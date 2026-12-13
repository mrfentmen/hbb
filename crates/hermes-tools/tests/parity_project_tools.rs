//! Parity oracles for `tools/project_tools.py` @ a6d60ed, mirroring
//! `tests/tools/test_project_tools.py` (create/switch/list scoping, the
//! pending-note shape, the four could-not-move cases, duplicate-create
//! idempotency, and the delegate-blocked project toolset).
//!
//! The GUI workspace callback, the terminal override table, and the gateway
//! session policy are explicit inputs (Rust has no monkeypatching); the
//! per-test session table stands in for `tui_gateway.server`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use hermes_tools::project_tools::{
    self, activated, apply_workspace, calling_session_project_id, clear_db_path_override,
    clear_project_workspace_callback, clear_scope_providers, handle_project, normalize_slug,
    primary_path, project_create, project_list, project_switch, register_desktop_project,
    resolve_token, set_db_path_override, set_project_workspace_callback, slugify, Project,
    ProjectFolder, ProjectsDb, ScopeProviders, SessionPolicy, TaskOverrides, WorkspaceCallback,
    WorkspaceMove, WorkspaceVerdict,
};
use hermes_tools::registry::registry;

// ── harness ─────────────────────────────────────────────────────────────

/// RAII reset for the thread-local gateway inputs.
struct EnvGuard;
impl Drop for EnvGuard {
    fn drop(&mut self) {
        clear_project_workspace_callback();
        clear_scope_providers();
        clear_db_path_override();
    }
}

fn open_db() -> (tempfile::TempDir, ProjectsDb, EnvGuard) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = ProjectsDb::open(&dir.path().join("projects.db")).expect("open db");
    (dir, db, EnvGuard)
}

fn make_project(db: &mut ProjectsDb, name: &str, folders: &[&str]) -> String {
    let folders: Vec<String> = folders.iter().map(|s| s.to_string()).collect();
    let primary = folders.first().cloned();
    db.create_project(name, None, &folders, primary.as_deref())
        .expect("create project")
}

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).expect("json output")
}

/// A workspace callback recording `(task_id, path, name)` moves.
fn recording(
    moves: Arc<Mutex<Vec<(String, String, String)>>>,
    verdict: WorkspaceVerdict,
) -> WorkspaceCallback {
    Arc::new(move |task_id: &str, path: &str, name: &str| {
        moves.lock().unwrap().push((
            task_id.to_string(),
            path.to_string(),
            name.to_string(),
        ));
        Ok(verdict)
    })
}

fn providers(
    table: Arc<Mutex<HashMap<String, String>>>,
    policy_cwd: Option<(String, String)>,
) -> ScopeProviders {
    let overrides: Arc<dyn Fn(&str) -> Option<TaskOverrides> + Send + Sync> = {
        let table = Arc::clone(&table);
        Arc::new(move |task_id: &str| {
            table.lock().unwrap().get(task_id).map(|cwd| TaskOverrides {
                cwd_source: Some("session".to_string()),
                cwd: Some(cwd.clone()),
                host_workspace: None,
            })
        })
    };
    let policy = policy_cwd.map(|(source, cwd)| {
        let policy = SessionPolicy { source, cwd };
        let policy: Arc<dyn Fn() -> Option<SessionPolicy> + Send + Sync> =
            Arc::new(move || Some(policy.clone()));
        policy
    });
    ScopeProviders {
        overrides: Some(overrides),
        policy,
    }
}

// ── upstream: create paths ──────────────────────────────────────────────

#[test]
fn agent_session_create_keeps_pointer_and_leaves_session() {
    let (_dir, mut db, _guard) = open_db();
    let active_id = make_project(&mut db, "Foreground", &["/work/foreground"]);
    db.set_active(Some(&active_id)).unwrap();

    let moves = Arc::new(Mutex::new(Vec::new()));
    set_project_workspace_callback(Some(recording(Arc::clone(&moves), WorkspaceVerdict::Moved)));
    let result = parse(&project_create(&mut db, "Background", Some("/work/background")));

    assert_eq!(db.get_active_id().unwrap(), Some(active_id));
    let created = db.get_project(&result["id"].as_str().unwrap().to_string()).unwrap().unwrap();
    assert_eq!(created.name, "Background");
    assert!(moves.lock().unwrap().is_empty());
    assert_eq!(result["success"], true);
}

