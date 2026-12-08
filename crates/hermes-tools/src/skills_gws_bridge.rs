//! Google Workspace `gws` bridge, ported from
//! `skills/productivity/google-workspace/scripts/gws_bridge.py` @ a6d60ed (117 LOC).
//!
//! The bridge refreshes the Hermes OAuth token when expired, then execs `gws`
//! with `GOOGLE_WORKSPACE_CLI_TOKEN` in the environment.
//!
//! Module name: `skills_gws_bridge` (checked: no `skills_gws_*` or
//! `skills_google_workspace_*` module exists in `crates/hermes-tools/src/`
//! on `origin/main`; `skill.rs` / `skill_provenance.rs` are the only
//! skill-adjacent modules, so this name cannot collide and does not
//! duplicate them — it owns only the bridge, not skill loading).
//! Home resolution reuses `hermes_constants::home::get_hermes_home` (the
//! Rust counterpart of `_hermes_home.get_hermes_home`); the atomic
//! owner-only write reuses `hermes_utils::atomic::atomic_json_write`
//! (the counterpart of `_secure_storage.write_private_json`).
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream calls `sys.exit(1)` after printing to stderr; here every
//!   failure is a typed [`GwsBridgeError`] whose `Display` carries the same
//!   `ERROR: ...` first line. The two-line hint (`Please re-authenticate…` /
//!   `Re-run setup.py…`) is a constant the caller prints, not part of the
//!   `Display`, so errors stay single-line and log-safe.
//! - Upstream `get_valid_token` raises `KeyError` when a valid JSON file has
//!   no `token` key; here that is `MissingAccessToken`.
//! - Upstream `refresh_token` raises `KeyError` when the refresh reply has
//!   no `access_token` / `expires_in`; here that is `BadRefreshReply`.
//! - Upstream `datetime.fromisoformat` raises on an unparsable `expiry`;
//!   here an unparsable expiry is treated as expired (fail-safe refresh).
//! - Upstream writes the refreshed file with `json.dump(indent=2)`; the port
//!   writes indent 2 plus a trailing newline via `atomic_json_write`.
//! - Secrets (`client_secret`, `refresh_token`, access tokens, response
//!   bodies that may echo them) never appear in `Display`, `Debug` is
//!   derived only from redacted fields, and no token value is logged.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, FixedOffset, Utc};
use serde_json::Value;

/// Environment variable the bridge injects for the `gws` child.
pub const GOOGLE_WORKSPACE_CLI_TOKEN_ENV: &str = "GOOGLE_WORKSPACE_CLI_TOKEN";

/// Child binary execed by the bridge (argv, never a shell string).
pub const GWS_BINARY: &str = "gws";

/// Token file name under `HERMES_HOME`.
pub const GOOGLE_TOKEN_FILE: &str = "google_token.json";

/// Refresh HTTP timeout (upstream `urlopen(..., timeout=15)`).
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(15);

/// Required refresh fields (upstream `required_keys`).
pub const REQUIRED_REFRESH_FIELDS: &[&str] =
    &["client_id", "client_secret", "refresh_token", "token_uri"];

/// Usage line (upstream `main` when `len(sys.argv) < 2`).
pub const USAGE: &str = "Usage: gws_bridge.py <gws args...>";

/// First stderr line when no token file exists.
pub const NO_TOKEN_MESSAGE: &str =
    "ERROR: No Google token found. Run setup.py --auth-url first.";

/// Second stderr line when refresh fields are missing.
pub const REAUTH_HINT: &str =
    "Please re-authenticate by running the Google Workspace setup script.";

/// Second stderr line when a refresh request fails.
pub const RERUN_SETUP_HINT: &str = "Re-run setup.py to re-authenticate.";

/// Typed bridge failures. No variant carries a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GwsBridgeError {
    /// No arguments were passed to the bridge.
    #[error("Usage: gws_bridge.py <gws args...>")]
    Usage,
    /// No token file at the resolved path.
    #[error("ERROR: No Google token found. Run setup.py --auth-url first.")]
    MissingTokenFile,
    /// Token file is not valid JSON.
    #[error("ERROR: google_token.json is not valid JSON: {detail}")]
    InvalidTokenJson { detail: String },
    /// Refresh needs fields the file does not have. Carries names only.
    #[error("ERROR: google_token.json is missing required fields: {fields}")]
    MissingFields { fields: String },
    /// Valid JSON but no usable access token.
    #[error("ERROR: google_token.json has no access token; re-authenticate and retry.")]
    MissingAccessToken,
    /// Refresh reply decoded but lacked the success shape. Lengths only.
    #[error("ERROR: token refresh reply was not usable (need access_token and expires_in).")]
    BadRefreshReply,
    /// Token endpoint answered with an error status. Body is capped.
    #[error("ERROR: Token refresh failed (HTTP {status}): {body}")]
    RefreshHttp { status: u16, body: String },
    /// Transport failure with the endpoint redacted to its first line.
    #[error("ERROR: Token refresh failed (network): {detail}")]
    RefreshNetwork { detail: String },
    /// Filesystem failure with no path secret (message only).
    #[error("ERROR: token storage failed: {detail}")]
    Storage { detail: String },
    /// Spawning or waiting on `gws` failed.
    #[error("ERROR: failed to run gws: {detail}")]
    GwsSpawn { detail: String },
}

