//! Per-profile view of `hermes_cli.models`' module-level catalog slots.
//!
//! PARITY: `hermes_cli/models_profile_cache.py` @ a6d60ed. PORT SEAM: the
//! Python module attribute becomes a `ProfileSlots` map; the caller supplies
//! the active home override and home key, so this crate need not depend on
//! the unported `hermes_constants` process globals.

use std::collections::HashMap;

use serde_json::Value;

/// Slots split between the launch profile and each routed home.
#[derive(Debug, Default)]
pub struct ProfileSlots {
    launch: HashMap<String, Value>,
    by_home: HashMap<(String, String), Value>,
}

impl ProfileSlots {
    /// `module.<attr>` without an override; a routed home's cold value under
    /// one. A missing launch slot is `None` (Python raises `AttributeError`).
    pub fn get(
        &self,
        attr: &str,
        default: Value,
        home_override: Option<&str>,
        home_key: &str,
    ) -> Option<Value> {
        match home_override {
            None => self.launch.get(attr).cloned(),
            Some(_) => Some(
                self.by_home
                    .get(&(home_key.to_string(), attr.to_string()))
                    .cloned()
                    .unwrap_or(default),
            ),
        }
    }

    /// Write the launch slot without an override, or the routed home's slot.
    pub fn set(&mut self, attr: &str, value: Value, home_override: Option<&str>, home_key: &str) {
        match home_override {
            None => {
                self.launch.insert(attr.to_string(), value);
            }
            Some(_) => {
                self.by_home
                    .insert((home_key.to_string(), attr.to_string()), value);
            }
        }
    }
}
