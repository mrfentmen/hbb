//! Rust parity tests for `hermes_cli.platforms` @ a6d60ed.
//!
//! No dedicated upstream test file at the pin; these cases pin the builtin
//! order, exact labels/toolsets, plugin labels, duplicate suppression, and
//! fallbacks.

use hermes_cli::platforms::{
    get_all_platforms, get_all_platforms_with_plugins, platform_label, platform_label_with_plugin,
    PluginPlatform,
};

const KEYS: &[&str] = &[
    "cli",
    "telegram",
    "discord",
    "slack",
    "whatsapp",
    "whatsapp_cloud",
    "signal",
    "bluebubbles",
    "email",
    "mattermost",
    "matrix",
    "webhook",
    "api_server",
    "cron",
];

#[test]
fn builtins_keep_upstream_order_and_exact_metadata() {
    let platforms = get_all_platforms();
    let keys: Vec<&str> = platforms.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, KEYS);

    assert_eq!(platforms[0].1.label, "🖥️  CLI");
    assert_eq!(platforms[0].1.default_toolset, "hermes-cli");
    assert_eq!(platforms[5].1.label, "📱 WhatsApp Business (Cloud)");
    assert_eq!(platforms[5].1.default_toolset, "hermes-whatsapp");
    assert_eq!(platforms[12].1.label, "🌐 API Server");
    assert_eq!(platforms[12].1.default_toolset, "hermes-api-server");
}

#[test]
fn platform_label_returns_builtin_label_or_default() {
    assert_eq!(platform_label("discord", "fallback"), "💬 Discord");
    assert_eq!(
        platform_label("whatsapp_cloud", "fallback"),
        "📱 WhatsApp Business (Cloud)"
    );
    assert_eq!(platform_label("unknown", "fallback"), "fallback");
    assert_eq!(platform_label("unknown", ""), "");
}

#[test]
fn plugin_label_uses_two_spaces_when_an_emoji_is_present() {
    let plugin = PluginPlatform {
        name: "irc",
        emoji: "💬",
        label: "IRC",
    };
    assert_eq!(
        platform_label_with_plugin("irc", "fallback", Some(&plugin)),
        "💬  IRC"
    );
    let plain = PluginPlatform {
        name: "irc",
        emoji: "",
        label: "IRC",
    };
    assert_eq!(
        platform_label_with_plugin("irc", "fallback", Some(&plain)),
        "IRC"
    );
}

#[test]
fn builtin_key_wins_over_a_plugin_with_the_same_name() {
    let plugin = PluginPlatform {
        name: "cli",
        emoji: "X",
        label: "Plugin CLI",
    };
    assert_eq!(
        platform_label_with_plugin("cli", "fallback", Some(&plugin)),
        "🖥️  CLI"
    );
}

#[test]
fn plugin_platforms_append_after_builtins_and_skip_duplicates() {
    let plugins = [
        PluginPlatform {
            name: "irc",
            emoji: "💬",
            label: "IRC",
        },
        PluginPlatform {
            name: "cli",
            emoji: "",
            label: "Duplicate",
        },
    ];
    let merged = get_all_platforms_with_plugins(&plugins);
    assert_eq!(merged.len(), KEYS.len() + 1);
    assert_eq!(merged.last().unwrap().0, "irc");
    assert_eq!(merged.last().unwrap().1.label, "💬  IRC");
    assert_eq!(merged.last().unwrap().1.default_toolset, "hermes-irc");
}
