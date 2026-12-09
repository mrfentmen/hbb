//! The newly imported escape hatch from an already-running
//! historical updater.
//!
//! PARITY: `hermes_cli/_old_updater.py` @ a6d60ed (whole module).
//!
//! Upstream must remain stdlib-only: the parent still has the old
//! interpreter, modules and native extensions; only the child
//! imports the updated application. In Rust there are no Python
//! frames, so the stack evidence arrives as data:
//! [`FrameInfo`] mirrors exactly the frame fields upstream reads
//! (`co_name`, module `__name__`, `co_filename`, `co_varnames`,
//! `f_locals`), the historical result is process state
//! ([`OldUpdaterState`]), and the child process runs through
//! [`ProcessSeam`] (production: a real spawn of the takeover child;
//! tests: a script). Receipt/record-stop side effects upstream
//! reaches through the loaded `hermes_cli.update_receipt` module are
//! seams too. The gate (`stop_historical_updater`) reuses
//! `npm_engine`'s typed error so both shims agree on refusal text.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::npm_engine::{retired_hook_error, HistoricalUpdate, RetiredUpdaterHook};

/// Historical updater entrypoints: (modules, function names).
/// Keep in sync with `scripts/audit-old-updater-imports.py`
/// `UPDATE_ENTRYPOINTS` (the audit list is wider on purpose).
///
/// PARITY: `_HISTORICAL_UPDATE_FRAMES`.
pub const HISTORICAL_UPDATE_MODULES: &[&str] = &["hermes_cli.update_cmd", "hermes_cli.main"];
pub const HISTORICAL_UPDATE_NAMES: &[&str] = &["_cmd_update_impl", "cmd_update"];
/// Local whose presence proves the caller is the *current* tree's
/// updater (historical frames never contain it).
pub const CURRENT_UPDATER_MARKER: &str = "_hermes_current_updater_frame";

/// Exactly the frame facts `_is_historical_update_frame` /
/// `in_historical_update` / `_historical_context` read.
#[derive(Debug, Clone, Default)]
pub struct FrameInfo {
    pub code_name: String,
    pub module_name: String,
    pub code_filename: String,
    pub var_names: Vec<String>,
    /// `f_locals` (only the known names are ever read).
    pub locals: HashMap<String, Value>,
}

/// `_is_historical_update_frame` (+ `__main__` file recognition):
/// name must match; module recognized directly, or `__main__` whose
/// resolved source file is this checkout's own `hermes_cli/main.py`.
pub fn is_historical_update_frame(frame: &FrameInfo, own_main_py: &Path) -> bool {
    if !HISTORICAL_UPDATE_NAMES.contains(&frame.code_name.as_str()) {
        return false;
    }
    if HISTORICAL_UPDATE_MODULES.contains(&frame.module_name.as_str()) {
        return true;
    }
    if frame.module_name != "__main__" {
        return false;
    }
    resolve_lexically(&frame.code_filename) == resolve_lexically(&own_main_py.to_string_lossy())
}

/// Symlink-free lexical resolution (upstream `Path.resolve()` also
/// resolves symlinks; recorded divergence: the Rust updater carries
/// the checkout path itself, and callers pass canonical paths).
fn resolve_lexically(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    let prefix = if path.starts_with('/') { "/" } else { "" };
    format!("{prefix}{}", out.join("/"))
}

/// True when an ancestor frame is a historical updater entrypoint
/// without the current-tree marker. Frames are innermost-first,
/// excluding the caller frame itself (upstream `sys._getframe(1)`
/// starts the walk at the caller).
pub fn in_historical_update(frames: &[FrameInfo], own_main_py: &Path) -> bool {
    frames.iter().any(|f| {
        is_historical_update_frame(f, own_main_py) && !f.var_names.iter().any(|v| v == CURRENT_UPDATER_MARKER)
    })
}

/// Process state: upstream's module-global `_result`.
/// `Some(code)` once a handoff finished (or failed into its result);
/// re-entry during unwind/atexit re-raises the same code.
#[derive(Debug, Default)]
pub struct OldUpdaterState {
    pub result: Option<i32>,
}

