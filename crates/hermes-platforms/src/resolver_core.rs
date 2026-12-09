//! Passive command location and the result types every resolver shares.
//!
//! PARITY SCOPE: `hermes_platform/resolver/core.py` @ `a6d60ed` — `ABSENT`,
//! `CheckState`, `Observation`, `Candidate`, `LookupContext`, `Resolution`,
//! `Kind`, `locate_command`.
//!
//! `locate_command` reads only file metadata. It never opens a file, spawns,
//! or connects.
//!
//! ## Seam mapping (Python -> Rust)
//!
//! - `ABSENT` (caller did not say) -> [`LookupPath::Absent`]; `None`
//!   (ambient) -> [`LookupPath::Ambient`]; `""` (search nothing) ->
//!   [`LookupPath::Explicit`] with an empty string.
//! - `Kind` (a `Literal`) -> [`Kind`]; [`Kind::as_str`] returns the exact
//!   upstream snake_case spellings.
//! - `Resolution.command` (a 0/1-tuple) -> [`Resolution::command`], which
//!   returns the same single value as `Option<&str>`.
//! - `ctx.pathext` is honored on Windows only, matching the
//!   `os.name == "nt"` guard upstream.

use std::path::{Path, PathBuf};

/// Check states for one observed fact. `detail` on [`Observation`] is never parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    NotChecked,
    Present,
    Absent,
    Unavailable,
    Error,
}

impl CheckState {
    /// Upstream `CheckState` value spellings (`"not_checked"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            CheckState::NotChecked => "not_checked",
            CheckState::Present => "present",
            CheckState::Absent => "absent",
            CheckState::Unavailable => "unavailable",
            CheckState::Error => "error",
        }
    }
}

/// One checked fact. Consumers branch on `state`; `detail` is never parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation<T> {
    pub state: CheckState,
    pub value: Option<T>,
    pub detail: String,
}

impl<T> Observation<T> {
    /// An unchecked fact: `NOT_CHECKED` with no value and no detail.
    pub fn not_checked() -> Self {
        Self {
            state: CheckState::NotChecked,
            value: None,
            detail: String::new(),
        }
    }
}

/// One probed location for a command name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub value: String,
    pub source: String,
    pub present: bool,
}

/// What the caller said about the search path: unsaid, ambient, or explicit.
///
/// `""` (explicit empty) means "search nothing", matching `ctx.path == ""`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupPath {
    Absent,
    Ambient,
    Explicit(String),
}

impl Default for LookupPath {
    fn default() -> Self {
        LookupPath::Absent
    }
}

/// Where to look. `path` defaults to [`LookupPath::Absent`] (caller did not
/// say); both `Absent` and `Ambient` search the ambient `PATH`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LookupContext {
    pub path: LookupPath,
    pub pathext: Option<String>,
}

impl LookupContext {
    /// The `PATH`-style search root, or `None` for an ambient search.
    pub fn effective_path(&self) -> Option<&str> {
        match &self.path {
            LookupPath::Explicit(s) => Some(s.as_str()),
            LookupPath::Absent | LookupPath::Ambient => None,
        }
    }
}

/// Where a located command came from. `PackageRunner` is never emitted here;
/// it exists because sibling resolvers share this vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    ExplicitPath,
    PathExecutable,
    KnownPath,
    PackageRunner,
    Missing,
}

impl Kind {
    /// Upstream `Kind` literal spellings.
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::ExplicitPath => "explicit_path",
            Kind::PathExecutable => "path_executable",
            Kind::KnownPath => "known_path",
            Kind::PackageRunner => "package_runner",
            Kind::Missing => "missing",
        }
    }
}

/// Every probed candidate in probe order, plus the winning kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub kind: Kind,
    pub candidates: Vec<Candidate>,
}

impl Resolution {
    /// The winning command value: the first present candidate, if any.
    pub fn command(&self) -> Option<&str> {
        self.candidates
            .iter()
            .find(|c| c.present)
            .map(|c| c.value.as_str())
    }

