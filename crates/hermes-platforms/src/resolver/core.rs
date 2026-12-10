//! Result and context types shared by every resolver, plus passive command
//! location (`locate_command`).
//!
//! PARITY SCOPE: `hermes_platform/resolver/core.py` @ `a6d60ed` — 1:1 port of
//! `CheckState`, `Observation`, `Candidate`, `LookupContext`, `Resolution`,
//! and `locate_command`. Like upstream, `locate_command` reads only file
//! metadata: it never opens a file, spawns, or connects.
//!
//! Type mapping to upstream:
//! - `Kind = Literal["explicit_path", "path_executable", "known_path",
//!   "missing"]` → the `Kind` enum (upstream strings via `Kind::as_str`).
//! - `LookupContext.path`'s `str | None | ABSENT` union → the `LookupPath`
//!   enum; the `ABSENT` sentinel is `LookupPath::Absent`.
//! - `Resolution.command`'s zero-or-one element tuple → `Option<String>`.
//!
//! Divergences (std-only port; no `shutil`, `pwd`, or `os.confstr`):
//! - Unix `os.access(p, os.X_OK)` is approximated by "any execute bit set"
//!   (`mode & 0o111`): std exposes no effective uid, so a file whose execute
//!   bits exist but are not granted to the effective user is a false
//!   positive. Windows `X_OK` behaves as existence, as in CPython.
//! - `shutil.which` with `PATH` unset falls back to `os.confstr("CS_PATH")`
//!   then `os.defpath`; this port uses the reference platform's
//!   `os.defpath` value (`/bin:/usr/bin`) directly. On Windows an unset
//!   `PATH` finds nothing.
//! - `os.path.expanduser`'s `~user` form needs the `pwd` database; such
//!   names are returned unchanged (upstream falls back to `pwd.getpwnam` /
//!   `USERNAME` profile guessing).
//! - `shutil.which`'s `PATH`-directory dedup via `os.path.normcase` (no
//!   observable effect on the first hit) and its dirname fast path
//!   (unreachable: `locate_command` routes any name containing a separator
//!   to the explicit-path branch before `which` runs) are omitted.
//! - Windows `_winapi.NeedCurrentDirectoryForExePathW` is approximated by its
//!   documented contract: the current directory is searched unless the
//!   `NoDefaultCurrentDirectoryInExePath` entry is present in the injected
//!   environment.
//! - The crate reads no process environment (no-live-credentials audit,
//!   task 267): every `os.environ` value upstream reads — `PATH`,
//!   `PATHEXT`, `HOME`, `USERPROFILE`, `HOMEPATH`, `HOMEDRIVE`,
//!   `USERNAME`, `NoDefaultCurrentDirectoryInExePath`, and any `$var` /
//!   `%var%` expansion target — is served from the `ResolverEnv` map
//!   passed to `locate_command` instead; a missing entry behaves like an
//!   unset variable. Map values are `String`, so the upstream non-Unicode
//!   case cannot arise.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Upstream `Kind = Literal[...]`: which branch of the search produced the
/// result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    ExplicitPath,
    PathExecutable,
    KnownPath,
    Missing,
}

impl Kind {
    /// Upstream literal string.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::ExplicitPath => "explicit_path",
            Kind::PathExecutable => "path_executable",
            Kind::KnownPath => "known_path",
            Kind::Missing => "missing",
        }
    }
}

/// Upstream `CheckState`: the state of one checked fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckState {
    NotChecked,
    Present,
    Absent,
    Unavailable,
    Error,
}

impl CheckState {
    /// Upstream enum value string.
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

/// One checked fact. Consumers branch on `state`; `detail` is never parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation<T> {
    pub state: CheckState,
    pub value: Option<T>,
    pub detail: String,
}

impl<T> Observation<T> {
    pub fn not_checked() -> Self {
        Self {
            state: CheckState::NotChecked,
            value: None,
            detail: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub value: String,
    pub source: String,
    pub present: bool,
}

/// Upstream `path: str | None | ABSENT`: `Absent` = caller did not say,
/// `Ambient` = `None` (ambient), `Explicit` = the search path — with
/// `Explicit("")` meaning search nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LookupPath {
    #[default]
    Absent,
    Ambient,
    Explicit(String),
}

/// Upstream `LookupContext` frozen dataclass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LookupContext {
    pub path: LookupPath,
    pub pathext: Option<String>,
}

