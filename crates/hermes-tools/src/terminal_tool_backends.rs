//! Execution-environment backend dispatch for the terminal tool.
//!
//! PARITY: `tools/terminal_tool_backends.py` @ a6d60ed is a generated shim
//! (34 LOC, `scripts/move/generate_shims.py`); it re-exports
//! `terminal_backends/backends.py` @ a6d60ed (432 LOC), which is the real
//! behavior ported here.
//!
//! What this module covers (pure, I/O-free dispatch surface):
//! - backend name tables (`_ENV_BUILDERS`, `_BACKEND_SPECS`, `_SANDBOX_ROWS`);
//! - config-to-kwargs shapers (`_ssh_config_from_config`,
//!   `_local_config_from_config`, `_container_config_from_config`,
//!   `_resources`, `_DOCKER_KWARGS` projection);
//! - Vercel runtime/disk/auth verdicts (`_check_vercel`);
//! - Modal unavailable-reason strings (`_modal_unavailable_reason`);
//! - requirement-verdict plumbing (`_modal_pre`, `_ssh_pre`, `_daytona_post`,
//!   `_check_requirements`) as pure functions over caller-supplied probes;
//! - the last-unavailable-reason slot (`terminal_backend_unavailable_reason`).
//!
//! DEFERRED SEAMS (each fails exactly like the upstream `except` path; the
//! caller supplies the probe so this module never touches the network,
//! the filesystem, or another lane's runtime):
//! - environment constructors (`LocalEnvironment`, `DockerEnvironment`,
//!   `ModalEnvironment`, `SSHEnvironment`, daytona/vercel SDKs, plugin
//!   providers, hosted scope) live in OpenCode-1 `terminal.rs` / the
//!   backend crates; this module only names the builder (`BuilderKind`).
//! - `find_docker` / `docker version` probing, `importlib.find_spec`,
//!   `agent.secret_scope.get_secret`, `serves_routed_profile`,
//!   `is_managed_tool_gateway_ready`, `managed_nous_tools_enabled`, and the
//!   `hermes setup terminal` install hint are caller inputs, never reads.
//! - logging: `_reject` records the reason and emits `log::error`, mirroring
//!   upstream's `logger.error`; it never prints or panics.

use std::cell::RefCell;

use serde_json::{json, Map, Value};

/// Declared home for Vercel Sandbox environments.
/// PARITY: `_VERCEL_SANDBOX_DEFAULT_CWD`.
pub const VERCEL_SANDBOX_DEFAULT_CWD: &str = "/vercel/sandbox";

/// Runtimes the Vercel Sandbox backend accepts (blank means "server default").
/// PARITY: `_SUPPORTED_VERCEL_RUNTIMES`.
pub const SUPPORTED_VERCEL_RUNTIMES: [&str; 3] = ["node24", "node22", "python3.13"];

/// Built-in backend names.
/// PARITY: `_ENV_BUILDERS` keys.
pub const BUILTIN_BACKENDS: [&str; 6] =
    ["local", "docker", "modal", "daytona", "vercel_sandbox", "ssh"];

/// Backends with a requirement-checker spec.
/// PARITY: `_BACKEND_SPECS` keys.
pub const BACKEND_SPEC_NAMES: [&str; 6] =
    ["local", "docker", "ssh", "modal", "vercel_sandbox", "daytona"];

/// Sandbox backends and whether their builder takes `image`.
/// PARITY: `_SANDBOX_ROWS` (daytona takes image; vercel_sandbox does not).
pub const SANDBOX_BACKENDS: [(&str, bool); 2] = [("daytona", true), ("vercel_sandbox", false)];

/// Probe failure text per backend.
/// PARITY: `_PROBE_FAILED_REASONS`.
pub fn probe_failed_reason(backend: &str) -> Option<&'static str> {
    match backend {
        "docker" => Some("Docker is installed but the Docker daemon is not running"),
        _ => None,
    }
}