    /// The winning candidate's source, or `"none"` when nothing is present.
    pub fn source(&self) -> &str {
        self.candidates
            .iter()
            .find(|c| c.present)
            .map(|c| c.source.as_str())
            .unwrap_or("none")
    }

    /// The present candidates, in probe order.
    pub fn present(&self) -> Vec<&Candidate> {
        self.candidates.iter().filter(|c| c.present).collect()
    }

    /// Whether any candidate was found (`kind != "missing"`).
    pub fn found(&self) -> bool {
        self.kind != Kind::Missing
    }
}

/// `~` / `~/` prefix expansion from `HOME` (else `USERPROFILE`).
fn expand_user(path: &str) -> String {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|s| s.to_string_lossy().into_owned());
    match home {
        Some(h) if path == "~" => h,
        Some(h) if path.starts_with("~/") => format!("{h}{}", &path[1..]),
        #[cfg(windows)]
        Some(h) if path.starts_with("~\\") => format!("{h}{}", &path[1..]),
        _ => path.to_string(),
    }
}

fn is_var_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `$name` / `${name}` expansion (plus `%name%` on Windows). Unknown or
/// malformed references are left as-is, matching `os.path.expandvars`.
fn expand_vars(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' {
            if i + 1 < chars.len() && chars[i + 1] == '{' {
                match chars[i + 2..].iter().position(|&c| c == '}') {
                    Some(end) => {
                        let name: String = chars[i + 2..i + 2 + end].iter().collect();
                        if !name.is_empty() && name.chars().all(is_var_char) {
                            match std::env::var(&name) {
                                Ok(v) => out.push_str(&v),
                                Err(_) => out.push_str(&chars[i..i + 2 + end + 1].iter().collect::<String>()),
                            }
                        } else {
                            out.push_str(&chars[i..i + 2 + end + 1].iter().collect::<String>());
                        }
                        i += 2 + end + 1;
                    }
                    None => {
                        out.push('$');
                        i += 1;
                    }
                }
            } else {
                let mut j = i + 1;
                while j < chars.len() && is_var_char(chars[j]) {
                    j += 1;
                }
                if j == i + 1 {
                    out.push('$');
                    i += 1;
                } else {
                    let name: String = chars[i + 1..j].iter().collect();
                    match std::env::var(&name) {
                        Ok(v) => out.push_str(&v),
                        Err(_) => out.push_str(&chars[i..j].iter().collect::<String>()),
                    }
                    i = j;
                }
            }
        } else if cfg!(windows) && chars[i] == '%' {
            match chars[i + 1..].iter().position(|&c| c == '%') {
                Some(end) if end > 0 => {
                    let name: String = chars[i + 1..i + 1 + end].iter().collect();
                    if name.chars().all(is_var_char) {
                        match std::env::var(&name) {
                            Ok(v) => out.push_str(&v),
                            Err(_) => out.push_str(&chars[i..i + 1 + end + 1].iter().collect::<String>()),
                        }
                    } else {
                        out.push_str(&chars[i..i + 1 + end + 1].iter().collect::<String>());
                    }
                    i += 1 + end + 1;
                }
                _ => {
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

/// `os.path.expanduser` then `os.path.expandvars`.
fn expand(path: &str) -> String {
    expand_vars(&expand_user(path))
}

/// Regular file plus execute permission (any `+x` bit on Unix; existence on
/// Windows, where executability is extension-based and probed via PATHEXT).
fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::metadata(path) {
            Ok(m) => m.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Search roots for a raw file name: the explicit override, else ambient `PATH`.
fn search_roots(search_path: Option<&str>) -> Vec<PathBuf> {
    match search_path {
        Some(p) => std::env::split_paths(p).collect(),
        None => std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default(),
    }
}

/// Direct `PATH` search with no extension probing.
fn search_dirs(name: &str, search_path: Option<&str>) -> Option<String> {
    for dir in search_roots(search_path) {
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

/// Ambient Windows extension list, `""` first so a fully-suffixed name wins.
#[cfg(windows)]
fn ambient_pathext_exts() -> Vec<String> {
    let raw =
        std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    let mut exts = vec![String::new()];
    exts.extend(raw.split(';').filter(|e| !e.is_empty()).map(str::to_string));
    exts
}

/// `shutil.which` equivalent for a bare name: `""` searches nothing; an
/// explicit `pathext` is honored only on Windows without touching the
/// environment.
fn which(name: &str, ctx: &LookupContext) -> Option<String> {
    if let LookupPath::Explicit(s) = &ctx.path {
        if s.is_empty() {
            return None;
        }
    }
    let effective = ctx.effective_path();
    #[cfg(windows)]
    {
        if let Some(pathext) = ctx.pathext.as_deref() {
            let mut tries = vec![String::new()];
            tries.extend(
                pathext
                    .split(';')
                    .filter(|e| !e.is_empty())
                    .map(str::to_string),
            );
            for ext in &tries {
                if let Some(hit) = search_dirs(&format!("{name}{ext}"), effective) {
                    return Some(hit);
                }
            }
            return None;
        }
        let exts = ambient_pathext_exts();
        for dir in search_roots(effective) {
            for ext in &exts {
                let candidate = dir.join(format!("{name}{ext}"));
                if is_executable_file(&candidate) {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        search_dirs(name, effective)
    }
}

/// Known-dir candidate variants: one per dir; on Windows each bare name may
/// carry any `PATHEXT` suffix but still records a single candidate per dir.
fn known_dir_variants(base: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        let raw = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string());
        let mut out = vec![base.to_string()];
        out.extend(
            raw.split(';')
                .filter(|e| !e.is_empty())
                .map(|e| format!("{base}{e}")),
        );
        out
    }
    #[cfg(not(windows))]
    {
        vec![base.to_string()]
    }
}

/// Find `name` on `PATH`, then in `known_dirs`, recording every candidate in
/// probe order. A name with a path separator is an explicit path: only an
/// absolute executable path counts, so a relative path never resolves
/// against the ambient working directory.
pub fn locate_command(name: &str, ctx: &LookupContext, known_dirs: &[&str]) -> Resolution {
    let name = name.trim();
    let has_sep = name.contains(std::path::MAIN_SEPARATOR)
        || (cfg!(windows) && name.contains('/'));
    if has_sep {
        let expanded = expand(name);
        let expanded_path = Path::new(&expanded);
        let present = expanded_path.is_absolute() && is_executable_file(expanded_path);
        return Resolution {
            kind: if present {
                Kind::ExplicitPath
            } else {
                Kind::Missing
            },
            candidates: vec![Candidate {
                value: expanded,
                source: "explicit".to_string(),
                present,
            }],
        };
    }

    let mut candidates = Vec::with_capacity(1 + known_dirs.len());
    let hit = which(name, ctx);
    candidates.push(Candidate {
        value: hit.clone().unwrap_or_else(|| name.to_string()),
        source: "PATH".to_string(),
        present: hit.is_some(),
    });
    for d in known_dirs {
        let base = Path::new(&expand(d))
            .join(name)
            .to_string_lossy()
            .into_owned();
        let found = known_dir_variants(&base)
            .into_iter()
            .find(|v| is_executable_file(Path::new(v)));
        candidates.push(Candidate {
            value: found.clone().unwrap_or_else(|| base.clone()),
            source: format!("known_dir:{d}"),
            present: found.is_some(),
        });
    }

    let mut kind = Kind::Missing;
    for c in &candidates {
        if c.present {
            kind = if c.source == "PATH" {
                Kind::PathExecutable
            } else {
                Kind::KnownPath
            };
            break;
        }
    }
    Resolution { kind, candidates }
}
