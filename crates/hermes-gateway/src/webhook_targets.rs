//! Saved webhook `deliver` targets the gateway can dispatch.
//!
//! PARITY: `gateway/webhook_targets.py` @ a6d60ed (whole module).
//!
//! One side-effect-free check shared by the webhook adapter (route load) and
//! `hermes webhook` (subscribe / list). Plugin discovery stays with the caller.
//! A platform that left core for a catalog plugin stays dispatchable before
//! that plugin registers: a secondary profile's plugin may not be in this
//! process's registry, and a skipped route is not re-read until its file
//! changes. Without the plugin, delivery fails naming the install.

use std::collections::HashSet;
use std::sync::{OnceLock, RwLock};

use serde_json::Value;

/// PARITY: `BUILTIN_DELIVER_PLATFORMS` (upstream lines 6-12).
pub const BUILTIN_DELIVER_PLATFORMS: &[&str] = &[
    "telegram",
    "discord",
    "slack",
    "signal",
    "sms",
    "whatsapp",
    "matrix",
    "mattermost",
    "email",
    "bluebubbles",
    "qqbot",
];

/// The `platform` field of every `LEFT_CORE` row in
/// `hermes_cli/left_core_migration/rows.py` @ a6d60ed. Upstream reads that
/// table at call time; this port pins its platform names here so the check
/// stays side-effect-free and needs no Python/runtime dependency.
pub const LEFT_CORE_PLATFORMS: &[&str] = &[
    "homeassistant",
    "yuanbao",
    "dingtalk",
    "wecom",
    "wecom_callback",
    "weixin",
    "qqbot",
    "feishu",
];

/// PARITY: `_NON_PLATFORM_TARGETS` (upstream line 13).
const NON_PLATFORM_TARGETS: &[&str] = &["log", "github_comment"];

static REGISTERED: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();

fn registry() -> &'static RwLock<HashSet<String>> {
    REGISTERED.get_or_init(|| RwLock::new(HashSet::new()))
}

/// Record a plugin platform registration (the gateway's
/// `platform_registry.register` seam). Idempotent, as upstream is for the
/// same name registered twice.
pub fn register_platform(name: impl Into<String>) {
    registry().write().unwrap().insert(name.into());
}

/// Remove a plugin platform registration (`platform_registry.unregister`).
pub fn unregister_platform(name: &str) {
    registry().write().unwrap().remove(name);
}

/// PARITY: `platform_registry.is_registered(name)` (upstream lines 26-28).
/// The upstream import is wrapped in `suppress(Exception)`; this seam is
/// always available, so the fail-open arm is unreachable here.
pub fn is_registered(name: &str) -> bool {
    registry().read().unwrap().contains(name)
}

/// PARITY: `is_known_platform` (upstream lines 16-29). Built-in names,
/// left-core platform names, and plugin-registered platforms are all known.
pub fn is_known_platform(name: &str) -> bool {
    BUILTIN_DELIVER_PLATFORMS.contains(&name)
        || LEFT_CORE_PLATFORMS.contains(&name)
        || is_registered(name)
}

/// A saved `deliver` value. Python's `object` is either a string or a
/// non-string scalar/container; only the string form can name a target.
pub trait DeliverTarget {
    fn deliver_target_str(&self) -> Option<&str>;
}

impl DeliverTarget for &str {
    fn deliver_target_str(&self) -> Option<&str> {
        Some(*self)
    }
}

impl DeliverTarget for String {
    fn deliver_target_str(&self) -> Option<&str> {
        Some(self.as_str())
    }
}

impl DeliverTarget for &String {
    fn deliver_target_str(&self) -> Option<&str> {
        Some(self.as_str())
    }
}

impl DeliverTarget for Value {
    fn deliver_target_str(&self) -> Option<&str> {
        self.as_str()
    }
}

impl DeliverTarget for &Value {
    fn deliver_target_str(&self) -> Option<&str> {
        (**self).as_str()
    }
}

/// PARITY: `is_dispatchable_target` (upstream lines 32-34). A hand-edited
/// non-string `deliver` is never dispatchable, even if its rendered text
/// would name a valid platform.
pub fn is_dispatchable_target<T: DeliverTarget>(target: T) -> bool {
    let Some(name) = target.deliver_target_str() else {
        return false;
    };
    NON_PLATFORM_TARGETS.contains(&name) || is_known_platform(name)
}
