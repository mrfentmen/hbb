//! Project tools — the agent's intentional handle on first-class Projects.
//!
//! PARITY: `tools/project_tools.py` @ a6d60ed (221 LOC, whole module).
//! Creating/switching is an explicit tool call, never a side effect of `cd`.
//! GUI-only: the `project` toolset stays off the core tools; the desktop/TUI
//! gateway folds it in and wires [`set_project_workspace_callback`] so the
//! live session's cwd and sidebar follow. A live session's switch re-anchors
//! only that session, and create never moves it; neither may move the
//! profile-global Desktop selection shared by concurrent chats.
//!
//! The store surface mirrors the `hermes_cli.projects_db` functions this tool
//! reads (`list_projects`, `get_project`, `find_by_primary_path`,
//! `create_project`, `set_active`, `get_active_id`, `project_for_path`);
//! that module is a separate ledger row, so this module owns a rusqlite
//! implementation of exactly that surface against the same schema.
//!
//! Seams (the pattern used by `clarify`): the GUI workspace callback, the
//! terminal override table (`tools/terminal_tool.py resolve_task_overrides`)
//! and the gateway session policy (`gateway/session_policy.py active_policy`)
//! arrive as explicit inputs. A bare dispatch has neither, so it takes the
//! CLI/messaging path — the DB write still happens, nothing moves — exactly
//! like the upstream `ImportError` / `None`-callback branches.
//!
//! DIVERGENCES:
//! - The workspace verdict is typed ([`WorkspaceVerdict`]); a legacy Python
//!   callback returning `None` counts as moved, which collapses to
//!   [`WorkspaceVerdict::Moved`] at the type boundary.
//! - `normalize_slug` renders the offending slug single-quoted; Python's
//!   `{slug!r}` repr matches for ordinary slugs and differs only in
//!   exotic quoting/escapes.
//! - Project ids are `p_` + 4 OS-CSPRNG bytes (`/dev/urandom`, `expect` on
//!   failure — the `debug_helpers` precedent), the `secrets.token_hex(4)`
//!   equivalent without a `rand` dependency.
//! - `PRAGMA journal_mode=WAL` is attempted with a DELETE fallback, the
//!   `sqlite_util.open_db` rule for network filesystems.

use std::cell::RefCell;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use once_cell::sync::Lazy;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Registered tool name. PARITY: `registry.register(name="desktop_project", ...)` (upstream line 199).
pub const TOOL_NAME: &str = "desktop_project";
/// Toolset carrying the tool. PARITY: `toolset="project"` (upstream line 200).
pub const TOOLSET: &str = "project";

/// One folder in a project. PARITY: `ProjectFolder` (`hermes_cli/projects_db.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectFolder {
    pub path: String,
    pub label: Option<String>,
    pub is_primary: bool,
    pub added_at: i64,
}

/// A project row with its folders. PARITY: `Project` (`hermes_cli/projects_db.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub created_at: i64,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub board_slug: Option<String>,
    pub primary_path: Option<String>,
    pub archived: bool,
    pub folders: Vec<ProjectFolder>,
}

