//! Helpers shared by the non-local terminal backends (docker, ssh, cloud SDKs).
//!
//! PARITY: terminal_backends/remote_common.py @ a6d60ed (whole module, 99 LOC).
//!
//! Two upstream subsystems are unported here; both are behind the module's
//! own `try/except Exception` import guard upstream, so their absence is the
//! upstream fail-open path, not a stub:
//! - `terminal_backends.env_passthrough` (registered/config passthrough names
//!   and `resolve_passthrough_value`) — supplied by [`PassthroughSources`].
//! - `agent.secret_scope` (`is_multiplex_active`, `_is_global_env`) — the
//!   multiplex flag is a source field; [`is_global_env`] is the port of the
//!   static table so its shell-name unset filter still works.
//!
//! The provider/internal secret predicates are imported unconditionally
//! upstream, so they are implemented in full (static blocklist from
//! `terminal_backends.local_env_policy` @ a6d60ed); the dynamic per-profile
//! adapter/config names that live in unported config/plugin crates are an
//! explicit `registered` set on [`PassthroughSources`].
//!
//! `ensure_lazy_dep` depends on the Python `pm` package. Rust has no such
//! package manager: with no [`set_pm_ensure_hook`] installed this returns the
//! upstream `ImportError` path (`pm` unavailable). A hook reproduces
//! `pm.ensure_import` for callers that have one. No fake success is returned.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// `gateway.bridged_env.BRIDGED_ENV_MARKER_PREFIX` @ a6d60ed.
const BRIDGED_ENV_MARKER_PREFIX: &str = "HERMES_BRIDGED_";

/// `terminal_backends.local_env_policy._STATIC_PROVIDER_ENV_BLOCKLIST` +
/// `DEPLOYMENT_STAMP_ENV` @ a6d60ed. Names are matched upper-folded.
/// Newline-separated to keep the data byte-identical to the pinned set.
const PROVIDER_ENV_BLOCKLIST: &str = "\
GATEWAY_STATUS_REPORT_URL
GATEWAY_RELAY_SLEEP_URL
OPENAI_BASE_URL
OPENAI_API_KEY
OPENAI_API_BASE
OPENAI_ORG_ID
OPENAI_ORGANIZATION
OPENROUTER_API_KEY
ANTHROPIC_BASE_URL
ANTHROPIC_API_KEY
ANTHROPIC_TOKEN
LLM_MODEL
GOOGLE_API_KEY
GEMINI_API_KEY
GEMINI_BASE_URL
VERTEX_CREDENTIALS_PATH
GOOGLE_APPLICATION_CREDENTIALS
DEEPSEEK_API_KEY
MISTRAL_API_KEY
GROQ_API_KEY
TOGETHER_API_KEY
PERPLEXITY_API_KEY
COHERE_API_KEY
FIREWORKS_API_KEY
XAI_API_KEY
HELICONE_API_KEY
PARALLEL_API_KEY
FIRECRAWL_API_KEY
FIRECRAWL_API_URL
TELEGRAM_HOME_CHANNEL
TELEGRAM_HOME_CHANNEL_NAME
DISCORD_HOME_CHANNEL
DISCORD_HOME_CHANNEL_NAME
DISCORD_REQUIRE_MENTION
DISCORD_FREE_RESPONSE_CHANNELS
DISCORD_AUTO_THREAD
SLACK_HOME_CHANNEL
SLACK_HOME_CHANNEL_NAME
SLACK_ALLOWED_USERS
WHATSAPP_ENABLED
WHATSAPP_MODE
WHATSAPP_ALLOWED_USERS
SIGNAL_HTTP_URL
SIGNAL_ACCOUNT
SIGNAL_ALLOWED_USERS
SIGNAL_GROUP_ALLOWED_USERS
SIGNAL_HOME_CHANNEL
SIGNAL_HOME_CHANNEL_NAME
SIGNAL_IGNORE_STORIES
EMAIL_ADDRESS
EMAIL_PASSWORD
EMAIL_IMAP_HOST
EMAIL_SMTP_HOST
EMAIL_HOME_ADDRESS
EMAIL_HOME_ADDRESS_NAME
HERMES_DASHBOARD_SESSION_TOKEN
HERMES_TUI_SIDECAR_URL
HERMES_TUI_GATEWAY_URL
OSC7577_TOKEN
GATEWAY_ALLOWED_USERS
GH_TOKEN
GITHUB_APP_ID
GITHUB_APP_PRIVATE_KEY_PATH
GITHUB_APP_INSTALLATION_ID
MODAL_TOKEN_ID
MODAL_TOKEN_SECRET
DAYTONA_API_KEY
GATEWAY_RELAY_ID
GATEWAY_RELAY_SECRET
GATEWAY_RELAY_DELIVERY_KEY
VERCEL_OIDC_TOKEN
VERCEL_TOKEN
VERCEL_PROJECT_ID
VERCEL_TEAM_ID
NOUS_API_KEY
QWEN_API_KEY
HERMES_ANON_API_SECRET
HERMES_DASHBOARD_BASIC_AUTH_PASSWORD
HERMES_DASHBOARD_BASIC_AUTH_SECRET
HERMES_DASHBOARD_DRAIN_SECRET
HERMES_DASHBOARD_OIDC_CLIENT_SECRET
HERMES_MEET_REALTIME_KEY
BRV_API_KEY
RETAINDB_API_KEY
RETAINDB_BASE_URL";

