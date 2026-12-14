//! Bootstrap pin fragment generator for the standalone installers.
//!
//! PARITY: `scripts/gen-bootstrap-pins.py` @ a6d60ed (210 LOC, ported 1:1).
//!
//! The installers bootstrap uv (and, on Windows, git) BEFORE any checkout
//! exists, so they cannot read `pm/lock.json` at run time. This module
//! derives the same plain-data fragments the script splices between markers
//! in each installer from the SAME authority the pm package manager uses
//! for every managed tool. The drift test (`--check`) fails when the
//! committed bytes disagree with the lock table.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `main()` / argparse stay with the caller: the library owns fragment
//!   generation, validation, and splicing; process args and exit codes do
//!   not belong in `hermes-tools`.
//! - `REPO_ROOT` / `PINS_PATH` globals are caller-supplied paths
//!   ([`load_lock_file`]); the library never touches the filesystem except
//!   inside [`splice_file`] / [`load_lock_file`].
//! - Python `KeyError` on a missing target becomes `Err` carrying
//!   `"<tool> pin for <target>: missing artifact"`; `ValueError` texts are
//!   preserved verbatim.
//! - `_splice` searches `END_MARK` from `BEGIN_MARK` (same marked block);
//!   upstream searches the whole text, which only differs for files that
//!   already hold two fragments.

use std::path::Path;

use serde_json::Value;

/// Start of the generated block the script splices into each installer.
pub const BEGIN_MARK: &str =
    "# --- BEGIN GENERATED: bootstrap pins (scripts/gen-bootstrap-pins.py) ---";
/// End of the generated block the script splices into each installer.
pub const END_MARK: &str = "# --- END GENERATED: bootstrap pins ---";

/// sh installer targets, in upstream emission order.
pub const POSIX_TARGETS: &[&str] = &[
    "linux-x64",
    "linux-arm64",
    "linux-x64-musl",
    "linux-arm64-musl",
    "darwin-x64",
    "darwin-arm64",
];

/// PowerShell installer targets, in upstream emission order.
pub const WINDOWS_TARGETS: &[&str] = &["win32-x64", "win32-arm64"];

/// Content-addressed mirror origin (`pm/artifact-mirror.json` @ a6d60ed).
pub const MIRROR_ORIGIN: &str = "https://hermes-assets.nousresearch.com";
/// Content-addressed key prefix (`pm/artifact-mirror.json` @ a6d60ed).
pub const MIRROR_KEY_PREFIX: &str = "upstream/sha256/";
/// `MIRROR_ORIGIN` + `/` + `MIRROR_KEY_PREFIX` (the `PUBLIC_PREFIX`).
pub const MIRROR_PUBLIC_PREFIX: &str =
    "https://hermes-assets.nousresearch.com/upstream/sha256/";

/// Lowercase hex SHA256 (`re.fullmatch(r"[a-f0-9]{64}", …)`).
fn is_full_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// `pm/artifact_mirror.object_key` — the store key for pinned bytes.
pub fn object_key(sha256: &str) -> Result<String, String> {
    if !is_full_sha256(sha256) {
        return Err("A pinned input requires a full lowercase SHA256".to_string());
    }
    Ok(format!("{MIRROR_KEY_PREFIX}{sha256}"))
}

/// `pm/artifact_mirror.mirror_url` — the public copy of pinned bytes.
pub fn mirror_url(sha256: &str) -> Result<String, String> {
    Ok(format!("{MIRROR_ORIGIN}/{}", object_key(sha256)?))
}

/// Python truthiness for the `missing` gap marker.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            n.as_i64().is_some_and(|i| i != 0)
                || n.as_u64().is_some_and(|u| u != 0)
                || n.as_f64().is_some_and(|f| f != 0.0)
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// `_validate_artifact`: the table entry for `target` must stage `https`
/// bytes with a full SHA256. A declared gap is a generator error, never a
/// skipped target.
pub fn validate_artifact(tool: &str, target: &str, spec: &Value) -> Result<(), String> {
    if let Some(missing) = spec.get("missing") {
        if is_truthy(missing) {
            let detail = match missing {
                Value::String(s) => s.clone(),
                _ => missing.to_string(),
            };
            return Err(format!(
                "{tool} pin for {target}: the table declares a gap ({detail}), so there is nothing to generate"
            ));
        }
    }
    let url = spec.get("url").and_then(Value::as_str).unwrap_or("");
    if !url.starts_with("https://") {
        return Err(format!("{tool} pin for {target}: url must be https"));
    }
    let sha = spec.get("sha256").and_then(Value::as_str).unwrap_or("");
    if !is_full_sha256(sha) {
        return Err(format!("{tool} pin for {target}: sha256 must be 64 hex chars"));
    }
    Ok(())
}