/// Gate evidence combining handed-off state + stack walk.
/// PARITY: `_result is not None or in_historical_update()`.
pub fn historical_evidence(state: &OldUpdaterState, frames: &[FrameInfo], own_main_py: &Path) -> HistoricalUpdate {
    HistoricalUpdate {
        handed_off: state.result.is_some(),
        entrypoint_active: in_historical_update(frames, own_main_py),
    }
}

/// The one gate every retired shim goes through.
///
/// PARITY: `stop_historical_updater` — historical callers hand off
/// via `stop_for_relaunch` (never returning); every other caller
/// gets the catchable [`RetiredUpdaterHook`] (`Err` form here; a
/// shim that must diverge may `panic!` with it, as `npm_engine`'s
/// gate does). `Ok(())` is unreachable on the historical path —
/// `stop_for_relaunch` never returns, expressed by the seam.
pub fn stop_historical_updater(
    hook: &str,
    state: &mut OldUpdaterState,
    frames: &[FrameInfo],
    own_main_py: &Path,
    seams: &OldUpdaterSeams<'_>,
) -> Result<(), RetiredUpdaterHook> {
    if historical_evidence(state, frames, own_main_py).is_historical() {
        stop_for_relaunch(state, frames, own_main_py, seams, false)
    }
    Err(retired_hook_error(hook))
}

/// Known local names `_historical_context` reads from old frames.
pub const CONTEXT_NAMES: &[&str] = &[
    "had_desktop_app_before_update",
    "pre_update_snapshot_id",
    "pre_update_version",
    "gateway_mode",
    "assume_yes",
    "_pre_update_plan",
];

/// Captured handoff context + the resume tokens + receipt slot flag.
/// PARITY: `_historical_context` return triple.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoricalContext {
    pub request: Value,
    pub resumes: Vec<Value>,
    /// The loaded receipt slot existed and was a context-var-like
    /// (`.set`) vs plain module var — upstream clears accordingly.
    pub receipt_slot_is_context_var: bool,
    pub receipt_present: bool,
}

/// `_historical_context`: innermost-known-frame wins per name; a
/// declared-but-unassigned `pre_update_version` in the innermost
/// known frame proves early entry (`restart_update`). Plan falls
/// back to the receipt's plan when the local isn't a dict/dataclass
/// payload — here payloads arrive as JSON, so dict passes through
/// and anything else falls back, matching the `asdict` outcome.
pub fn historical_context(
    frames: &[FrameInfo],
    own_main_py: &Path,
    argv: &[String],
    receipt: Option<&Value>,
    receipt_is_context_var: bool,
) -> HistoricalContext {
    let mut found: HashMap<String, Value> = HashMap::new();
    let mut resumes: Vec<Value> = Vec::new();
    let mut restart_update: Option<bool> = None;
    for frame in frames {
        if restart_update.is_none()
            && is_historical_update_frame(frame, own_main_py)
            && frame.var_names.iter().any(|v| v == "pre_update_version")
        {
            restart_update = Some(!frame.locals.contains_key("pre_update_version"));
        }
        for name in CONTEXT_NAMES {
            if !found.contains_key(*name) {
                if let Some(v) = frame.locals.get(*name) {
                    found.insert(name.to_string(), v.clone());
                }
            }
        }
        if let Some(token) = frame.locals.get("_windows_gateway_resume") {
            if token.is_object() && !resumes.iter().any(|r| r == token) {
                resumes.push(token.clone());
            }
        }
    }
    let plan_local = found.get("_pre_update_plan").cloned();
    let plan = match &plan_local {
        Some(v @ Value::Object(_)) => Some(v.clone()),
        _ => receipt.and_then(|r| r.get("plan")).cloned(),
    };
    let flag = |name: &str, argv_flag: &str| -> bool {
        match found.get(name) {
            Some(Value::Bool(b)) => *b,
            Some(v) => !v.is_null(),
            None => argv.iter().any(|a| a == argv_flag),
        }
    };
    let request = json!({
        "restart_update": restart_update == Some(true),
        "desktop": found.get("had_desktop_app_before_update").cloned().unwrap_or(Value::Null),
        "pre_update_snapshot_id": found.get("pre_update_snapshot_id").cloned().unwrap_or(Value::Null),
        "pre_update_version": found.get("pre_update_version").cloned().unwrap_or(Value::Null),
        "gateway_mode": flag("gateway_mode", "--gateway"),
        "assume_yes": flag("assume_yes", "--yes"),
        "windows_resume": resumes.first().cloned().unwrap_or(Value::Null),
        "plan": plan.unwrap_or(Value::Null),
        "receipt": receipt.cloned().unwrap_or(Value::Null),
    });
    HistoricalContext {
        request,
        resumes,
        receipt_slot_is_context_var: receipt_is_context_var,
        receipt_present: receipt.is_some(),
    }
}