/// Schema init. PARITY: `SCHEMA_SQL` (`hermes_cli/projects_db.py`).
const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS projects (
    id            TEXT PRIMARY KEY,
    slug          TEXT NOT NULL UNIQUE,
    name          TEXT NOT NULL,
    description   TEXT,
    icon          TEXT,
    color         TEXT,
    board_slug    TEXT,
    primary_path  TEXT,
    created_at    INTEGER NOT NULL,
    archived      INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS project_folders (
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path        TEXT NOT NULL,
    label       TEXT,
    is_primary  INTEGER NOT NULL DEFAULT 0,
    added_at    INTEGER NOT NULL,
    PRIMARY KEY (project_id, path)
);

CREATE INDEX IF NOT EXISTS idx_project_folders_path
    ON project_folders(path);

CREATE TABLE IF NOT EXISTS project_meta (
    key    TEXT PRIMARY KEY,
    value  TEXT
);

CREATE TABLE IF NOT EXISTS discovered_repos (
    root          TEXT PRIMARY KEY,
    label         TEXT,
    last_seen     INTEGER NOT NULL
);
";

/// TEXT columns added to `projects` after v1; re-applied idempotently on
/// every open so a legacy DB upgrades in place.
/// PARITY: `_OPTIONAL_PROJECT_COLUMNS` (upstream).
const OPTIONAL_PROJECT_COLUMNS: [&str; 4] =
    ["board_slug", "primary_path", "icon", "color"];

/// A raw `projects` row in column order.
/// PARITY: the `_load_project` field set (upstream).
#[allow(clippy::type_complexity)]
type ProjectRow = (
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);

/// Derive a slug candidate from a human name (best-effort).
/// PARITY: `_slugify` (upstream).
pub fn slugify(name: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            s.push(ch);
            dash = false;
        } else if !dash {
            s.push('-');
            dash = true;
        }
    }
    let s = s.trim_matches(['-', '_']);
    let s: &str = if s.len() > 64 { &s[..64] } else { s };
    let s = s.trim_matches(['-', '_']);
    if s.is_empty() {
        "project".to_string()
    } else {
        s.to_string()
    }
}

/// Lowercase + strip a slug; `None` for empty; error for invalid.
/// PARITY: `normalize_slug` (upstream).
pub fn normalize_slug(slug: &str) -> Result<Option<String>, String> {
    let s = slug.trim().to_lowercase();
    if s.is_empty() {
        return Ok(None);
    }
    let valid = s.len() <= 64
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !valid {
        return Err(format!(
            "invalid project slug '{slug}': must be 1-64 chars, lowercase alphanumerics / hyphens / underscores, not starting with '-' or '_'"
        ));
    }
    Ok(Some(s))
}

/// Absolute, user-expanded, separator-normalized path (no trailing sep).
/// PARITY: `_normalize_path` (upstream).
pub fn normalize_path(path: &str) -> String {
    let expanded = shellexpand::tilde(path.trim()).to_string();
    let abs = absolute_lexical(&expanded);
    let trimmed = abs.trim_matches(['/', '\\']);
    if trimmed.is_empty() {
        abs
    } else {
        trimmed.to_string()
    }
}

fn absolute_lexical(path: &str) -> String {
    let joined = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    let mut out = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().to_string()
}

