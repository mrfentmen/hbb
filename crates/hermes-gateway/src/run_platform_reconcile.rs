//! Hot platform reconcile decisions (`gateway/run_platform_reconcile.py` @ a6d60ed).
//!
//! Upstream behavior tests: `tests/gateway/test_platform_build_print_settled.py`,
//! `tests/gateway/test_platform_hot_start.py`. A running gateway starts,
//! restarts or stops one platform adapter when a served profile's config
//! changes. BuildPrint hashes are log-safe: they reveal no token, only whether
//! the material an adapter build read moved.
//!
//! Divergences (RULES §2): plugin registration, `.env` reads, adapter builds
//! and the async verb pump belong to the gateway runtime. Settings, owned env
//! values and the registration verdict are injected as data; this crate owns
//! the diff, receipts, ledger and verb home routing. Digests use the std
//! deterministic hasher instead of SHA-256 (no new dependency or lockfile
//! change); they are log-safe equality tokens, not cryptographic attestations.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Map, Value};

/// Settings stamped by `_instantiate_adapter`, not build material.
pub const RUNNER_STAMPED_EXTRA: [&str; 2] = ["group_sessions_per_user", "thread_sessions_per_user"];
/// Settings the runner reads for delivery; changing them is not a rebuild.
pub const RUNNER_OWNED_FIELDS: [&str; 1] = ["home_channel"];
/// Control-verb response fields that accumulate until an answer drains them.
pub const CHANGE_LISTS: [&str; 4] = ["started", "restarted", "stopped", "installed"];
/// Bound on the control verb's wait for a reconcile (upstream `_VERB_WAIT_SECS`).
pub const VERB_WAIT_SECS: f64 = 10.0;

/// `BuildPrint`: the config and env hashes one adapter build read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildPrint {
    pub config: String,
    pub env: Option<String>,
}

impl BuildPrint {
    /// An unmatched env side proves nothing: a reconnect-queued entry takes a
    /// fresh env print at its next attempt.
    pub fn differs(&self, other: &BuildPrint) -> bool {
        self.config != other.config
            || (self.env.is_some() && other.env.is_some() && self.env != other.env)
    }
}

/// One profile's adapter changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlatformPlan {
    pub start: BTreeSet<String>,
    pub restart: BTreeSet<String>,
    pub stop: BTreeSet<String>,
    pub forget: BTreeSet<String>,
}

impl PlatformPlan {
    pub fn has_changes(&self) -> bool {
        !(self.start.is_empty() && self.restart.is_empty() && self.stop.is_empty())
    }
}

/// `platform_build_print`: hash the typed settings (minus runner-owned fields
/// and runner-stamped extras) plus the plugin registration verdict, and the
/// platform-owned env values the adapter reads at connect.
pub fn platform_build_print(
    settings: &Value,
    registered: bool,
    env: Option<&BTreeMap<String, String>>,
    runner_read_env: &[String],
    owned_prefixes: &[String],
) -> BuildPrint {
    let mut filtered = settings.clone();
    if let Some(obj) = filtered.as_object_mut() {
        for field in RUNNER_OWNED_FIELDS {
            obj.remove(field);
        }
        if let Some(extra) = obj.get_mut("extra").and_then(Value::as_object_mut) {
            for field in RUNNER_STAMPED_EXTRA {
                extra.remove(field);
            }
        }
    }
    let config = digest(&Value::Array(vec![filtered, Value::Bool(registered)]));
    let env = env.map(|values| {
        let owned: BTreeMap<String, String> = values
            .iter()
            .filter(|(name, _)| {
                owned_prefixes.iter().any(|prefix| name.starts_with(prefix))
                    && !runner_read_env.iter().any(|read| {
                        name.as_str() == read.as_str() || name.starts_with(&format!("{read}_"))
                    })
            })
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        digest(&string_map(&owned))
    });
    BuildPrint { config, env }
}

/// `plan_platform_changes`: only platforms a build attempt owns are stopped.
/// Runtime-owned adapters (the LOCAL session adapter) have no BuildPrint.
pub fn plan_platform_changes(
    wanted: &BTreeMap<String, BuildPrint>,
    built: &BTreeMap<String, BuildPrint>,
    live: &BTreeSet<String>,
) -> PlatformPlan {
    let changed: BTreeSet<String> = wanted
        .iter()
        .filter(|(platform, print)| built.get(*platform).is_some_and(|old| old.differs(print)))
        .map(|(platform, _)| platform.clone())
        .collect();
    let gone: Vec<&String> = built
        .keys()
        .filter(|platform| !wanted.contains_key(*platform))
        .collect();
    PlatformPlan {
        start: wanted
            .keys()
            .filter(|platform| {
                !built.contains_key(*platform)
                    || (changed.contains(*platform) && !live.contains(*platform))
            })
            .cloned()
            .collect(),
        restart: wanted
            .keys()
            .filter(|platform| changed.contains(*platform) && live.contains(*platform))
            .cloned()
            .collect(),
        stop: gone
            .iter()
            .filter(|platform| live.contains(*platform))
            .map(|platform| (*platform).clone())
            .collect(),
        forget: gone
            .iter()
            .filter(|platform| !live.contains(*platform))
            .map(|platform| (*platform).clone())
            .collect(),
    }
}

