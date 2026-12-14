//! Subject dossier management + consent gate + least-disclosure field selection.
//!
//! PARITY: `optional-skills/security/unbroker/scripts/dossier.py` @ a6d60ed
//! (whole module, 144 LOC).
//!
//! Per-subject data lives under `PDD_DATA_DIR` (default
//! `$HERMES_HOME/unbroker`), the same trust boundary Hermes uses for `.env`
//! and OAuth tokens. Dossiers persist as `subjects/<id>/dossier.json` via
//! atomic write (temp + rename, `0600`).
//!
//! DIVERGENCES (documented):
//! - `storage.py` age-encryption (`encryption=age` for sensitive paths) is
//!   not ported (no crypto home in this crate); dossiers write as plaintext
//!   JSON at `0600` until that seam lands.
//! - `os.urandom(8)` reads `/dev/urandom` with a time/pid fallback; the
//!   observable shape (`sub_` + 10 lowercase hex) is unchanged.
//! - `require_authorized` returns `Err(AuthorizationError)` instead of
//!   raising `PermissionError`; the message text matches upstream.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use sha1::{Digest, Sha1};

/// Identifiers never volunteered in an opt-out (would expand exposure).
///
/// PARITY: `NEVER_VOLUNTEER` (upstream line 12).
pub const NEVER_VOLUNTEER: &[&str] = &[
    "ssn",
    "social_security_number",
    "passport",
    "drivers_license",
];

/// Consent methods that count as authorization.
///
/// PARITY: `VALID_CONSENT_METHODS` (upstream line 14).
pub const VALID_CONSENT_METHODS: &[&str] = &["self", "written_authorization", "poa"];

/// Refusal when a subject has no recorded authorization.
///
/// PARITY: `require_authorized` raise (upstream lines 41-44).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct AuthorizationError(pub String);

/// UTC now in `YYYY-MM-DDTHH:MM:SSZ` form.
///
/// PARITY: `now` (upstream lines 17-18).
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn random_bytes8() -> [u8; 8] {
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let mut b = [0u8; 8];
        if f.read_exact(&mut b).is_ok() {
            return b;
        }
    }
    // Fallback (no new deps): nanos + pid folded into 8 bytes.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mixed = nanos ^ ((pid << 64) | 0x9e37_79b9_7f4a_7c15);
    mixed.to_le_bytes()[..8].try_into().unwrap_or([0u8; 8])
}

/// Opaque subject id; derives NOTHING from the name.
///
/// PARITY: `new_subject_id` (upstream lines 21-24). `full_name` is kept
/// only for call compatibility.
pub fn new_subject_id(_full_name: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(random_bytes8());
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sub_{}", &hex[..10])
}

/// Unbroker data root: `$PDD_DATA_DIR`, else `$HERMES_HOME/unbroker`.
///
/// PARITY: `paths.data_dir` (sibling module).
pub fn data_dir() -> PathBuf {
    if let Ok(v) = std::env::var("PDD_DATA_DIR") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    hermes_constants::get_hermes_home().join("unbroker")
}

/// `subjects/<id>/dossier.json` under the resolved data dir.
///
/// PARITY: `paths.dossier_path` (sibling module).
pub fn dossier_path(subject_id: &str) -> PathBuf {
    dossier_path_at(&data_dir(), subject_id)
}

/// Explicit-root form of [`dossier_path`].
pub fn dossier_path_at(dir: &Path, subject_id: &str) -> PathBuf {
    dir.join("subjects").join(subject_id).join("dossier.json")
}

fn default_preferences() -> Value {
    serde_json::json!({"email_mode": "draft_only", "rescan_interval_days": 120})
}

/// Build + persist a dossier.
///
/// PARITY: `create` (upstream lines 27-39).
pub fn create(
    identity: Value,
    consent: Value,
    residency: &str,
    prefs: Option<Value>,
) -> std::io::Result<Value> {
    create_at(&data_dir(), identity, consent, residency, prefs)
}