/// Active `HERMES_HOME` joined with the token file name.
///
/// PARITY: `get_token_path` (`get_hermes_home() / "google_token.json"`).
pub fn hermes_token_path() -> PathBuf {
    token_path_for_home(&hermes_constants::home::get_hermes_home())
}

/// Same join against an explicit home (tests, temp dirs).
pub fn token_path_for_home(home: &Path) -> PathBuf {
    home.join(GOOGLE_TOKEN_FILE)
}

/// Copy `payload`, defaulting a missing `type` to `authorized_user`.
///
/// PARITY: `_normalize_authorized_user_payload`. Non-object JSON is
/// returned unchanged (upstream assumes a dict; the bridge only ever
/// handles objects).
pub fn normalize_authorized_user_payload(payload: &Value) -> Value {
    let Value::Object(map) = payload else {
        return payload.clone();
    };
    let mut out = map.clone();
    if out.get("type").and_then(Value::as_str).is_none_or(str::is_empty) {
        out.insert(
            "type".to_string(),
            Value::String("authorized_user".to_string()),
        );
    }
    Value::Object(out)
}

/// Names from [`REQUIRED_REFRESH_FIELDS`] absent (or non-string) in `data`.
pub fn missing_refresh_fields(data: &serde_json::Map<String, Value>) -> Vec<String> {
    REQUIRED_REFRESH_FIELDS
        .iter()
        .filter(|k| data.get(**k).and_then(Value::as_str).is_none_or(str::is_empty))
        .map(|s| s.to_string())
        .collect()
}

/// First stderr line for a missing-fields failure.
pub fn missing_fields_message(missing: &[String]) -> String {
    format!(
        "ERROR: google_token.json is missing required fields: {}",
        missing.join(", ")
    )
}

/// True when `now >= expiry`. Empty expiry means "not expired" (upstream
/// returns the token without refreshing); unparsable expiry means expired
/// (fail-safe refresh; see module divergences).
pub fn is_expiry_reached(expiry: &str, now: DateTime<Utc>) -> bool {
    if expiry.is_empty() {
        return false;
    }
    let Ok(exp) = DateTime::parse_from_rfc3339(expiry) else {
        return true;
    };
    now >= exp.with_timezone(&Utc)
}

/// Expiry stamp for `now + expires_in_secs`, formatted like Python
/// `datetime.isoformat()` (`+00:00`, not `Z`).
pub fn refresh_expiry_isoformat(now: DateTime<Utc>, expires_in_secs: i64) -> String {
    let end = now + chrono::Duration::seconds(expires_in_secs);
    let fixed: DateTime<FixedOffset> =
        end.with_timezone(&FixedOffset::east_opt(0).expect("zero offset"));
    fixed.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, false)
}

/// Form fields for the refresh POST. The refresh token travels in the body
/// with `grant_type=refresh_token` (upstream `urlencode(params)`).
pub fn refresh_form_fields(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Vec<(String, String)> {
    vec![
        ("client_id".to_string(), client_id.to_string()),
        ("client_secret".to_string(), client_secret.to_string()),
        ("refresh_token".to_string(), refresh_token.to_string()),
        ("grant_type".to_string(), "refresh_token".to_string()),
    ]
}

/// Decode a refresh reply body into `(access_token, expires_in_secs)`.
pub fn parse_refresh_response(body: &[u8]) -> Result<(String, i64), GwsBridgeError> {
    let text = String::from_utf8_lossy(body);
    let json: Value = serde_json::from_str(&text).map_err(|_| GwsBridgeError::BadRefreshReply)?;
    let access = json
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(GwsBridgeError::BadRefreshReply)?;
    let expires_in = json
        .get("expires_in")
        .and_then(Value::as_i64)
        .ok_or(GwsBridgeError::BadRefreshReply)?;
    Ok((access.to_string(), expires_in))
}

/// `["gws", ...extra_args]` (upstream `["gws"] + sys.argv[1:]`).
pub fn build_gws_command(extra_args: &[String]) -> Vec<String> {
    let mut cmd = Vec::with_capacity(extra_args.len() + 1);
    cmd.push(GWS_BINARY.to_string());
    cmd.extend(extra_args.iter().cloned());
    cmd
}

/// Read and parse the token file.
pub fn load_token_file(path: &Path) -> Result<Value, GwsBridgeError> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            GwsBridgeError::MissingTokenFile
        } else {
            GwsBridgeError::Storage {
                detail: format!("cannot read token file: {e}"),
            }
        }
    })?;
    serde_json::from_str(&text).map_err(|e| GwsBridgeError::InvalidTokenJson {
        detail: format!("{e}"),
    })
}