/// `_load_lock` (utf-8-sig): parse lock JSON, stripping one leading BOM.
pub fn parse_lock(text: &str) -> Result<Value, String> {
    let stripped = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    serde_json::from_str(stripped).map_err(|err| format!("lock.json: invalid JSON: {err}"))
}

/// `_load_lock` from disk (utf-8-sig bytes).
pub fn load_lock_file(path: &Path) -> Result<Value, String> {
    let raw = std::fs::read(path)
        .map_err(|err| format!("bootstrap pins: cannot read {}: {err}", path.display()))?;
    let body = if raw.starts_with(b"\xef\xbb\xbf") {
        &raw[3..]
    } else {
        &raw[..]
    };
    let text = std::str::from_utf8(body)
        .map_err(|err| format!("bootstrap pins: {} is not valid UTF-8: {err}", path.display()))?;
    parse_lock(text)
}

fn tool_entry<'a>(lock: &'a Value, tool: &str) -> Result<&'a Value, String> {
    lock.get("packages")
        .and_then(|packages| packages.get(tool))
        .ok_or_else(|| format!("lock.json: missing packages.{tool}"))
}

fn entry_artifacts<'a>(tool: &str, entry: &'a Value) -> Result<&'a Value, String> {
    entry
        .get("artifacts")
        .ok_or_else(|| format!("lock.json: packages.{tool} is missing artifacts"))
}

fn checked_spec<'a>(
    tool: &str,
    artifacts: &'a Value,
    target: &str,
) -> Result<&'a Value, String> {
    let spec = artifacts
        .get(target)
        .ok_or_else(|| format!("{tool} pin for {target}: missing artifact"))?;
    validate_artifact(tool, target, spec)?;
    Ok(spec)
}

/// `_load_uv_pin`: the `uv` entry, validated for every sh + ps1 target.
pub fn uv_pin(lock: &Value) -> Result<Value, String> {
    let entry = tool_entry(lock, "uv")?;
    let artifacts = entry_artifacts("uv", entry)?;
    for target in POSIX_TARGETS.iter().chain(WINDOWS_TARGETS.iter()) {
        checked_spec("uv", artifacts, target)?;
    }
    Ok(entry.clone())
}

/// `_load_git_pin`: the `git` entry, validated for the Windows targets the
/// sh installers never stage (macOS/Linux use the machine git).
pub fn git_pin(lock: &Value) -> Result<Value, String> {
    let entry = tool_entry(lock, "git")?;
    let artifacts = entry_artifacts("git", entry)?;
    for target in WINDOWS_TARGETS {
        checked_spec("git", artifacts, target)?;
    }
    Ok(entry.clone())
}

fn spec_url_sha(tool: &str, target: &str, spec: &Value) -> Result<(String, String), String> {
    validate_artifact(tool, target, spec)?;
    // Validated above: both fields exist with the right shape.
    let url = spec
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let sha = spec
        .get("sha256")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok((url, sha))
}

/// `_sh_fragment`: the `install.sh` block for the POSIX targets.
pub fn sh_fragment(uv: &Value) -> Result<String, String> {
    let version = uv
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| "uv pin: missing version".to_string())?;
    let artifacts = uv
        .get("artifacts")
        .ok_or_else(|| "uv pin: missing artifacts".to_string())?;
    let mut lines: Vec<String> = vec![
        BEGIN_MARK.to_string(),
        "# Derived from pm/lock.json. DO NOT EDIT BY HAND:".to_string(),
        "# run scripts/gen-bootstrap-pins.py after a pin bump.".to_string(),
        format!("UV_PIN_VERSION=\"{version}\""),
        String::new(),
        "# Sets UV_PIN_URL + UV_PIN_SHA256 for a <os>-<arch> target key.".to_string(),
        "uv_bootstrap_pin() {".to_string(),
        "    case \"$1\" in".to_string(),
    ];
    for target in POSIX_TARGETS {
        let spec = artifacts
            .get(*target)
            .ok_or_else(|| format!("uv pin for {target}: missing artifact"))?;
        let (url, sha) = spec_url_sha("uv", target, spec)?;
        let mirror = mirror_url(&sha)?;
        lines.push(format!("        {target})"));
        lines.push(format!("            UV_PIN_URL=\"{url}\""));
        lines.push(format!("            UV_PIN_MIRROR=\"{mirror}\""));
        lines.push(format!("            UV_PIN_SHA256=\"{sha}\""));
        lines.push("            ;;".to_string());
    }
    lines.extend(
        [
            "        *)",
            "            UV_PIN_URL=\"\"",
            "            UV_PIN_SHA256=\"\"",
            "            return 1",
            "            ;;",
            "    esac",
            "}",
            END_MARK,
        ]
        .iter()
        .map(|line| line.to_string()),
    );
    Ok(lines.join("\n"))
}

