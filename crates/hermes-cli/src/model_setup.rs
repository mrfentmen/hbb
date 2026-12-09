//! Public helpers for a provider plugin's own `hermes model` step.
//!
//! PARITY: `hermes_cli/model_setup.py` @ a6d60ed (whole module), delegating
//! to `_persist_model` / `_note_setup_failure` in
//! `model_setup_flows_common.py` (lines 21-25, 100-117) and
//! `clear_model_endpoint_credentials` in `hermes_cli/config.py`
//! (lines 761-784). The config load/save, model-choice record, OAuth
//! deactivation, and setup metric are other modules' doors; they enter
//! as the injected [`ModelSetupIO`] seam. The section build order and
//! the credential scrub are this module's logic.

use serde_json::{Map, Value};

/// The config doors `_persist_model` walks through, in upstream order:
/// record the choice, open the section, save, deactivate.
pub trait ModelSetupIO {
    /// Record *selected* as the model choice (`_save_model_choice`).
    fn save_model_choice(&self, selected: &str);
    /// Open the config's model section (``_load_config_model_section``):
    /// the live section map, or a fresh `{}` when absent/non-dict.
    fn load_model_section(&self) -> Map<String, Value>;
    /// Persist the whole config (`save_config`) then deactivate the
    /// previously active OAuth provider (`deactivate_provider`).
    fn commit(&self, cfg_model_section: &Map<String, Value>);
    /// Record why a flow ends without a pick, for the opt-in
    /// provider-setup metric; a no-op outside a tracked flow
    /// (`note_provider_setup_failure`).
    fn note_setup_failure(&self, failure_class: &str);
}

/// Remove stale inline endpoint credentials from a model config section.
///
/// PARITY: `clear_model_endpoint_credentials` — `api_key` is valid only
/// for explicit custom endpoints; built-in providers resolve credentials
/// from env/auth.json/the pool. `key_env` / `api_key_env` are credential
/// *pointers* written by custom-endpoint activation; leaving them behind
/// on a provider switch routes the new provider's requests to the old
/// endpoint's env var, so they clear under the same flag.
pub fn clear_model_endpoint_credentials(
    model: &mut Map<String, Value>,
    clear_api_key: bool,
    clear_api_mode: bool,
    clear_base_url: bool,
) {
    if clear_api_key {
        for key in ["api_key", "api", "key_env", "api_key_env"] {
            model.shift_remove(key);
        }
    }
    if clear_api_mode {
        model.shift_remove("api_mode");
    }
    if clear_base_url {
        model.shift_remove("base_url");
    }
}

/// Save *model* on *provider* as the default; returns the saved section.
///
/// PARITY: `persist_model_selection` -> `_persist_model` with no drops:
/// record the choice, open the section, set `provider`, then `base_url`
/// and `api_mode` when given (that order is the config.yaml key order),
/// scrub inline endpoint credentials — `api_mode` included, since
/// upstream's default here is `clear_api_mode=True` — then save and
/// deactivate the previously active OAuth provider.
pub fn persist_model_selection(
    io: &dyn ModelSetupIO,
    model: &str,
    provider: &str,
    base_url: Option<&str>,
    api_mode: Option<&str>,
) -> Map<String, Value> {
    io.save_model_choice(model);
    let mut section = io.load_model_section();
    section.insert("provider".into(), Value::String(provider.to_string()));
    if let Some(base_url) = base_url {
        section.insert("base_url".into(), Value::String(base_url.to_string()));
    }
    if let Some(api_mode) = api_mode {
        section.insert("api_mode".into(), Value::String(api_mode.to_string()));
    }
    clear_model_endpoint_credentials(&mut section, true, true, false);
    io.commit(&section);
    section
}

/// Record why the flow ends without a pick (`"auth"`, `"no_models"`, ...)
/// for the opt-in provider-setup metric; a no-op outside a tracked
/// `hermes model` / setup flow.
///
/// PARITY: `note_setup_failure` -> `_note_setup_failure`.
pub fn note_setup_failure(io: &dyn ModelSetupIO, failure_class: &str) {
    io.note_setup_failure(failure_class);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        events: RefCell<Vec<String>>,
        section: RefCell<Map<String, Value>>,
        committed: RefCell<Option<Map<String, Value>>>,
    }

    impl ModelSetupIO for Recorder {
        fn save_model_choice(&self, selected: &str) {
            self.events.borrow_mut().push(format!("choice:{selected}"));
        }
        fn load_model_section(&self) -> Map<String, Value> {
            self.section.borrow().clone()
        }
        fn commit(&self, section: &Map<String, Value>) {
            self.events.borrow_mut().push("commit".into());
            *self.committed.borrow_mut() = Some(section.clone());
        }
        fn note_setup_failure(&self, failure_class: &str) {
            self.events.borrow_mut().push(format!("failure:{failure_class}"));
        }
    }

    #[test]
    fn persist_writes_section_in_order_and_scrubs_credentials() {
        let rec = Recorder::default();
        // Stale leftovers from a previous custom-endpoint activation.
        *rec.section.borrow_mut() = [
            ("api_key".into(), Value::String("sk-old".into())),
            ("key_env".into(), Value::String("OLD_KEY".into())),
            ("base_url".into(), Value::String("https://old".into())),
        ]
        .into_iter()
        .collect();
        let saved = persist_model_selection(
            &rec,
            "gpt-x",
            "prov",
            Some("https://api.example"),
            Some("chat_completions"),
        );
        assert_eq!(rec.events.borrow().as_slice(), ["choice:gpt-x", "commit"]);
        // provider, then base_url (api_mode scrubbed by the default clear).
        let keys: Vec<&str> = saved.keys().map(String::as_str).collect();
        assert_eq!(keys, ["provider", "base_url"]);
        assert_eq!(saved["provider"], json!("prov"));
        assert_eq!(saved["base_url"], json!("https://api.example"));
        assert_eq!(rec.committed.borrow().as_ref(), Some(&saved));
    }

    #[test]
    fn persist_without_endpoint_fields_omits_them() {
        let rec = Recorder::default();
        let saved = persist_model_selection(&rec, "m", "p", None, None);
        assert_eq!(saved.keys().collect::<Vec<_>>(), vec!["provider"]);
    }

    #[test]
    fn credential_scrub_flags_match_upstream_gating() {
        let mut section: Map<String, Value> = [
            ("api_key".into(), json!("k")),
            ("api".into(), json!("k")),
            ("key_env".into(), json!("E")),
            ("api_key_env".into(), json!("E")),
            ("api_mode".into(), json!("m")),
            ("base_url".into(), json!("u")),
            ("provider".into(), json!("p")),
        ]
        .into_iter()
        .collect();
        clear_model_endpoint_credentials(&mut section, false, false, false);
        assert_eq!(section.len(), 7);
        clear_model_endpoint_credentials(&mut section, true, false, true);
        assert_eq!(section.keys().collect::<Vec<_>>(), vec!["api_mode", "provider"]);
    }

    #[test]
    fn note_setup_failure_forwards_class() {
        let rec = Recorder::default();
        note_setup_failure(&rec, "no_models");
        assert_eq!(rec.events.borrow().as_slice(), ["failure:no_models"]);
    }
}

use serde_json::json;