impl LookupContext {
    /// `ABSENT` and `None` both mean ambient; only a real string wins (`""`
    /// included — `_which` short-circuits on it separately).
    pub fn effective_path(&self) -> Option<&str> {
        match &self.path {
            LookupPath::Explicit(p) => Some(p),
            LookupPath::Absent | LookupPath::Ambient => None,
        }
    }
}

/// The environment the resolver searches, injected by the caller: the crate
/// reads no process environment (no-live-credentials audit, task 267), so
/// every value upstream reads from `os.environ` is a map entry here, and a
/// missing entry behaves like an unset variable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolverEnv {
    pub vars: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub kind: Kind,
    pub candidates: Vec<Candidate>,
}

impl Resolution {
    /// First present candidate's value, or nothing.
    pub fn command(&self) -> Option<String> {
        self.candidates
            .iter()
            .find(|c| c.present)
            .map(|c| c.value.clone())
    }

    /// First present candidate's source, or `"none"`.
    pub fn source(&self) -> &str {
        self.candidates
            .iter()
            .find(|c| c.present)
            .map(|c| c.source.as_str())
            .unwrap_or("none")
    }

    pub fn present(&self) -> Vec<&Candidate> {
        self.candidates.iter().filter(|c| c.present).collect()
    }

    pub fn found(&self) -> bool {
        self.kind != Kind::Missing
    }
}

/// `os.pathsep`
const PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };

/// CPython `shutil._WIN_DEFAULT_PATHEXT`.
const WIN_DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WS;.MSC";

