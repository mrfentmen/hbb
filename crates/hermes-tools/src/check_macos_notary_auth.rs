//! Pre-build App Store Connect credential check for macOS notarization.
//!
//! PARITY: scripts/ci/check_macos_notary_auth.py @ a6d60ed (310 LOC, ported 1:1).
//!
//! Runs `xcrun notarytool history` right after writing `apple-api-key.p8` so
//! revoked keys, missing legal agreements (HTTP 401/403), or malformed PEM files
//! fail the macOS build in seconds instead of after building and signing.
//! Transient Apple 5xx / network / timeout blips emit a warning and exit 0 so
//! `Build and package` keeps its full retry path and Gatekeeper verification.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `subprocess.TimeoutExpired` / `OSError` map to
//!   [`RunnerError::Timeout`] / [`RunnerError::Io`] with the same observable
//!   contract (transient, same messages; `FileNotFoundError` kept distinct from
//!   `OSError` like Python's `type(exc).__name__`).
//! - `utf-8-sig` BOM stripping is manual; invalid UTF-8 maps to
//!   `UnicodeDecodeError` like Python.
//! - Base64 `validate=True` is implemented without new deps (strict alphabet
//!   plus padding checks, same rejections).
//! - `{timeout:g}` uses Rust `Display` for `f64`, identical for the timeouts
//!   this check emits.
//! - CLI parsing covers the four upstream flags (`--key`, `--key-id`,
//!   `--issuer`, `--timeout` in space or `=` form) with env defaults
//!   (`APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER`); `--help`
//!   prints usage and returns 0 like argparse.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use regex::Regex;

/// `-----BEGIN PRIVATE KEY-----` envelope head.
pub const PEM_BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
/// `-----END PRIVATE KEY-----` envelope tail.
pub const PEM_END: &str = "-----END PRIVATE KEY-----";
/// AlgorithmIdentifier contents: OID id-ecPublicKey + OID prime256v1.
pub const P256_ALGORITHM: &[u8] = &[
    0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce,
    0x3d, 0x03, 0x01, 0x07,
];
/// Upstream `_DEFAULT_TIMEOUT_SECONDS`.
pub const DEFAULT_TIMEOUT_SECONDS: f64 = 30.0;

static HTTP_STATUS_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)\b(?:HTTP\s+status\s+code|"?statusCode"?)\s*:\s*(?:Optional\()?(\d{3})\b"#)
        .expect("HTTP_STATUS_RE compiles")
});
static TRANSIENT_TRANSPORT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)\b(?:NSURLErrorDomain|kCFStreamErrorDomain|The request timed out|network connection was lost|cannot find host|cannot connect to host|Internet connection appears to be offline)\b"#)
        .expect("TRANSIENT_TRANSPORT_RE compiles")
});
static DETERMINISTIC_LOCAL_AUTH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)(?:\bThe value\b[^\n]*\bis invalid for\s+'--(?:key|key-id|issuer)\b|\bInvalid option:|\b(?:private key|invalid PEM|ASN\.?1|CryptoKit)\b|\bThe file\b[^\n]*couldn['’]t be opened\b|\b(?:Unauthenticated|Invalid credentials|required agreement is missing or has expired|signed the necessary legal agreements)\b)"#)
        .expect("DETERMINISTIC_LOCAL_AUTH_RE compiles")
});

/// Upstream `PreflightStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreflightStatus {
    Ok,
    AuthFailed,
    Transient,
}

impl PreflightStatus {
    /// Upstream enum value (`"ok"` / `"auth_failed"` / `"transient"`).
    pub fn as_str(self) -> &'static str {
        match self {
            PreflightStatus::Ok => "ok",
            PreflightStatus::AuthFailed => "auth_failed",
            PreflightStatus::Transient => "transient",
        }
    }
}

/// Upstream `PreflightResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightResult {
    pub status: PreflightStatus,
    pub message: String,
    pub detail: String,
}

