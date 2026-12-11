//! Carry automation state across a compression rotation.
//!
//! PARITY: `agent/compression_automation.py` @ a6d60ed (whole module, 25
//! lines). Upstream moves three process-global, session-keyed signals to the
//! child session — the bot-to-bot chain, a prompt-cache keep-alive miss and
//! an adaptive-cache tier — then migrates the `/goal`, `/heartbeat` and
//! `/loop` sidecars unless the `RuntimeSessionStore` owner already moved them
//! atomically.
//!
//! The three registries belong to other upstream modules (`agent.bot_chain`,
//! `agent.prompt_cache_lifecycle[.tier]`) and the migrations to `hermes_cli`;
//! none has a Rust counterpart in this crate yet. They cross as
//! [`CompressionAutomationTargets`] seams (the crate's injected-loader
//! convention) instead of duplicating storage or inventing a no-op default.
//! Callers supply the real operations; this module owns the observable part:
//! carry order, the runtime-store skip, and fail-open sidecars.

/// Real operations the rotation delegates to.
///
/// Carry closures take `(old_session_id, new_session_id)` and own their
/// guards (empty ids, equal ids, missing entries) exactly as upstream does.
/// Migration closures take `(old_session_id, new_session_id)` plus the
/// `reason` for goal and loop; upstream passes `"compression"` for both.
/// An `Err` models an upstream `Exception` and is discarded by
/// [`carry_compression_automation`], as `_swallow` only logs at DEBUG.
pub struct CompressionAutomationTargets<'a> {
    pub carry_chain: &'a dyn Fn(&str, &str),
    pub carry_missed_route: &'a dyn Fn(&str, &str),
    pub carry_cache_tier: &'a dyn Fn(&str, &str),
    pub migrate_goal: &'a dyn Fn(&str, &str, &str) -> Result<(), String>,
    pub migrate_heartbeat: &'a dyn Fn(&str, &str) -> Result<(), String>,
    pub migrate_loop: &'a dyn Fn(&str, &str, &str) -> Result<(), String>,
}

/// Carry in-process automation state and, unless already owned by a runtime
/// session store, migrate the automation sidecars.
///
/// PARITY: `carry_compression_automation` (upstream lines 4-25).
/// `new_session_id` is `agent.session_id` at call time and
/// `runtime_session_store` is `isinstance(agent._session_db, RuntimeSessionStore)`.
pub fn carry_compression_automation(
    new_session_id: &str,
    old_session_id: &str,
    runtime_session_store: bool,
    targets: &CompressionAutomationTargets<'_>,
) {
    (targets.carry_chain)(old_session_id, new_session_id);
    (targets.carry_missed_route)(old_session_id, new_session_id);
    (targets.carry_cache_tier)(old_session_id, new_session_id);
    if runtime_session_store {
        return;
    }
    let _ = (targets.migrate_goal)(old_session_id, new_session_id, "compression");
    let _ = (targets.migrate_heartbeat)(old_session_id, new_session_id);
    let _ = (targets.migrate_loop)(old_session_id, new_session_id, "compression");
}
