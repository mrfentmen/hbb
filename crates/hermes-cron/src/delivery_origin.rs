//! Relay egress discriminators carried by a cron fire's persisted job origin.
//!
//! PARITY: `cron/scheduler_delivery_origin.py` @ a6d60ed. Upstream behavior
//! test: `tests/cron/test_cron_relay_dm_origin_user_id.py`.
//!
//! Relay egress is fail-closed on a discriminator and its routing caches are
//! cold after every boot, so the persisted origin supplies them. Only the
//! origin target inherits them; a fan-out recipient is not the origin's
//! author. `setdefault` never overrides router or home stamping. `user_id` is
//! read by relay transports only.

use serde_json::{Map, Value};

/// The persisted origin discriminators for one live cron delivery target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeliveryOrigin {
    /// `t.origin_target`: false for a fan-out target.
    pub origin_target: bool,
    /// `t.origin["scope_id"]`, persisted with the job.
    pub scope_id: Option<String>,
    /// `t.origin_user_id`, read by relay transports only. The caller resolves
    /// it to None for fan-out targets (`scheduler_delivery.py:1695`).
    pub user_id: Option<String>,
    /// `t.is_relay`: true when the adapter fronts a relay connection.
    pub is_relay: bool,
}

/// Stamp the origin's `scope_id` / `user_id` onto a live send's metadata.
///
/// Both maps get the same value, and an existing key always wins. Empty
/// discriminators are not stamped, matching upstream's falsy check.
pub fn stamp_origin_discriminators(
    origin: &DeliveryOrigin,
    route_metadata: &mut Map<String, Value>,
    media_metadata: &mut Map<String, Value>,
) {
    let discriminators = [
        (
            "scope_id",
            if origin.origin_target {
                origin.scope_id.as_deref()
            } else {
                None
            },
        ),
        (
            "user_id",
            if origin.is_relay {
                origin.user_id.as_deref()
            } else {
                None
            },
        ),
    ];
    for (key, value) in discriminators {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            route_metadata
                .entry(key)
                .or_insert_with(|| Value::String(value.to_owned()));
            media_metadata
                .entry(key)
                .or_insert_with(|| Value::String(value.to_owned()));
        }
    }
}