/// Explicit-root form of [`create`].
pub fn create_at(
    dir: &Path,
    identity: Value,
    consent: Value,
    residency: &str,
    prefs: Option<Value>,
) -> std::io::Result<Value> {
    let full_name = identity
        .get("full_name")
        .and_then(Value::as_str)
        .unwrap_or("subject");
    let mut dossier = Map::new();
    dossier.insert(
        "subject_id".to_string(),
        Value::String(new_subject_id(full_name)),
    );
    dossier.insert("consent".to_string(), consent);
    dossier.insert("identity".to_string(), identity);
    dossier.insert(
        "residency_jurisdiction".to_string(),
        Value::String(residency.to_string()),
    );
    dossier.insert(
        "preferences".to_string(),
        prefs.unwrap_or_else(default_preferences),
    );
    dossier.insert("created_at".to_string(), Value::String(now()));
    let dossier = Value::Object(dossier);
    save_at(dir, &dossier)?;
    Ok(dossier)
}

/// Load a dossier; `None` when absent.
///
/// PARITY: `load` (upstream lines 42-43).
pub fn load(subject_id: &str) -> Option<Value> {
    load_at(&data_dir(), subject_id)
}

/// Explicit-root form of [`load`].
pub fn load_at(dir: &Path, subject_id: &str) -> Option<Value> {
    let path = dossier_path_at(dir, subject_id);
    let raw = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Atomically persist a dossier; returns the path.
///
/// PARITY: `save` (upstream lines 46-47).
pub fn save(dossier: &Value) -> std::io::Result<PathBuf> {
    save_at(&data_dir(), dossier)
}

/// Explicit-root form of [`save`].
pub fn save_at(dir: &Path, dossier: &Value) -> std::io::Result<PathBuf> {
    let subject_id = dossier
        .get("subject_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let path = dossier_path_at(dir, subject_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    hermes_utils::atomic::atomic_json_write(&path, dossier, 2, Some(0o600), false)?;
    Ok(path)
}

fn is_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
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
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// True when consent is present, affirmative, and uses a valid method.
///
/// PARITY: `is_authorized` (upstream lines 50-52).
pub fn is_authorized(dossier: &Value) -> bool {
    let c = dossier.get("consent");
    let authorized = c
        .and_then(|c| c.get("authorized"))
        .is_some_and(is_truthy);
    let method_ok = c
        .and_then(|c| c.get("method"))
        .and_then(Value::as_str)
        .is_some_and(|m| VALID_CONSENT_METHODS.contains(&m));
    authorized && method_ok
}

/// Refuse when [`is_authorized`] is false.
///
/// PARITY: `require_authorized` (upstream lines 55-58).
pub fn require_authorized(dossier: &Value) -> Result<(), AuthorizationError> {
    if is_authorized(dossier) {
        return Ok(());
    }
    let subject = dossier
        .get("subject_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    Err(AuthorizationError(format!(
        "subject '{subject}' has no recorded authorization; refusing to act"
    )))
}

/// Primary name + aliases (maiden/married/nicknames), deduped, priority order.
///
/// PARITY: `all_names` (upstream lines 61-71).
pub fn all_names(dossier: &Value) -> Vec<String> {
    let ident = dossier.get("identity");
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |n: &str, out: &mut Vec<String>, seen: &mut std::collections::HashSet<String>| {
        if !n.is_empty() && seen.insert(n.to_lowercase()) {
            out.push(n.to_string());
        }
    };
    if let Some(name) = ident.and_then(|i| i.get("full_name")).and_then(Value::as_str) {
        push(name, &mut out, &mut seen);
    }
    if let Some(aliases) = ident
        .and_then(|i| i.get("also_known_as"))
        .and_then(Value::as_array)
    {
        for a in aliases {
            if let Some(s) = a.as_str() {
                push(s, &mut out, &mut seen);
            }
        }
    }
    out
}

/// Current + prior addresses, each tagged with `kind` (current|prior).
///
/// PARITY: `all_addresses` (upstream lines 74-83).
pub fn all_addresses(dossier: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let ident = dossier.get("identity");
    if let Some(cur) = ident.and_then(|i| i.get("current_address")) {
        if let Some(obj) = cur.as_object() {
            if !obj.is_empty() {
                let mut m = obj.clone();
                let kind = m
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("current")
                    .to_string();
                m.insert("kind".to_string(), Value::String(kind));
                out.push(Value::Object(m));
            }
        }
    }
    if let Some(priors) = ident
        .and_then(|i| i.get("prior_addresses"))
        .and_then(Value::as_array)
    {
        for a in priors {
            if let Some(obj) = a.as_object() {
                let mut m = obj.clone();
                let kind = m
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("prior")
                    .to_string();
                m.insert("kind".to_string(), Value::String(kind));
                out.push(Value::Object(m));
            }
        }
    }
    out
}

