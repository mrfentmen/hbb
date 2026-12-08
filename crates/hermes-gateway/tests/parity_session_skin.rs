//! Parity tests for `gateway/session_skin.py` @ a6d60ed, mirroring upstream
//! `tests/gateway/test_runtime_describe_skin.py` plus the skin-engine payload
//! contract (built-in resolution, user override, fail-closed defaults).

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde_json::Value;

use hermes_gateway::session_skin::resolved_skin;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_hermes_home<F: FnOnce(&Path)>(f: F) {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let td = tempfile::TempDir::new().unwrap();
    let home = td.path().join(".hermes");
    fs::create_dir_all(&home).unwrap();
    let previous = std::env::var_os("HERMES_HOME");
    // SAFETY: env mutation serialized by ENV_LOCK across tests in this binary.
    unsafe { std::env::set_var("HERMES_HOME", &home) };
    f(&home);
    unsafe {
        match previous {
            Some(value) => std::env::set_var("HERMES_HOME", value),
            None => std::env::remove_var("HERMES_HOME"),
        }
    }
}

#[test]
fn resolves_configured_builtin_skin() {
    with_hermes_home(|home| {
        fs::write(home.join("config.yaml"), "display:\n  skin: ares\n").unwrap();

        let skin = resolved_skin();
        assert_eq!(skin["name"], "ares");
        assert_eq!(skin["colors"]["banner_title"], "#C7A96B");
        assert!(skin["colors"].as_object().unwrap().len() >= 20);
        assert!(skin["branding"]
            .as_object()
            .unwrap()
            .contains_key("agent_name"));
        assert_eq!(skin["help_header"], "(⚔) Available Commands");
        assert_eq!(skin["tool_prefix"], "╎");
        for key in [
            "name",
            "colors",
            "light_colors",
            "dark_colors",
            "branding",
            "banner_logo",
            "banner_hero",
            "tool_prefix",
            "help_header",
            "customCSS",
        ] {
            assert!(skin.get(key).is_some(), "missing {key}");
        }
    });
}

#[test]
fn user_skin_overrides_builtin_and_caps_custom_css() {
    with_hermes_home(|home| {
        fs::write(home.join("config.yaml"), "display:\n  skin: custom\n").unwrap();
        let skins = home.join("skins");
        fs::create_dir_all(&skins).unwrap();
        let css = "x".repeat(32_769);
        fs::write(
            skins.join("custom.yaml"),
            format!(
                "name: custom\n\
                 colors:\n  banner_title: '#123456'\n\
                 light_colors:\n  banner_title: '#abcdef'\n\
                 branding:\n  help_header: custom help\n\
                 customCSS: '  {css}  '\n"
            ),
        )
        .unwrap();

        let skin = resolved_skin();
        assert_eq!(skin["name"], "custom");
        assert_eq!(skin["colors"]["banner_title"], "#123456");
        // colors and branding inherit from `default`; palettes do not.
        assert_eq!(skin["colors"]["banner_border"], "#CD7F32");
        assert_eq!(skin["light_colors"].as_object().unwrap().len(), 1);
        assert_eq!(skin["dark_colors"], Value::Object(Default::default()));
        assert_eq!(skin["branding"]["agent_name"], "Hermes Agent");
        assert_eq!(skin["help_header"], "custom help");
        assert_eq!(skin["banner_logo"], "");
        assert_eq!(skin["customCSS"].as_str().unwrap().chars().count(), 32_768);
    });
}

#[test]
fn broken_config_is_empty_but_missing_config_is_default() {
    with_hermes_home(|_home| {
        let skin = resolved_skin();
        assert_eq!(skin["name"], "default");
        assert!(!skin["colors"].as_object().unwrap().is_empty());
    });

    with_hermes_home(|home| {
        fs::write(home.join("config.yaml"), "display: [unterminated").unwrap();
        assert!(resolved_skin().as_object().unwrap().is_empty());
    });
}

#[test]
fn unsafe_skin_name_falls_back_to_default() {
    with_hermes_home(|home| {
        fs::write(home.join("config.yaml"), "display:\n  skin: ../outside\n").unwrap();
        let skin = resolved_skin();
        assert_eq!(skin["name"], "default");
        assert!(!skin["colors"].as_object().unwrap().is_empty());
    });
}