#[test]
fn project_create_leaves_the_profile_active_pointer() {
    let (_dir, mut db, _guard) = open_db();
    let previous_id = make_project(&mut db, "Previous", &["/work/previous"]);
    db.set_active(Some(&previous_id)).unwrap();

    let result = parse(&project_create(&mut db, "Created", Some("/work/created")));

    assert_eq!(db.get_active_id().unwrap(), Some(previous_id));
    assert_eq!(result["success"], true);
}

#[test]
fn create_empty_name_is_an_error() {
    let (_dir, mut db, _guard) = open_db();
    let result = parse(&project_create(&mut db, "   ", None));
    assert_eq!(result["success"], false);
    assert!(result["error"].as_str().unwrap().contains("name is required"));
}

#[test]
fn idempotent_create_reuses_the_folder_project() {
    let (_dir, mut db, _guard) = open_db();
    let foreground = make_project(&mut db, "Foreground", &["/work/foreground"]);
    let existing = make_project(&mut db, "Existing", &["/work/existing"]);
    db.set_active(Some(&foreground)).unwrap();

    let moves = Arc::new(Mutex::new(Vec::new()));
    set_project_workspace_callback(Some(recording(Arc::clone(&moves), WorkspaceVerdict::Moved)));
    let result = parse(&project_create(&mut db, "Again", Some("/work/existing")));

    assert_eq!(result["id"], existing);
    assert_eq!(db.get_active_id().unwrap(), Some(foreground));
    assert!(moves.lock().unwrap().is_empty());
}

#[test]
fn create_duplicate_folder_directly_is_an_error() {
    let (_dir, mut db, _guard) = open_db();
    make_project(&mut db, "Existing", &["/work/existing"]);
    let err = db
        .create_project("Again", None, &["/work/existing".to_string()], Some("/work/existing"))
        .unwrap_err();
    assert!(err.contains("already belongs to project"));
}

// ── upstream: switch paths ──────────────────────────────────────────────

#[test]
fn legacy_switch_sets_the_profile_active_pointer() {
    let (_dir, mut db, _guard) = open_db();
    let active_id = make_project(&mut db, "Active", &["/work/active"]);
    let target_id = make_project(&mut db, "Target", &["/work/target"]);
    db.set_active(Some(&active_id)).unwrap();

    let result = parse(&project_switch(&db, &target_id, None, None).unwrap());

    assert_eq!(db.get_active_id().unwrap(), Some(target_id));
    assert_eq!(result["success"], true);
    assert_eq!(result["id"], target_id);
    assert_eq!(result["moved"], false);
}

#[test]
fn agent_session_switch_keeps_pointer_and_moves_session() {
    let (_dir, mut db, _guard) = open_db();
    let active_id = make_project(&mut db, "Foreground", &["/work/foreground"]);
    let background_id = make_project(&mut db, "Background", &["/work/background"]);
    db.set_active(Some(&active_id)).unwrap();

    let moves = Arc::new(Mutex::new(Vec::new()));
    let cb = recording(Arc::clone(&moves), WorkspaceVerdict::Moved);
    let result = parse(
        &project_switch(&db, &background_id, Some("session-background"), Some(&cb)).unwrap(),
    );

    assert_eq!(db.get_active_id().unwrap(), Some(active_id));
    assert_eq!(result["success"], true);
    assert_eq!(result["id"], background_id);
    assert_eq!(
        *moves.lock().unwrap(),
        vec![(
            "session-background".to_string(),
            "/work/background".to_string(),
            "Background".to_string()
        )]
    );
}

#[test]
fn switch_without_callback_sets_pointer() {
    let (_dir, mut db, _guard) = open_db();
    let active_id = make_project(&mut db, "Active", &["/work/active"]);
    let target_id = make_project(&mut db, "Target", &["/work/target"]);
    db.set_active(Some(&active_id)).unwrap();

    let result = parse(&project_switch(&db, &target_id, Some("cli-session"), None).unwrap());

    assert_eq!(db.get_active_id().unwrap(), Some(target_id));
    assert_eq!(result["success"], true);
    assert!(result["not_moved_reason"]
        .as_str()
        .unwrap()
        .contains("no live GUI session"));
}