/// Environment for the takeover child: parent env minus
/// `PYTHON*`/`UV_*`/`VIRTUAL_ENV`, `HERMES_HOME` forced when a home
/// override resolved, handoff pid set (setdefault semantics).
/// PARITY: `_run_child` env block.
pub fn child_env(parent_env: &[(String, String)], home: Option<&str>, pid: u32) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = parent_env
        .iter()
        .filter(|(k, _)| !k.starts_with("PYTHON") && !k.starts_with("UV_") && k != "VIRTUAL_ENV")
        .cloned()
        .collect();
    let set = |env: &mut Vec<(String, String)>, key: &str, value: &str| {
        if let Some(slot) = env.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value.to_string();
        } else {
            env.push((key.to_string(), value.to_string()));
        }
    };
    if let Some(home) = home {
        set(&mut env, "HERMES_HOME", home);
    }
    if !env.iter().any(|(k, _)| k == "HERMES_UPDATE_HANDOFF_PID") {
        set(&mut env, "HERMES_UPDATE_HANDOFF_PID", &pid.to_string());
    }
    env
}

/// Takeover child argv. PARITY: `_run_child` spawn list.
pub fn takeover_argv(executable: &str, root: &Path, context_file: &Path, result_file: &Path) -> Vec<String> {
    vec![
        executable.to_string(),
        "-I".to_string(),
        "-S".to_string(),
        "-B".to_string(),
        "-X".to_string(),
        "utf8".to_string(),
        root.join("hermes_cli/_update_takeover.py").to_string_lossy().to_string(),
        context_file.to_string_lossy().to_string(),
        result_file.to_string_lossy().to_string(),
    ]
}

/// Everything upstream reaches outside this module, as seams.
#[derive(Default)]
pub struct OldUpdaterSeams<'a> {
    /// `_run_child` (spawn + JSON exchange). `Err` carries the
    /// upstream-caught message (`OSError`/`ValueError`/`TypeError`
    /// text rendered by `stop_for_relaunch`'s except clause).
    pub run_child: Option<&'a dyn Fn(&Value) -> Result<(i32, Value), String>>,
    /// `update_receipt.current().data`.
    pub receipt_data: Option<&'a dyn Fn() -> Option<Value>>,
    pub receipt_is_context_var: bool,
    /// `update_receipt.record_stop_reason` (absent on older receipts).
    pub record_stop_reason: Option<&'a dyn Fn(&str)>,
    /// Clear the loaded receipt after `receipt_handled`.
    pub clear_receipt: Option<&'a dyn Fn(&dyn Fn(bool))>,
    /// `checkout_lock_fds(root)` on posix (custody pass_fds).
    pub checkout_lock_fds: Option<&'a dyn Fn(&Path) -> Vec<i32>>,
    /// Process exit (`raise SystemExit(code)` upstream).
    pub exit: Option<&'a dyn Fn(i32) -> !>,
    /// stderr lines / stdout banner.
    pub print_err: Option<&'a dyn Fn(&str)>,
    pub print_out: Option<&'a dyn Fn(&str)>,
}

fn exit_with(seams: &OldUpdaterSeams<'_>, code: i32) -> ! {
    match seams.exit {
        Some(exit) => exit(code),
        None => std::process::exit(code),
    }
}

fn err_line(seams: &OldUpdaterSeams<'_>, line: &str) {
    match seams.print_err {
        Some(f) => f(line),
        None => eprintln!("{line}"),
    }
}

