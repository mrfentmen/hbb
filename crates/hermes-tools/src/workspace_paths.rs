//! Path resolution for file tools: task-aware base dir, `~` expansion, workspace-divergence warning.
//!
//! PARITY: `terminal_backends/workspace_paths.py` @ a6d60ed (407 lines). The
//! core invariant is the same: the base anchoring relative paths is absolute
//! and comes from the task's terminal cwd, never an unanchored process cwd
//! when a real anchor exists. A relative or sentinel `TERMINAL_CWD` must not
//! silently route a worktree edit into the main checkout.
//!
//! Divergences, each at a seam the Python module imports rather than defines:
//! - Live terminal environments, per-session cwd stores, task overrides,
//!   terminal config, hosted scope and SSH home detection are supplied as
//!   data in [`WorkspaceContext`] instead of being read from process globals.
//!   [`WorkspaceContext::from_process`] fills the process-backed values.
//! - The live environment's class-name hint and plugin `is_container` flag
//!   are carried in [`Backend`] by the caller.
//! - Git Bash `/c/Users/...` translation is Windows-only; container and SSH
//!   paths are POSIX and never rewritten. Host paths use the platform path
//!   type.
//! - Python `Path.resolve()` becomes [`resolve_host_path`]: canonicalize the
//!   longest existing prefix and append the missing tail.

use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// `TERMINAL_CWD` values that mean "not configured".
pub const TERMINAL_CWD_SENTINELS: &[&str] = &["", ".", "./", "auto", "cwd"];

const CONTAINER_BACKENDS: &[&str] = &["docker", "modal", "daytona", "vercel_sandbox"];

#[derive(Debug, Error)]
pub enum PathResolutionError {
    #[error("Cannot resolve {path:?} in the sandbox: '~user' paths are not supported. Pass an absolute path.")]
    SandboxTildeUser { path: String },
    #[error("Cannot resolve {path:?}: the sandbox declared no home directory. Pass an absolute path.")]
    SandboxNoHome { path: String },
    #[error("Cannot resolve a relative path: the sandbox's working directory is not known. Pass an absolute path.")]
    SandboxNoCwd,
    #[error("current directory unavailable: {0}")]
    CurrentDir(#[from] io::Error),
}

/// An absolute path. Host paths are canonicalized; container and SSH paths
/// are POSIX strings resolved in their own namespace, with no host deref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedPath {
    Host(PathBuf),
    Remote(String),
}

impl ResolvedPath {
    pub fn as_text(&self) -> Cow<'_, str> {
        match self {
            Self::Host(path) => path.to_string_lossy(),
            Self::Remote(text) => Cow::Borrowed(text),
        }
    }
}

/// Terminal backend classification used for path decisions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backend {
    pub name: String,
    pub is_container: bool,
}

impl Backend {
    pub fn new(name: impl Into<String>, is_container: bool) -> Self {
        Self {
            name: name.into(),
            is_container,
        }
    }

    pub fn local() -> Self {
        Self::new("local", false)
    }

    pub fn ssh() -> Self {
        Self::new("ssh", false)
    }

    pub fn container(name: &str) -> Self {
        Self::new(name, true)
    }

    pub fn from_name(name: &str, plugin_is_container: bool) -> Self {
        let name = name.trim().to_lowercase();
        let name = if name.is_empty() {
            "local".to_string()
        } else {
            name
        };
        let is_container = CONTAINER_BACKENDS.contains(&name.as_str()) || plugin_is_container;
        Self::new(name, is_container)
    }

    pub fn is_ssh(&self) -> bool {
        self.name == "ssh"
    }
}

/// Home declared by a hosted sandbox; never the host process home.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostedScope {
    pub sandbox_home: Option<String>,
}