/// `agent.secret_scope._GLOBAL_ENV_EXACT` / `_GLOBAL_ENV_PREFIXES` /
/// launch-only keys @ a6d60ed.
const GLOBAL_ENV_EXACT: &str = "\
HERMES_HOME
HERMES_PROFILE
HERMES_GATEWAY_LOCK_DIR
HERMES_MAX_ITERATIONS
HERMES_API_TIMEOUT
HERMES_REDACT_SECRETS
HERMES_NOUS_TIMEOUT_SECONDS
_HERMES_GATEWAY
HERMES_MANAGED_DIR
PATH
HOME
USER
LANG
LC_ALL
TZ
PWD
SHELL
TMPDIR
VIRTUAL_ENV
PYTHONPATH
SSL_CERT_FILE
HERMES_KANBAN_DB
HERMES_KANBAN_WORKSPACES_ROOT
HERMES_KANBAN_BOARD
API_SERVER_ENABLED
API_SERVER_HOST
API_SERVER_PORT
API_SERVER_CORS_ORIGINS
GATEWAY_RELAY_URL
GATEWAY_RELAY_ENDPOINT
GATEWAY_RELAY_ALLOW_DIRECT_PLATFORMS
GATEWAY_RELAY_PLATFORMS
GATEWAY_RELAY_BOT_IDS
GATEWAY_RELAY_ROUTE_KEYS
GATEWAY_RELAY_INSTANCE_ID
GATEWAY_RELAY_WAKE_URL
GATEWAY_RELAY_DISPLAY_NAME";
const GLOBAL_ENV_PREFIXES: &str = "\
HERMES_KANBAN_
HERMES_TELEGRAM_
TERMINAL_";
const LAUNCH_ONLY_ENV_KEYS: &str = "\
HERMES_MANAGED_DIR
HERMES_HOME
GATEWAY_STATUS_REPORT_URL
HERMES_INSTALL_STATE_DIR";

/// `load_hermes_env_vars`: `~/.hermes/.env` values, or `{}` — a broken
/// `.env` must not fail command execution. Reads the active Hermes home via
/// `hermes_constants::get_env_path` (profile-aware, like upstream).
pub fn load_hermes_env_vars() -> BTreeMap<String, String> {
    match std::fs::read(hermes_constants::get_env_path()) {
        Ok(raw) => parse_dotenv_bytes(&raw),
        Err(_) => BTreeMap::new(),
    }
}

/// BOM-stripped UTF-8 with latin-1 fallback, like
/// `agent.secret_scope._decode_env_bytes` @ a6d60ed.
fn decode_env_bytes(raw: &[u8]) -> String {
    let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
    match std::str::from_utf8(raw) {
        Ok(text) => text.to_string(),
        Err(_) => raw.iter().map(|&b| char::from(b)).collect(),
    }
}