/// Upstream `_der_element`: tag, content start, content end of a
/// definite-length DER element at `pos`; `None` when truncated.
pub fn der_element(der: &[u8], pos: usize) -> Option<(u8, usize, usize)> {
    if pos + 2 > der.len() {
        return None;
    }
    let tag = der[pos];
    let mut length = der[pos + 1] as usize;
    let mut cursor = pos + 2;
    if length & 0x80 != 0 {
        let count = length & 0x7F;
        if count > 8 {
            return None;
        }
        if cursor + count > der.len() {
            return None;
        }
        let mut value: usize = 0;
        for i in 0..count {
            value = (value << 8) | (der[cursor + i] as usize);
        }
        length = value;
        cursor += count;
    }
    if cursor + length > der.len() {
        return None;
    }
    Some((tag, cursor, cursor + length))
}

/// Upstream `_is_p256_pkcs8`: PKCS#8 PrivateKeyInfo for an EC P-256 key
/// (App Store Connect's ES256), filling `der` exactly.
pub fn is_p256_pkcs8(der: &[u8]) -> bool {
    let (tag, pos, end) = match der_element(der, 0) {
        Some(v) => v,
        None => return false,
    };
    if tag != 0x30 || end != der.len() {
        return false;
    }
    let mut fields: Vec<(u8, &[u8])> = Vec::new();
    let mut cursor = pos;
    while cursor < end && fields.len() < 3 {
        match der_element(der, cursor) {
            Some((child, start, next)) => {
                fields.push((child, &der[start..next]));
                cursor = next;
            }
            None => return false,
        }
    }
    if fields.len() != 3 {
        return false;
    }
    if fields[0].0 != 0x02 || fields[1].0 != 0x30 || fields[2].0 != 0x04 {
        return false;
    }
    fields[1].1 == P256_ALGORITHM
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Strict base64 decode mirroring `base64.b64decode(..., validate=True)`.
fn base64_decode_validated(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    if bytes.len() % 4 != 0 {
        return None;
    }
    let pad = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if pad > 2 {
        return None;
    }
    let body_end = bytes.len() - pad;
    for &b in &bytes[..body_end] {
        if b == b'=' || base64_value(b).is_none() {
            return None;
        }
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut i = 0;
    while i < bytes.len() {
        let mut sextets = [0u8; 4];
        let mut pad_in_block = 0;
        for j in 0..4 {
            let b = bytes[i + j];
            if b == b'=' {
                pad_in_block += 1;
            } else if let Some(v) = base64_value(b) {
                sextets[j] = v;
            } else {
                return None;
            }
        }
        if pad_in_block > 0 && i + 4 != bytes.len() {
            return None;
        }
        if pad_in_block > 2 {
            return None;
        }
        let triple = ((sextets[0] as u32) << 18)
            | ((sextets[1] as u32) << 12)
            | ((sextets[2] as u32) << 6)
            | (sextets[3] as u32);
        out.push(((triple >> 16) & 0xFF) as u8);
        if pad_in_block < 2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if pad_in_block < 1 {
            out.push((triple & 0xFF) as u8);
        }
        i += 4;
    }
    Some(out)
}

/// Upstream `validate_p8_pem`: `None` when valid, `Some(error)` otherwise.
pub fn validate_p8_pem(pem_text: &str) -> Option<String> {
    let lines: Vec<String> = pem_text
        .splitlines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return Some("App Store Connect .p8 key file is empty".to_string());
    }
    let begin_count = lines.iter().filter(|l| l.as_str() == PEM_BEGIN).count();
    let end_count = lines.iter().filter(|l| l.as_str() == PEM_END).count();
    if begin_count != 1 || end_count != 1 {
        return Some(format!(
            "App Store Connect .p8 key file must contain exactly one PKCS#8 PEM block ({PEM_BEGIN} / {PEM_END})"
        ));
    }
    let begin_idx = lines.iter().position(|l| l.as_str() == PEM_BEGIN).unwrap_or(0);
    let end_idx = lines.iter().position(|l| l.as_str() == PEM_END).unwrap_or(0);
    if end_idx <= begin_idx + 1 {
        return Some(
            "App Store Connect .p8 key file has an empty or inverted PEM block".to_string(),
        );
    }
    let body_lines = &lines[begin_idx + 1..end_idx];
    if body_lines.iter().any(|l| l.starts_with("-----")) {
        return Some(
            "App Store Connect .p8 key file contains nested PEM markers".to_string(),
        );
    }
    let joined: String = body_lines.concat();
    let der = match base64_decode_validated(&joined) {
        Some(d) => d,
        None => {
            return Some(
                "App Store Connect .p8 key file contains invalid base64 PEM data".to_string(),
            )
        }
    };
    if !is_p256_pkcs8(&der) {
        return Some(
            "App Store Connect .p8 key file does not contain a complete PKCS#8 EC P-256 private key"
                .to_string(),
        );
    }
    None
}

/// Upstream `classify_notarytool_failure`.
pub fn classify_notarytool_failure(output: &str) -> (PreflightStatus, String) {
    if let Some(caps) = HTTP_STATUS_RE.captures(output) {
        let code: u32 = caps
            .get(1)
            .and_then(|m| m.as_str().parse().ok())
            .unwrap_or(0);
        if code == 401 {
            return (
                PreflightStatus::AuthFailed,
                "Apple rejected App Store Connect credentials (HTTP 401 Unauthenticated) — verify the Team API key in release-signing is active and matches APPLE_API_KEY_ID and APPLE_API_ISSUER".to_string(),
            );
        }
        if code == 403 {
            return (
                PreflightStatus::AuthFailed,
                "Apple rejected App Store Connect credentials (HTTP 403 Forbidden) — check the API key role (Developer/App Manager/Admin) and any pending Apple Developer Program legal agreements".to_string(),
            );
        }
        return (
            PreflightStatus::Transient,
            format!(
                "notarytool credential preflight received transient HTTP {code} from Apple; continuing to Build and package"
            ),
        );
    }
    if TRANSIENT_TRANSPORT_RE.is_match(output) {
        return (
            PreflightStatus::Transient,
            "notarytool credential preflight hit a transient Apple network error; continuing to Build and package".to_string(),
        );
    }
    if DETERMINISTIC_LOCAL_AUTH_RE.is_match(output) {
        return (
            PreflightStatus::AuthFailed,
            "notarytool rejected local App Store Connect credentials or key file — verify APPLE_API_KEY_P8, APPLE_API_KEY_ID, and APPLE_API_ISSUER in release-signing".to_string(),
        );
    }
    (
        PreflightStatus::Transient,
        "notarytool credential preflight exited non-zero without a deterministic auth error; continuing to Build and package".to_string(),
    )
}

/// Upstream `_success_message`.
pub fn success_message(stdout: &str) -> String {
    const DEFAULT: &str = "App Store Connect credentials verified via notarytool history.";
    let payload: serde_json::Value = match serde_json::from_str(stdout) {
        Ok(v) => v,
        Err(_) => return DEFAULT.to_string(),
    };
    match payload.get("history") {
        Some(serde_json::Value::Array(list)) => format!(
            "App Store Connect credentials verified via notarytool history ({} submissions visible).",
            list.len()
        ),
        _ => DEFAULT.to_string(),
    }
}

/// Completed child process for [`check_notary_auth`] runners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Runner failure modes: timeout maps to `TimeoutExpired`, `Io` carries
/// Python's `type(exc).__name__` (`FileNotFoundError` vs `OSError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerError {
    Timeout,
    Io(String),
}