/// Comparison key for primary-path dedup (absolute + case/sep-normalized).
/// PARITY: `_primary_path_key` (upstream; `normcase` is identity on POSIX).
pub fn primary_path_key(path: &str) -> String {
    let norm = normalize_path(path);
    if cfg!(windows) {
        norm.replace('/', "\\").to_lowercase()
    } else {
        norm
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn new_project_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 4];
    let mut rng = std::fs::File::open("/dev/urandom").expect("open /dev/urandom");
    rng.read_exact(&mut bytes).expect("read /dev/urandom");
    format!(
        "p_{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    )
}

/// The per-profile projects DB (`$HERMES_HOME/projects.db`).
/// PARITY: `projects_db_path` / `connect_closing` (upstream).
pub struct ProjectsDb {
    conn: Connection,
}

impl ProjectsDb {
    /// Open (and initialize if needed) the projects DB at `path`.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA foreign_keys=ON")
            .map_err(|e| e.to_string())?;
        // WAL with DELETE fallback for network filesystems (the `open_db` rule).
        let wal: Option<String> = conn
            .query_row("PRAGMA journal_mode=WAL", params![], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if wal.as_deref().map(|m| m.to_uppercase()) != Some("WAL".to_string()) {
            conn.execute_batch("PRAGMA journal_mode=DELETE")
                .map_err(|e| e.to_string())?;
        }
        conn.execute_batch(SCHEMA_SQL).map_err(|e| e.to_string())?;
        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(projects)")
            .map_err(|e| e.to_string())?
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        for col in OPTIONAL_PROJECT_COLUMNS {
            if !cols.iter().any(|c| c == col) {
                conn.execute_batch(&format!("ALTER TABLE projects ADD COLUMN {col} TEXT"))
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(Self { conn })
    }

    fn load_project(&self, id: &str) -> Result<Option<Project>, String> {
        let row: Option<ProjectRow> = self
            .conn
            .query_row(
                "SELECT id, slug, name, created_at, description, icon, color, board_slug, primary_path, archived FROM projects WHERE id = ?",
                params![id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;
        row.map(|r| self.materialize(r)).transpose()
    }

    fn materialize(&self, r: ProjectRow) -> Result<Project, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path, label, is_primary, added_at FROM project_folders WHERE project_id = ? ORDER BY is_primary DESC, added_at ASC",
            )
            .map_err(|e| e.to_string())?;
        let folders = stmt
            .query_map(params![r.0], |row| {
                Ok(ProjectFolder {
                    path: row.get(0)?,
                    label: row.get(1)?,
                    is_primary: row.get::<_, i64>(2)? != 0,
                    added_at: row.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(Project {
            id: r.0,
            slug: r.1,
            name: r.2,
            created_at: r.3,
            description: r.4,
            icon: r.5,
            color: r.6,
            board_slug: r.7,
            primary_path: r.8,
            archived: r.9 != 0,
            folders,
        })
    }

    /// PARITY: `list_projects` (upstream; `created_at ASC`, archived hidden
    /// unless `include_archived`).
    pub fn list_projects(&self, include_archived: bool) -> Result<Vec<Project>, String> {
        let sql = if include_archived {
            "SELECT id FROM projects ORDER BY created_at ASC".to_string()
        } else {
            "SELECT id FROM projects WHERE archived = 0 ORDER BY created_at ASC".to_string()
        };
        let ids: Vec<String> = self
            .conn
            .prepare(&sql)
            .map_err(|e| e.to_string())?
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for id in &ids {
            match self.load_project(id)? {
                Some(p) => out.push(p),
                None => return Err(format!("project {id} vanished while listing")),
            }
        }
        Ok(out)
    }

    /// Look up a project by id first, then by slug.
    /// PARITY: `get_project` (upstream).
    pub fn get_project(&self, id_or_slug: &str) -> Result<Option<Project>, String> {
        if let Some(p) = self.load_project(id_or_slug)? {
            return Ok(Some(p));
        }
        let slug = id_or_slug.to_lowercase();
        let id: Option<String> = self
            .conn
            .query_row("SELECT id FROM projects WHERE slug = ?", params![slug], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        id.map(|id| self.load_project(&id)).transpose().map(|o| o.flatten())
    }

    fn unique_slug(&self, candidate: &str) -> Result<String, String> {
        let mut n = 1u64;
        let mut slug = candidate.to_string();
        loop {
            let taken: Option<String> = self
                .conn
                .query_row("SELECT 1 FROM projects WHERE slug = ?", params![slug], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(|e| e.to_string())?;
            if taken.is_none() {
                return Ok(slug);
            }
            n += 1;
            let suffix = format!("-{n}");
            let stem_len = 64usize.saturating_sub(suffix.len());
            let stem = candidate
                .as_bytes()
                .get(..stem_len.min(candidate.len()))
                .and_then(|b| std::str::from_utf8(b).ok())
                .unwrap_or("")
                .trim_matches(['-', '_']);
            slug = format!("{stem}{suffix}");
        }
    }

    /// The first (oldest) project whose primary path matches `path`.
    /// PARITY: `find_by_primary_path` (upstream).
    pub fn find_by_primary_path(
        &self,
        path: &str,
        include_archived: bool,
    ) -> Result<Option<Project>, String> {
        let key = primary_path_key(path);
        if key.is_empty() {
            return Ok(None);
        }
        for proj in self.list_projects(include_archived)? {
            let primary = primary_path(&proj);
            if let Some(primary) = primary {
                if primary_path_key(&primary) == key {
                    return Ok(Some(proj));
                }
            }
        }
        Ok(None)
    }

    /// Create a project and return its id. `ValueError` equivalents are
    /// `Err` strings. PARITY: `create_project` (upstream).
    pub fn create_project(
        &mut self,
        name: &str,
        slug: Option<&str>,
        folders: &[String],
        primary_path: Option<&str>,
    ) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("project name must not be empty".to_string());
        }
        let candidate = match slug {
            Some(s) => normalize_slug(s)?.unwrap_or_else(|| slugify(name)),
            None => slugify(name),
        };
        let pid = new_project_id();
        let now = now_secs();
        let mut folder_paths: Vec<String> = Vec::new();
        for f in folders {
            let n = normalize_path(f);
            if !n.is_empty() && !folder_paths.contains(&n) {
                folder_paths.push(n);
            }
        }
        let mut primary = primary_path.map(normalize_path);
        if let Some(p) = &primary {
            if !folder_paths.contains(p) {
                folder_paths.insert(0, p.clone());
            }
        }
        if primary.is_none() && !folder_paths.is_empty() {
            primary = Some(folder_paths[0].clone());
        }
        if let Some(p) = &primary {
            if let Some(existing) = self.find_by_primary_path(p, false)? {
                return Err(format!(
                    "folder already belongs to project '{}' ({}); switch to it instead of creating a duplicate",
                    existing.slug, existing.id
                ));
            }
        }
        let slug = self.unique_slug(&candidate)?;
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO projects (id, slug, name, description, icon, color, board_slug, primary_path, created_at, archived) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0)",
            params![
                pid, slug, name, None::<String>, None::<String>, None::<String>, None::<String>,
                primary, now
            ],
        )
        .map_err(|e| e.to_string())?;
        for path in &folder_paths {
            let is_primary = Some(path) == primary.as_ref();
            tx.execute(
                "INSERT INTO project_folders (project_id, path, label, is_primary, added_at) VALUES (?, ?, ?, ?, ?)",
                params![pid, path, None::<String>, is_primary as i64, now],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(pid)
    }

    /// Set (or clear, when `None`) the active project pointer.
    /// PARITY: `set_active` (upstream).
    pub fn set_active(&self, project_id: Option<&str>) -> Result<(), String> {
        match project_id {
            None => self
                .conn
                .execute("DELETE FROM project_meta WHERE key = 'active_id'", params![])
                .map(|_| ())
                .map_err(|e| e.to_string()),
            Some(id) => self
                .conn
                .execute(
                    "INSERT INTO project_meta (key, value) VALUES ('active_id', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![id],
                )
                .map(|_| ())
                .map_err(|e| e.to_string()),
        }
    }

    /// PARITY: `get_active_id` (upstream).
    pub fn get_active_id(&self) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT value FROM project_meta WHERE key = 'active_id'",
                params![],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    /// The project owning `path`: a folder owns it when equal or an
    /// ancestor, longest folder wins. PARITY: `project_for_path` (upstream).
    pub fn project_for_path(
        &self,
        path: &str,
        include_archived: bool,
    ) -> Result<Option<Project>, String> {
        if path.trim().is_empty() {
            return Ok(None);
        }
        let target = normalize_path(path);
        let mut best: Option<(usize, String)> = None;
        for proj in self.list_projects(include_archived)? {
            for folder in &proj.folders {
                let stem = folder.path.trim_end_matches(['/', '\\']);
                let sep = std::path::MAIN_SEPARATOR;
                let owns = target == folder.path
                    || target.starts_with(format!("{stem}{sep}").as_str())
                    || target.starts_with(format!("{stem}/").as_str());
                if owns {
                    let len = folder.path.len();
                    if best.as_ref().map(|(l, _)| len > *l).unwrap_or(true) {
                        best = Some((len, proj.id.clone()));
                    }
                }
            }
        }
        best.map(|(_, id)| self.get_project(&id))
            .transpose()
            .map(|o| o.flatten())
    }
}

/// The workspace move verdict. PARITY: the callback return (`False` /
/// `"pending"` / anything else, where legacy `None` counts as moved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceVerdict {
    /// The session moved (or a legacy verdict-less callback returned).
    Moved,
    /// The move commits at the end of the calling turn.
    Pending,
    /// No live GUI session owns the task.
    NoSession,
}

/// `(task_id, primary_path, project_name) -> verdict or reason`.
/// `Err` mirrors a raising callback (`workspace move failed: {exc}`).
pub type WorkspaceCallback =
    Arc<dyn Fn(&str, &str, &str) -> Result<WorkspaceVerdict, String> + Send + Sync>;

thread_local! {
    static WORKSPACE_CALLBACK: RefCell<Option<WorkspaceCallback>> = const { RefCell::new(None) };
}

/// Set by the GUI gateway. PARITY: `set_project_workspace_callback`.
pub fn set_project_workspace_callback(cb: Option<WorkspaceCallback>) {
    WORKSPACE_CALLBACK.with(|slot| *slot.borrow_mut() = cb);
}

/// The installed callback, so a second GUI host can wrap it.
/// PARITY: `get_project_workspace_callback`.
pub fn get_project_workspace_callback() -> Option<WorkspaceCallback> {
    WORKSPACE_CALLBACK.with(|slot| slot.borrow().clone())
}

/// Clear the workspace callback (tests; mirrors setting `None` upstream).
pub fn clear_project_workspace_callback() {
    set_project_workspace_callback(None);
}

/// Task override lookup (`tools/terminal_tool.py resolve_task_overrides`).
/// `cwd_source == "session"` reads `cwd`, anything else reads
/// `host_workspace` — a missing source falls through to the session policy.
#[derive(Debug, Clone, Default)]
pub struct TaskOverrides {
    pub cwd_source: Option<String>,
    pub cwd: Option<String>,
    pub host_workspace: Option<String>,
}

/// Frozen gateway turn policy (`gateway/session_policy.py active_policy`).
#[derive(Debug, Clone)]
pub struct SessionPolicy {
    /// `"gui"`, `"tui"`, or another source.
    pub source: String,
    pub cwd: String,
}

/// Explicit session-scope inputs (the late-import seams made injectable).
#[derive(Default, Clone)]
pub struct ScopeProviders {
    /// `resolve_task_overrides(task_id)`; `None` = no override table.
    pub overrides: Option<Arc<dyn Fn(&str) -> Option<TaskOverrides> + Send + Sync>>,
    /// `active_policy()`; `None` = no gateway package (`ImportError`).
    pub policy: Option<Arc<dyn Fn() -> Option<SessionPolicy> + Send + Sync>>,
}

thread_local! {
    static SCOPE_PROVIDERS: RefCell<ScopeProviders> =
        const { RefCell::new(ScopeProviders { overrides: None, policy: None }) };
}

/// Install the session-scope providers for this thread (the GUI gateway
/// injects these before dispatch; tests script them directly).
pub fn set_scope_providers(providers: ScopeProviders) {
    SCOPE_PROVIDERS.with(|slot| *slot.borrow_mut() = providers);
}

/// Clear the session-scope providers (tests).
pub fn clear_scope_providers() {
    SCOPE_PROVIDERS.with(|slot| *slot.borrow_mut() = ScopeProviders::default());
}

fn scope_providers() -> ScopeProviders {
    SCOPE_PROVIDERS.with(|slot| slot.borrow().clone())
}

/// `(scoped, project_id)` for the calling session.
/// PARITY: `_calling_session_project_id` (upstream).
pub fn calling_session_project_id(
    db: &ProjectsDb,
    task_id: Option<&str>,
    providers: &ScopeProviders,
) -> Result<(bool, Option<String>), String> {
    if let Some(tid) = task_id {
        if let Some(overrides_fn) = &providers.overrides {
            if let Some(overrides) = overrides_fn(tid) {
                if let Some(source) = &overrides.cwd_source {
                    let cwd = if source == "session" {
                        overrides.cwd.clone()
                    } else {
                        overrides.host_workspace.clone()
                    };
                    let project = match cwd {
                        Some(cwd) if !cwd.is_empty() => {
                            db.project_for_path(&cwd, false)?.map(|p| p.id)
                        }
                        _ => None,
                    };
                    return Ok((true, project));
                }
            }
        }
    }
    // No override entry: a Desktop/TUI chat the gateway owns runs its turn
    // with its frozen policy bound; any other caller is unscoped.
    let Some(policy_fn) = &providers.policy else {
        return Ok((false, None));
    };
    let Some(policy) = policy_fn() else {
        return Ok((false, None));
    };
    let Some(tid) = task_id else {
        return Ok((false, None));
    };
    let _ = tid;
    if policy.source != "gui" && policy.source != "tui" {
        return Ok((false, None));
    }
    let project = if policy.cwd.is_empty() {
        None
    } else {
        db.project_for_path(&policy.cwd, false)?.map(|p| p.id)
    };
    Ok((true, project))
}

/// The outcome of moving the calling session into a project folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceMove {
    Moved,
    Pending,
    Failed,
}

/// Move the calling session into `path`: `(move, why_not)`.
/// PARITY: `_apply_workspace` (upstream).
pub fn apply_workspace(
    task_id: Option<&str>,
    path: Option<&str>,
    name: &str,
    callback: Option<&WorkspaceCallback>,
) -> (WorkspaceMove, Option<String>) {
    let Some(path) = path.filter(|p| !p.is_empty()) else {
        return (
            WorkspaceMove::Failed,
            Some("project has no folder".to_string()),
        );
    };
    let Some(task_id) = task_id.filter(|t| !t.is_empty()) else {
        return (WorkspaceMove::Failed, Some("no calling session".to_string()));
    };
    let Some(cb) = callback else {
        return (
            WorkspaceMove::Failed,
            Some(
                "no live GUI session to move (CLI/messaging): only the active project changed"
                    .to_string(),
            ),
        );
    };
    let verdict = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cb(task_id, path, name)
    }));
    match verdict {
        Ok(Ok(WorkspaceVerdict::Moved)) => (WorkspaceMove::Moved, None),
        Ok(Ok(WorkspaceVerdict::Pending)) => (WorkspaceMove::Pending, None),
        Ok(Ok(WorkspaceVerdict::NoSession)) => (
            WorkspaceMove::Failed,
            Some("no live GUI session owns this task".to_string()),
        ),
        Ok(Err(exc)) => (
            WorkspaceMove::Failed,
            Some(format!("workspace move failed: {exc}")),
        ),
        Err(_) => (
            WorkspaceMove::Failed,
            Some("workspace move failed: callback panicked".to_string()),
        ),
    }
}

/// Explicit primary path first, then the primary folder, then the first.
/// PARITY: `_primary_path` (upstream).
pub fn primary_path(proj: &Project) -> Option<String> {
    if let Some(p) = &proj.primary_path {
        if !p.is_empty() {
            return Some(p.clone());
        }
    }
    for folder in &proj.folders {
        if folder.is_primary {
            return Some(folder.path.clone());
        }
    }
    proj.folders.first().map(|f| f.path.clone())
}

/// Exact id / slug / name first, then case-insensitive slug / name.
/// PARITY: `_resolve` (upstream).
pub fn resolve_token(db: &ProjectsDb, token: &str) -> Result<Option<Project>, String> {
    let token = token.trim();
    if token.is_empty() {
        return Ok(None);
    }
    let projects = db.list_projects(true)?;
    for proj in &projects {
        if token == proj.id || token == proj.slug || proj.name == token {
            return Ok(Some(proj.clone()));
        }
    }
    let low = token.to_lowercase();
    for proj in &projects {
        if proj.slug.to_lowercase() == low || proj.name.to_lowercase() == low {
            return Ok(Some(proj.clone()));
        }
    }
    Ok(None)
}

/// Move the live session into `proj`; one that cannot move switches the
/// profile-global pointer instead. PARITY: `_activated` (upstream).
pub fn activated(
    db: &ProjectsDb,
    proj: &Project,
    task_id: Option<&str>,
    callback: Option<&WorkspaceCallback>,
) -> Result<String, String> {
    let primary = primary_path(proj);
    let (moved, reason) = apply_workspace(task_id, primary.as_deref(), &proj.name, callback);
    if moved == WorkspaceMove::Failed {
        db.set_active(Some(&proj.id))?;
    }
    let moved_json = match moved {
        WorkspaceMove::Moved => json!(true),
        WorkspaceMove::Pending => json!("pending"),
        WorkspaceMove::Failed => json!(false),
    };
    let mut result = serde_json::Map::new();
    result.insert("success".to_string(), json!(true));
    result.insert("id".to_string(), json!(proj.id));
    result.insert("slug".to_string(), json!(proj.slug));
    result.insert("name".to_string(), json!(proj.name));
    result.insert(
        "primary_path".to_string(),
        primary.clone().map(json::Value::String).unwrap_or(Value::Null),
    );
    result.insert("moved".to_string(), moved_json);
    if let Some(reason) = reason {
        result.insert("not_moved_reason".to_string(), json!(reason));
    }
    if moved == WorkspaceMove::Pending {
        if let Some(primary) = primary {
            result.insert(
                "note".to_string(),
                json!(format!(
                    "This chat moves to {primary} when this turn ends; commands in this turn still run in the current folder. If the folder is gone by then, the chat stays put."
                )),
            );
        }
    }
    Ok(serde_json::to_string(&Value::Object(result)).unwrap_or_default())
}

/// PARITY: `project_list` (upstream).
pub fn project_list(
    db: &ProjectsDb,
    task_id: Option<&str>,
    providers: &ScopeProviders,
) -> Result<String, String> {
    // Another tab's switch moves the profile-global pointer; this chat's
    // project is its own cwd.
    let (scoped, mut active) = calling_session_project_id(db, task_id, providers)?;
    if !scoped {
        active = db.get_active_id()?;
    }
    let projects = db.list_projects(false)?;
    let listed: Vec<Value> = projects
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "slug": p.slug,
                "name": p.name,
                "primary_path": primary_path(p).map(json::Value::String).unwrap_or(Value::Null),
                "active": Some(&p.id) == active.as_ref(),
            })
        })
        .collect();
    Ok(json!({"active_id": active, "projects": listed}).to_string())
}