/// The dotenv subset Hermes writes itself: `export`, `#` comments, bare,
/// single-quoted and double-quoted (including multi-line) values, with
/// `\"` / `\\` unescaped in double quotes. `${VAR}` stays literal — profile
/// scope resolution is a separate seam. Mirrors `parse_dotenv_text` +
/// `_parse_env_value` @ a6d60ed.
fn parse_dotenv_bytes(raw: &[u8]) -> BTreeMap<String, String> {
    let text = decode_env_bytes(raw);
    let mut env = BTreeMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("export")
            .filter(|rest| rest.starts_with(char::is_whitespace))
        {
            line = rest.trim_start();
        }
        let Some((name, raw_value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let value = raw_value.trim_start();
        if let Some(quote) = value.chars().next().filter(|c| *c == '\'' || *c == '"') {
            let mut body = value[quote.len_utf8()..].to_string();
            loop {
                if let Some(end) = closing_quote(&body, quote) {
                    let mut parsed = body[..end].to_string();
                    if quote == '"' {
                        parsed = unescape_double_quoted(&parsed);
                    }
                    env.insert(name.to_string(), parsed);
                    break;
                }
                body.push('\n');
                match lines.next() {
                    Some(next) => body.push_str(next),
                    None => {
                        // Unterminated quote: Python's tokenizer drops the
                        // assignment; keep the file from failing execution.
                        break;
                    }
                }
            }
            continue;
        }
        let bare = value.split_once(" #").map_or(value, |(before, _)| before);
        env.insert(name.to_string(), bare.trim_end().to_string());
    }
    env
}

/// Index of the closing quote, skipping `\"` / `\\` inside double quotes.
fn closing_quote(value: &str, quote: char) -> Option<usize> {
    let bytes = value.as_bytes();
    let quote_byte = quote as u8;
    let mut index = 0;
    while index < bytes.len() {
        if quote == '"'
            && bytes[index] == b'\\'
            && matches!(bytes.get(index + 1), Some(b'"' | b'\\'))
        {
            index += 2;
            continue;
        }
        if bytes[index] == quote_byte {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn unescape_double_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' && matches!(chars.clone().next(), Some('"' | '\\')) {
            out.push(chars.next().expect("peeked escape char"));
        } else {
            out.push(ch);
        }
    }
    out
}

/// `terminal_backends.local_env_policy._is_hermes_internal_secret` @ a6d60ed.
pub fn is_hermes_internal_secret(key: &str) -> bool {
    let upper = key.to_uppercase();
    if upper.starts_with(BRIDGED_ENV_MARKER_PREFIX) {
        return true;
    }
    if upper.starts_with("AUXILIARY_")
        && (upper.ends_with("_API_KEY") || upper.ends_with("_BASE_URL"))
    {
        return true;
    }
    if upper == "HERMES_MODEL_API_KEY"
        || upper == "HERMES_DELEGATION_API_KEY"
        || ((upper.starts_with("HERMES_CUSTOM_") || upper.starts_with("HERMES_PROVIDER_"))
            && upper.ends_with("_API_KEY"))
    {
        return true;
    }
    upper.starts_with("GATEWAY_RELAY_")
        && (upper.ends_with("_SECRET") || upper.ends_with("_KEY") || upper.ends_with("_TOKEN"))
}

/// `terminal_backends.local_env_policy._is_provider_env_blocklisted` @
/// a6d60ed. `registered` is the upper-folded dynamic deny set (adapter
/// manifests and config credential pointers); `None` uses the static list
/// alone, the path upstream takes when its config/plugin imports fail.
pub fn is_provider_env_blocklisted(name: &str, registered: Option<&BTreeSet<String>>) -> bool {
    let upper = name.to_uppercase();
    if PROVIDER_ENV_BLOCKLIST
        .lines()
        .any(|name| name == upper.as_str())
    {
        return true;
    }
    registered.is_some_and(|names| names.contains(&upper))
}

/// `terminal_backends.environment_session_env._SHELL_ENV_NAME_RE.fullmatch`
/// @ a6d60ed: `^[A-Za-z_][A-Za-z0-9_]*$`.
fn is_shell_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `agent.secret_scope._is_global_env` @ a6d60ed.
pub fn is_global_env(name: &str) -> bool {
    GLOBAL_ENV_EXACT.lines().any(|entry| entry == name)
        || GLOBAL_ENV_PREFIXES
            .lines()
            .any(|prefix| name.starts_with(prefix))
        || LAUNCH_ONLY_ENV_KEYS
            .lines()
            .any(|key| key.eq_ignore_ascii_case(name))
}

/// `env_passthrough.resolve_passthrough_value` (name, fallback) -> value.
pub type ResolveValueHook = dyn Fn(&str, Option<&str>) -> Option<String> + Send + Sync;

/// Upstream's unported `env_passthrough` / `agent.secret_scope` reads,
/// supplied by the caller. Defaults mirror upstream's `except Exception`
/// import path: no implicit passthrough, no multiplex, no scope resolver.
pub struct PassthroughSources {
    /// `get_all_passthrough()` (skill/config registered names).
    pub passthrough_keys: BTreeSet<String>,
    /// `is_multiplex_active()`.
    pub multiplex_active: bool,
    /// Upper-folded adapter-secret / config-declared credential names.
    pub registered_secrets: BTreeSet<String>,
    /// `agent.secret_scope._is_global_env`.
    pub is_global_env: fn(&str) -> bool,
    /// `env_passthrough.resolve_passthrough_value` (name, fallback) -> value.
    pub resolve_value: Option<Arc<ResolveValueHook>>,
}

impl Default for PassthroughSources {
    fn default() -> Self {
        Self {
            passthrough_keys: BTreeSet::new(),
            multiplex_active: false,
            registered_secrets: BTreeSet::new(),
            is_global_env,
            resolve_value: None,
        }
    }
}

/// Values to forward into a remote shell plus the scoped names that must be
/// unset there. Explicit forward entries are an operator opt-in that bypass
/// the internal-secret and provider blocklist filters; implicit ones do not.
/// Returns `(exec_env, unset_names)` sorted like upstream's `sorted()` loop.
pub fn resolve_passthrough_env(
    explicit_forward: &[String],
    sources: &PassthroughSources,
    hermes_env_loader: &dyn Fn() -> BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeSet<String>) {
    let mut forward_keys: BTreeSet<String> = explicit_forward.iter().cloned().collect();
    for key in &sources.passthrough_keys {
        if !is_hermes_internal_secret(key)
            && !is_provider_env_blocklisted(key, Some(&sources.registered_secrets))
        {
            forward_keys.insert(key.clone());
        }
    }

    let hermes_env = if forward_keys.is_empty() {
        BTreeMap::new()
    } else {
        hermes_env_loader()
    };

    let mut exec_env = BTreeMap::new();
    let mut unset_names = BTreeSet::new();
    for key in forward_keys {
        // Python `os.getenv(key) or hermes_env.get(key)`: empty process-env
        // values fall through to the profile .env, but an empty .env value is
        // still a present value.
        let mut value = std::env::var(&key)
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| hermes_env.get(&key).cloned());
        if let Some(resolve) = &sources.resolve_value {
            value = resolve(&key, value.as_deref());
        }
        match value {
            Some(value) => {
                exec_env.insert(key, value);
            }
            None if sources.multiplex_active
                && !(sources.is_global_env)(&key)
                && is_shell_env_name(&key) =>
            {
                unset_names.insert(key);
            }
            None => {}
        }
    }
    (exec_env, unset_names)
}