thread_local! {
    static LAST_UNAVAILABLE_REASON: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Log *reason*, remember it for the user-facing notice, and report failure.
/// PARITY: `_reject`.
pub fn reject(reason: &str) -> bool {
    record_unavailable_reason(Some(reason.to_string()));
    log::error!("{reason}");
    false
}

/// Store (or clear) the last failure reason without logging.
/// PARITY: `_record_unavailable_reason`.
pub fn record_unavailable_reason(reason: Option<String>) {
    LAST_UNAVAILABLE_REASON.with(|slot| *slot.borrow_mut() = reason);
}

/// Why the last terminal requirements check failed, in plain words; None when it passed.
/// PARITY: `terminal_backend_unavailable_reason`.
pub fn terminal_backend_unavailable_reason() -> Option<String> {
    LAST_UNAVAILABLE_REASON.with(|slot| slot.borrow().clone())
}

fn get(config: &Map<String, Value>, key: &str, default: &Value) -> Value {
    config.get(key).cloned().unwrap_or_else(|| default.clone())
}

fn str_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `ssh_config` for environment construction.
/// PARITY: `_ssh_config_from_config`.
pub fn ssh_config_from_config(config: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert(
        "host".to_string(),
        get(config, "ssh_host", &Value::String(String::new())),
    );
    out.insert(
        "user".to_string(),
        get(config, "ssh_user", &Value::String(String::new())),
    );
    out.insert(
        "port".to_string(),
        get(config, "ssh_port", &json!(22)),
    );
    out.insert(
        "key".to_string(),
        get(config, "ssh_key", &Value::String(String::new())),
    );
    out.insert(
        "persistent".to_string(),
        get(config, "ssh_persistent", &Value::Bool(true)),
    );
    out
}

/// `local_config` for environment construction (persistent, default on).
/// PARITY: `_local_config_from_config`.
pub fn local_config_from_config(config: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert(
        "persistent".to_string(),
        get(config, "local_persistent", &Value::Bool(true)),
    );
    out
}

/// `container_config` for environment construction.
/// PARITY: `_container_config_from_config` (key order follows upstream).
pub fn container_config_from_config(config: &Map<String, Value>) -> Map<String, Value> {
    let defaults: [(&str, Value); 20] = [
        ("container_cpu", json!(1)),
        ("container_memory", json!(5120)),
        ("container_disk", json!(51200)),
        ("container_persistent", json!(true)),
        ("modal_mode", json!("auto")),
        ("vercel_runtime", json!("")),
        ("vercel_image", json!("")),
        ("docker_volumes", json!([])),
        ("docker_mount_cwd_to_workspace", json!(false)),
        ("docker_forward_env", json!([])),
        ("docker_env", json!({})),
        ("docker_run_as_host_user", json!(false)),
        ("docker_extra_args", json!([])),
        ("docker_shm_size", json!("1g")),
        ("docker_network", json!(true)),
        ("docker_persist_across_processes", json!(true)),
        ("docker_shared_container_key", json!("")),
        ("docker_orphan_reaper", json!(true)),
        ("docker_snap_compat", json!(false)),
        ("docker_image_pinned", json!(false)),
    ];
    let mut out = Map::new();
    for (key, default) in defaults {
        out.insert(key.to_string(), get(config, key, &default));
    }
    out
}

/// Common sandbox resource kwargs (cpu / memory in MB / disk in MB / persistence).
/// PARITY: `_resources`.
pub fn sandbox_resources(container_config: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert(
        "cpu".to_string(),
        get(container_config, "container_cpu", &json!(1)),
    );
    out.insert(
        "memory".to_string(),
        get(container_config, "container_memory", &json!(5120)),
    );
    out.insert(
        "disk".to_string(),
        get(container_config, "container_disk", &json!(51200)),
    );
    out.insert(
        "persistent_filesystem".to_string(),
        get(container_config, "container_persistent", &json!(true)),
    );
    out
}

/// Docker builder kwargs projected out of `container_config`.
/// PARITY: `_DOCKER_KWARGS`.
pub fn docker_kwargs_from_container_config(
    container_config: &Map<String, Value>,
) -> Map<String, Value> {
    let rows: [(&str, &str, Value); 12] = [
        ("volumes", "docker_volumes", json!([])),
        (
            "auto_mount_cwd",
            "docker_mount_cwd_to_workspace",
            json!(false),
        ),
        ("forward_env", "docker_forward_env", json!([])),
        ("env", "docker_env", json!({})),
        (
            "run_as_host_user",
            "docker_run_as_host_user",
            json!(false),
        ),
        ("network", "docker_network", json!(true)),
        ("extra_args", "docker_extra_args", json!([])),
        (
            "persist_across_processes",
            "docker_persist_across_processes",
            json!(true),
        ),
        (
            "shared_container_key",
            "docker_shared_container_key",
            json!(""),
        ),
        ("shm_size", "docker_shm_size", json!("1g")),
        ("snap_compat", "docker_snap_compat", json!(false)),
        ("image_pinned", "docker_image_pinned", json!(false)),
    ];
    let mut out = Map::new();
    for (name, key, default) in rows {
        out.insert(name.to_string(), get(container_config, key, &default));
    }
    out
}

/// Blank means "server default" and is accepted.
/// PARITY: `_is_supported_vercel_runtime`.
pub fn is_supported_vercel_runtime(runtime: &str) -> bool {
    runtime.is_empty() || SUPPORTED_VERCEL_RUNTIMES.contains(&runtime)
}

/// Which builder constructs the environment; anything else is a plugin backend.
/// PARITY: `_ENV_BUILDERS` dispatch in `_create_environment` (hosted-scope and
/// plugin-registry lookups are caller-side seams, not modeled here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuilderKind {
    Local,
    Docker,
    Modal,
    Daytona,
    VercelSandbox,
    Ssh,
    Plugin,
}