/// Create only creates: this chat stays where it is and the active project
/// is untouched; `switch` moves. PARITY: `project_create` (upstream; the
/// unused `task_id` parameter is dropped).
pub fn project_create(db: &mut ProjectsDb, name: &str, path: Option<&str>) -> String {
    let name = name.trim();
    if name.is_empty() {
        return json!({"success": false, "error": "name is required"}).to_string();
    }
    let folder = path.map(|p| p.trim()).filter(|p| !p.is_empty());
    let folder = folder.map(|f| {
        let expanded = shellexpand::tilde(f).to_string();
        absolute_lexical(&expanded)
    });
    let existing = match &folder {
        Some(f) => match db.find_by_primary_path(f, false) {
            Ok(e) => e,
            Err(e) => return json!({"success": false, "error": e}).to_string(),
        },
        None => None,
    };
    let proj = match existing {
        // Idempotent create: the folder already belongs to a project.
        // Reusing it beats minting a duplicate — duplicated projects
        // render N identical sidebar subtrees.
        Some(proj) => proj,
        None => {
            let folders: Vec<String> = folder.iter().cloned().collect();
            let pid = match db.create_project(
                name,
                None,
                &folders,
                folder.as_deref(),
            ) {
                Ok(pid) => pid,
                Err(e) => return json!({"success": false, "error": e}).to_string(),
            };
            match db.get_project(&pid) {
                Ok(Some(proj)) => proj,
                Ok(None) => {
                    return json!({"success": false, "error": "project vanished after create"})
                        .to_string()
                }
                Err(e) => return json!({"success": false, "error": e}).to_string(),
            }
        }
    };
    json!({
        "success": true,
        "id": proj.id,
        "slug": proj.slug,
        "name": proj.name,
        "primary_path": primary_path(&proj).map(json::Value::String).unwrap_or(Value::Null),
    })
    .to_string()
}

