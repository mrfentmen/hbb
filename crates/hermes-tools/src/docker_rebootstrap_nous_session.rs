//! Boot-time re-seed of a terminally-dead Nous bootstrap session.
//!
//! PARITY: `scripts/docker_rebootstrap_nous_session.py` @ a6d60ed (238 LOC).
//! Re-seeds `providers.nous` in `auth.json` from
//! `HERMES_AUTH_JSON_REBOOTSTRAP` when the on-disk entry is terminal
//! (quarantined `last_auth_error.relogin_required` with tokens cleared) or
//! when the orchestrator seed's `obtained_at` is newer than the local one.
//! Surgical: only `providers.nous` is replaced. Fail-safe: parse/IO read
//! failures leave `auth.json` untouched; write failures propagate to the
//! boot hook which must swallow them and exit 0.
//!
//! DIVERGENCES: JSON bytes use `serde_json` compact form (no trailing
//! newline) instead of Python `json.dump` defaults (`, ` / `: `
//! separators); parsed data is identical. Timestamp parsing accepts
//! RFC 3339 (`Z` or numeric offset, `T` or single-space separator) and
//! rejects naive/guessed forms as upstream does. Atomic write uses the
//! `tempfile` crate (already a dependency) with a random name in the
//! destination dir, `0600`, fsync, rename — the same steps as the
//! stdlib-only hand-rolled path upstream documents.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::Value;

/// Env var the orchestrator sets to the re-seed payload. Deliberately
/// DISTINCT from `HERMES_AUTH_JSON_BOOTSTRAP` (create-only, blank-volume
/// seed) so the two paths can never be confused.
pub const REBOOTSTRAP_ENV: &str = "HERMES_AUTH_JSON_REBOOTSTRAP";
/// Expected VPS bootstrap client in the seed's `providers.nous` entry.
pub const BOOTSTRAP_CLIENT_ID: &str = "hermes-cli-vps";

/// Python truthiness for JSON values (`last_auth_error.relogin_required`,
/// token presence). `None`/null/false/0/""/[]/{} are false; else true.
fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// True iff the on-disk Nous provider entry is terminal/quarantined AND
/// holds no usable credential. Mirrors the `terminal` predicate in
/// `hermes_cli.auth.get_nous_session_validity`.
pub fn nous_entry_is_terminal(nous_state: Option<&Value>) -> bool {
    let Some(state) = nous_state else {
        return false;
    };
    let Some(obj) = state.as_object() else {
        return false;
    };
    let last_err = obj.get("last_auth_error");
    let relogin = last_err
        .and_then(|v| v.as_object())
        .and_then(|o| o.get("relogin_required"));
    if !is_truthy(relogin) {
        return false;
    }
    // Only terminal while no live token remains; a present token counts as
    // healthy and must NOT be clobbered.
    if is_truthy(obj.get("access_token")) || is_truthy(obj.get("refresh_token")) {
        return false;
    }
    true
}

/// Pull the `providers.nous` block out of a `HERMES_AUTH_JSON_REBOOTSTRAP`
/// payload (a full `auth.json` document). Returns `None` unless it carries
/// the expected VPS bootstrap client plus non-blank access and refresh
/// tokens — caller treats `None` as "nothing to do".
pub fn extract_nous_from_seed(seed_raw: &str) -> Option<Value> {
    let seed: Value = serde_json::from_str(seed_raw).ok()?;
    let providers = seed.get("providers")?.as_object()?;
    let nous = providers.get("nous")?;
    let obj = nous.as_object()?;
    if obj.is_empty() {
        return None;
    }
    if obj.get("client_id").and_then(Value::as_str) != Some(BOOTSTRAP_CLIENT_ID) {
        return None;
    }
    for key in ["access_token", "refresh_token"] {
        match obj.get(key).and_then(Value::as_str) {
            Some(t) if !t.trim().is_empty() => {}
            _ => return None,
        }
    }
    Some(nous.clone())
}

/// Parse an OAuth timestamp without guessing. Rejects empty/whitespace,
/// non-strings, naive (offset-less) and malformed values with `None`.
pub fn parse_timestamp(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let s = value?.as_str()?;
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.with_timezone(&Utc));
    }
    // Python `fromisoformat` allows a space separator where RFC 3339 wants
    // `T`; retry once with the first space swapped, nothing more.
    if t.contains(' ') && !t.contains('T') {
        let swapped = t.replacen(' ', "T", 1);
        if let Ok(dt) = DateTime::parse_from_rfc3339(&swapped) {
            return Some(dt.with_timezone(&Utc));
        }
    }
    None
}

