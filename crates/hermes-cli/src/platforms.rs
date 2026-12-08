//! Shared platform registry for Hermes Agent.
//!
//! PARITY: `hermes_cli/platforms.py` @ a6d60ed. PORT SEAM: the upstream
//! module reaches the gateway plugin registry lazily; callers here pass the
//! resolved plugin entry, keeping this crate free of a gateway dependency.

/// Metadata for a single platform entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    pub label: String,
    pub default_toolset: String,
}

/// A gateway plugin-registered platform entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPlatform<'a> {
    pub name: &'a str,
    pub emoji: &'a str,
    pub label: &'a str,
}

/// Builtins in menu order: `(key, label, default_toolset)`.
const BUILTINS: &[(&str, &str, &str)] = &[
    ("cli", "🖥️  CLI", "hermes-cli"),
    ("telegram", "📱 Telegram", "hermes-telegram"),
    ("discord", "💬 Discord", "hermes-discord"),
    ("slack", "💼 Slack", "hermes-slack"),
    ("whatsapp", "📱 WhatsApp", "hermes-whatsapp"),
    (
        "whatsapp_cloud",
        "📱 WhatsApp Business (Cloud)",
        "hermes-whatsapp",
    ),
    ("signal", "📡 Signal", "hermes-signal"),
    ("bluebubbles", "💙 BlueBubbles", "hermes-bluebubbles"),
    ("email", "📧 Email", "hermes-email"),
    ("mattermost", "💬 Mattermost", "hermes-mattermost"),
    ("matrix", "💬 Matrix", "hermes-matrix"),
    ("webhook", "🔗 Webhook", "hermes-webhook"),
    ("api_server", "🌐 API Server", "hermes-api-server"),
    ("cron", "⏰ Cron", "hermes-cron"),
];

fn builtin_platforms() -> Vec<(String, PlatformInfo)> {
    BUILTINS
        .iter()
        .map(|(key, label, toolset)| {
            (
                (*key).to_string(),
                PlatformInfo {
                    label: (*label).to_string(),
                    default_toolset: (*toolset).to_string(),
                },
            )
        })
        .collect()
}

fn plugin_label(entry: &PluginPlatform<'_>) -> String {
    if entry.emoji.is_empty() {
        entry.label.to_string()
    } else {
        format!("{}  {}", entry.emoji, entry.label)
    }
}

/// Return the display label for a builtin platform key, or `default`.
pub fn platform_label(key: &str, default: &str) -> String {
    platform_label_with_plugin(key, default, None)
}

/// Return the display label for a builtin or plugin platform key, or
/// `default`.
pub fn platform_label_with_plugin(
    key: &str,
    default: &str,
    plugin: Option<&PluginPlatform<'_>>,
) -> String {
    if let Some((_, label, _)) = BUILTINS.iter().find(|(name, _, _)| *name == key) {
        return (*label).to_string();
    }
    if let Some(entry) = plugin.filter(|entry| entry.name == key) {
        return plugin_label(entry);
    }
    default.to_string()
}

/// Builtins plus plugin-registered platforms, appended after builtins.
pub fn get_all_platforms_with_plugins(plugins: &[PluginPlatform<'_>]) -> Vec<(String, PlatformInfo)> {
    let mut merged = builtin_platforms();
    for entry in plugins {
        if merged.iter().any(|(name, _)| name.as_str() == entry.name) {
            continue;
        }
        merged.push((
            entry.name.to_string(),
            PlatformInfo {
                label: plugin_label(entry),
                default_toolset: format!("hermes-{}", entry.name),
            },
        ));
    }
    merged
}

/// The builtin platform registry in menu order.
pub fn get_all_platforms() -> Vec<(String, PlatformInfo)> {
    get_all_platforms_with_plugins(&[])
}