/// PARITY: `project_switch` (upstream).
pub fn project_switch(
    db: &ProjectsDb,
    project: &str,
    task_id: Option<&str>,
    callback: Option<&WorkspaceCallback>,
) -> Result<String, String> {
    let proj = resolve_token(db, project)?;
    let Some(proj) = proj else {
        let error = format!("no project matching '{project}'");
        return Ok(json!({"success": false, "error": error}).to_string());
    };
    activated(db, &proj, task_id, callback)
}

/// PARITY: `_handle_project` (upstream). One action enum instead of three
/// tools; the action error names the accepted set.
pub fn handle_project(
    db: &mut ProjectsDb,
    args: &Value,
    task_id: Option<&str>,
    providers: &ScopeProviders,
    callback: Option<&WorkspaceCallback>,
) -> String {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match action {
        "list" => project_list(db, task_id, providers)
            .unwrap_or_else(|e| json!({"success": false, "error": e}).to_string()),
        "create" => {
            let name = args.get("name").and_then(Value::as_str).unwrap_or("");
            let path = args.get("path").and_then(Value::as_str);
            project_create(db, name, path)
        }
        "switch" => {
            let name = args.get("name").and_then(Value::as_str).unwrap_or("");
            project_switch(db, name, task_id, callback)
                .unwrap_or_else(|e| json!({"success": false, "error": e}).to_string())
        }
        _ => json!({"success": false, "error": "action must be one of: create, switch, list."})
            .to_string(),
    }
}