/// Inputs the Python module reads from runtime globals, gathered in one place.
#[derive(Debug, Clone)]
pub struct WorkspaceContext {
    pub process_cwd: PathBuf,
    pub profile_home: Option<PathBuf>,
    pub terminal_cwd: Option<String>,
    pub backend: Backend,
    pub container_default_cwd: Option<String>,
    pub session_cwds: HashMap<String, String>,
    pub task_overrides: HashMap<String, String>,
    pub hosted: Option<HostedScope>,
    /// Only a home actually detected by the SSH backend belongs here; a
    /// guessed `/home/<user>` is not a remote home.
    pub ssh_remote_home: Option<String>,
}

impl WorkspaceContext {
    pub fn new(process_cwd: PathBuf) -> Self {
        Self {
            process_cwd,
            profile_home: None,
            terminal_cwd: None,
            backend: Backend::local(),
            container_default_cwd: None,
            session_cwds: HashMap::new(),
            task_overrides: HashMap::new(),
            hosted: None,
            ssh_remote_home: None,
        }
    }

    /// Build a context from the real process environment.
    pub fn from_process() -> io::Result<Self> {
        let mut context = Self::new(env::current_dir()?);
        context.terminal_cwd = env::var("TERMINAL_CWD").ok();
        context.backend = Backend::from_name(&env::var("TERMINAL_ENV").unwrap_or_default(), false);
        context.profile_home = hermes_constants::get_subprocess_home(None)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        Ok(context)
    }

    pub fn uses_container_paths(&self, _task_id: &str) -> bool {
        self.hosted.is_some() || self.backend.is_container
    }

    pub fn container_backend_for_task(&self, task_id: &str) -> Option<&str> {
        if self.uses_container_paths(task_id) {
            Some(&self.backend.name)
        } else {
            None
        }
    }

    /// `~` under a hosted scope means the sandbox home, never this host's HOME.
    pub fn expand_tilde(
        &self,
        path: &str,
        _task_id: &str,
    ) -> Result<String, PathResolutionError> {
        if path.is_empty() || !path.contains('~') {
            return Ok(path.to_string());
        }
        if self.hosted.is_some() {
            return self.expand_sandbox_tilde(path);
        }
        if let Some(home) = self.profile_home.as_ref().and_then(|h| h.to_str()) {
            if let Some(expanded) = expand_with_home(path, home) {
                return Ok(expanded);
            }
        }
        if let Some(home) = env::var("HOME").or_else(|_| env::var("USERPROFILE")).ok() {
            if let Some(expanded) = expand_with_home(path, &home) {
                return Ok(expanded);
            }
        }
        Ok(path.to_string())
    }

    fn expand_sandbox_tilde(&self, path: &str) -> Result<String, PathResolutionError> {
        if !path.starts_with('~') {
            return Ok(path.to_string());
        }
        if path != "~" && !path.starts_with("~/") {
            return Err(PathResolutionError::SandboxTildeUser {
                path: path.to_string(),
            });
        }
        let home = self
            .hosted
            .as_ref()
            .and_then(|scope| scope.sandbox_home.as_deref())
            .filter(|home| is_posix_abs(home))
            .ok_or_else(|| PathResolutionError::SandboxNoHome {
                path: path.to_string(),
            })?;
        Ok(format!("{home}{}", &path[1..]))
    }

    fn sentinel_free_abs_cwd(&self, raw: Option<&str>, task_id: &str) -> Option<String> {
        let raw = raw?.trim();
        if is_sentinel(raw) {
            return None;
        }
        let expanded = match self.expand_tilde(raw, task_id) {
            Ok(path) => path,
            // A hosted `~` the sandbox gives no meaning to anchors nothing.
            Err(_) if self.hosted.is_some() => return None,
            Err(_) => raw.to_string(),
        };
        if Path::new(&expanded).is_absolute() {
            Some(expanded)
        } else {
            None
        }
    }