/// `{timeout:g}` formatting.
pub fn format_timeout(timeout: f64) -> String {
    format!("{timeout}")
}

fn read_p8_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "FileNotFoundError".to_string()
        } else {
            "OSError".to_string()
        }
    })?;
    let stripped = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        &bytes[..]
    };
    String::from_utf8(stripped.to_vec()).map_err(|_| "UnicodeDecodeError".to_string())
}

fn default_runner(argv: &[String], timeout: f64) -> Result<ProcOutput, RunnerError> {
    if argv.is_empty() {
        return Err(RunnerError::Io("OSError".to_string()));
    }
    let mut cmd = Command::new(&argv[0]);
    if argv.len() > 1 {
        cmd.args(&argv[1..]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::NotFound {
                return Err(RunnerError::Io("FileNotFoundError".to_string()));
            }
            return Err(RunnerError::Io("OSError".to_string()));
        }
    };
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code().unwrap_or(-1);
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(mut out) = child.stdout.take() {
                    use std::io::Read as _;
                    let mut buf = Vec::new();
                    let _ = out.read_to_end(&mut buf);
                    stdout = String::from_utf8_lossy(&buf).into_owned();
                }
                if let Some(mut err) = child.stderr.take() {
                    use std::io::Read as _;
                    let mut buf = Vec::new();
                    let _ = err.read_to_end(&mut buf);
                    stderr = String::from_utf8_lossy(&buf).into_owned();
                }
                return Ok(ProcOutput {
                    code,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunnerError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunnerError::Io("OSError".to_string()));
            }
        }
    }
}

