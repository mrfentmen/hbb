//! User OAuth helper for the Google Chat gateway adapter.
//!
//! PARITY: `plugins/platforms/google_chat/oauth.py` @ `a6d60ed` (whole module).
//! Paths, email keying, private JSON persistence, PKCE-session plumbing,
//! callback parsing, pinned dependency probes and the `/setup-files` CLI shape
//! are ported with real filesystem/JSON behavior.
//!
//! Divergence: token exchange, refresh, Google API client construction and
//! `pm.sync_venv` installs need the Python Google client libraries and the PM
//! installer; they are intentionally not recreated here. `home` is passed by
//! the caller instead of reading `HERMES_HOME` behind the module's back.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

/// Least privilege for both `media.upload` and `messages.create`.
pub const SCOPES: &[&str] = &["https://www.googleapis.com/auth/chat.messages.create"];
/// Google deprecated `oob`; the localhost redirect is expected to fail and the
/// user pastes the code from the failed browser URL back into chat.
pub const REDIRECT_URI: &str = "http://localhost:1";
/// Exact pins from the upstream extras; stale pins trigger a repair.
pub const REQUIRED_PACKAGES: &[&str] = &[
    "google-cloud-pubsub==2.39.0",
    "google-api-python-client==2.201.0",
    "google-auth==2.62.0",
    "google-auth-oauthlib==1.5.0",
    "google-auth-httplib2==0.4.4",
    "httplib2==0.32.0",
    "pyasn1==0.6.5",
];
/// Upstream `_DEPENDENCY_EXTRAS`.
pub const DEPENDENCY_EXTRAS: &[&str] = &["google", "google-chat"];