/// `_turn_platform`: the platform of an `agent:<ns>:<platform>:...` session key.
pub fn turn_platform(session_key: &str) -> &str {
    session_key.split(':').nth(2).unwrap_or_default()
}

/// `_receipt`: the one `reconcile-platforms` answer shape.
pub fn receipt(
    profile: &str,
    started: &[String],
    restarted: &[String],
    stopped: &[String],
    states: &BTreeMap<String, String>,
    reasons: &BTreeMap<String, String>,
    installed: &[String],
) -> Value {
    Value::Object(Map::from_iter([
        ("applied".to_owned(), Value::Bool(true)),
        ("profile".to_owned(), Value::String(profile.to_owned())),
        (
            "changed".to_owned(),
            Value::Bool(!started.is_empty() || !restarted.is_empty() || !stopped.is_empty()),
        ),
        ("started".to_owned(), string_array(started)),
        ("restarted".to_owned(), string_array(restarted)),
        ("stopped".to_owned(), string_array(stopped)),
        ("platforms".to_owned(), string_map(states)),
        ("reasons".to_owned(), string_map(reasons)),
        ("installed".to_owned(), string_array(installed)),
    ]))
}

/// `_unserved_receipt`: the profile was parked or removed; nothing of it runs.
pub fn unserved_receipt(profile: &str, stopped: &[String]) -> Value {
    let mut answer = receipt(
        profile,
        &[],
        &[],
        stopped,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &[],
    );
    if let Some(obj) = answer.as_object_mut() {
        obj.insert("applied".to_owned(), Value::Bool(false));
        obj.insert("reason".to_owned(), Value::String("not_served".to_owned()));
        obj.insert(
            "error".to_owned(),
            Value::String(format!(
                "profile '{profile}' is no longer served by this gateway (parked or removed); see its log"
            )),
        );
        let mut sorted = stopped.to_vec();
        sorted.sort();
        obj.insert("stopped".to_owned(), string_array(&sorted));
    }
    answer
}

/// `_unreadable_receipt`: nothing applied; running platforms keep their state.
pub fn unreadable_receipt(
    profile: &str,
    error: &str,
    states: &BTreeMap<String, String>,
    installed: &[String],
) -> Value {
    let mut answer = receipt(profile, &[], &[], &[], states, &BTreeMap::new(), installed);
    if let Some(obj) = answer.as_object_mut() {
        obj.insert("applied".to_owned(), Value::Bool(false));
        obj.insert(
            "reason".to_owned(),
            Value::String("config_unreadable".to_owned()),
        );
        obj.insert(
            "error".to_owned(),
            Value::String(format!(
                "config.yaml cannot be read; the running gateway kept its current platforms ({error})"
            )),
        );
    }
    answer
}

/// `publish_runner_owned_settings`: copy runner-read fields into live configs
/// in place. No rebuild is owed, so every holder of the live object sees it.
pub fn publish_runner_owned_settings(
    live: &mut BTreeMap<String, Value>,
    fresh: &BTreeMap<String, Value>,
) {
    for (platform, current) in live.iter_mut() {
        let Some(new) = fresh.get(platform) else {
            continue;
        };
        for name in RUNNER_OWNED_FIELDS {
            if let (Some(current_value), Some(new_value)) = (current.get(name), new.get(name)) {
                if current_value != new_value {
                    current[name] = new_value.clone();
                }
            }
        }
    }
}

/// `_credential_print`: the digest of the `.env` bytes a credential arrives in.
pub fn credential_print(bytes: Option<&[u8]>) -> String {
    bytes.map(hash_hex).unwrap_or_default()
}

#[derive(Debug, Default)]
struct LedgerState {
    lists: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    latest: BTreeMap<String, Value>,
}

/// `PlatformChangeLedger`: every applied change is reported to exactly one
/// answer for that profile. Lists accumulate; `drain` pairs them with the
/// newest state snapshot in one step.
#[derive(Debug, Default)]
pub struct PlatformChangeLedger {
    state: Mutex<LedgerState>,
}