/// Find `name` on PATH, then in `known_dirs`, recording every candidate in
/// probe order.
pub fn locate_command(
    name: &str,
    ctx: Option<&LookupContext>,
    known_dirs: &[&str],
    env: &ResolverEnv,
) -> Resolution {
    let default_ctx = LookupContext::default();
    let ctx = ctx.unwrap_or(&default_ctx);
    let name = name.trim();

    if has_path_separator(name) {
        let expanded = expand(name, env);
        // A relative explicit path would resolve against the ambient cwd; only absolute paths are trusted.
        let present = is_abs(&expanded) && is_executable_file(Path::new(&expanded));
        let candidates = vec![Candidate {
            value: expanded,
            source: "explicit".to_string(),
            present,
        }];
        let kind = if present {
            Kind::ExplicitPath
        } else {
            Kind::Missing
        };
        return Resolution { kind, candidates };
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    let hit = which(name, ctx, env);
    candidates.push(Candidate {
        value: hit.clone().unwrap_or_else(|| name.to_string()),
        source: "PATH".to_string(),
        present: hit.is_some(),
    });
    for d in known_dirs {
        let base = Path::new(&expand(d, env)).join(name);
        let base = base.to_string_lossy().into_owned();
        let found = known_dir_variants(&base, env)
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

/// Upstream `_known_dir_variants`: on Windows a bare name in a known dir may
/// carry any PATHEXT suffix; one candidate is recorded per dir.
fn known_dir_variants(base: &str, env: &ResolverEnv) -> Vec<String> {
    if !cfg!(windows) {
        return vec![base.to_string()];
    }
    let exts = match env.vars.get("PATHEXT") {
        Some(v) => v.as_str(),
        None => WIN_DEFAULT_PATHEXT,
    };
    let mut variants = vec![base.to_string()];
    variants.extend(
        exts.split(PATH_SEP)
            .filter(|e| !e.is_empty())
            .map(|e| format!("{base}{e}")),
    );
    variants
}

/// Upstream `_which`: the `LookupContext`-aware `shutil.which`.
fn which(name: &str, ctx: &LookupContext, env: &ResolverEnv) -> Option<String> {
    // An explicit empty path searches nothing; ambient is different from empty.
    if matches!(&ctx.path, LookupPath::Explicit(p) if p.is_empty()) {
        return None;
    }
    let effective = ctx.effective_path();
    if ctx.pathext.is_some() && cfg!(windows) {
        // shutil.which reads PATHEXT from os.environ; an explicit pathext is
        // honored without mutating it.
        let exts: Vec<&str> = ctx
            .pathext
            .as_deref()
            .unwrap_or("")
            .split(PATH_SEP)
            .filter(|e| !e.is_empty())
            .collect();
        for ext in std::iter::once("").chain(exts) {
            let probe = format!("{name}{ext}");
            if let Some(hit) = which_search(&probe, effective, env) {
                return Some(hit);
            }
        }
        return None;
    }
    which_search(name, effective, env)
}

/// `shutil.which(cmd, mode=F_OK | X_OK)` semantics: the PATH walk. The dirname
/// fast path is unreachable from `locate_command` (names with separators never
/// get here), so only the PATH walk is implemented.
fn which_search(cmd: &str, path: Option<&str>, env: &ResolverEnv) -> Option<String> {
    let path = match path {
        Some(p) => p.to_string(),
        None => env.vars.get("PATH").cloned().unwrap_or_else(|| {
            if cfg!(windows) {
                String::new()
            } else {
                // os.defpath (os.confstr("CS_PATH") is not reachable from std)
                "/bin:/usr/bin".to_string()
            }
        }),
    };
    // PATH='' doesn't match, whereas PATH=':' looks in the current directory.
    if path.is_empty() {
        return None;
    }
    let mut dirs: Vec<&str> = path.split(PATH_SEP).collect();
    if cfg!(windows)
        && env.vars.get("NoDefaultCurrentDirectoryInExePath").is_none()
        && !dirs.contains(&".")
    {
        // _winapi.NeedCurrentDirectoryForExePathW's documented env contract.
        dirs.insert(0, ".");
    }
    let files: Vec<String> = if cfg!(windows) {
        let source = match env.vars.get("PATHEXT") {
            Some(v) if !v.is_empty() => v.as_str(),
            _ => WIN_DEFAULT_PATHEXT,
        };
        let pathext: Vec<&str> = source
            .split(PATH_SEP)
            .filter(|e| !e.is_empty())
            .map(|e| e.trim_end_matches('.'))
            .collect();
        let mut files: Vec<String> = pathext.iter().map(|e| format!("{cmd}{e}")).collect();
        // With X_OK, simulate cmd.exe: direct match only if the extension is
        // in PATHEXT.
        if pathext
            .iter()
            .any(|e| cmd.to_uppercase().ends_with(&e.to_uppercase()))
        {
            files.insert(0, cmd.to_string());
        }
        files
    } else {
        vec![cmd.to_string()]
    };
    for dir in dirs {
        for file in &files {
            let candidate = Path::new(dir).join(file);
            if access_check(&candidate) {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// CPython `shutil._access_check`: exists, satisfies the mode, not a dir.
fn access_check(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(md) => !md.is_dir() && x_ok(&md),
        Err(_) => false,
    }
}

/// `os.path.isfile(p) and os.access(p, os.X_OK)`
fn is_executable_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(md) => md.is_file() && x_ok(&md),
        Err(_) => false,
    }
}

#[cfg(unix)]
fn x_ok(md: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    // os.access(X_OK) approximation: any execute bit (see module divergences).
    md.permissions().mode() & 0o111 != 0
}

#[cfg(windows)]
fn x_ok(_md: &fs::Metadata) -> bool {
    // CPython's os.access on Windows treats X_OK as F_OK (existence).
    true
}

/// `os.sep in name or (os.altsep and os.altsep in name)`
fn has_path_separator(name: &str) -> bool {
    if cfg!(windows) {
        name.contains('\\') || name.contains('/')
    } else {
        name.contains('/')
    }
}

/// `os.path.isabs` (Windows branch follows CPython 3.12 `ntpath.isabs`).
fn is_abs(path: &str) -> bool {
    if cfg!(windows) {
        let head: Vec<char> = path.chars().take(3).collect();
        let norm = |c: char| if c == '/' { '\\' } else { c };
        head.first().map(|&c| norm(c) == '\\').unwrap_or(false)
            || (head.get(1) == Some(&':') && head.get(2).map(|&c| norm(c) == '\\').unwrap_or(false))
    } else {
        path.starts_with('/')
    }
}

/// `os.path.expandvars(os.path.expanduser(p))`
fn expand(path: &str, env: &ResolverEnv) -> String {
    let expanded = expand_user(path, env);
    if cfg!(windows) {
        expand_nt_vars(&expanded, env)
    } else {
        expand_posix_vars(&expanded, env)
    }
}

/// `os.path.expanduser`: `~` (and `~user`) via the platform's home lookup.
fn expand_user(path: &str, env: &ResolverEnv) -> String {
    if cfg!(windows) {
        expand_user_nt(path, env)
    } else {
        expand_user_posix(path, env)
    }
}

/// `os.path.expanduser` (posix): `~` via `$HOME`; `~user` needs `pwd`.
fn expand_user_posix(path: &str, env: &ResolverEnv) -> String {
    // path starts with '~' (checked by the caller).
    let rest = match path.strip_prefix('~') {
        Some(r) if r.is_empty() || r.starts_with('/') => r,
        // "~user": needs the pwd database; not reachable from std.
        _ => return path.to_string(),
    };
    let userhome = match env.vars.get("HOME") {
        Some(h) => h.clone(),
        // No HOME: upstream falls back to pwd.getpwuid; treat as unknown.
        None => return path.to_string(),
    };
    let userhome = userhome.trim_end_matches('/');
    let joined = format!("{userhome}{rest}");
    if joined.is_empty() {
        "/".to_string()
    } else {
        joined
    }
}

/// `ntpath.expanduser`: `USERPROFILE`, else `HOMEDRIVE` + `HOMEPATH`; `~user`
/// is a guess keyed off `USERNAME`.
fn expand_user_nt(path: &str, env: &ResolverEnv) -> String {
    let chars: Vec<char> = path.chars().collect();
    let n = chars.len();
    let mut i = 1;
    while i < n && chars[i] != '/' && chars[i] != '\\' {
        i += 1;
    }
    let userhome = if let Some(p) = env.vars.get("USERPROFILE") {
        p.clone()
    } else {
        match env.vars.get("HOMEPATH") {
            Some(h) => {
                let drive = env.vars.get("HOMEDRIVE").cloned().unwrap_or_default();
                // ntpath.join(drive, homepath): an absolute homepath wins.
                let absolute =
                    h.starts_with('\\') || h.starts_with('/') || h.chars().nth(1) == Some(':');
                if drive.is_empty() || absolute {
                    h.clone()
                } else {
                    // A drive prefix is drive-relative: no separator inserted.
                    format!("{drive}{h}")
                }
            }
            None => return path.to_string(),
        }
    };
    let userhome = if i != 1 {
        // ~user: guess keyed off USERNAME.
        let target: String = chars[1..i].iter().collect();
        let current = env.vars.get("USERNAME").cloned();
        if current.as_deref() != Some(target.as_str()) {
            let base = Path::new(&userhome);
            let base_name = base
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            if current.as_deref() != Some(base_name.as_str()) {
                return path.to_string();
            }
            base.parent()
                .unwrap_or(Path::new(""))
                .join(&target)
                .to_string_lossy()
                .into_owned()
        } else {
            userhome
        }
    } else {
        userhome
    };
    let consumed: usize = chars[..i].iter().map(|c| c.len_utf8()).sum();
    format!("{userhome}{}", &path[consumed..])
}

/// `posixpath.expandvars`: `$var` and `${var}` (ASCII word names); unknown
/// variables left unchanged.
fn expand_posix_vars(path: &str, env: &ResolverEnv) -> String {
    if !path.contains('$') {
        return path.to_string();
    }
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(pos) = rest.find('$') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let bytes = after.as_bytes();
        if bytes.first() == Some(&b'{') {
            match after[1..].find('}') {
                Some(close) => {
                    let name = &after[1..1 + close];
                    match env.vars.get(name) {
                        Some(v) => out.push_str(v),
                        None => out.push_str(&after[..1 + close + 1]),
                    }
                    rest = &after[1 + close + 1..];
                }
                None => {
                    // `\{[^}]*\}?` swallows the rest of the string unchanged.
                    out.push('$');
                    out.push_str(after);
                    break;
                }
            }
        } else {
            let name_end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            if name_end == 0 {
                out.push('$');
                rest = after;
            } else {
                let name = &after[..name_end];
                match env.vars.get(name) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(&after[..name_end]),
                }
                rest = &after[name_end..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `ntpath.expandvars`: `$var`, `${var}`, `%var%`, `$$`, `%var` literal,
/// single-quoted sections verbatim; unknown variables left unchanged.
fn expand_nt_vars(path: &str, env: &ResolverEnv) -> String {
    if !path.contains('$') && !path.contains('%') && !path.contains('\'') {
        return path.to_string();
    }
    let mut out = String::with_capacity(path.len());
    let mut rest = path;
    while !rest.is_empty() {
        // ntpath copies single-quoted sections verbatim.
        if rest.starts_with('\'') {
            match rest[1..].find('\'') {
                Some(end) => {
                    out.push_str(&rest[..end + 2]);
                    rest = &rest[end + 2..];
                }
                None => {
                    out.push_str(rest);
                    break;
                }
            }
            continue;
        }
        let bytes = rest.as_bytes();
        match bytes[0] {
            b'%' => {
                if bytes.get(1) == Some(&b'%') {
                    out.push('%');
                    rest = &rest[2..];
                    continue;
                }
                match rest[1..].find('%') {
                    Some(close) => {
                        let name = &rest[1..1 + close];
                        match env.vars.get(name) {
                            Some(v) => out.push_str(v),
                            None => out.push_str(&rest[..1 + close + 1]),
                        }
                        rest = &rest[1 + close + 1..];
                    }
                    None => {
                        out.push_str(rest);
                        break;
                    }
                }
            }
            b'$' => {
                if bytes.get(1) == Some(&b'$') {
                    out.push('$');
                    rest = &rest[2..];
                    continue;
                }
                if bytes.get(1) == Some(&b'{') {
                    match rest[2..].find('}') {
                        Some(close) => {
                            let name = &rest[2..2 + close];
                            match env.vars.get(name) {
                                Some(v) => out.push_str(v),
                                None => out.push_str(&rest[..2 + close + 1]),
                            }
                            rest = &rest[2 + close + 1..];
                        }
                        None => {
                            // `\{[^}]*\}?` swallows the rest of the string unchanged.
                            out.push_str(rest);
                            break;
                        }
                    }
                    continue;
                }
                // ntpath names are letters, digits, '_' and '-'.
                let name_end = rest[1..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .map(|pos| 1 + pos)
                    .unwrap_or(rest.len());
                if name_end == 1 {
                    out.push('$');
                    rest = &rest[1..];
                } else {
                    let name = &rest[1..name_end];
                    match env.vars.get(name) {
                        Some(v) => out.push_str(v),
                        None => out.push_str(&rest[..name_end]),
                    }
                    rest = &rest[name_end..];
                }
            }
            _ => {
                let c_len = rest.chars().next().unwrap().len_utf8();
                out.push_str(&rest[..c_len]);
                rest = &rest[c_len..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch_dir(label: &str) -> PathBuf {
        // The crate reads no environment (task 267): root the scratch space
        // at the compile-time manifest dir (gitignored target/), not the
        // process temp directory.
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("resolver-core-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    fn empty_ctx() -> LookupContext {
        LookupContext {
            path: LookupPath::Explicit(String::new()),
            pathext: None,
        }
    }

    #[test]
    fn empty_path_is_a_miss_not_ambient() {
        let res = locate_command("python3", Some(&empty_ctx()), &[], &ResolverEnv::default());
        assert_eq!(res.kind, Kind::Missing);
        assert_eq!(res.command(), None);
        assert!(res.present().is_empty());
    }

    #[test]
    fn absent_and_none_both_mean_ambient() {
        assert_eq!(LookupContext::default().path, LookupPath::Absent);
        assert_eq!(LookupContext::default().effective_path(), None);
        assert_eq!(
            LookupContext {
                path: LookupPath::Ambient,
                pathext: None
            }
            .effective_path(),
            None
        );
        assert_eq!(
            LookupContext {
                path: LookupPath::Explicit("/x".to_string()),
                pathext: None
            }
            .effective_path(),
            Some("/x")
        );
    }

    #[test]
    fn one_candidate_per_known_dir_regardless_of_pathext() {
        let tmp = scratch_dir("one-per-dir");
        let a = tmp.join("a").display().to_string();
        let b = tmp.join("b").display().to_string();
        let res = locate_command(
            "nothing-here",
            Some(&empty_ctx()),
            &[a.as_str(), b.as_str()],
            &ResolverEnv::default(),
        );
        let sources: Vec<&str> = res.candidates.iter().map(|c| c.source.as_str()).collect();
        assert_eq!(
            sources,
            vec![
                "PATH".to_string(),
                format!("known_dir:{a}"),
                format!("known_dir:{b}")
            ]
        );
        cleanup(&tmp);
    }

    #[cfg(unix)]
    mod posix {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// Upstream `_make_exe`: create a file and grant the user execute bit.
        fn make_exe(path: &Path) -> PathBuf {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "#!/bin/sh\n").unwrap();
            let mut perms = fs::metadata(path).unwrap().permissions();
            perms.set_mode(perms.mode() | 0o100);
            fs::set_permissions(path, perms).unwrap();
            path.to_path_buf()
        }

        #[test]
        fn path_hit_comes_first_and_known_dirs_are_still_recorded() {
            let tmp = scratch_dir("path-first");
            let on_path = make_exe(&tmp.join("pathbin").join("tool"));
            let in_known = make_exe(&tmp.join("known").join("tool"));
            let ctx = LookupContext {
                path: LookupPath::Explicit(on_path.parent().unwrap().display().to_string()),
                pathext: None,
            };
            let known_dir = in_known.parent().unwrap().display().to_string();
            let res = locate_command(
                "tool",
                Some(&ctx),
                &[known_dir.as_str()],
                &ResolverEnv::default(),
            );
            assert_eq!(res.kind, Kind::PathExecutable);
            assert_eq!(res.command(), Some(on_path.display().to_string()));
            let presents: Vec<bool> = res.candidates.iter().map(|c| c.present).collect();
            assert_eq!(presents, vec![true, true]);
            let values: Vec<String> = res.present().into_iter().map(|c| c.value.clone()).collect();
            assert_eq!(
                values,
                vec![
                    on_path.display().to_string(),
                    in_known.display().to_string()
                ]
            );
            cleanup(&tmp);
        }

        #[test]
        fn known_dir_hit_when_path_misses() {
            let tmp = scratch_dir("known-hit");
            let in_known = make_exe(&tmp.join("known").join("tool"));
            let known_dir = in_known.parent().unwrap().display().to_string();
            let res = locate_command(
                "tool",
                Some(&empty_ctx()),
                &[known_dir.as_str()],
                &ResolverEnv::default(),
            );
            assert_eq!(res.kind, Kind::KnownPath);
            assert_eq!(res.source(), format!("known_dir:{known_dir}"));
            assert!(!res.candidates[0].present);
            cleanup(&tmp);
        }

        #[test]
        fn explicit_path_bypasses_search() {
            let tmp = scratch_dir("explicit");
            let exe = make_exe(&tmp.join("bin").join("tool"));
            let res = locate_command(
                &exe.display().to_string(),
                Some(&empty_ctx()),
                &[],
                &ResolverEnv::default(),
            );
            assert_eq!(res.kind, Kind::ExplicitPath);
            assert_eq!(res.command(), Some(exe.display().to_string()));
            let missing = locate_command(
                &tmp.join("nope").join("tool").display().to_string(),
                Some(&empty_ctx()),
                &[],
                &ResolverEnv::default(),
            );
            assert_eq!(missing.kind, Kind::Missing);
            assert_eq!(missing.candidates[0].source, "explicit");
            cleanup(&tmp);
        }

        #[test]
        fn locate_never_searches_the_working_directory() {
            let tmp = scratch_dir("cwd");
            make_exe(&tmp.join("tool"));
            assert_eq!(
                locate_command("tool", Some(&empty_ctx()), &[], &ResolverEnv::default()).kind,
                Kind::Missing
            );
            let relative = locate_command(
                "./tool",
                Some(&empty_ctx()),
                &[],
                &ResolverEnv::default(),
            );
            assert_eq!(relative.kind, Kind::Missing);
            assert!(!relative.candidates[0].present);
            cleanup(&tmp);
        }

        #[test]
        fn known_dir_expands_home_and_env() {
            let tmp = scratch_dir("expand-home-env");
            let exe = make_exe(&tmp.join("home").join(".local").join("bin").join("tool"));
            let home = tmp.join("home").display().to_string();
            let toolroot = tmp.join("home").join(".local").display().to_string();
            let mut env = ResolverEnv::default();
            env.vars.insert("HOME".to_string(), home);
            env.vars.insert("TOOLROOT".to_string(), toolroot);
            let ctx = empty_ctx();
            for spec in ["~/.local/bin", "$TOOLROOT/bin"] {
                let res = locate_command("tool", Some(&ctx), &[spec], &env);
                assert_eq!(
                    res.command(),
                    Some(exe.display().to_string()),
                    "spec: {spec}"
                );
            }
            cleanup(&tmp);
        }
    }

    #[cfg(windows)]
    mod windows {
        use super::*;

        #[test]
        fn windows_pathext_is_honored_without_mutating_environ() {
            let tmp = scratch_dir("win-pathext");
            let bin = tmp.join("bin");
            fs::create_dir_all(&bin).unwrap();
            let exe = bin.join("tool.cmd");
            fs::write(&exe, "@echo off\r\n").unwrap();
            let env = ResolverEnv::default();
            let ctx = LookupContext {
                path: LookupPath::Explicit(bin.display().to_string()),
                pathext: Some(".CMD".to_string()),
            };
            let res = locate_command("tool", Some(&ctx), &[], &env);
            assert_eq!(res.kind, Kind::PathExecutable);
            assert_eq!(
                res.command().unwrap().to_lowercase(),
                exe.display().to_string().to_lowercase()
            );
            assert!(env.vars.is_empty());
            cleanup(&tmp);
        }
    }
}