/// Name the builder for *env_type* without constructing anything.
pub fn resolve_builder(env_type: &str) -> BuilderKind {
    match env_type {
        "local" => BuilderKind::Local,
        "docker" => BuilderKind::Docker,
        "modal" => BuilderKind::Modal,
        "daytona" => BuilderKind::Daytona,
        "vercel_sandbox" => BuilderKind::VercelSandbox,
        "ssh" => BuilderKind::Ssh,
        _ => BuilderKind::Plugin,
    }
}

/// Whether *env_type* names a built-in backend.
pub fn is_builtin_backend(env_type: &str) -> bool {
    resolve_builder(env_type) != BuilderKind::Plugin
}

/// Whether the sandbox builder takes `image` (daytona) or not (vercel_sandbox).
/// PARITY: `_SANDBOX_ROWS` third-tuple flag; None for non-sandbox backends.
pub fn sandbox_takes_image(env_type: &str) -> Option<bool> {
    SANDBOX_BACKENDS
        .iter()
        .find(|(name, _)| *name == env_type)
        .map(|(_, takes)| *takes)
}

/// Modal backend selection as seen by the reason formatter.
/// `selected_backend`: None (no backend), "managed", or "direct".
/// `managed_mode_blocked`: mode == managed while the Nous gate is off.
pub struct ModalState<'a> {
    pub mode: &'a str,
    pub selected_backend: Option<&'a str>,
    pub managed_mode_blocked: bool,
}