impl PlatformChangeLedger {
    pub fn record(&self, answer: &Value) {
        let Some(profile) = answer.get("profile").and_then(Value::as_str) else {
            return;
        };
        let mut state = self.state.lock().expect("platform ledger poisoned");
        let mut latest = answer.as_object().cloned().unwrap_or_default();
        for field in CHANGE_LISTS {
            latest.remove(field);
        }
        state
            .latest
            .insert(profile.to_owned(), Value::Object(latest));
        let changed: Vec<(String, Vec<String>)> = CHANGE_LISTS
            .iter()
            .filter_map(|field| {
                let values = answer.get(*field)?.as_array()?;
                let names: Vec<String> = values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect();
                (!names.is_empty()).then(|| ((*field).to_owned(), names))
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        let lists = state.lists.entry(profile.to_owned()).or_default();
        for (field, names) in changed {
            let held = lists.entry(field).or_default();
            for name in names {
                if !held.contains(&name) {
                    held.push(name);
                }
            }
        }
    }

    /// The unreported changes plus the newest snapshot; `None` if never recorded.
    pub fn drain(&self, profile: &str) -> Option<Value> {
        let mut state = self.state.lock().expect("platform ledger poisoned");
        let latest = state.latest.get(profile)?.clone();
        let lists = state.lists.remove(profile).unwrap_or_default();
        let mut answer = latest.as_object().cloned().unwrap_or_default();
        let mut any_change = false;
        for field in CHANGE_LISTS {
            let names: Vec<String> = lists.get(field).cloned().unwrap_or_default();
            any_change |= !names.is_empty() && field != "installed";
            answer.insert(field.to_owned(), string_array(&names));
        }
        answer.insert("changed".to_owned(), Value::Bool(any_change));
        Some(Value::Object(answer))
    }

    /// A profile newly served owes nothing from a previous serving of its name.
    pub fn forget(&self, profile: &str) {
        let mut state = self.state.lock().expect("platform ledger poisoned");
        state.lists.remove(profile);
        state.latest.remove(profile);
    }
}

/// Which profile a control-verb `home` names, using resolved home keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeResolution {
    Primary,
    Named(String),
    Unserved(String),
}

/// `reconcile_platforms_verb`'s home routing: the primary home and the process
/// home both name the launch profile; anything else must be a served profile.
pub fn resolve_home(
    requested: &str,
    process_home: &str,
    primary_home: &str,
    served: &[(String, String)],
) -> HomeResolution {
    let key = home_key(requested);
    if key == home_key(primary_home) || key == home_key(process_home) {
        return HomeResolution::Primary;
    }
    match served.iter().find(|(_, home)| home_key(home) == key) {
        Some((name, _)) => HomeResolution::Named(name.clone()),
        None => HomeResolution::Unserved(requested.to_owned()),
    }
}

/// The answer while a reconcile is still connecting (upstream verb timeout).
pub fn pending_answer(plan: &PlatformPlan, installing: bool) -> Value {
    Value::Object(Map::from_iter([
        ("applied".to_owned(), Value::Bool(true)),
        ("pending".to_owned(), Value::Bool(true)),
        ("starting".to_owned(), string_set(&plan.start)),
        ("restarting".to_owned(), string_set(&plan.restart)),
        ("stopping".to_owned(), string_set(&plan.stop)),
        ("installing".to_owned(), Value::Bool(installing)),
    ]))
}

fn home_key(path: &str) -> String {
    match std::fs::canonicalize(Path::new(path)) {
        Ok(resolved) => resolved.to_string_lossy().into_owned(),
        Err(_) => path.trim_end_matches('/').to_owned(),
    }
}

fn string_array(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}

fn string_set(values: &BTreeSet<String>) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}

fn string_map(values: &BTreeMap<String, String>) -> Value {
    Value::Object(
        values
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.clone())))
            .collect(),
    )
}

fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

fn digest(material: &Value) -> String {
    let raw = canonical_json(material);
    hash_hex(raw.as_bytes())[..16].to_owned()
}

fn hash_hex(bytes: &[u8]) -> String {
    let mut salt = 0u64;
    let mut text = String::with_capacity(64);
    for _ in 0..4 {
        let mut hasher = DefaultHasher::new();
        salt.hash(&mut hasher);
        bytes.hash(&mut hasher);
        salt = hasher.finish();
        text.push_str(&format!("{salt:016x}"));
    }
    text
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => json_string(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|key| {
                    format!(
                        "{}:{}",
                        json_string(key),
                        canonical_json(&map[*key])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}