/// POSIX shell quoting, matching `shlex.quote` @ a6d60ed: safe characters
/// pass through; everything else is single-quoted with embedded `'` written
/// as `'"'"'`.
pub fn shlex_quote(value: &str) -> String {
    const SAFE: &str = "@%+=:,./-";
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || SAFE.contains(c))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// Prefix `cmd_string` with `unset` of the profile-scoped names the remote
/// shell must not see.
pub fn prepend_unset<'a>(cmd_string: &str, names: impl IntoIterator<Item = &'a str>) -> String {
    let mut names: Vec<&str> = names.into_iter().collect();
    names.sort_unstable();
    if names.is_empty() {
        return cmd_string.to_string();
    }
    let quoted: Vec<String> = names.into_iter().map(shlex_quote).collect();
    format!(
        "unset {} 2>/dev/null || true\n{cmd_string}",
        quoted.join(" ")
    )
}

/// Env for the docker/ssh CLIENT subprocess: forwarded values travel here
/// (owner-readable `/proc/*/environ`) while argv carries names only. `None`
/// means inherit when nothing to add.
pub fn client_env_with(values: &BTreeMap<String, String>) -> Option<BTreeMap<String, String>> {
    if values.is_empty() {
        return None;
    }
    let mut env: BTreeMap<String, String> = std::env::vars().collect();
    for (name, value) in values {
        env.insert(name.clone(), value.clone());
    }
    Some(env)
}

/// Captured stdout/stderr of [`run_capture`], decoded utf-8/replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOutput {
    pub stdout: String,
    pub stderr: String,
    /// Python `CompletedProcess.returncode`; `None` when the child died from
    /// a signal (Rust `ExitStatus::code()` has no value in that case).
    pub returncode: Option<i32>,
}

/// Failures from [`run_capture`]. Messages never carry env values.
#[derive(Debug)]
pub enum RunCaptureError {
    EmptyCommand,
    Io(std::io::Error),
    Timeout,
    /// `check=true` and a non-zero exit; carries the exit code only.
    NonZeroExit(i32),
}