/// Upstream `check_notary_auth`.
pub fn check_notary_auth(
    key_path: &str,
    key_id: &str,
    issuer: &str,
    timeout: f64,
    runner: Option<&dyn Fn(&[String], f64) -> Result<ProcOutput, RunnerError>>,
) -> PreflightResult {
    let clean_path = key_path.trim().to_string();
    let clean_key_id = key_id.trim().to_string();
    let clean_issuer = issuer.trim().to_string();
    let mut missing: Vec<&str> = Vec::new();
    if clean_path.is_empty() {
        missing.push("APPLE_API_KEY");
    }
    if clean_key_id.is_empty() {
        missing.push("APPLE_API_KEY_ID");
    }
    if clean_issuer.is_empty() {
        missing.push("APPLE_API_ISSUER");
    }
    if !missing.is_empty() {
        return PreflightResult {
            status: PreflightStatus::AuthFailed,
            message: format!(
                "App Store Connect notarization credential inputs are unset: {}",
                missing.join(", ")
            ),
            detail: String::new(),
        };
    }
    let path = Path::new(&clean_path);
    if !path.is_file() {
        return PreflightResult {
            status: PreflightStatus::AuthFailed,
            message: format!("App Store Connect .p8 key file does not exist: {clean_path}"),
            detail: String::new(),
        };
    }
    let pem_text = match read_p8_file(path) {
        Ok(t) => t,
        Err(kind) => {
            return PreflightResult {
                status: PreflightStatus::AuthFailed,
                message: format!(
                    "App Store Connect .p8 key file could not be read ({kind}): {clean_path}"
                ),
                detail: String::new(),
            }
        }
    };
    if let Some(err) = validate_p8_pem(&pem_text) {
        return PreflightResult {
            status: PreflightStatus::AuthFailed,
            message: err,
            detail: String::new(),
        };
    }
    let argv = vec![
        "xcrun".to_string(),
        "notarytool".to_string(),
        "history".to_string(),
        "--key".to_string(),
        clean_path.clone(),
        "--key-id".to_string(),
        clean_key_id.clone(),
        "--issuer".to_string(),
        clean_issuer.clone(),
        "--output-format".to_string(),
        "json".to_string(),
    ];
    let outcome = match runner {
        Some(f) => f(&argv, timeout),
        None => default_runner(&argv, timeout),
    };
    let proc = match outcome {
        Ok(p) => p,
        Err(RunnerError::Timeout) => {
            return PreflightResult {
                status: PreflightStatus::Transient,
                message: format!(
                    "notarytool credential preflight timed out after {}s; continuing to Build and package",
                    format_timeout(timeout)
                ),
                detail: String::new(),
            }
        }
        Err(RunnerError::Io(kind)) => {
            return PreflightResult {
                status: PreflightStatus::Transient,
                message: format!(
                    "notarytool credential preflight could not invoke xcrun ({kind}); continuing to Build and package"
                ),
                detail: String::new(),
            }
        }
    };
    if proc.code == 0 {
        return PreflightResult {
            status: PreflightStatus::Ok,
            message: success_message(&proc.stdout),
            detail: String::new(),
        };
    }
    let mut parts: Vec<&str> = Vec::new();
    if !proc.stderr.trim().is_empty() {
        parts.push(proc.stderr.as_str());
    }
    if !proc.stdout.trim().is_empty() {
        parts.push(proc.stdout.as_str());
    }
    let output = parts.join("\n");
    let (status, message) = classify_notarytool_failure(&output);
    PreflightResult {
        status,
        message,
        detail: format!("xcrun notarytool history exited with status {}", proc.code),
    }
}

/// Parsed CLI flags with env defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct CliArgs {
    pub key: String,
    pub key_id: String,
    pub issuer: String,
    pub timeout: f64,
}