static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum OAuthError {
    #[error("file not found: {0}")]
    FileNotFound(PathBuf),
    #[error("invalid JSON at {0}")]
    InvalidJson(PathBuf),
    #[error("not a Google OAuth client secret file: missing 'installed' or 'web' key")]
    NotClientSecret,
    #[error("no 'code' parameter found in URL")]
    NoCode,
    #[error("pending OAuth session not found: {0}")]
    PendingMissing(PathBuf),
    #[error("pending OAuth session is missing PKCE data")]
    MissingPkce,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Upstream `_sanitize_email`: lowercase, collapse unsafe runs to `_`, keep the
/// result readable under `google_chat_user_tokens/`.
pub fn sanitize_email(email: &str) -> String {
    let mut out = String::with_capacity(email.len());
    let mut in_run = false;
    for c in email.to_lowercase().chars() {
        if matches!(c, 'a'..='z' | '0'..='9' | '.' | '_' | '@' | '-') {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('_');
            in_run = true;
        }
    }
    if out.is_empty() {
        "_unknown_".to_string()
    } else {
        out
    }
}

/// `HERMES_HOME`-relative token file: per-user under the tokens dir, else legacy.
pub fn token_rel(email: Option<&str>) -> String {
    match email.filter(|e| !e.is_empty()) {
        Some(email) => format!("google_chat_user_tokens/{}.json", sanitize_email(email)),
        None => "google_chat_user_token.json".to_string(),
    }
}

pub fn user_tokens_dir(home: &Path) -> PathBuf {
    home.join("google_chat_user_tokens")
}

pub fn token_path(home: &Path, email: Option<&str>) -> PathBuf {
    home.join(token_rel(email))
}

pub fn client_secret_path(home: &Path) -> PathBuf {
    home.join("google_chat_user_client_secret.json")
}

pub fn pending_auth_path(home: &Path, email: Option<&str>) -> PathBuf {
    match email.filter(|e| !e.is_empty()) {
        Some(email) => home
            .join("google_chat_user_oauth_pending")
            .join(format!("{}.json", sanitize_email(email))),
        None => home.join("google_chat_user_oauth_pending.json"),
    }
}

/// Upstream `_normalize_authorized_user_payload`: google-auth expects the type.
pub fn normalize_authorized_user_payload(mut payload: Value) -> Value {
    let missing_type = payload
        .get("type")
        .map(|v| v.as_str() == Some("") || v.is_null())
        .unwrap_or(true);
    if missing_type {
        if let Some(object) = payload.as_object_mut() {
            object.insert("type".to_string(), Value::String("authorized_user".to_string()));
        }
    }
    payload
}

#[cfg(unix)]
fn set_dir_private(path: &Path) {
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn set_dir_private(_path: &Path) {}

#[cfg(unix)]
fn open_private(path: &Path) -> std::io::Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> std::io::Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

fn write_private_file(path: &Path, content: &str) -> Result<(), OAuthError> {
    let mut file = open_private(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

/// Upstream `_write_private_json`: private parent, private temp, atomic rename.
/// No `*.tmp.*` file remains after a successful write.
pub fn write_private_json(path: &Path, data: &Value) -> Result<(), OAuthError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        set_dir_private(parent);
    }
    let stem = path
        .file_stem()
        .unwrap_or(std::ffi::OsStr::new(""))
        .to_string_lossy();
    let temp = path.with_file_name(format!(
        "{}.tmp.{}",
        stem,
        TMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let content = serde_json::to_string_pretty(data)
        .map_err(|_| OAuthError::InvalidJson(path.to_path_buf()))?;
    let written = write_private_file(&temp, &content);
    if written.is_ok() {
        fs::rename(&temp, path)?;
    } else {
        let _ = fs::remove_file(&temp);
    }
    written
}

fn expand_user(path: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("~") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(rest);
        }
    }
    path.to_path_buf()
}

/// Upstream `store_client_secret`: validate a Google client-secret file and copy
/// it into `HERMES_HOME` with private permissions.
pub fn store_client_secret(home: &Path, path: &Path) -> Result<PathBuf, OAuthError> {
    let source = expand_user(path);
    let resolved = fs::canonicalize(&source)
        .map_err(|_| OAuthError::FileNotFound(source.to_path_buf()))?;
    let text = fs::read_to_string(&resolved)
        .map_err(|_| OAuthError::InvalidJson(resolved.to_path_buf()))?;
    let payload: Value =
        serde_json::from_str(&text).map_err(|_| OAuthError::InvalidJson(resolved.to_path_buf()))?;
    if payload.get("installed").is_none() && payload.get("web").is_none() {
        return Err(OAuthError::NotClientSecret);
    }
    let target = client_secret_path(home);
    write_private_json(&target, &payload)?;
    Ok(target)
}

/// Upstream `list_authorized_emails`: sanitized stems of per-user token files;
/// the legacy single-user token has no known owner and is excluded.
pub fn list_authorized_emails(home: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(user_tokens_dir(home)) else {
        return Vec::new();
    };
    let mut emails = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            emails.push(stem.to_string());
        }
    }
    emails.sort();
    emails
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(value) => {
                        out.push(value);
                        i += 3;
                    }
                    None => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decoded query parameters of a pasted failed-redirect URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallbackParams {
    pairs: Vec<(String, String)>,
}

impl CallbackParams {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(name, _)| name.as_str() == key)
            .map(|(_, value)| value.as_str())
    }
}

/// Upstream `_callback_params`: `None` for a raw auth code, decoded query for a URL.
pub fn callback_params(code_or_url: &str) -> Option<CallbackParams> {
    if !code_or_url.starts_with("http") {
        return None;
    }
    let after_scheme = code_or_url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(code_or_url);
    let without_fragment = after_scheme.split('#').next().unwrap_or("");
    let query = without_fragment
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or("");
    let mut pairs = Vec::new();
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        pairs.push((percent_decode(key), percent_decode(value)));
    }
    Some(CallbackParams { pairs })
}

/// Upstream `_extract_code_and_state`: raw code or the full pasted redirect URL.
pub fn extract_code_and_state(
    code_or_url: &str,
) -> Result<(String, Option<String>), OAuthError> {
    let Some(params) = callback_params(code_or_url) else {
        return Ok((code_or_url.to_string(), None));
    };
    let code = params.get("code").ok_or(OAuthError::NoCode)?.to_string();
    let state = params.get("state").map(str::to_string);
    Ok((code, state))
}