/// Default store location (`$HERMES_HOME/projects.db`).
pub fn default_db_path() -> PathBuf {
    hermes_constants::home::get_hermes_home().join("projects.db")
}

thread_local! {
    static DB_PATH_OVERRIDE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Override the store path for this thread (tests).
pub fn set_db_path_override(path: PathBuf) {
    DB_PATH_OVERRIDE.with(|slot| *slot.borrow_mut() = Some(path));
}

/// Clear the store path override (tests).
pub fn clear_db_path_override() {
    DB_PATH_OVERRIDE.with(|slot| *slot.borrow_mut() = None);
}

fn db_path() -> PathBuf {
    DB_PATH_OVERRIDE.with(|slot| slot.borrow().clone().unwrap_or_else(default_db_path))
}

fn open_default_db() -> Result<ProjectsDb, String> {
    ProjectsDb::open(&db_path())
}

struct DesktopProjectHandler;
impl ToolHandler for DesktopProjectHandler {
    fn call(&self, args: Value, task_id: Option<&str>, _: Option<&str>) -> ToolResult {
        let mut db = match open_default_db() {
            Ok(db) => db,
            Err(e) => return ToolResult::Text(tool_error(e, &[])),
        };
        let providers = scope_providers();
        let callback = get_project_workspace_callback();
        ToolResult::Text(handle_project(
            &mut db,
            &args,
            task_id,
            &providers,
            callback.as_ref(),
        ))
    }
}

/// Tool schema. PARITY: the `registry.register(... schema={...})` block
/// (upstream lines 199-222).
pub static DESKTOP_PROJECT_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "desktop_project",
        "description": (
            "Create or switch desktop Projects (named workspaces). create: make one; pass path to "
            "anchor it to a repo/folder. This chat stays where it is and the active project is unchanged. "
            "switch: move this chat into an existing project by name/slug/id (the chat's workspace "
            "moves there, the sidebar follows); the intentional way to move the session, not `cd`. "
            "list: all projects + which one this chat is in."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["create", "switch", "list"]},
                "name": {"type": "string", "description": "create: human name. switch: name, slug, or id."},
                "path": {"type": "string", "description": "create: repo/folder to anchor to."},
            },
            "required": ["action"],
        },
    })
});

/// Register the `desktop_project` tool into the registry singleton.
pub fn register_desktop_project() {
    registry()
        .register(
            TOOL_NAME,
            TOOLSET,
            DESKTOP_PROJECT_SCHEMA.clone(),
            Arc::new(DesktopProjectHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register desktop_project");
}