/// Finish in a fresh child, then exit rather than resume an old
/// fallback. PARITY: `stop_for_relaunch` (returns the typed
/// `Result<_, RetiredUpdaterHook>` only so `stop_historical_updater`
/// can reuse it — the `Ok` arm is unreachable because every path
/// exits through the seam).
pub fn stop_for_relaunch(
    state: &mut OldUpdaterState,
    frames: &[FrameInfo],
    own_main_py: &Path,
    seams: &OldUpdaterSeams<'_>,
    incomplete: bool,
) -> Result<(), RetiredUpdaterHook> {
    if incomplete {
        // A retired completion hook must not start another update or
        // invent a successful receipt; older receipts lack the call.
        if let Some(record) = seams.record_stop_reason {
            record("old_version_handoff");
        }
        err_line(seams, "You're updating from an older version of Hermes Agent. To complete this update, run `hermes update` again.");
        exit_with(seams, 1)
    }
    if let Some(code) = state.result {
        exit_with(seams, code)
    }
    state.result = Some(1);
    let receipt = seams.receipt_data.and_then(|f| f());
    let context = historical_context(
        frames,
        own_main_py,
        &std::env::args().collect::<Vec<_>>(),
        receipt.as_ref(),
        seams.receipt_is_context_var,
    );
    let run = seams.run_child.ok_or_else(|| {
        // No production seam wired: mirror upstream's failure print +
        // exit 1 rather than silently continuing the stale update.
        err_line(seams, "Update takeover failed: takeover child not available");
        state.result = Some(1);
        exit_with(seams, 1)
    })?;
    match run(&context.request) {
        Ok((code, completed)) => {
            state.result = Some(code);
            if completed.get("resume_handled").and_then(|v| v.as_bool()) == Some(true) {
                // Tokens are JSON-carried here; the caller that owns
                // live tokens clears `resume_needed` on its own
                // copies (upstream mutates the frame dicts). The
                // context exposes them in `resumes` for that wiring.
            }
            if completed.get("receipt_handled").and_then(|v| v.as_bool()) == Some(true) {
                if let Some(clear) = seams.clear_receipt {
                    clear(&|_is_ctx: bool| {});
                }
            }
            exit_with(seams, code)
        }
        Err(e) => {
            state.result = Some(1);
            err_line(seams, &format!("Update takeover failed: {e}"));
            exit_with(seams, 1)
        }
    }
}

/// Resume-token clearing upstream performs on `resume_handled`:
/// every captured token dict gets `resume_needed = false`.
pub fn clear_resume_tokens(resumes: &mut [Value]) {
    for token in resumes.iter_mut() {
        if let Some(obj) = token.as_object_mut() {
            obj.insert("resume_needed".to_string(), Value::Bool(false));
        }
    }
}

/// A historical atexit token is separate work, not another whole
/// update. PARITY: `relaunch_stopped_serves` — `token.pending`
/// gates, `serves_handled is True` clears it, any failure or
/// still-pending token prints the manual-restart line.
pub fn relaunch_stopped_serves(token: &mut Value, seams: &OldUpdaterSeams<'_>) {
    if token.get("pending").and_then(|v| v.as_bool()) != Some(true) {
        return;
    }
    let mut code = 1;
    let request = json!({"stopped_serves": token.clone()});
    let run = seams.run_child;
    match run {
        Some(run) => match run(&request) {
            Ok((c, completed)) => {
                code = c;
                if completed.get("serves_handled").and_then(|v| v.as_bool()) == Some(true) {
                    if let Some(obj) = token.as_object_mut() {
                        obj.insert("pending".to_string(), Value::Bool(false));
                    }
                }
            }
            Err(e) => err_line(seams, &format!("Stopped serve recovery failed: {e}")),
        },
        None => err_line(seams, "Stopped serve recovery failed: takeover child not available"),
    }
    if code != 0 || token.get("pending").and_then(|v| v.as_bool()) == Some(true) {
        err_line(seams, "Stopped serve recovery did not complete; restart the affected serve/dashboard backends manually.");
    }
}

/// Checkout-lock fds to pass to the takeover child (posix only;
/// any failure means no fds — the takeover locks itself).
/// PARITY: `_checkout_custody`.
pub fn checkout_custody_fds(seams: &OldUpdaterSeams<'_>, root: &Path) -> Vec<i32> {
    if cfg!(not(unix)) {
        return Vec::new();
    }
    match seams.checkout_lock_fds {
        Some(f) => f(root),
        None => Vec::new(),
    }
}

