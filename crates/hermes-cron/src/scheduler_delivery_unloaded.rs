//! PARITY: `cron/scheduler_delivery_unloaded.py` @ a6d60ed (97 LOC).
//!
//! Saved home channels and moved-platform refs whose plugin is not loaded in
//! the served profile must be reported, never dropped silently. Upstream
//! behavior tests: `tests/cron/test_cron_unloaded_plugin_home.py`,
//! `tests/gateway/test_webhook_profile_egress.py` (moved-platform hints).
//!
//! Upstream reaches process globals late-bound (`gateway.config_loader`,
//! `platform_registry`, `hermes_cli.left_core_migration`, and the delivery
//! module's platform sets). This port takes the already-resolved inputs as
//! arguments instead, like `crate::job_args`:
//! - `saved_home_channel` takes the merged platform block the gateway loader
//!   built (upstream calls `_merged_platform_block(get_hermes_home(), name)`).
//! - `unloaded_home_platforms` takes the normalized `platform_blocks` view and
//!   an `is_registered` predicate (upstream calls the loader and registry).
//! - the install-hint and target parser/validator callbacks are the real
//!   left-core and gateway functions, supplied by the caller. No lookup is
//!   stubbed here.
//!
//! Divergences (RULES §2):
//! - Upstream's `list(_delivery._iter_home_target_platforms())` plugin-discovery
//!   side effect happens before registry reads; the caller here passes a
//!   post-discovery registry snapshot through `is_registered`.
//! - `_primary_registration` (the gateway's primary-scope snapshot lookup) and
//!   `entry_parsed_target` / `validated_target` live in the gateway lane and
//!   are injected as `primary_parsed` / `validate` callbacks.

use std::collections::HashSet;

use serde_json::{Map, Value};

/// `_CORE_HOME_PLATFORMS` (upstream line 19): core-owned home platforms that
/// need no plugin registration.
pub const CORE_HOME_PLATFORMS: [&str; 3] = ["local", "relay", "msgraph_webhook"];

/// `(chat_id, thread_id, error)` from the upstream target functions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefTarget {
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
    pub error: Option<String>,
}

/// The gateway's `entry_parsed_target` seam (no claim = `None`).
pub type ParsedTarget<'a> = dyn Fn(&str, &str) -> Option<RefTarget> + 'a;

/// The gateway's `validated_target` seam.
pub type ValidateTarget<'a> = dyn Fn(&str, &str, &str, Option<&str>) -> RefTarget + 'a;

/// Python truthiness of a config value.
fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_none_or(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn block_home_channel(block: &Value) -> Option<&Map<String, Value>> {
    block
        .get("home_channel")
        .and_then(Value::as_object)
        .filter(|home| home.get("chat_id").is_some_and(py_truthy))
}

/// `_saved_home_channel` (upstream lines 22-31). `block` is the merged
/// platform block for the requested name; an absent/invalid block yields the
/// upstream empty `{}`.
pub fn saved_home_channel(block: Option<&Value>) -> Map<String, Value> {
    block
        .and_then(block_home_channel)
        .cloned()
        .unwrap_or_default()
}

/// `_unloaded_home_platforms` (upstream lines 34-48). `platform_blocks` is the
/// normalized config view including moved platforms; the two sets are the
/// delivery module's known and non-push-origin platforms.
pub fn unloaded_home_platforms(
    platform_blocks: &Map<String, Value>,
    known_delivery: &HashSet<String>,
    non_push_origin: &HashSet<String>,
    is_registered: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut saved: Vec<&String> = platform_blocks
        .iter()
        .filter(|(_, block)| block_home_channel(block).is_some())
        .map(|(name, _)| name)
        .collect();
    saved.sort();

    let core: HashSet<&str> = known_delivery
        .iter()
        .chain(non_push_origin.iter())
        .map(String::as_str)
        .chain(CORE_HOME_PLATFORMS)
        .collect();
    saved
        .into_iter()
        .filter(|name| !core.contains(name.as_str()) && !is_registered(name))
        .cloned()
        .collect()
}

/// `_unloaded_home_error` (upstream lines 51-57). `install_hint` is
/// `platform_install_hint(platform_name)`: an empty hint selects the generic
/// `hermes plugins list` remedy.
pub fn unloaded_home_error(platform_name: &str, install_hint: &dyn Fn(&str) -> String) -> String {
    let hint = install_hint(platform_name);
    let remedy = if hint.is_empty() {
        format!(
            ". Install or enable the plugin that provides '{platform_name}' (`hermes plugins list`)"
        )
    } else {
        hint
    };
    format!(
        "{platform_name} home channel skipped: no loaded plugin provides the platform{remedy}, or remove platforms.{platform_name}.home_channel from config.yaml"
    )
}

/// `_note_unloaded_homes` (upstream lines 60-64): append one error per name,
/// deduplicated by exact message. `None` = no `skipped` list to append to.
pub fn note_unloaded_homes<'a>(
    names: impl IntoIterator<Item = &'a str>,
    skipped: Option<&mut Vec<String>>,
    install_hint: &dyn Fn(&str) -> String,
) {
    let Some(skipped) = skipped else {
        return;
    };
    for name in names {
        let error = unloaded_home_error(name, install_hint);
        if !skipped.contains(&error) {
            skipped.push(error);
        }
    }
}

/// `moved_platform_hint` (upstream lines 66-73): the install hint for a
/// normalized platform name whose plugin is not loaded, else `""`.
pub fn moved_platform_hint(
    platform_name: &str,
    is_registered: &dyn Fn(&str) -> bool,
    install_hint: &dyn Fn(&str) -> String,
) -> String {
    let name = platform_name.trim().to_lowercase();
    if is_registered(&name) {
        String::new()
    } else {
        install_hint(&name)
    }
}

/// `_moved_platform_ref` (upstream lines 83-93): the primary's own parser wins;
/// otherwise core's generic `chat[:thread]` split, then the primary's
/// validator. `primary_parsed` returns `None` when the entry has no parser or
/// the parser does not claim the ref.
pub fn moved_platform_ref(
    platform_key: &str,
    reference: &str,
    primary_parsed: &ParsedTarget<'_>,
    validate: &ValidateTarget<'_>,
) -> RefTarget {
    if let Some(claimed) = primary_parsed(platform_key, reference) {
        return claimed;
    }
    let (chat_id, thread_id) = match reference.split_once(':') {
        Some((chat, thread)) => (chat, (!thread.is_empty()).then_some(thread)),
        None => (reference, None),
    };
    validate(platform_key, reference, chat_id, thread_id)
}
