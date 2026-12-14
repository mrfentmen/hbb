//! Stdio MCP servers whose native addon was built for another Node.js.
//!
//! PARITY: `tools/mcp/node_abi.py` @ a6d60ed (88 LOC).
//!
//! Hermes runs every stdio MCP server on its own managed Node, never the
//! user's. A server whose `.node` addon was compiled under another Node dies
//! at startup with `NODE_MODULE_VERSION` / `ERR_DLOPEN_FAILED`, and only its
//! stderr says so. This module turns that stderr into an error naming the
//! remedy: rebuild the server under Hermes's Node.
//!
//! DIVERGENCE: upstream reads the managed node/npm through `pm` at call time
//! (`_managed`, importing `pm.installed_package` lazily). Rust has no `pm`
//! crate on this side of the boundary, so the managed install is an explicit
//! caller-provided input (`node_abi_error` takes `node`/`npm` instead of
//! importing them). The message construction is otherwise entry-for-entry.

use std::fmt;
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;

/// Stderr markers of a native-addon load failure (upstream `_ABI_MARKERS`).
pub const ABI_MARKERS: &[&str] = &["NODE_MODULE_VERSION", "ERR_DLOPEN_FAILED"];

static MODULE_PATH_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"'([^'\n]+?\.node)'|(\S+?\.node):").expect("node_abi module regex"));

static ABI_VERSIONS_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)using\s+NODE_MODULE_VERSION (\d+)\..*?requires\s+NODE_MODULE_VERSION (\d+)")
        .expect("node_abi versions regex")
});

/// A stdio server's native addon does not load under Hermes's Node.
/// Permanent: every retry loads the same binary, so the server parks until
/// the user rebuilds it (upstream `NodeAbiMismatchError`, a `RuntimeError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeAbiMismatchError(String);

impl NodeAbiMismatchError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// Upstream `str(exc)`: the constructor message, nothing else.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NodeAbiMismatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NodeAbiMismatchError {}

/// Whether stderr shows a native-addon load failure (upstream guard in
/// `node_abi_error`: non-empty stderr containing either marker).
pub fn is_abi_failure(stderr_text: &str) -> bool {
    !stderr_text.is_empty()
        && ABI_MARKERS.iter().any(|marker| stderr_text.contains(marker))
}

/// The `.node` path from stderr, quoted (`'...node'`) or bare (`...node:`)
/// (upstream `_MODULE_PATH.search`).
pub fn extract_module_path(stderr_text: &str) -> Option<String> {
    let found = MODULE_PATH_RE.captures(stderr_text)?;
    let quoted = found.get(1).map(|m| m.as_str().to_string());
    let bare = found.get(2).map(|m| m.as_str().to_string());
    quoted.or(bare)
}

/// `(built_against, required_by_ours)` from a
/// `using NODE_MODULE_VERSION X... requires NODE_MODULE_VERSION Y` span
/// (upstream `_ABI_VERSIONS.search`).
pub fn extract_abi_versions(stderr_text: &str) -> Option<(String, String)> {
    let found = ABI_VERSIONS_RE.captures(stderr_text)?;
    Some((
        found.get(1)?.as_str().to_string(),
        found.get(2)?.as_str().to_string(),
    ))
}

/// `(project root, package name)` owning a `.node` path: the directory above
/// its innermost `node_modules` and the (possibly scoped) package under it
/// (upstream `_package_of`).
pub fn package_of(module_path: &str) -> (Option<PathBuf>, String) {
    let parts: Vec<String> = Path::new(module_path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let marks: Vec<usize> = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| part.as_str() == "node_modules")
        .map(|(i, _)| i)
        .collect();
    let Some(&at) = marks.last() else {
        return (None, String::new());
    };
    if at + 1 >= parts.len() {
        return (None, String::new());
    }
    let mut package = parts[at + 1].clone();
    if package.starts_with('@') && at + 2 < parts.len() {
        package = format!("{package}/{}", parts[at + 2]);
    }
    let collected: PathBuf = parts[..at].iter().collect();
    let root = if collected.as_os_str().is_empty() {
        // Upstream `str(Path())` renders as ".".
        PathBuf::from(".")
    } else {
        collected
    };
    (Some(root), package)
}