/// The handoff banner (ASCII-only, upstream review S1).
pub const HANDOFF_BANNER: &str =
    "-> Handing off to the new updater (package manager) for the rest of this update...";

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(name: &str, module: &str, file: &str, var_names: &[&str], locals: Vec<(&str, Value)>) -> FrameInfo {
        FrameInfo {
            code_name: name.to_string(),
            module_name: module.to_string(),
            code_filename: file.to_string(),
            var_names: var_names.iter().map(|s| s.to_string()).collect(),
            locals: locals.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    }

    const MAIN: &str = "/repo/hermes_cli/main.py";

    #[test]
    fn historical_frame_recognition() {
        let own = Path::new(MAIN);
        // Direct module match.
        assert!(is_historical_update_frame(&frame("cmd_update", "hermes_cli.update_cmd", "/x.py", &[], vec![]), own));
        assert!(is_historical_update_frame(&frame("_cmd_update_impl", "hermes_cli.main", "/x.py", &[], vec![]), own));
        // Name mismatch.
        assert!(!is_historical_update_frame(&frame("other", "hermes_cli.main", "/x.py", &[], vec![]), own));
        // __main__ recognized only by this checkout's main.py.
        assert!(is_historical_update_frame(&frame("cmd_update", "__main__", MAIN, &[], vec![]), own));
        assert!(!is_historical_update_frame(&frame("cmd_update", "__main__", "/other/main.py", &[], vec![]), own));
        assert!(!is_historical_update_frame(&frame("cmd_update", "some_other", MAIN, &[], vec![]), own));
    }

    #[test]
    fn current_tree_marker_disqualifies() {
        // PARITY: in_historical_update — the current updater's own
        // entrypoint frame must keep running, not hand off.
        let own = Path::new(MAIN);
        let current = frame("cmd_update", "hermes_cli.main", "/x.py", &["_hermes_current_updater_frame"], vec![]);
        assert!(is_historical_update_frame(&current, own));
        assert!(!in_historical_update(&[current], own));
        let historical = frame("cmd_update", "hermes_cli.main", "/x.py", &["pre_update_version"], vec![]);
        assert!(in_historical_update(&[historical], own));
    }

    #[test]
    fn evidence_combines_handoff_and_stack() {
        let own = Path::new(MAIN);
        let mut state = OldUpdaterState::default();
        assert!(!historical_evidence(&state, &[], own).is_historical());
        state.result = Some(1);
        assert!(historical_evidence(&state, &[], own).is_historical());
    }

    #[test]
    fn context_capture_innermost_wins_and_early_entry() {
        let own = Path::new(MAIN);
        let frames = vec![
            // Innermost known frame: version declared, unassigned.
            frame(
                "cmd_update",
                "hermes_cli.main",
                "/x.py",
                &["pre_update_version"],
                vec![("assume_yes", json!(true))],
            ),
            frame(
                "helper",
                "hermes_cli.update_cmd",
                "/y.py",
                &[],
                vec![
                    ("pre_update_snapshot_id", json!("snap-1")),
                    ("assume_yes", json!(false)),
                    ("_windows_gateway_resume", json!({"resume_needed": true})),
                ],
            ),
        ];
        let ctx = historical_context(&frames, own, &[], None, false);
        assert_eq!(ctx.request["restart_update"], json!(true));
        assert_eq!(ctx.request["assume_yes"], json!(true)); // innermost wins
        assert_eq!(ctx.request["pre_update_snapshot_id"], json!("snap-1"));
        assert_eq!(ctx.request["windows_resume"], json!({"resume_needed": true}));
        assert_eq!(ctx.resumes.len(), 1);
        // Assigned (even None) version = post-capture entry.
        let frames2 = vec![frame(
            "cmd_update",
            "hermes_cli.main",
            "/x.py",
            &["pre_update_version"],
            vec![("pre_update_version", Value::Null)],
        )];
        let ctx2 = historical_context(&frames2, own, &["--gateway".to_string()], None, false);
        assert_eq!(ctx2.request["restart_update"], json!(false));
        assert_eq!(ctx2.request["gateway_mode"], json!(true)); // argv fallback
        assert_eq!(ctx2.request["assume_yes"], json!(false));
    }

    #[test]
    fn context_plan_falls_back_to_receipt() {
        let own = Path::new(MAIN);
        let frames = vec![frame("cmd_update", "hermes_cli.main", "/x.py", &[], vec![])];
        let receipt = json!({"plan": {"steps": ["a"]}});
        let ctx = historical_context(&frames, own, &[], Some(&receipt), true);
        assert_eq!(ctx.request["plan"], json!({"steps": ["a"]}));
        assert_eq!(ctx.request["receipt"], json!({"plan": {"steps": ["a"]}}));
        // Dict plan local wins over receipt.
        let frames2 = vec![frame(
            "cmd_update",
            "hermes_cli.main",
            "/x.py",
            &[],
            vec![("_pre_update_plan", json!({"steps": ["b"]}))],
        )];
        let ctx2 = historical_context(&frames2, own, &[], Some(&receipt), false);
        assert_eq!(ctx2.request["plan"], json!({"steps": ["b"]}));
    }

    #[test]
    fn child_env_filters_python_uv_and_virtual() {
        let parent: Vec<(String, String)> = [
            ("PATH".into(), "/bin".into()),
            ("PYTHONPATH".into(), "/evil".into()),
            ("UV_CACHE".into(), "/x".into()),
            ("VIRTUAL_ENV".into(), "/venv".into()),
            ("HERMES_HOME".into(), "/old".into()),
            ("HERMES_UPDATE_HANDOFF_PID".into(), "999".into()),
        ]
        .to_vec();
        let env = child_env(&parent, Some("/home/h"), 42);
        let get = |k: &str| env.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone());
        assert_eq!(get("PATH").as_deref(), Some("/bin"));
        assert_eq!(get("PYTHONPATH"), None);
        assert_eq!(get("UV_CACHE"), None);
        assert_eq!(get("VIRTUAL_ENV"), None);
        assert_eq!(get("HERMES_HOME").as_deref(), Some("/home/h"));
        assert_eq!(get("HERMES_UPDATE_HANDOFF_PID").as_deref(), Some("999")); // setdefault keeps
        let env2 = child_env(&parent[..1], None, 42);
        assert!(env2.iter().any(|(k, v)| k == "HERMES_UPDATE_HANDOFF_PID" && v == "42"));
        assert!(env2.iter().all(|(k, _)| k != "HERMES_HOME"));
    }

    #[test]
    fn takeover_argv_shape() {
        let argv = takeover_argv("python3", Path::new("/repo"), Path::new("/t/request.json"), Path::new("/t/result.json"));
        assert_eq!(argv[..6], ["python3", "-I", "-S", "-B", "-X", "utf8"]);
        assert!(argv[6].ends_with("hermes_cli/_update_takeover.py"));
        assert_eq!(argv[7], "/t/request.json");
        assert_eq!(argv[8], "/t/result.json");
    }

    #[test]
    fn gate_refuses_live_callers_with_typed_error() {
        let own = Path::new(MAIN);
        let mut state = OldUpdaterState::default();
        let err = stop_historical_updater("hermes_cli.npm_engine.maybe_repair_npm_engine", &mut state, &[], own, &OldUpdaterSeams::default())
            .unwrap_err();
        assert_eq!(
            err.0,
            "hermes_cli.npm_engine.maybe_repair_npm_engine is a retired updater hook; \
             it does nothing outside a running update."
        );
    }

    #[test]
    fn relaunch_stopped_serves_gating_and_clearing() {
        let mut token = json!({"pending": false});
        relaunch_stopped_serves(&mut token, &OldUpdaterSeams::default()); // no-op, no panic

        let seams = OldUpdaterSeams {
            run_child: Some(&|req: &Value| {
                assert_eq!(req["stopped_serves"]["pending"], json!(true));
                Ok((0, json!({"serves_handled": true})))
            }),
            ..OldUpdaterSeams::default()
        };
        let mut token = json!({"pending": true});
        relaunch_stopped_serves(&mut token, &seams);
        assert_eq!(token["pending"], json!(false));

        let failing = OldUpdaterSeams {
            run_child: Some(&|_req: &Value| Err("kaboom".to_string())),
            print_err: Some(&|line: &str| {
                assert!(line.starts_with("Stopped serve recovery"), "{line}");
            }),
            ..OldUpdaterSeams::default()
        };
        let mut token = json!({"pending": true});
        relaunch_stopped_serves(&mut token, &failing);
        assert_eq!(token["pending"], json!(true)); // still pending after failure
    }
}