    /// Session record, then raw-keyed task override, then absolute
    /// `TERMINAL_CWD` (or the sanitized container cwd under a hosted scope).
    pub fn authoritative_workspace_root(&self, task_id: &str) -> Option<String> {
        let mut recorded = self.session_cwds.get(task_id).cloned();
        if let Some(value) = recorded.as_mut() {
            if self.hosted.is_some() && value.trim_start().starts_with('~') {
                *value = self.sentinel_free_abs_cwd(Some(value.as_str()), task_id)?;
            }
        }
        if let Some(value) = recorded.filter(|value| !value.trim().is_empty()) {
            return Some(value);
        }
        if let Some(override_cwd) = self
            .task_overrides
            .get(task_id)
            .and_then(|raw| self.sentinel_free_abs_cwd(Some(raw), task_id))
        {
            return Some(override_cwd);
        }
        self.configured_terminal_cwd(task_id)
    }

    fn configured_terminal_cwd(&self, task_id: &str) -> Option<String> {
        if self.hosted.is_some() {
            return self.container_default_cwd(task_id);
        }
        self.sentinel_free_abs_cwd(self.terminal_cwd.as_deref(), task_id)
    }

    fn container_default_cwd(&self, _task_id: &str) -> Option<String> {
        match self.container_default_cwd.as_deref() {
            Some("~") => self
                .hosted
                .as_ref()
                .and_then(|scope| scope.sandbox_home.clone()),
            Some(cwd) if is_posix_abs(cwd) => Some(cwd.to_string()),
            _ => None,
        }
    }

    /// Absolute base for relative paths, in the task's namespace.
    pub fn resolve_base_dir(
        &self,
        task_id: &str,
        container_paths: Option<bool>,
    ) -> Result<ResolvedPath, PathResolutionError> {
        if container_paths.is_none() && self.backend.is_ssh() {
            return Ok(self.resolve_ssh_path(".", task_id));
        }
        let container = container_paths.unwrap_or_else(|| self.uses_container_paths(task_id));
        let root = self
            .authoritative_workspace_root(task_id)
            .or_else(|| {
                if container {
                    self.container_default_cwd(task_id)
                } else {
                    None
                }
            });
        let process_cwd = self.process_cwd.to_string_lossy();
        if self.hosted.is_some() {
            let text = match root {
                Some(root) => self.host_text(&root, container, task_id)?,
                None => String::new(),
            };
            if !is_posix_abs(&text) {
                return Err(PathResolutionError::SandboxNoCwd);
            }
            return self.anchor(&text, &process_cwd, container);
        }
        let text = match root {
            Some(root) => self.host_text(&root, container, task_id)?,
            None => process_cwd.to_string(),
        };
        self.anchor(&text, &process_cwd, container)
    }

    fn host_text(
        &self,
        text: &str,
        _container_paths: bool,
        task_id: &str,
    ) -> Result<String, PathResolutionError> {
        self.expand_tilde(text, task_id)
    }