/// (log message, ValueError message) for a modal_state with no selected backend.
/// PARITY: `_modal_unavailable_reason`. `gateway_message` is the caller-read
/// `nous_tool_gateway_unavailable_message("managed Modal execution")`;
/// `serves_routed` is `serves_routed_profile()`; `managed_enabled` is
/// `managed_nous_tools_enabled()`.
pub fn modal_unavailable_reason(
    state: &ModalState<'_>,
    serves_routed: bool,
    managed_enabled: bool,
    gateway_message: &str,
) -> (String, String) {
    if state.managed_mode_blocked || state.mode == "managed" {
        let tail = if state.managed_mode_blocked {
            format!(
                "Nous Tool Gateway access is not currently available and no direct Modal \
                 credentials/config were found. {gateway_message} Choose \
                 TERMINAL_MODAL_MODE=direct/auto to use direct Modal credentials."
            )
        } else {
            format!("the managed tool gateway is unavailable. {gateway_message}")
        };
        return (
            format!("Modal backend selected with TERMINAL_MODAL_MODE=managed, but {tail}"),
            format!("Modal backend is configured for managed mode, but {tail}"),
        );
    }
    if state.mode == "direct" {
        let missing = if serves_routed {
            "this profile does not set both MODAL_TOKEN_ID and MODAL_TOKEN_SECRET (the ~/.modal.toml \
             login serves only a single-profile Hermes)"
        } else {
            "no direct Modal credentials/config were found"
        };
        let choice = if managed_enabled { "managed/auto" } else { "auto" };
        return (
            format!(
                "Modal backend selected with TERMINAL_MODAL_MODE=direct, but {missing}. \
                 Configure Modal or choose TERMINAL_MODAL_MODE={choice}."
            ),
            format!("Modal backend is configured for direct mode, but {missing}."),
        );
    }
    let found = if managed_enabled {
        "or managed tool gateway was found"
    } else {
        "was found"
    };
    let fix = if managed_enabled {
        ", set up the managed gateway, or"
    } else {
        " or"
    };
    (
        format!(
            "Modal backend selected but no direct Modal credentials/config {found}. \
             Configure Modal{fix} choose a different TERMINAL_ENV."
        ),
        format!("Modal backend selected but no direct Modal credentials/config {found}."),
    )
}

/// Verdict of the ssh `pre` checker.
/// PARITY: `_ssh_pre` (True when configured, else the setup-terminal reason).
pub fn check_ssh_requirements(ssh_host: &str, ssh_user: &str) -> Result<(), String> {
    if !ssh_host.is_empty() && !ssh_user.is_empty() {
        Ok(())
    } else {
        Err("the SSH host and user are not configured (TERMINAL_SSH_HOST / TERMINAL_SSH_USER); \
             run `hermes setup terminal` to enter them or pick the 'local' backend"
            .to_string())
    }
}

/// Verdict of the daytona `post` checker: the API key is present.
/// PARITY: `_daytona_post`.
pub fn check_daytona_requirements(api_key_present: bool) -> Result<(), String> {
    if api_key_present {
        Ok(())
    } else {
        Err("the 'daytona' backend is missing its API key or SDK".to_string())
    }
}

/// Verdict of the docker binary check.
/// PARITY: the `binary` branch of `_check_requirements` (`docker version`,
/// exit 0 required). The caller supplies the finder/probe results.
pub fn check_docker_requirements(
    executable: Option<&str>,
    missing_message: &str,
    probe_exit_code: Option<i32>,
) -> Result<(), String> {
    let Some(exe) = executable else {
        let message = if missing_message.is_empty() {
            "the 'docker' backend's executable was not found".to_string()
        } else {
            missing_message.to_string()
        };
        return Err(message);
    };
    match probe_exit_code {
        Some(0) => Ok(()),
        Some(code) => {
            let probe_failed = probe_failed_reason("docker").unwrap_or("the probe failed");
            Err(format!("{probe_failed} (`{exe} version` exited with code {code})"))
        }
        None => {
            let probe_failed = probe_failed_reason("docker").unwrap_or("the probe failed");
            Err(format!("{probe_failed} (`{exe} version` exited with code unknown)"))
        }
    }
}

