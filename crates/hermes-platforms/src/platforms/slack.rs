//! Slack platform package entry (P4).
//!
//! PARITY: `plugins/platforms/slack/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values below
//! are independent literals from `plugins/platforms/slack/adapter.py`
//! `register()` (lines 6632+): name, label, required env, install hint.
//! The adapter body (`SlackAdapter`, check/setup/standalone fns) is a
//! separate missing row; `register` here records the entry contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="slack", …)`.
pub const PLATFORM_NAME: &str = "slack";

// PARITY: `register(ctx)` entry point (upstream `adapter.py:6632`).
/// Package entry point — registers Slack with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Slack".to_string(),
        required_env: vec!["SLACK_BOT_TOKEN".to_string(), "SLACK_APP_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Slack support.".to_string(),
    });
}

// PARITY: `plugins/platforms/slack/adapter_hint.py` @ a6d60ed (12 LOC).
// System-prompt platform hint bytes, kept out of the adapter facade
// upstream. These bytes land in every cached system prompt for this
// platform: edit deliberately (upstream warning kept).
pub mod adapter_hint {
    /// PARITY: `PLATFORM_HINT` — appended to the Slack system prompt verbatim.
    pub const PLATFORM_HINT: &str = "You are in a Slack workspace communicating with your user. Standard markdown is auto-converted to Slack formatting (bold, headers, links, code); tables are NOT supported — use bullet lists or labeled lines. You can send media files natively: include MEDIA:/absolute/path/to/file in your response. Images (.png, .jpg, .webp) are uploaded as photo attachments, audio as file attachments. You can also include image URLs in markdown format ![alt](url) and they will be uploaded as attachments.";
}