/// Whether the orchestrator seed is a newer bootstrap session than the
/// local one. Both sides need a parseable tz-aware `obtained_at` and the
/// seed must be strictly newer; incomparable pairs never roll back.
pub fn seed_is_newer(local_nous: Option<&Value>, seed_nous: &Value) -> bool {
    let local_obj = match local_nous.and_then(Value::as_object) {
        Some(o) => o,
        None => return false,
    };
    let seed_obj = match seed_nous.as_object() {
        Some(o) => o,
        None => return false,
    };
    match (
        parse_timestamp(local_obj.get("obtained_at")),
        parse_timestamp(seed_obj.get("obtained_at")),
    ) {
        (Some(local), Some(seed)) => seed > local,
        _ => false,
    }
}

/// Core logic. `Ok` status strings for logging/testing:
/// `no_seed`, `bad_seed`, `no_auth_file`, `auth_unreadable`,
/// `not_terminal`, `reseeded`, `reseeded_newer`.
/// Read/parse failures are `Ok` no-ops (leave the file as-is); only the
/// atomic write can `Err`, and the boot hook must swallow that and exit 0.
pub fn reseed_if_terminal(
    auth_path: &Path,
    seed_raw: &str,
) -> std::io::Result<&'static str> {
    if seed_raw.is_empty() {
        return Ok("no_seed");
    }
    let Some(seed_nous) = extract_nous_from_seed(seed_raw) else {
        return Ok("bad_seed");
    };
    if !auth_path.exists() {
        // Blank volume — the normal first-boot case, not a re-seed.
        return Ok("no_auth_file");
    }

    let bytes = match std::fs::read(auth_path) {
        Ok(b) => b,
        Err(_) => return Ok("auth_unreadable"),
    };
    // `utf-8-sig`: strip a BOM exactly as upstream's codec does.
    let body: &[u8] = bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .map_or(bytes.as_slice(), |rest| rest);
    let mut store: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return Ok("auth_unreadable"),
    };
    let Some(store_obj) = store.as_object_mut() else {
        return Ok("auth_unreadable");
    };
    let providers = store_obj
        .entry("providers".to_owned())
        .or_insert_with(|| Value::Object(Default::default()));
    if !providers.is_object() {
        *providers = Value::Object(Default::default());
    }

    let local_nous: Option<Value> = providers
        .as_object()
        .and_then(|p| p.get("nous"))
        .cloned();
    let terminal = nous_entry_is_terminal(local_nous.as_ref());
    let newer = seed_is_newer(local_nous.as_ref(), &seed_nous);
    if !terminal && !newer {
        return Ok("not_terminal");
    }

    if let Some(map) = providers.as_object_mut() {
        map.insert("nous".to_owned(), seed_nous);
    }

    // 0600 from creation: random name so a SIGKILL'd boot-hook PID can
    // never collide with a stale temp (upstream documents the same rule).
    let dir: &Path = match auth_path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let basename = auth_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "auth.json".to_owned());
    let mut tmp = tempfile::Builder::new()
        .prefix(&format!("{basename}.rebootstrap."))
        .suffix(".tmp")
        .tempfile_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o600))?;
    }
    let payload = serde_json::to_vec(&store).map_err(std::io::Error::other)?;
    {
        use std::io::Write;
        tmp.write_all(&payload)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
    }
    tmp.persist(auth_path).map_err(|e| e.error)?;
    Ok(if terminal { "reseeded" } else { "reseeded_newer" })
}

/// Resolve the `auth.json` path: explicit argv value wins, else
/// `$HERMES_HOME/auth.json`, else bare `auth.json`.
pub fn resolve_auth_path(argv_first: Option<&str>, hermes_home: Option<&str>) -> PathBuf {
    if let Some(arg) = argv_first {
        if !arg.is_empty() {
            return PathBuf::from(arg);
        }
    }
    match hermes_home {
        Some(home) if !home.is_empty() => Path::new(home).join("auth.json"),
        _ => PathBuf::from("auth.json"),
    }
}

/// Exact log line `main()` prints for a finished status.
pub fn status_message(status: &str) -> String {
    match status {
        "reseeded" => format!(
            "[rebootstrap] Nous bootstrap session was terminal; re-seeded auth.json from {REBOOTSTRAP_ENV}"
        ),
        "reseeded_newer" => format!(
            "[rebootstrap] Applied newer orchestrator-issued Nous bootstrap session from {REBOOTSTRAP_ENV}"
        ),
        other => format!("[rebootstrap] no-op ({other})"),
    }
}

/// Log line for a swallowed write failure. Always exits 0: a failed
/// re-seed must never take the container further down.
pub fn error_message(err: &impl std::fmt::Debug) -> String {
    format!("[rebootstrap] error (ignored): {err:?}")
}