    fn anchor(
        &self,
        text: &str,
        base: &str,
        container_paths: bool,
    ) -> Result<ResolvedPath, PathResolutionError> {
        if container_paths {
            let joined = if is_posix_abs(text) {
                text.to_string()
            } else {
                posix_join(base, text)
            };
            return Ok(ResolvedPath::Remote(normalize_posix(&joined)));
        }
        let path = Path::new(text);
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            Path::new(base).join(path)
        };
        Ok(ResolvedPath::Host(resolve_host_path(&joined)?))
    }

    /// First non-sentinel session/override/`TERMINAL_CWD` cwd that is usable
    /// on the SSH target. Host drive paths are skipped.
    fn ssh_remote_anchor(&self, task_id: &str) -> String {
        let candidates = [
            self.session_cwds.get(task_id),
            self.task_overrides.get(task_id),
            self.terminal_cwd.as_ref(),
        ];
        for raw in candidates {
            let text = raw.map(String::as_str).unwrap_or("").trim();
            if !is_sentinel(text) && (text.starts_with('~') || is_posix_abs(text)) {
                return text.to_string();
            }
        }
        "~".to_string()
    }

    /// Resolve in the SSH target's namespace: `Path.resolve()` and the
    /// profile home both name host directories and must not be used here.
    fn resolve_ssh_path(&self, filepath: &str, task_id: &str) -> ResolvedPath {
        let text = filepath.trim();
        let mut text = if !text.starts_with('~') && !is_posix_abs(text) {
            posix_join(&self.ssh_remote_anchor(task_id), text)
        } else {
            text.to_string()
        };
        if text == "~" || text.starts_with("~/") {
            if let Some(home) = self
                .ssh_remote_home
                .as_deref()
                .filter(|home| is_posix_abs(home))
            {
                text = format!("{home}{}", &text[1..]);
            }
        }
        if !text.starts_with('~') {
            return ResolvedPath::Remote(normalize_posix(&text));
        }
        let (head, tail) = text.split_once('/').unwrap_or((text.as_str(), ""));
        let tail = if tail.is_empty() {
            ".".to_string()
        } else {
            normalize_posix(tail)
        };
        ResolvedPath::Remote(if tail == "." {
            head.to_string()
        } else {
            format!("{head}/{tail}")
        })
    }

    /// Resolve against the task's absolute base directory.
    pub fn resolve_path_for_task(
        &self,
        filepath: &str,
        task_id: &str,
    ) -> Result<ResolvedPath, PathResolutionError> {
        if self.backend.is_ssh() {
            return Ok(self.resolve_ssh_path(filepath, task_id));
        }
        let container = self.uses_container_paths(task_id);
        let text = self.host_text(filepath, container, task_id)?;
        let base = self.resolve_base_dir(task_id, Some(container))?;
        self.anchor(&text, base.as_text().as_ref(), container)
    }

    /// Resolve an operation on the directory entry itself: the parent is
    /// resolved but a symlink in the last component is kept.
    pub fn resolve_entry_for_task(
        &self,
        filepath: &str,
        task_id: &str,
    ) -> Result<ResolvedPath, PathResolutionError> {
        let (parent, name) = split_entry(filepath);
        if matches!(name.as_str(), "" | "." | "..")
            || (parent.is_empty() && name.starts_with('~'))
        {
            return self.resolve_path_for_task(filepath, task_id);
        }
        let parent_ref = if parent.is_empty() { "." } else { parent.as_str() };
        let base = self.resolve_path_for_task(parent_ref, task_id)?;
        Ok(match base {
            ResolvedPath::Host(path) => ResolvedPath::Host(path.join(name)),
            ResolvedPath::Remote(text) => ResolvedPath::Remote(posix_join(&text, &name)),
        })
    }

    /// Warn when a relative path resolves outside the task's workspace root:
    /// the edit would land in a different checkout than the terminal's cwd.
    pub fn path_resolution_warning(
        &self,
        filepath: &str,
        resolved: &ResolvedPath,
        task_id: &str,
    ) -> Option<String> {
        let resolved_text = resolved.as_text().into_owned();
        let root = if self.backend.is_ssh() {
            if filepath.starts_with('~') || is_posix_abs(filepath) {
                return None;
            }
            self.resolve_ssh_path(".", task_id).as_text().into_owned()
        } else {
            let expanded = self.expand_tilde(filepath, task_id).ok()?;
            if Path::new(&expanded).is_absolute() {
                return None;
            }
            let workspace_root = self.authoritative_workspace_root(task_id)?;
            let expanded_root = self.expand_tilde(&workspace_root, task_id).ok()?;
            if self.uses_container_paths(task_id) {
                normalize_posix(&expanded_root)
            } else {
                resolve_host_path(Path::new(&expanded_root))
                    .ok()?
                    .to_string_lossy()
                    .into_owned()
            }
        };
        let inside = match resolved {
            ResolvedPath::Remote(_) => is_remotely_under(&root, &resolved_text),
            ResolvedPath::Host(path) => {
                if self.backend.is_ssh() {
                    is_remotely_under(&root, &resolved_text)
                } else {
                    path.strip_prefix(root.as_str()).is_ok()
                }
            }
        };
        if inside {
            return None;
        }
        Some(format!(
            "Relative path '{filepath}' resolved to '{resolved_text}', which is OUTSIDE the active workspace ('{root}'). The edit will land in a different directory than the terminal's cwd. If this is not intended (e.g. a git-worktree session writing into the main checkout), pass an absolute path under the workspace instead."
        ))
    }
}