#[test]
fn switch_to_pathless_project_sets_pointer() {
    let (_dir, mut db, _guard) = open_db();
    let active_id = make_project(&mut db, "Active", &["/work/active"]);
    let pathless_id = make_project(&mut db, "Pathless", &[]);
    db.set_active(Some(&active_id)).unwrap();

    let moves = Arc::new(Mutex::new(Vec::new()));
    let cb = recording(Arc::clone(&moves), WorkspaceVerdict::Moved);
    let result =
        parse(&project_switch(&db, &pathless_id, Some("session-a"), Some(&cb)).unwrap());

    assert_eq!(db.get_active_id().unwrap(), Some(pathless_id));
    assert!(moves.lock().unwrap().is_empty());
    assert_eq!(result["moved"], false);
    assert!(result["not_moved_reason"]
        .as_str()
        .unwrap()
        .contains("project has no folder"));
}

#[test]
fn switch_unknown_project_errors_with_raw_token() {
    let (_dir, db, _guard) = open_db();
    let result = parse(&project_switch(&db, "  nope  ", None, None).unwrap());
    assert_eq!(result["success"], false);
    assert_eq!(result["error"], "no project matching '  nope  '");
}

#[test]
fn switch_reports_moved_without_reason() {
    let (_dir, mut db, _guard) = open_db();
    let target_id = make_project(&mut db, "Target", &["/work/target"]);
    let cb = recording(Arc::new(Mutex::new(Vec::new())), WorkspaceVerdict::Moved);
    let result = parse(&project_switch(&db, &target_id, Some("gui"), Some(&cb)).unwrap());
    assert_eq!(result["moved"], true);
    assert!(result.get("not_moved_reason").is_none());
}

#[test]
fn legacy_verdict_less_callback_counts_as_moved() {
    // Upstream: a callback returning None (no verdict) still moved the
    // session. The typed verdict collapses that to Moved at the boundary.
    let (_dir, mut db, _guard) = open_db();
    make_project(&mut db, "Legacy", &["/work/legacy"]);
    let created = parse(&project_create(&mut db, "Legacy2", Some("/work/legacy2")));
    let cb = recording(Arc::new(Mutex::new(Vec::new())), WorkspaceVerdict::Moved);
    let result = parse(
        &project_switch(
            &db,
            created["id"].as_str().unwrap(),
            Some("gui-session"),
            Some(&cb),
        )
        .unwrap(),
    );
    assert_eq!(result["moved"], true);
}

#[test]
fn switch_pending_reports_the_turn_end_note() {
    let (_dir, mut db, _guard) = open_db();
    let target_id = make_project(&mut db, "Target", &["/work/target"]);
    let cb = recording(Arc::new(Mutex::new(Vec::new())), WorkspaceVerdict::Pending);
    let result = parse(&project_switch(&db, &target_id, Some("gui"), Some(&cb)).unwrap());
    assert_eq!(result["moved"], "pending");
    assert!(result["note"]
        .as_str()
        .unwrap()
        .contains("when this turn ends"));
    // A pending move leaves the pointer alone, like a completed one.
    assert_eq!(db.get_active_id().unwrap(), None);
}

// Upstream parametrized: no-callback / no-task / no-session / raised.
#[test]
fn switch_that_could_not_move_says_so_and_switches_pointer() {
    for (id, callback, task_id, reason) in [
        (
            "no-callback",
            None,
            Some("cli-session"),
            "no live GUI session",
        ),
        (
            "no-task",
            Some(Ok(WorkspaceVerdict::Moved)),
            None,
            "no calling session",
        ),
        (
            "no-session",
            Some(Ok(WorkspaceVerdict::NoSession)),
            Some("gui-session"),
            "no live GUI session owns",
        ),
        (
            "raised",
            Some(Err("boom".to_string())),
            Some("gui-session"),
            "workspace move failed: boom",
        ),
    ] {
        let (_dir, mut db, _guard) = open_db();
        let created = parse(&project_create(&mut db, "Wt", Some("/work/wt")));
        let cb: Option<WorkspaceCallback> = callback.map(|v| {
            let cb: WorkspaceCallback =
                Arc::new(move |_: &str, _: &str, _: &str| v.clone());
            cb
        });
        let result = parse(
            &project_switch(&db, created["id"].as_str().unwrap(), task_id, cb.as_ref()).unwrap(),
        );
        assert_eq!(result["success"], true, "case {id}");
        assert_eq!(result["moved"], false, "case {id}");
        assert!(
            result["not_moved_reason"].as_str().unwrap().contains(reason),
            "case {id}"
        );
        assert_eq!(
            db.get_active_id().unwrap(),
            Some(created["id"].as_str().unwrap().to_string()),
            "case {id}"
        );
    }
}

