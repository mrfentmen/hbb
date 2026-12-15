//! Redaction: no secret value appears in a masked view or in a
//! `Debug` rendering, on any config path.

use std::fs;
use std::path::PathBuf;

use hermes_config::home::resolve_home_from;
use hermes_config::{load, masked_view, Config};

fn load_text(text: &str) -> (Config, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "hermes-config-redact-{}-{}",
        std::process::id(),
        text.len()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("config.yaml"), text).unwrap();
    let home = resolve_home_from(Some(root.to_string_lossy().into_owned()), None, None).unwrap();
    (load(&home).unwrap(), root)
}

#[test]
fn masked_view_never_prints_secrets() {
    let (cfg, root) = load_text(
        "model:\n  default: m\n  api_key: sk-live-secret-1\n  aliases:\n    x:\n      api_key: sk-live-secret-2\ngateway:\n  api_server:\n    token: tok-live-secret-3\n",
    );
    let view = masked_view(&cfg);
    for secret in ["sk-live-secret-1", "sk-live-secret-2", "tok-live-secret-3"] {
        assert!(
            !view.contains(secret),
            "secret leaked into masked view: {secret}"
        );
    }
    assert!(view.contains("default: m"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn debug_rendering_never_prints_secrets() {
    let (cfg, root) = load_text("model:\n  default: m\n  api_key: sk-live-secret-9\n");
    let shown = format!("{cfg:?}");
    assert!(!shown.contains("sk-live-secret-9"));
    assert!(shown.contains("model_api_key_present"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn non_secret_values_survive_masking() {
    let (cfg, root) = load_text(
        "model:\n  default: m\n  base_url: https://example.invalid\n  aliases:\n    mistral:\n      key_env: MISTRAL_API_KEY\n",
    );
    let view = masked_view(&cfg);
    assert!(view.contains("base_url: https://example.invalid"));
    assert!(view.contains("key_env: MISTRAL_API_KEY"));
    let _ = fs::remove_dir_all(&root);
}
