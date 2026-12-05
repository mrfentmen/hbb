//! Masked display and secret redaction for every config path.
//!
//! A key is treated as secret when its last segment names a credential:
//! `api_key` (or anything ending in `_api_key`), `*_token`,
//! `password`, or `secret`. Environment-variable *names* such as
//! `model.aliases.<name>.key_env` are not values and are not masked.
//! Masked output replaces the value with `****`; the real value is
//! never written to a string, log line, or error by this module.

use crate::load::Config;
use crate::yaml::Value;

/// Whether the last segment of a dotted key names a secret value.
pub fn is_secret_key(key: &str) -> bool {
    let last = key.rsplit('.').next().unwrap_or(key).to_ascii_lowercase();
    last == "api_key"
        || last.ends_with("_api_key")
        || last.ends_with("_token")
        || last == "token"
        || last == "password"
        || last == "secret"
        || last == "access_token"
        || last == "auth_token"
}

/// The placeholder shown in place of a secret value.
pub const MASK: &str = "****";

/// A copy of a document with every secret value replaced by `****`.
/// Structure, key order, and non-secret values are unchanged.
pub fn mask_document(value: &Value) -> Value {
    mask_at(value, "")
}

fn mask_at(value: &Value, path: &str) -> Value {
    match value {
        Value::Map(pairs) => Value::Map(
            pairs
                .iter()
                .map(|(k, v)| {
                    let child_path = if path.is_empty() {
                        k.clone()
                    } else {
                        format!("{path}.{k}")
                    };
                    (k.clone(), mask_at(v, &child_path))
                })
                .collect(),
        ),
        Value::List(items) => Value::List(items.iter().map(|item| mask_at(item, path)).collect()),
        other => {
            if is_secret_key(path) {
                Value::Str(MASK.to_string())
            } else {
                other.clone()
            }
        }
    }
}

/// The masked view of a loaded config, as YAML text. This is what
/// `hbb config show --masked` prints. No secret value appears in the
/// output.
pub fn masked_view(config: &Config) -> String {
    crate::yaml::to_yaml(&mask_document(config.document()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::resolve_home_from;
    use crate::load::Config;

    fn load_from(text: &str) -> Config {
        let root = std::env::temp_dir().join(format!(
            "hermes-config-mask-{}-{}",
            std::process::id(),
            text.len()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("config.yaml"), text).unwrap();
        let home =
            resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
        let cfg = Config::load(&home).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        cfg
    }

    #[test]
    fn secret_keys_are_masked() {
        assert!(is_secret_key("model.api_key"));
        assert!(is_secret_key("foo.custom_api_key"));
        assert!(is_secret_key("auth.access_token"));
        assert!(is_secret_key("password"));
        assert!(!is_secret_key("model.base_url"));
        assert!(!is_secret_key("model.aliases.mistral.key_env"));
        assert!(!is_secret_key("model.provider"));
    }

    #[test]
    fn masked_view_hides_values_but_keeps_structure() {
        let cfg = load_from(
            "model:\n  default: m\n  provider: p\n  api_key: sk-do-not-print\n  aliases:\n    mistral:\n      key_env: MISTRAL_API_KEY\nagent:\n  max_turns: 150\n",
        );
        let view = masked_view(&cfg);
        assert!(!view.contains("sk-do-not-print"));
        assert!(view.contains("api_key: \"****\""));
        assert!(view.contains("default: m"));
        assert!(view.contains("key_env: MISTRAL_API_KEY"));
        assert!(view.contains("max_turns: 150"));
    }
}