/// Distinct city/state pairs across all addresses.
///
/// PARITY: `all_locations` (upstream lines 86-95).
pub fn all_locations(dossier: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for a in all_addresses(dossier) {
        let city = a.get("city").and_then(Value::as_str).unwrap_or("");
        if city.is_empty() {
            continue;
        }
        let state = a.get("state").and_then(Value::as_str).unwrap_or("");
        let key = (city.to_lowercase(), state.to_lowercase());
        if seen.insert(key) {
            out.push(serde_json::json!({
                "city": city,
                "state": a.get("state").cloned().unwrap_or(Value::Null)
            }));
        }
    }
    out
}

/// Designated contact email, else the first listed.
///
/// PARITY: `contact_email` (upstream lines 98-103).
pub fn contact_email(dossier: &Value) -> Option<String> {
    let ident = dossier.get("identity")?;
    let prefs = dossier.get("preferences");
    if let Some(designated) = prefs
        .and_then(|p| p.get("contact_email_for_optouts"))
        .and_then(Value::as_str)
    {
        if !designated.is_empty() {
            return Some(designated.to_string());
        }
    }
    ident
        .get("emails")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_str)
        .next()
        .map(str::to_string)
}

/// The number a phone-led run is scrubbing, if designated at intake.
///
/// PARITY: `focus_phone` (upstream lines 106-112).
pub fn focus_phone(dossier: &Value) -> Option<String> {
    dossier
        .get("preferences")?
        .get("focus_phone")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn first_name_of(full_name: Option<&str>) -> Option<String> {
    let first = full_name.unwrap_or("").split(' ').next().unwrap_or("");
    if first.is_empty() {
        None
    } else {
        Some(first.to_string())
    }
}

/// Return ONLY the dossier fields a broker's opt-out actually requires.
///
/// PARITY: `select_disclosure` (upstream lines 115-143). Skips
/// `NEVER_VOLUNTEER` and `profile_url`; skips absent (`None`) values.
pub fn select_disclosure(
    dossier: &Value,
    inputs: &[&str],
    override_email: Option<&str>,
) -> Map<String, Value> {
    let ident = dossier.get("identity");
    let addr = ident
        .and_then(|i| i.get("current_address"))
        .and_then(Value::as_object);
    let addr_empty = addr.is_none_or(Map::is_empty);
    let phones: Vec<&str> = ident
        .and_then(|i| i.get("phones"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut available: Map<String, Value> = Map::new();
    let full_name = ident
        .and_then(|i| i.get("full_name"))
        .and_then(Value::as_str);
    if let Some(n) = full_name {
        available.insert("full_name".to_string(), Value::String(n.to_string()));
    }
    if let Some(f) = first_name_of(full_name) {
        available.insert("first_name".to_string(), Value::String(f));
    }
    let email = match override_email.filter(|e| !e.is_empty()) {
        Some(e) => Some(e.to_string()),
        None => contact_email(dossier),
    };
    if let Some(e) = email {
        available.insert("contact_email".to_string(), Value::String(e));
    }
    if !addr_empty {
        // `current_address` mirrors `addr or None`: empty dict stays absent.
        available.insert(
            "current_address".to_string(),
            Value::Object(addr.expect("non-empty").clone()),
        );
    }
    if let Some(v) = addr.and_then(|a| a.get("line1")) {
        available.insert("street".to_string(), v.clone());
    }
    if let Some(v) = addr.and_then(|a| a.get("city")) {
        available.insert("city".to_string(), v.clone());
    }
    if let Some(v) = addr.and_then(|a| a.get("state")) {
        available.insert("state".to_string(), v.clone());
    }
    if let Some(v) = addr.and_then(|a| a.get("postal")) {
        available.insert("postal".to_string(), v.clone());
    }
    if let Some(v) = ident.and_then(|i| i.get("date_of_birth")) {
        available.insert("date_of_birth".to_string(), v.clone());
    }
    let phone = focus_phone(dossier).or_else(|| phones.first().map(|s| s.to_string()));
    if let Some(p) = phone {
        available.insert("phone".to_string(), Value::String(p));
    }
    let mut out = Map::new();
    for key in inputs {
        if *key == "profile_url" || NEVER_VOLUNTEER.contains(key) {
            continue;
        }
        if let Some(v) = available.get(*key) {
            if v.is_null() {
                continue;
            }
            out.insert(key.to_string(), v.clone());
        }
    }
    out
}