/// Extract the access token from decoded token JSON.
pub fn extract_access_token(data: &Value) -> Result<String, GwsBridgeError> {
    data.get("token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or(GwsBridgeError::MissingAccessToken)
}

/// Atomically persist token JSON owner-only (0600), creating the parent dir.
///
/// PARITY: `_secure_storage.write_private_json` (O_EXCL 0600 temp +
/// `os.replace` + fsync). Here `atomic_json_write` provides the
/// temp + fsync + replace with pinned mode.
pub fn write_private_token_json(path: &Path, data: &Value) -> Result<(), GwsBridgeError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| GwsBridgeError::Storage {
            detail: format!("cannot create token dir: {e}"),
        })?;
    }
    hermes_utils::atomic::atomic_json_write(path, data, 2, Some(0o600), false).map_err(|e| {
        GwsBridgeError::Storage {
            detail: format!("cannot write token file: {e}"),
        }
    })
}

/// POST the refresh form to `token_uri` with [`REFRESH_TIMEOUT`].
fn post_refresh_form(
    token_uri: &str,
    form: &[(String, String)],
) -> Result<Vec<u8>, GwsBridgeError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(REFRESH_TIMEOUT)
        .build()
        .map_err(|e| GwsBridgeError::RefreshNetwork {
            detail: redact_network_error(&e.to_string()),
        })?;
    let response = client.post(token_uri).form(form).send().map_err(|e| {
        if let Some(status) = e.status() {
            return GwsBridgeError::RefreshHttp {
                status: status.as_u16(),
                body: String::new(),
            };
        }
        GwsBridgeError::RefreshNetwork {
            detail: redact_network_error(&e.to_string()),
        }
    })?;
    let status = response.status();
    let bytes = response.bytes().map_err(|e| GwsBridgeError::RefreshNetwork {
        detail: redact_network_error(&e.to_string()),
    })?;
    if !status.is_success() {
        let body: String = String::from_utf8_lossy(&bytes)
            .chars()
            .take(2000)
            .collect();
        return Err(GwsBridgeError::RefreshHttp {
            status: status.as_u16(),
            body,
        });
    }
    Ok(bytes.to_vec())
}

/// First line of a transport error, capped, with any echoed URL cut.
fn redact_network_error(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = match first.find("http") {
        Some(i) => first[..i].trim_end(),
        None => first,
    };
    let cut = cut.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

/// Refresh `token_data` in place, persist to `token_file`, return the data.
///
/// Validates [`REQUIRED_REFRESH_FIELDS`], POSTs the form, stores
/// `token` + `expiry`, normalizes `type`, and writes owner-only JSON.
pub fn refresh_token_at(token_file: &Path, token_data: &mut Value) -> Result<(), GwsBridgeError> {
    let Value::Object(map) = token_data else {
        return Err(GwsBridgeError::InvalidTokenJson {
            detail: "token file must hold a JSON object".to_string(),
        });
    };
    let missing = missing_refresh_fields(map);
    if !missing.is_empty() {
        return Err(GwsBridgeError::MissingFields {
            fields: missing.join(", "),
        });
    }
    let client_id = map["client_id"].as_str().unwrap_or_default().to_string();
    let client_secret = map["client_secret"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let refresh_token = map["refresh_token"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let token_uri = map["token_uri"].as_str().unwrap_or_default().to_string();
    let form = refresh_form_fields(&client_id, &client_secret, &refresh_token);
    let body = post_refresh_form(&token_uri, &form)?;
    let (access_token, expires_in) = parse_refresh_response(&body)?;
    map.insert("token".to_string(), Value::String(access_token));
    map.insert(
        "expiry".to_string(),
        Value::String(refresh_expiry_isoformat(Utc::now(), expires_in)),
    );
    let normalized = normalize_authorized_user_payload(&Value::Object(map.clone()));
    *token_data = normalized;
    write_private_token_json(token_file, token_data)
}

/// Return a valid access token, refreshing through `token_file` when the
/// stored `expiry` has passed. Empty `expiry` means "still valid".
pub fn get_valid_token_at(token_file: &Path) -> Result<String, GwsBridgeError> {
    let mut data = load_token_file(token_file)?;
    let expiry = data
        .get("expiry")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !expiry.is_empty() && is_expiry_reached(&expiry, Utc::now()) {
        refresh_token_at(token_file, &mut data)?;
    }
    extract_access_token(&data)
}

/// Return a valid access token from the active `HERMES_HOME`.
pub fn get_valid_token() -> Result<String, GwsBridgeError> {
    get_valid_token_at(&hermes_token_path())
}

/// Exec `gws` with `extra_args` and the token in the environment, returning
/// the child exit code (upstream `sys.exit(result.returncode)`).
pub fn run_gws_passthrough(extra_args: &[String], token: &str) -> Result<i32, GwsBridgeError> {
    if extra_args.is_empty() {
        return Err(GwsBridgeError::Usage);
    }
    let status = std::process::Command::new(GWS_BINARY)
        .args(extra_args)
        .env(GOOGLE_WORKSPACE_CLI_TOKEN_ENV, token)
        .status()
        .map_err(|e| GwsBridgeError::GwsSpawn {
            detail: format!("cannot spawn {GWS_BINARY}: {e}"),
        })?;
    Ok(status.code().unwrap_or(1))
}
