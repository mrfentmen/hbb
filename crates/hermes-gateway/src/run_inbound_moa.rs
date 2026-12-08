//! `/moa <prompt>`: one prompt through the default MoA preset, then restore the prior model.
//!
//! PARITY: `gateway/run_inbound_moa.py` @ a6d60ed (whole module).
//!
//! LOCAL sessions (Desktop, Ink TUI, ACP, `chat -q`) run their frozen launch route, so the preset
//! rides the admitted turn's execution; every other platform takes the one-shot session override.
//!
//! LAYERING NOTE: upstream mixes into a live `GatewayRunner` and reads ContextVars. This crate
//! does not own the runner, local policies or the config loader, so those seams are injected:
//! [`MoaHost`] is the runner plus the module-level collaborators, [`MoaEvent`] and [`MoaSource`]
//! are the inbound event and its source. Concrete implementations belong to the owning layers.
//!
//! DIVERGENCE: `default_preset()` is synchronous here (the caller's config loader is injected),
//! and `t()` resolves to the pinned English strings from `locales/en.yaml`; locale selection and
//! a real config loader are not part of this crate yet.

use std::any::Any;
use std::sync::Arc;

use serde_json::{json, Value};

/// PARITY: `hermes_cli/moa_config.py::moa_usage` (upstream line 378).
pub const MOA_USAGE: &str = "Usage: /moa <prompt>  (runs one prompt through the default MoA preset, then restores your model; pick a preset from the model picker to switch for the session)";
/// PARITY: `t("gateway.moa.prepare_failed")`, `locales/en.yaml` line 855.
pub const MOA_PREPARE_FAILED: &str = "Failed to prepare MoA turn.";
/// PARITY: `t("gateway.moa.managed_session")`, `locales/en.yaml` line 856.
pub const MOA_MANAGED_SESSION: &str = "/moa isn't available in this session: safe-mode, config-free, kanban and managed-worker sessions run every turn on their own model. Send the prompt without /moa.";
/// PARITY: `normalize_moa_config({})["default_preset"]` — the built-in fallback preset.
pub const DEFAULT_MOA_PRESET: &str = "default";
/// PARITY: `gateway/config.py::Platform.LOCAL`.
pub const LOCAL_PLATFORM: &str = "local";

/// PARITY: `(handled, reply)` returned by `_hm_cmd_moa`: `handled = false` lets the turn run.
pub type MoaOutcome = (bool, Option<String>);

/// A local session's frozen policy. Opaque here: `gateway/session_policy.py` owns its fields;
/// [`MoaHost::policy_is_managed`] asks the owner the `policy_if_managed(policy) is not None` question.
pub type LocalPolicy = Arc<dyn Any + Send + Sync>;

/// PARITY: the inbound event, mutated by the handler (`text`, `_moa_preset`) and read for `message_id`.
pub trait MoaEvent {
    /// PARITY: `event.get_command_args()` — the bare command payload, without `/moa`.
    fn command_args(&self) -> &str;
    /// PARITY: `event.message_id`, the executing admission id.
    fn message_id(&self) -> &str;
    /// PARITY: `event.text = moa_payload`.
    fn set_text(&mut self, text: String);
    /// PARITY: `event._moa_preset = preset` in `admit_moa_turn`.
    fn set_moa_preset(&mut self, preset: String);
}

/// PARITY: the inbound event's source, used for the platform checks.
pub trait MoaSource {
    fn platform(&self) -> &str;
}