// ── upstream: multi-session scoping ─────────────────────────────────────

#[test]
fn two_sessions_switch_projects_independently() {
    let (dir, mut db, _guard) = open_db();
    let paths: HashMap<&str, PathBuf> = ["foreground", "a", "b"]
        .iter()
        .map(|n| (*n, dir.path().join(n)))
        .collect();
    for p in paths.values() {
        std::fs::create_dir_all(p).unwrap();
    }
    let sp = |p: &PathBuf| p.to_string_lossy().to_string();
    let foreground = make_project(&mut db, "Foreground", &[&sp(&paths["foreground"])]);
    db.set_active(Some(&foreground)).unwrap();

    let table = Arc::new(Mutex::new(HashMap::from([
        ("tab-a".to_string(), sp(&paths["foreground"])),
        ("tab-b".to_string(), sp(&paths["foreground"])),
    ])));
    let prov = providers(Arc::clone(&table), None);
    let cb: WorkspaceCallback = {
        let table = Arc::clone(&table);
        Arc::new(move |task_id: &str, path: &str, _name: &str| {
            table.lock().unwrap().insert(task_id.to_string(), path.to_string());
            Ok(WorkspaceVerdict::Moved)
        })
    };
    let tool = |db: &mut ProjectsDb, action: &str, task: &str, name: &str, path: Option<&str>| {
        let mut args = serde_json::Map::new();
        args.insert("action".to_string(), json!(action));
        if !name.is_empty() {
            args.insert("name".to_string(), json!(name));
        }
        if let Some(p) = path {
            args.insert("path".to_string(), json!(p));
        }
        parse(&handle_project(db, &Value::Object(args), Some(task), &prov, Some(&cb)))
    };

    let project_a = tool(&mut db, "create", "tab-a", "Project A", Some(&sp(&paths["a"])))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let project_b = tool(&mut db, "create", "tab-b", "Project B", Some(&sp(&paths["b"])))["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Create only creates.
    assert_eq!(tool(&mut db, "list", "tab-a", "", None)["active_id"], project_a);
    tool(&mut db, "switch", "tab-a", "Project A", None);
    tool(&mut db, "switch", "tab-b", "Project B", None);

    let cwd = |t: &str| table.lock().unwrap()[t].clone();
    assert_eq!((cwd("tab-a"), cwd("tab-b")), (sp(&paths["a"]), sp(&paths["b"])));
    assert_eq!(db.get_active_id().unwrap(), Some(foreground.clone()));
    assert_eq!(tool(&mut db, "list", "tab-a", "", None)["active_id"], json!(project_a));
    assert_eq!(tool(&mut db, "list", "tab-b", "", None)["active_id"], json!(project_b));

    assert_eq!(tool(&mut db, "switch", "tab-b", "Project A", None)["id"], project_a);
    assert_eq!(tool(&mut db, "list", "tab-b", "", None)["active_id"], json!(project_a));
    assert_eq!(tool(&mut db, "list", "tab-a", "", None)["active_id"], json!(project_a));
    assert_eq!(tool(&mut db, "switch", "tab-a", "Foreground", None)["id"], foreground);
    assert_eq!(tool(&mut db, "list", "tab-a", "", None)["active_id"], json!(foreground));
    assert_eq!(tool(&mut db, "list", "tab-b", "", None)["active_id"], json!(project_a));
    assert_eq!(db.get_active_id().unwrap(), Some(foreground));
}

#[test]
fn list_reports_no_project_for_a_detached_session() {
    let (_dir, mut db, _guard) = open_db();
    let active = make_project(&mut db, "Sidebar pick", &["/work/sidebar"]);
    db.set_active(Some(&active)).unwrap();

    // A registered session with no folder anywhere near a project.
    let table = Arc::new(Mutex::new(HashMap::from([(
        "detached".to_string(),
        String::new(),
    )])));
    let prov = providers(table, None);
    let listed = parse(&project_list(&db, Some("detached"), &prov).unwrap());
    assert_eq!(listed["active_id"], Value::Null);
    assert!(listed["projects"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| !p["active"].as_bool().unwrap()));
    // A caller the gateway never registered reads the global pointer.
    let unscoped = parse(&project_list(&db, None, &prov).unwrap());
    assert_eq!(unscoped["active_id"], active);
}

#[test]
fn list_keeps_session_project_when_terminal_reports_no_host_cwd() {
    // Upstream docker case: the terminal reports an empty host cwd, but the
    // chat is still in its folder via the frozen gateway policy.
    let (dir, mut db, _guard) = open_db();
    let folder = dir.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_string_lossy().to_string();
    let project = make_project(&mut db, "Project", &[&folder]);

    let prov = ScopeProviders {
        overrides: Some(Arc::new(|_: &str| {
            Some(TaskOverrides {
                cwd_source: None,
                cwd: Some(String::new()),
                host_workspace: None,
            })
        })),
        policy: Some(Arc::new({
            let folder = folder.clone();
            move || {
                Some(SessionPolicy {
                    source: "gui".to_string(),
                    cwd: folder.clone(),
                })
            }
        })),
    };
    let listed = parse(&project_list(&db, Some("docker-tab"), &prov).unwrap());
    assert_eq!(listed["active_id"], project);
}

// ── upstream: action dispatch + registry ─────────────────────────────────

#[test]
fn unknown_action_names_the_accepted_set() {
    let (_dir, mut db, _guard) = open_db();
    let prov = ScopeProviders::default();
    let result = parse(&handle_project(
        &mut db,
        &json!({"action": "rename"}),
        None,
        &prov,
        None,
    ));
    assert_eq!(result["success"], false);
    assert_eq!(
        result["error"],
        "action must be one of: create, switch, list."
    );
}

#[test]
fn resolve_matches_id_slug_name_and_case() {
    let (_dir, mut db, _guard) = open_db();
    let id = make_project(&mut db, "My Project", &["/work/my-project"]);
    let proj = db.get_project(&id).unwrap().unwrap();
    assert_eq!(resolve_token(&db, &id).unwrap().unwrap().id, id);
    assert_eq!(resolve_token(&db, &proj.slug).unwrap().unwrap().id, id);
    assert_eq!(resolve_token(&db, "My Project").unwrap().unwrap().id, id);
    assert_eq!(resolve_token(&db, "my project").unwrap().unwrap().id, id);
    assert_eq!(
        resolve_token(&db, &proj.slug.to_uppercase()).unwrap().unwrap().id,
        id
    );
    assert!(resolve_token(&db, "   ").unwrap().is_none());
    assert!(resolve_token(&db, "missing").unwrap().is_none());
}

#[test]
fn desktop_project_registers_under_the_project_toolset() {
    // The commanding session decides the working directory; a sub-agent
    // never moves or selects for it — upstream keeps `desktop_project` in
    // `DELEGATE_BLOCKED_TOOLS` and the single-tool `project` toolset. The
    // facts this module owns: the tool name, its toolset, and the dispatch.
    assert_eq!(project_tools::TOOL_NAME, "desktop_project");
    assert_eq!(project_tools::TOOLSET, "project");
    register_desktop_project();
    assert_eq!(
        registry().get_toolset_for_tool("desktop_project"),
        Some("project".to_string())
    );
}

#[test]
fn registry_dispatch_create_list_switch_round_trip() {
    let (dir, db, guard) = open_db();
    let _guard = guard;
    set_db_path_override(dir.path().join("projects.db"));
    register_desktop_project();
    let dispatch = |args: Value, task_id: Option<&str>| {
        let out = registry().dispatch("desktop_project", args, task_id, None);
        parse(out.as_str().expect("text dispatch"))
    };

    let created = dispatch(json!({"action": "create", "name": "Rt", "path": "/work/rt"}), None);
    assert_eq!(created["success"], true);
    let listed = dispatch(json!({"action": "list"}), None);
    assert_eq!(listed["active_id"], Value::Null);
    assert!(listed["projects"].as_array().unwrap().iter().any(|p| !p["active"].as_bool().unwrap()));
    let switched = dispatch(
        json!({"action": "switch", "name": created["id"]}),
        None,
    );
    assert_eq!(switched["success"], true);
    assert_eq!(switched["moved"], false);
    assert_eq!(
        dispatch(json!({"action": "list"}), None)["active_id"],
        created["id"]
    );
    assert!(db.get_active_id().unwrap().is_some());
}

// ── unit: slugs, paths, workspace, scope ─────────────────────────────────

#[test]
fn slugify_and_normalize_slug_match_upstream() {
    assert_eq!(slugify("My Project"), "my-project");
    assert_eq!(slugify("  ---  "), "project");
    assert_eq!(slugify("A"), "a");
    assert_eq!(normalize_slug(" My-Project_1 ").unwrap(), Some("my-project_1".to_string()));
    assert_eq!(normalize_slug("   ").unwrap(), None);
    assert!(normalize_slug("-bad").unwrap_err().contains("invalid project slug"));
    assert!(normalize_slug("has space").unwrap_err().contains("invalid project slug"));
    assert!(normalize_slug(&"x".repeat(65)).unwrap_err().contains("invalid project slug"));
}

#[test]
fn primary_path_prefers_field_then_primary_folder_then_first() {
    let folder = |p: &str, primary: bool| ProjectFolder {
        path: p.to_string(),
        label: None,
        is_primary: primary,
        added_at: 0,
    };
    let base = Project {
        id: "p_1".into(),
        slug: "s".into(),
        name: "N".into(),
        created_at: 0,
        description: None,
        icon: None,
        color: None,
        board_slug: None,
        primary_path: None,
        archived: false,
        folders: vec![folder("/a", false), folder("/b", true)],
    };
    assert_eq!(primary_path(&base), Some("/b".to_string()));
    let with_field = Project {
        primary_path: Some("/field".to_string()),
        ..base.clone()
    };
    assert_eq!(primary_path(&with_field), Some("/field".to_string()));
    let no_primary = Project {
        folders: vec![folder("/a", false)],
        ..base.clone()
    };
    assert_eq!(primary_path(&no_primary), Some("/a".to_string()));
    let empty = Project { folders: vec![], ..base };
    assert_eq!(primary_path(&empty), None);
}

#[test]
fn apply_workspace_rejects_missing_folder_and_session_first() {
    let (moved, reason) = apply_workspace(Some("t"), None, "N", None);
    assert_eq!((moved, reason.as_deref()), (WorkspaceMove::Failed, Some("project has no folder")));
    let (moved, reason) = apply_workspace(None, Some("/p"), "N", None);
    assert_eq!((moved, reason.as_deref()), (WorkspaceMove::Failed, Some("no calling session")));
}

#[test]
fn unscoped_caller_falls_back_to_the_global_pointer() {
    let (_dir, mut db, _guard) = open_db();
    let active = make_project(&mut db, "Active", &["/work/active"]);
    db.set_active(Some(&active)).unwrap();
    // No providers at all: CLI/messaging, same as the ImportError branch.
    let (scoped, project) =
        calling_session_project_id(&db, Some("cli"), &ScopeProviders::default()).unwrap();
    assert_eq!((scoped, project), (false, None));
    // A non-GUI policy source is unscoped too.
    let prov = ScopeProviders {
        overrides: None,
        policy: Some(Arc::new(|| {
            Some(SessionPolicy { source: "cron".to_string(), cwd: "/work/active".to_string() })
        })),
    };
    let (scoped, _) = calling_session_project_id(&db, Some("cron-task"), &prov).unwrap();
    assert!(!scoped);
    // A GUI policy binds the session workspace.
    let prov = ScopeProviders {
        overrides: None,
        policy: Some(Arc::new(|| {
            Some(SessionPolicy { source: "tui".to_string(), cwd: "/work/active".to_string() })
        })),
    };
    let (scoped, project) = calling_session_project_id(&db, Some("tui-task"), &prov).unwrap();
    assert_eq!((scoped, project), (true, Some(active)));
}

#[test]
fn activated_moves_or_sets_pointer() {
    let (_dir, mut db, _guard) = open_db();
    let target = make_project(&mut db, "Target", &["/work/target"]);
    let proj = db.get_project(&target).unwrap().unwrap();
    // No callback: pointer takes the switch.
    let result = parse(&activated(&db, &proj, Some("cli"), None).unwrap());
    assert_eq!(result["moved"], false);
    assert_eq!(db.get_active_id().unwrap(), Some(target));
}