/// Verdict of the Vercel `pre` checker.
/// PARITY: `_check_vercel`. `runtime` is trimmed like upstream's
/// `(config.get("vercel_runtime") or "").strip()`; `disk` is the coerced
/// `container_disk` value; SDK/auth presence are caller-supplied probes.
pub fn check_vercel_requirements(
    runtime: &str,
    disk: i64,
    sdk_present: bool,
    oidc_present: bool,
    token_tuple_present: bool,
    partial_token_tuple: bool,
) -> Result<(), String> {
    let runtime = runtime.trim();
    if !is_supported_vercel_runtime(runtime) {
        return Err(format!(
            "Vercel Sandbox runtime {runtime:?} is not supported. Set TERMINAL_VERCEL_RUNTIME to one of: {}.",
            SUPPORTED_VERCEL_RUNTIMES.join(", ")
        ));
    }
    if disk != 0 && disk != 51200 {
        return Err(format!(
            "Vercel Sandbox does not support custom TERMINAL_CONTAINER_DISK={disk}. \
             Use the default shared setting (51200 MB)."
        ));
    }
    if !sdk_present {
        return Err("vercel is required for the Vercel Sandbox terminal backend. \
                   Run hermes setup terminal and select Vercel Sandbox."
            .to_string());
    }
    if oidc_present || token_tuple_present {
        return Ok(());
    }
    let head = if partial_token_tuple {
        "selected with token auth, but VERCEL_TOKEN, VERCEL_PROJECT_ID, and VERCEL_TEAM_ID must all be \
         set together."
    } else {
        "selected but no supported auth configuration was found. Set VERCEL_TOKEN, VERCEL_PROJECT_ID, \
         and VERCEL_TEAM_ID for normal use."
    };
    Err(format!(
        "Vercel Sandbox backend {head} VERCEL_OIDC_TOKEN is supported for one-off local development only."
    ))
}

/// Verdict of the modal `pre` checker: managed passes, non-direct fails with
/// the shared reason, direct continues to the SDK-module check.
/// PARITY: `_modal_pre`.
pub enum ModalPreVerdict {
    Pass,
    Continue,
    Fail(String),
}

pub fn check_modal_pre(
    state: &ModalState<'_>,
    serves_routed: bool,
    managed_enabled: bool,
    gateway_message: &str,
) -> ModalPreVerdict {
    match state.selected_backend {
        Some("managed") => ModalPreVerdict::Pass,
        Some("direct") => ModalPreVerdict::Continue,
        _ => {
            let (log, _) =
                modal_unavailable_reason(state, serves_routed, managed_enabled, gateway_message);
            ModalPreVerdict::Fail(log)
        }
    }
}

/// Requirement-spec shape per backend.
/// PARITY: `_BACKEND_SPECS` (pre / binary / module / post slots).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequirementSpec {
    AlwaysOk,
    DockerBinary,
    SshPre,
    ModalPreModule,
    VercelPre,
    DaytonaPost,
    Plugin,
}

/// Name the requirement spec for *env_type* without running any probe.
pub fn requirement_spec(env_type: &str) -> RequirementSpec {
    match env_type {
        "local" => RequirementSpec::AlwaysOk,
        "docker" => RequirementSpec::DockerBinary,
        "ssh" => RequirementSpec::SshPre,
        "modal" => RequirementSpec::ModalPreModule,
        "vercel_sandbox" => RequirementSpec::VercelPre,
        "daytona" => RequirementSpec::DaytonaPost,
        _ => RequirementSpec::Plugin,
    }
}

/// Human config key lookup shared by the requirement error paths.
fn lookup<'a>(config: &'a Map<String, Value>, key: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    config.get(key).unwrap_or(&NULL)
}

/// Config accessors mirroring the env-var-sourced `_get_env_config` keys the
/// requirement checkers read.
pub fn config_ssh_host(config: &Map<String, Value>) -> String {
    str_of(lookup(config, "ssh_host")).trim().to_string()
}

pub fn config_ssh_user(config: &Map<String, Value>) -> String {
    str_of(lookup(config, "ssh_user")).trim().to_string()
}

pub fn config_vercel_runtime(config: &Map<String, Value>) -> String {
    str_of(lookup(config, "vercel_runtime")).trim().to_string()
}