/// The runner and module-level collaborators `_hm_cmd_moa` calls. Failure strings stand in for
/// upstream exceptions; the handler turns them into `MOA_PREPARE_FAILED` instead of a wrong-model turn.
pub trait MoaHost {
    /// PARITY: `await default_preset()`; `Err` is upstream's config-read exception path.
    fn default_preset(&self) -> Result<String, String>;
    /// PARITY: `policy_for_source(self, source)` — `Some` only for an authorized LOCAL session.
    fn policy_for_source(&self, source: &dyn MoaSource) -> Option<LocalPolicy>;
    /// PARITY: `active_sink() is not None` — a local `slash.exec` is capturing this command.
    fn command_sink_active(&self) -> bool;
    /// PARITY: `policy_if_managed(policy) is not None`.
    fn policy_is_managed(&self, policy: &LocalPolicy) -> bool;
    /// PARITY: `rebind_model_override(event.message_id, {"model": preset, "provider": "moa"})`.
    fn rebind_model_override(&mut self, message_id: &str, model_override: &Value) -> bool;
    /// PARITY: `runner._command_turn_admitted(event, session_key)`.
    fn command_turn_admitted(&self, event: &dyn MoaEvent, session_key: &str) -> bool;
    /// PARITY: `runner._claim_one_turn_restore(session_key)`.
    fn claim_one_turn_restore(&mut self, session_key: &str) -> Result<(), String>;
    /// PARITY: `runner._session_state(session_key).conversation.model_override = moa_override(preset)`.
    fn set_model_override(
        &mut self,
        session_key: &str,
        model_override: Value,
    ) -> Result<(), String>;
    /// PARITY: `runner._evict_cached_agent(session_key)`.
    fn evict_cached_agent(&mut self, session_key: &str) -> Result<(), String>;
}

/// PARITY: `moa_override(preset)` in `gateway/session_moa_turn.py` line 28.
fn moa_override(preset: &str) -> Value {
    json!({
        "provider": "moa",
        "model": preset,
        "base_url": "moa://local",
        // Virtual provider id, not a credential.
        "api_key": "moa-virtual-provider",
        "api_mode": "chat_completions",
    })
}

/// PARITY: `admit_moa_turn(runner, event, source, session_key, preset)` line 34.
fn admit_moa_turn(
    host: &dyn MoaHost,
    event: &mut dyn MoaEvent,
    source: &dyn MoaSource,
    session_key: &str,
    preset: &str,
) -> bool {
    if source.platform() == LOCAL_PLATFORM || !host.command_turn_admitted(&*event, session_key) {
        return false;
    }
    event.set_moa_preset(preset.to_owned());
    true
}

/// PARITY: `_moa_state = ...`, `_claim_one_turn_restore`, the override and the eviction, lines 50-54.
fn arm_one_shot(host: &mut dyn MoaHost, session_key: &str, preset: &str) -> Result<(), String> {
    host.claim_one_turn_restore(session_key)?;
    host.set_model_override(session_key, moa_override(preset))?;
    host.evict_cached_agent(session_key)
}

/// PARITY: `GatewayInboundMoaMixin._hm_cmd_moa` (upstream lines 17-58).
pub fn run_inbound_moa(
    host: &mut dyn MoaHost,
    event: &mut dyn MoaEvent,
    source: &dyn MoaSource,
    session_key: &str,
) -> MoaOutcome {
    let payload = event.command_args().trim().to_owned();
    if payload.is_empty() {
        return (true, Some(MOA_USAGE.to_owned()));
    }

    let preset = match host.default_preset() {
        Ok(preset) => preset,
        Err(err) => {
            log::warn!("/moa: config unreadable, using the default MoA preset: {err}");
            DEFAULT_MOA_PRESET.to_owned()
        }
    };

    if let Some(policy) = host.policy_for_source(source) {
        if host.command_sink_active() {
            // slash.exec submits /moa as typed; a managed worker never binds the preset.
            return if host.policy_is_managed(&policy) {
                (true, Some(MOA_MANAGED_SESSION.to_owned()))
            } else {
                (false, None)
            };
        }
        let model_override = json!({ "model": preset, "provider": "moa" });
        if !host.rebind_model_override(event.message_id(), &model_override) {
            return (true, Some(MOA_PREPARE_FAILED.to_owned()));
        }
        event.set_text(payload);
        return (false, None);
    }

    event.set_text(payload);
    if admit_moa_turn(host, event, source, session_key, &preset) {
        return (false, None); // its own admission carries the preset (#146026)
    }
    if let Err(err) = arm_one_shot(host, session_key, &preset) {
        log::warn!("/moa: could not bind the one-shot preset: {err}");
        return (true, Some(MOA_PREPARE_FAILED.to_owned()));
    }
    (false, None)
}
