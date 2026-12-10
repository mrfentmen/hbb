//! Resolver shared surface for `hermes-platforms`.
//!
//! PARITY SCOPE: the shared types the application resolver needs, ported 1:1
//! from the pinned upstream tree `hermes_platform/resolver/` @ `a6d60ed` —
//! `core.py` ([`CheckState`], [`Observation`], [`Candidate`], [`Kind`],
//! [`LookupContext`], [`Resolution`], [`locate_command`]), `base.py`
//! ([`Effort`], [`Inspection`], [`Probe`]) and the `known_dirs.py` tables
//! `app.py` reads. The remaining resolver inventory rows (`resolver.core`
//! full surface, `resolver.base` protocols, `resolver.known_dirs`,
//! `resolver.git`, `resolver.availability`, `resolver.windows_system`) are
//! separate rows; when their standalone ports land they supersede the
//! copies in this file and the duplicates collapse into them.
//!
//! Intentional divergences (documented per RULES.md §2):
//! - Upstream's `runtime_checkable` Protocol classes (`Resolver`,
//!   `Probeable`) are static-typing artifacts with no runtime behavior
//!   beyond `isinstance` checks; they are not ported.
//! - Upstream `LookupContext` uses a module-level `ABSENT` sentinel object
//!   for "caller did not say"; here that tri-state is [`PathSetting`].
//!   Absent, ambient (`None`) and explicit `""` keep their upstream
//!   meanings.
//! - Python `sys.platform` checks become compile-time `#[cfg]` checks;
//!   observable behavior per host is identical.
//! - `os.path.expanduser` has no `/etc/passwd` fallback when `HOME` is
//!   unset (the path is returned unchanged); environment values that are
//!   not valid UTF-8 are treated as unset.

use std::env;
use std::fs;
use std::path::Path;

/// Upstream `Kind = Literal["explicit_path", "path_executable", "known_path", "package_runner",
/// "missing"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ExplicitPath,
    PathExecutable,
    KnownPath,
    PackageRunner,
    Missing,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::ExplicitPath => "explicit_path",
            Kind::PathExecutable => "path_executable",
            Kind::KnownPath => "known_path",
            Kind::PackageRunner => "package_runner",
            Kind::Missing => "missing",
        }
    }
}

/// Upstream `CheckState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    NotChecked,
    Present,
    Absent,
    Unavailable,
    Error,
}

impl CheckState {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckState::NotChecked => "not_checked",
            CheckState::Present => "present",
            CheckState::Absent => "absent",
            CheckState::Unavailable => "unavailable",
            CheckState::Error => "error",
        }
    }
}

/// Upstream `Observation` — "One checked fact. Consumers branch on `state`;
/// `detail` is never parsed."
#[derive(Debug, Clone, PartialEq)]
pub struct Observation<T> {
    pub state: CheckState,
    pub value: Option<T>,
    pub detail: String,
}

impl<T> Observation<T> {
    pub fn new(state: CheckState, value: Option<T>, detail: impl Into<String>) -> Self {
        Observation {
            state,
            value,
            detail: detail.into(),
        }
    }

    pub fn not_checked() -> Self {
        Observation {
            state: CheckState::NotChecked,
            value: None,
            detail: String::new(),
        }
    }
}

/// Upstream `Candidate`.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub value: String,
    pub source: String,
    pub present: bool,
}

/// Upstream `LookupContext`'s `path` tri-state: `ABSENT` = caller did not
/// say (ambient), `Ambient` = `None` = ambient, `Explicit("")` = search
/// nothing.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum PathSetting {
    #[default]
    Absent,
    Ambient,
    Explicit(String),
}

/// Upstream `LookupContext`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LookupContext {
    pub path: PathSetting,
    pub pathext: Option<String>,
}

impl LookupContext {
    pub fn effective_path(&self) -> Option<&str> {
        match &self.path {
            PathSetting::Explicit(s) => Some(s),
            _ => None,
        }
    }
}

/// Upstream `Resolution`.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub kind: Kind,
    pub candidates: Vec<Candidate>,
}

impl Resolution {
    pub fn command(&self) -> Vec<String> {
        match self.candidates.iter().find(|c| c.present) {
            Some(c) => vec![c.value.clone()],
            None => Vec::new(),
        }
    }

    pub fn source(&self) -> &str {
        match self.candidates.iter().find(|c| c.present) {
            Some(c) => &c.source,
            None => "none",
        }
    }

    pub fn present(&self) -> Vec<&Candidate> {
        self.candidates.iter().filter(|c| c.present).collect()
    }

    pub fn found(&self) -> bool {
        self.kind != Kind::Missing
    }
}

/// Upstream `base.Effort` — what `probe` may do. `Network` never implies
/// subprocess; `Diagnostic` alone may spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Local,
    Network,
    Diagnostic,
}

/// Upstream `base.Inspection`.
#[derive(Debug, Clone, PartialEq)]
pub struct Inspection {
    pub version: Observation<String>,
    pub signer: Observation<String>,
}