/// Parse the four upstream flags (`--key`, `--key-id`, `--issuer`,
/// `--timeout` in space or `=` form) with env defaults.
pub fn parse_cli_args(
    argv: &[String],
    env: &HashMap<String, String>,
) -> Result<CliArgs, String> {
    let mut key = env.get("APPLE_API_KEY").cloned().unwrap_or_default();
    let mut key_id = env.get("APPLE_API_KEY_ID").cloned().unwrap_or_default();
    let mut issuer = env.get("APPLE_API_ISSUER").cloned().unwrap_or_default();
    let mut timeout = DEFAULT_TIMEOUT_SECONDS;
    let mut i = 0;
    while i < argv.len() {
        let arg = argv[i].as_str();
        if arg == "--key" {
            i += 1;
            if i >= argv.len() {
                return Err("argument --key: expected one argument".to_string());
            }
            key = argv[i].clone();
        } else if let Some(v) = arg.strip_prefix("--key=") {
            key = v.to_string();
        } else if arg == "--key-id" {
            i += 1;
            if i >= argv.len() {
                return Err("argument --key-id: expected one argument".to_string());
            }
            key_id = argv[i].clone();
        } else if let Some(v) = arg.strip_prefix("--key-id=") {
            key_id = v.to_string();
        } else if arg == "--issuer" {
            i += 1;
            if i >= argv.len() {
                return Err("argument --issuer: expected one argument".to_string());
            }
            issuer = argv[i].clone();
        } else if let Some(v) = arg.strip_prefix("--issuer=") {
            issuer = v.to_string();
        } else if arg == "--timeout" {
            i += 1;
            if i >= argv.len() {
                return Err("argument --timeout: expected one argument".to_string());
            }
            timeout = argv[i]
                .parse::<f64>()
                .map_err(|_| format!("argument --timeout: invalid float value: '{}'", argv[i]))?;
        } else if let Some(v) = arg.strip_prefix("--timeout=") {
            timeout = v
                .parse::<f64>()
                .map_err(|_| format!("argument --timeout: invalid float value: '{v}'"))?;
        } else if arg == "-h" || arg == "--help" {
            return Err("__HELP__".to_string());
        } else {
            return Err(format!("unrecognized arguments: {arg}"));
        }
        i += 1;
    }
    Ok(CliArgs {
        key,
        key_id,
        issuer,
        timeout,
    })
}

/// Render a result exactly like upstream `main` prints it.
pub fn render_result(result: &PreflightResult) -> (String, String, i32) {
    match result.status {
        PreflightStatus::Ok => (
            format!("[notary-preflight] {}\n", result.message),
            String::new(),
            0,
        ),
        PreflightStatus::Transient => {
            let mut out = format!("::warning::{}\n", result.message);
            if !result.detail.is_empty() {
                out.push_str(&format!("{}\n", result.detail));
            }
            (out, String::new(), 0)
        }
        PreflightStatus::AuthFailed => {
            let out = format!("::error::{}\n", result.message);
            let err = if result.detail.is_empty() {
                String::new()
            } else {
                format!("{}\n", result.detail)
            };
            (out, err, 1)
        }
    }
}

/// Testable `main`: parse, check, render without touching the real process I/O.
pub fn main_with_args(
    argv: &[String],
    env: &HashMap<String, String>,
    runner: Option<&dyn Fn(&[String], f64) -> Result<ProcOutput, RunnerError>>,
) -> (String, String, i32) {
    let args = match parse_cli_args(argv, env) {
        Ok(a) => a,
        Err(e) if e == "__HELP__" => {
            return (
                "usage: check_macos_notary_auth [--key KEY] [--key-id KEY_ID] [--issuer ISSUER] [--timeout TIMEOUT]\n"
                    .to_string(),
                String::new(),
                0,
            );
        }
        Err(e) => return (String::new(), format!("{e}\n"), 2),
    };
    let result = check_notary_auth(&args.key, &args.key_id, &args.issuer, args.timeout, runner);
    render_result(&result)
}

/// Run the check with the real environment and `xcrun`.
pub fn run() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let env: HashMap<String, String> = std::env::vars().collect();
    let (out, err, code) = main_with_args(&argv, &env, None);
    if !out.is_empty() {
        print!("{out}");
    }
    if !err.is_empty() {
        use std::io::Write as _;
        let _ = write!(std::io::stderr(), "{err}");
    }
    code
}