impl std::fmt::Display for RunCaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyCommand => write!(f, "run_capture: empty command"),
            Self::Io(err) => write!(f, "run_capture: {err}"),
            Self::Timeout => write!(f, "run_capture: timeout"),
            Self::NonZeroExit(code) => write!(f, "run_capture: exit status {code}"),
        }
    }
}

impl std::error::Error for RunCaptureError {}

fn wait_bounded(child: &mut Child, timeout: Duration) -> Result<ExitStatus, RunCaptureError> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(RunCaptureError::Io)? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunCaptureError::Timeout);
        }
        thread::sleep(Duration::from_millis(1));
    }
}

/// `subprocess.run` with the backend-standard capture settings: text mode
/// with utf-8/replace decoding, stdin closed (DEVNULL) so a CLI that
/// unexpectedly prompts cannot hang, and a hard timeout. Output goes to
/// inherit-able temp files (not pipes) so a grandchild holding a descriptor
/// cannot block the bounded wait.
pub fn run_capture(
    cmd: &[String],
    timeout: Duration,
    check: bool,
    env: Option<&BTreeMap<String, String>>,
) -> Result<CaptureOutput, RunCaptureError> {
    let (program, args) = cmd.split_first().ok_or(RunCaptureError::EmptyCommand)?;
    let mut stdout_file = tempfile::tempfile().map_err(RunCaptureError::Io)?;
    let mut stderr_file = tempfile::tempfile().map_err(RunCaptureError::Io)?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            stdout_file.try_clone().map_err(RunCaptureError::Io)?,
        ))
        .stderr(Stdio::from(
            stderr_file.try_clone().map_err(RunCaptureError::Io)?,
        ));
    if let Some(env) = env {
        command.env_clear();
        for (name, value) in env {
            command.env(name, value);
        }
    }
    let mut child = command.spawn().map_err(RunCaptureError::Io)?;
    let status = wait_bounded(&mut child, timeout)?;
    if check && !status.success() {
        return Err(RunCaptureError::NonZeroExit(status.code().unwrap_or(-1)));
    }

    stdout_file
        .seek(SeekFrom::Start(0))
        .map_err(RunCaptureError::Io)?;
    stderr_file
        .seek(SeekFrom::Start(0))
        .map_err(RunCaptureError::Io)?;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    stdout_file
        .read_to_end(&mut stdout)
        .map_err(RunCaptureError::Io)?;
    stderr_file
        .read_to_end(&mut stderr)
        .map_err(RunCaptureError::Io)?;
    Ok(CaptureOutput {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        returncode: status.code(),
    })
}

/// `bash [-l] -c <cmd>` argv tail used by every spawn-per-call backend.
pub fn bash_argv(cmd_string: &str, login: bool) -> Vec<String> {
    let mut argv = vec!["bash".to_string()];
    if login {
        argv.push("-l".to_string());
    }
    argv.push("-c".to_string());
    argv.push(cmd_string.to_string());
    argv
}

/// Result of `pm.ensure_import` (mirrors the exception it raises).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnsureLazyDepError {
    /// Upstream `ImportError` carrying `str(e)`.
    ImportError(String),
}

impl std::fmt::Display for EnsureLazyDepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ImportError(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for EnsureLazyDepError {}

/// The `pm.ensure_import(extra)` hook (`pm` is not ported to Rust).
pub type PmEnsureHook = dyn Fn(&str) -> Result<(), String> + Send + Sync;

static PM_ENSURE_HOOK: OnceLock<Mutex<Option<Arc<PmEnsureHook>>>> = OnceLock::new();

/// Install or clear the `pm.ensure_import` hook (test/provider seam).
pub fn set_pm_ensure_hook(hook: Option<Arc<PmEnsureHook>>) {
    let cell = PM_ENSURE_HOOK.get_or_init(|| Mutex::new(None));
    *cell.lock().expect("pm hook lock poisoned") = hook;
}

/// Lazy-install an optional SDK's pm extra (idempotent when the hook says
/// so). Without a hook, `pm` is unavailable and the upstream `ImportError`
/// path is returned; no success is reported without a real ensure call.
pub fn ensure_lazy_dep(extra: &str) -> Result<(), EnsureLazyDepError> {
    let hook = PM_ENSURE_HOOK
        .get()
        .and_then(|cell| cell.lock().ok())
        .and_then(|guard| guard.clone());
    match hook {
        Some(hook) => hook(extra).map_err(EnsureLazyDepError::ImportError),
        None => Err(EnsureLazyDepError::ImportError(
            "No module named 'pm'".to_string(),
        )),
    }
}