impl Inspection {
    pub fn ok(&self) -> bool {
        self.version.state != CheckState::Error && self.signer.state != CheckState::Error
    }
}

/// Upstream `base.Probe`. (Upstream `__bool__` raises `TypeError`; a Rust
/// struct simply has no boolean conversion, so that check has no
/// counterpart here.)
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub running: Observation<bool>,
    pub answering: Observation<bool>,
    pub endpoint: Observation<String>,
}

/// Upstream `os.path.expanduser` for the prefixes the resolver sees: `~`
/// and `~<sep>` resolve to the home directory, everything else (including
/// `~user`) is returned unchanged.
fn expanduser(path: &str) -> String {
    fn home() -> Option<String> {
        #[cfg(windows)]
        {
            if let Ok(home) = env::var("USERPROFILE") {
                return Some(home);
            }
            if let (Ok(drive), Ok(dir)) = (env::var("HOMEDRIVE"), env::var("HOMEPATH")) {
                return Some(format!("{drive}{dir}"));
            }
            None
        }
        #[cfg(not(windows))]
        env::var("HOME").ok()
    }
    if path == "~" {
        return home().unwrap_or_else(|| path.to_string());
    }
    #[cfg(windows)]
    let rest = path
        .strip_prefix('~')
        .and_then(|r| r.strip_prefix(['/', '\\']));
    #[cfg(not(windows))]
    let rest = path.strip_prefix("~/");
    if let Some(rest) = rest {
        if let Some(h) = home() {
            #[cfg(windows)]
            return format!("{h}\\{rest}");
            #[cfg(not(windows))]
            return format!("{h}/{rest}");
        }
    }
    path.to_string()
}

/// Upstream `os.path.expandvars`: POSIX expands `$VAR` and `${VAR}` (with
/// upstream's single-quote handling), Windows expands `%VAR%`; unknown
/// names are left unchanged.
fn expandvars(s: &str) -> String {
    #[cfg(windows)]
    {
        let mut out = String::new();
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '%' {
                match chars[i + 1..].iter().position(|&c| c == '%') {
                    Some(pos) => {
                        let name: String = chars[i + 1..i + 1 + pos].iter().collect();
                        i += pos + 2;
                        if !name.is_empty() {
                            match env::var(&name) {
                                Ok(value) => out.push_str(&value),
                                Err(_) => out.push_str(&format!("%{name}%")),
                            }
                        } else {
                            out.push_str("%%");
                        }
                    }
                    None => {
                        out.push('%');
                        i += 1;
                    }
                }
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        let mut out = String::new();
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\'' {
                match chars[i + 1..].iter().position(|&q| q == '\'') {
                    Some(pos) => {
                        let end = i + pos + 2;
                        out.extend(&chars[i..end]);
                        i = end;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                }
                continue;
            }
            if c != '$' {
                out.push(c);
                i += 1;
                continue;
            }
            if chars.get(i + 1) == Some(&'{') {
                match chars[i + 2..].iter().position(|&c| c == '}') {
                    Some(pos) => {
                        let name: String = chars[i + 2..i + 2 + pos].iter().collect();
                        i += pos + 3;
                        if !name.is_empty() {
                            match env::var(&name) {
                                Ok(value) => out.push_str(&value),
                                Err(_) => out.push_str(&format!("${{{name}}}")),
                            }
                        } else {
                            out.push_str("${}");
                        }
                    }
                    None => {
                        out.extend(&chars[i..]);
                        break;
                    }
                }
            } else {
                let mut name = String::new();
                i += 1;
                // Upstream varchars: ASCII letters, digits and '_'.
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    name.push(chars[i]);
                    i += 1;
                }
                match env::var(&name) {
                    Ok(value) => out.push_str(&value),
                    Err(_) if !name.is_empty() => out.push_str(&format!("${name}")),
                    Err(_) => out.push('$'),
                }
            }
        }
        out
    }
}

/// Upstream `_expand` (defined identically in `core.py` and `app.py`):
/// `expandvars(expanduser(path))`.
pub(crate) fn expand_path(path: &str) -> String {
    expandvars(&expanduser(path))
}

/// Upstream `_is_executable_file`.
pub(crate) fn is_executable_file(path: &str) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::metadata(path) {
            Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    }
    #[cfg(not(unix))]
    {
        fs::metadata(path).is_ok_and(|m| m.is_file())
    }
}

fn path_dirs(effective: Option<&str>) -> Vec<std::path::PathBuf> {
    match effective {
        Some(p) => env::split_paths(p).collect(),
        None => match env::var_os("PATH") {
            Some(p) => env::split_paths(&p).collect(),
            None => Vec::new(),
        },
    }
}

/// On Windows a bare name in a known dir may carry any PATHEXT suffix; one
/// candidate is recorded per dir.
fn known_dir_variants(base: &Path) -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        let exts = env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string());
        let mut variants = vec![base.to_path_buf()];
        for ext in exts.split(';').filter(|e| !e.is_empty()) {
            let mut b = base.as_os_str().to_owned();
            b.push(ext);
            variants.push(std::path::PathBuf::from(b));
        }
        variants
    }
    #[cfg(not(windows))]
    {
        vec![base.to_path_buf()]
    }
}