/// `_ps1_fragment`: the `install.ps1` block for the Windows targets.
pub fn ps1_fragment(uv: &Value, git: &Value) -> Result<String, String> {
    let uv_version = uv
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| "uv pin: missing version".to_string())?;
    let uv_artifacts = uv
        .get("artifacts")
        .ok_or_else(|| "uv pin: missing artifacts".to_string())?;
    let git_version = git
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| "git pin: missing version".to_string())?;
    let git_artifacts = git
        .get("artifacts")
        .ok_or_else(|| "git pin: missing artifacts".to_string())?;
    let mut lines: Vec<String> = vec![
        BEGIN_MARK.to_string(),
        "# Derived from pm/lock.json. DO NOT EDIT BY HAND:".to_string(),
        "# run scripts/gen-bootstrap-pins.py after a pin bump.".to_string(),
        format!("$script:UvPinVersion = \"{uv_version}\""),
        "$script:UvPinFiles = @{".to_string(),
    ];
    for target in WINDOWS_TARGETS {
        let spec = uv_artifacts
            .get(*target)
            .ok_or_else(|| format!("uv pin for {target}: missing artifact"))?;
        let (url, sha) = spec_url_sha("uv", target, spec)?;
        let mirror = mirror_url(&sha)?;
        lines.push(format!("    \"{target}\" = @{{"));
        lines.push(format!("        Url    = \"{url}\""));
        lines.push(format!("        MirrorUrl = \"{mirror}\""));
        lines.push(format!("        Sha256 = \"{sha}\""));
        lines.push("    }".to_string());
    }
    lines.push("}".to_string());
    lines.push(String::new());
    lines.push(format!("$script:GitPinVersion = \"{git_version}\""));
    lines.push("$script:GitPinFiles = @{".to_string());
    for target in WINDOWS_TARGETS {
        let spec = git_artifacts
            .get(*target)
            .ok_or_else(|| format!("git pin for {target}: missing artifact"))?;
        let (url, sha) = spec_url_sha("git", target, spec)?;
        let mirror = mirror_url(&sha)?;
        lines.push(format!("    \"{target}\" = @{{"));
        lines.push(format!("        Url    = \"{url}\""));
        lines.push(format!("        MirrorUrl = \"{mirror}\""));
        lines.push(format!("        Sha256 = \"{sha}\""));
        lines.push("    }".to_string());
    }
    lines.push("}".to_string());
    lines.push(END_MARK.to_string());
    Ok(lines.join("\n"))
}

/// Pure core of `_splice`: swap the marked block for `fragment`.
/// Returns the updated text and whether it already matched (`true` = up to
/// date). The caller's line endings win: a CRLF host (install.ps1) gets a
/// CRLF fragment so the file never mixes newlines.
pub fn splice_text(text: &str, fragment: &str) -> Result<(String, bool), String> {
    let begin = text
        .find(BEGIN_MARK)
        .ok_or_else(|| format!("bootstrap pins: missing marker {BEGIN_MARK}"))?;
    let end_rel = text[begin..]
        .find(END_MARK)
        .ok_or_else(|| format!("bootstrap pins: missing marker {END_MARK}"))?;
    let end = begin + end_rel + END_MARK.len();
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let fragment = fragment.replace('\n', newline);
    let updated = format!("{}{}{}", &text[..begin], fragment, &text[end..]);
    let fresh = updated.as_str() == text;
    Ok((updated, fresh))
}

/// `_splice`: replace the marked block in `path`, preserving a BOM and the
/// file's line endings. Returns `true` when already up to date. In `check`
/// mode drift is reported (`Ok(false)`) without writing.
pub fn splice_file(path: &Path, fragment: &str, check: bool) -> Result<bool, String> {
    let raw = std::fs::read(path)
        .map_err(|err| format!("bootstrap pins: cannot read {}: {err}", path.display()))?;
    let had_bom = raw.starts_with(b"\xef\xbb\xbf");
    let body = if had_bom { &raw[3..] } else { &raw[..] };
    let text = std::str::from_utf8(body).map_err(|err| {
        format!(
            "bootstrap pins: {} is not valid UTF-8: {err}",
            path.display()
        )
    })?;
    let (updated, fresh) = splice_text(text, fragment)?;
    if fresh {
        return Ok(true);
    }
    if !check {
        let mut out = Vec::with_capacity(updated.len() + 3);
        if had_bom {
            out.extend_from_slice(b"\xef\xbb\xbf");
        }
        out.extend_from_slice(updated.as_bytes());
        std::fs::write(path, out).map_err(|err| {
            format!("bootstrap pins: cannot write {}: {err}", path.display())
        })?;
    }
    Ok(false)
}