/// Upstream `_load_pending_auth` payload shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingAuth {
    pub state: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub email: String,
}

pub fn save_pending_auth(
    home: &Path,
    state: &str,
    code_verifier: &str,
    email: Option<&str>,
) -> Result<PathBuf, OAuthError> {
    let email = email.filter(|e| !e.is_empty());
    let path = pending_auth_path(home, email);
    let payload = PendingAuth {
        state: state.to_string(),
        code_verifier: code_verifier.to_string(),
        redirect_uri: REDIRECT_URI.to_string(),
        email: email.unwrap_or("").to_string(),
    };
    write_private_json(&path, &serde_json::to_value(payload).unwrap())?;
    Ok(path)
}

pub fn load_pending_auth(home: &Path, email: Option<&str>) -> Result<PendingAuth, OAuthError> {
    let path = pending_auth_path(home, email);
    if !path.exists() {
        return Err(OAuthError::PendingMissing(path));
    }
    let text = fs::read_to_string(&path).map_err(|_| OAuthError::InvalidJson(path.clone()))?;
    let pending: PendingAuth =
        serde_json::from_str(&text).map_err(|_| OAuthError::InvalidJson(path))?;
    if pending.state.is_empty() || pending.code_verifier.is_empty() {
        return Err(OAuthError::MissingPkce);
    }
    Ok(pending)
}

/// Upstream `_missing_required_packages`: exact `==` pins, no network or install.
pub fn missing_required_packages(
    version_of: impl Fn(&str) -> Option<String>,
) -> Vec<&'static str> {
    REQUIRED_PACKAGES
        .iter()
        .copied()
        .filter(|spec| {
            let (name, expected) = spec.split_once("==").unwrap_or((*spec, ""));
            version_of(name).as_deref() != Some(expected)
        })
        .collect()
}

/// The mutually exclusive command group behind `/setup-files`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    Check,
    ClientSecret(PathBuf),
    AuthUrl,
    AuthCode(String),
    Revoke,
    InstallDeps,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub command: CliCommand,
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CliError {
    #[error("one command is required")]
    NoCommand,
    #[error("commands are mutually exclusive")]
    MultipleCommands,
    #[error("{0} requires a value")]
    MissingValue(&'static str),
    #[error("unknown argument: {0}")]
    UnknownArgument(String),
}

fn set_command(slot: &mut Option<CliCommand>, command: CliCommand) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(CliError::MultipleCommands);
    }
    *slot = Some(command);
    Ok(())
}

/// Upstream `main`'s argparse surface, without the Python-only side effects.
pub fn parse_args(args: &[String]) -> Result<CliArgs, CliError> {
    let mut command = None;
    let mut email = None;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--check" => set_command(&mut command, CliCommand::Check)?,
            "--auth-url" => set_command(&mut command, CliCommand::AuthUrl)?,
            "--revoke" => set_command(&mut command, CliCommand::Revoke)?,
            "--install-deps" => set_command(&mut command, CliCommand::InstallDeps)?,
            "--client-secret" => {
                let value = args
                    .get(i + 1)
                    .ok_or(CliError::MissingValue("--client-secret"))?;
                set_command(&mut command, CliCommand::ClientSecret(PathBuf::from(value)))?;
                i += 1;
            }
            "--auth-code" => {
                let value = args
                    .get(i + 1)
                    .ok_or(CliError::MissingValue("--auth-code"))?;
                set_command(&mut command, CliCommand::AuthCode(value.clone()))?;
                i += 1;
            }
            "--email" => {
                email = Some(
                    args.get(i + 1)
                        .ok_or(CliError::MissingValue("--email"))?
                        .clone(),
                );
                i += 1;
            }
            other => return Err(CliError::UnknownArgument(other.to_string())),
        }
        i += 1;
    }
    Ok(CliArgs {
        command: command.ok_or(CliError::NoCommand)?,
        email,
    })
}