#[cfg(windows)]
fn which_one(name: &str, effective: Option<&str>) -> Option<String> {
    let pathext = env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string());
    let files: Vec<String> = [name.to_string()]
        .into_iter()
        .chain(
            pathext
                .split(';')
                .filter(|e| !e.is_empty())
                .map(|e| format!("{name}{e}")),
        )
        .collect();
    for dir in path_dirs(effective) {
        for file in &files {
            let full = dir.join(file);
            if is_executable_file(&full.to_string_lossy()) {
                return Some(full.to_string_lossy().into_owned());
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn which_one(name: &str, effective: Option<&str>) -> Option<String> {
    for dir in path_dirs(effective) {
        let full = dir.join(name);
        if is_executable_file(&full.to_string_lossy()) {
            return Some(full.to_string_lossy().into_owned());
        }
    }
    None
}

/// Upstream `_which`: `shutil.which` over the effective path (`""` means
/// search nothing, ambient means `PATH`), with the caller's `pathext`
/// honored on Windows without mutating the environment.
fn which(name: &str, ctx: &LookupContext) -> Option<String> {
    if matches!(&ctx.path, PathSetting::Explicit(s) if s.is_empty()) {
        return None;
    }
    let effective = ctx.effective_path();
    #[cfg(windows)]
    {
        if let Some(pathext) = &ctx.pathext {
            for ext in std::iter::once(String::new()).chain(
                pathext
                    .split(';')
                    .filter(|e| !e.is_empty())
                    .map(str::to_string),
            ) {
                let hit = which_one(&format!("{name}{ext}"), effective);
                if hit.is_some() {
                    return hit;
                }
            }
            return None;
        }
    }
    which_one(name, effective)
}

/// Upstream `locate_command`: find `name` on PATH, then in `known_dirs`,
/// recording every candidate in probe order. Reads file metadata only; it
/// never opens a file, spawns, or connects.
pub fn locate_command(name: &str, ctx: Option<&LookupContext>, known_dirs: &[&str]) -> Resolution {
    let ctx = ctx.cloned().unwrap_or_default();
    let name = name.trim();
    let has_sep = if cfg!(windows) {
        name.contains(['/', '\\'])
    } else {
        name.contains('/')
    };
    if has_sep {
        // A relative explicit path would resolve against the ambient cwd; only absolute paths
        // are trusted.
        let expanded = expand_path(name);
        let present = Path::new(&expanded).is_absolute() && is_executable_file(&expanded);
        let cand = Candidate {
            value: expanded,
            source: "explicit".to_string(),
            present,
        };
        let kind = if present {
            Kind::ExplicitPath
        } else {
            Kind::Missing
        };
        return Resolution {
            kind,
            candidates: vec![cand],
        };
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    let hit = which(name, &ctx);
    candidates.push(Candidate {
        value: hit.clone().unwrap_or_else(|| name.to_string()),
        source: "PATH".to_string(),
        present: hit.is_some(),
    });
    for dir in known_dirs {
        let base = Path::new(&expand_path(dir)).join(name);
        let found = known_dir_variants(&base)
            .into_iter()
            .map(|v| v.to_string_lossy().into_owned())
            .find(|v| is_executable_file(v.as_str()));
        let present = found.is_some();
        candidates.push(Candidate {
            value: found.unwrap_or_else(|| base.to_string_lossy().into_owned()),
            source: format!("known_dir:{dir}"),
            present,
        });
    }
    let mut kind = Kind::Missing;
    for cand in &candidates {
        if cand.present {
            kind = if cand.source == "PATH" {
                Kind::PathExecutable
            } else {
                Kind::KnownPath
            };
            break;
        }
    }
    Resolution { kind, candidates }
}

/// Upstream `known_dirs.py` tables read by `app.py`. The full `known_dirs`
/// row (homebrew, node, hermes-vendored, machine markers, ...) is a separate
/// inventory row and lives elsewhere when ported.
pub mod known_dirs {
    /// Upstream `mac_application_dirs`.
    pub fn mac_application_dirs() -> Vec<&'static str> {
        if cfg!(target_os = "macos") {
            vec!["/Applications", "~/Applications"]
        } else {
            Vec::new()
        }
    }

    /// Upstream `flatpak_export_dirs` — where flatpak links each installed
    /// app's launcher, named by its app id (system, then per-user).
    pub fn flatpak_export_dirs() -> Vec<&'static str> {
        if cfg!(target_os = "linux") {
            vec![
                "/var/lib/flatpak/exports/bin",
                "~/.local/share/flatpak/exports/bin",
            ]
        } else {
            Vec::new()
        }
    }

    /// Upstream `snap_bin_dirs`.
    pub fn snap_bin_dirs() -> Vec<&'static str> {
        if cfg!(target_os = "linux") {
            vec!["/snap/bin"]
        } else {
            Vec::new()
        }
    }
}

pub mod app;
mod plist;

pub use app::{AppDef, AppLocation, AppResolver, Endpoint, LocationSpec, LOCATION_KINDS};