/// Upstream `shlex.quote`: leave shell-safe bytes bare, single-quote rest.
fn shell_quote_posix(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Upstream windows quoting: `'...'` with `''` for an embedded quote.
fn shell_quote_windows(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn quote(value: &str) -> String {
    if cfg!(windows) {
        shell_quote_windows(value)
    } else {
        shell_quote_posix(value)
    }
}

/// The fix in the host shell's syntax (upstream `_remedy`).
pub fn remedy(root: Option<&Path>, package: &str, node: &Path, npm: &Path) -> String {
    let target = match root {
        Some(root) => format!(" {} --prefix {}", quote(package), quote(&root.to_string_lossy())),
        None => String::new(),
    };
    let rebuild = if cfg!(windows) {
        let path_entry = format!("{};", node.parent().unwrap_or(Path::new("")).display());
        format!(
            "$env:Path = {} + $env:Path; & {} rebuild{target}",
            quote(&path_entry),
            quote(&npm.to_string_lossy())
        )
    } else {
        format!(
            "PATH={}:\"$PATH\" {} rebuild{target}",
            quote(&node.parent().unwrap_or(Path::new("")).to_string_lossy()),
            quote(&npm.to_string_lossy())
        )
    };
    let Some(root) = root else {
        return format!("in the server's package directory run {rebuild}");
    };
    let parent_name = root
        .parent()
        .and_then(|parent| parent.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    if parent_name.as_deref() != Some("_npx") {
        return rebuild;
    }
    let delete = if cfg!(windows) {
        format!(
            "Remove-Item -Recurse -Force {}",
            quote(&root.to_string_lossy())
        )
    } else {
        format!("rm -rf {}", quote(&root.to_string_lossy()))
    };
    format!("{delete} (Hermes reinstalls it on the next start), or {rebuild}")
}

/// The remedy-naming error for a server whose stderr shows a native-addon
/// load failure, else `None` (upstream `node_abi_error`).
///
/// `node` is Hermes's own `(binary, version)` (upstream `_managed("node")`)
/// and `npm` its npm binary (upstream `_managed("npm")`); either `None`
/// means PM has no managed install, yielding the install-Hermes-Node message.
pub fn node_abi_error(
    server_name: &str,
    stderr_text: &str,
    node: Option<(&Path, &str)>,
    npm: Option<&Path>,
) -> Option<NodeAbiMismatchError> {
    if !is_abi_failure(stderr_text) {
        return None;
    }
    let module = extract_module_path(stderr_text).unwrap_or_default();
    let versions = extract_abi_versions(stderr_text);
    let node_version = node.map(|(_, version)| version).unwrap_or("");
    let ours = format!("Hermes's Node {node_version}").trim_end().to_string();
    let built = match versions {
        Some((built_against, required)) => {
            format!("NODE_MODULE_VERSION {built_against}; {ours} needs {required}")
        }
        None => format!("it does not load under {ours}"),
    };
    let seen = if module.is_empty() {
        "see logs/mcp-stderr.log".to_string()
    } else {
        module.clone()
    };
    // Diagnosis first: the startup banner keeps only the first ~120 chars.
    let head = format!(
        "native addon built for a different Node.js ({built}): {seen}. \
         Hermes runs MCP servers on its own Node; rebuild the server under it"
    );
    let (Some((node_bin, _)), Some(npm_bin)) = (node, npm) else {
        return Some(NodeAbiMismatchError::new(format!(
            "{head}: install Hermes's Node with `hermes pm install npm`, then run \
             `hermes mcp test {server_name}`"
        )));
    };
    let (root, package) = if module.is_empty() {
        (None, String::new())
    } else {
        package_of(&module)
    };
    Some(NodeAbiMismatchError::new(format!(
        "{head}: {}",
        remedy(root.as_deref(), &package, node_bin, npm_bin)
    )))
}