fn expand_with_home(path: &str, home: &str) -> Option<String> {
    if path == "~" {
        return Some(home.to_string());
    }
    path.strip_prefix("~/")
        .map(|rest| posix_join(home, rest))
}

fn is_sentinel(raw: &str) -> bool {
    let lower = raw.trim().to_lowercase();
    TERMINAL_CWD_SENTINELS.contains(&lower.as_str())
}

fn is_posix_abs(path: &str) -> bool {
    path.starts_with('/')
}

fn posix_join(base: &str, tail: &str) -> String {
    if tail.is_empty() {
        return base.to_string();
    }
    if base.is_empty() || tail.starts_with('/') {
        return tail.to_string();
    }
    if base.ends_with('/') {
        format!("{base}{tail}")
    } else {
        format!("{base}/{tail}")
    }
}

/// `posixpath.normpath` without following host symlinks.
pub fn normalize_posix(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let absolute = is_posix_abs(path);
    let double_slash = path.starts_with("//") && !path.starts_with("///");
    let mut components: Vec<&str> = Vec::new();
    for component in path.split('/') {
        match component {
            "" | "." => {}
            ".." if matches!(components.last(), Some(parent) if *parent != "..") => {
                components.pop();
            }
            ".." if !absolute => components.push(".."),
            ".." => {}
            part => components.push(part),
        }
    }
    let prefix = if double_slash {
        "//"
    } else if absolute {
        "/"
    } else {
        ""
    };
    let joined = components.join("/");
    if joined.is_empty() {
        if prefix.is_empty() {
            ".".to_string()
        } else {
            prefix.to_string()
        }
    } else {
        format!("{prefix}{joined}")
    }
}

fn is_remotely_under(root: &str, path: &str) -> bool {
    let root = normalize_posix(root);
    let path = normalize_posix(path);
    if root == "/" {
        return path.starts_with('/');
    }
    path == root || path.starts_with(format!("{root}/").as_str())
}

/// True for a still-`~`-relative SSH path that climbs above `~`.
pub fn ssh_path_escapes_home(resolved: &str) -> bool {
    let tail = if resolved.starts_with('~') {
        resolved.split_once('/').map_or("", |(_, tail)| tail)
    } else {
        ""
    };
    tail == ".." || tail.starts_with("../")
}

/// Python `Path.resolve()` on a possibly missing path: canonicalize the
/// longest existing prefix, then append the missing tail unchanged.
fn resolve_host_path(path: &Path) -> io::Result<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
        }
        if !existing.pop() {
            break;
        }
    }
    let mut resolved = std::fs::canonicalize(&existing)?;
    for part in tail.iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

/// `os.path.split` for a directory entry: trailing separators and `.` leaf
/// components are dropped so delete/rename act on the link, not its target.
fn split_entry(path: &str) -> (String, String) {
    let trimmed = path.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() && path.starts_with('/') {
        "/"
    } else {
        trimmed
    };
    let (parent, leaf) = match trimmed.rfind('/') {
        Some(index) => (&trimmed[..index], &trimmed[index + 1..]),
        None => ("", trimmed),
    };
    if leaf == "." && !parent.is_empty() {
        return split_entry(parent);
    }
    let parent = if parent.is_empty() && trimmed.starts_with('/') {
        "/"
    } else {
        parent
    };
    (parent.to_string(), leaf.to_string())
}
