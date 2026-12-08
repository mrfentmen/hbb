//! Platform scope rules for configured toolsets.
//!
//! PARITY: hermes_cli/toolset_scope.py @ a6d60ed
//! (`_TOOLSET_PLATFORM_RESTRICTIONS`, `toolset_allowed_for_platform`).

/// Toolsets with a restriction entry are available only on named platforms.
/// Unrestricted toolsets are available everywhere.
pub fn toolset_allowed_for_platform(ts_key: &str, platform: &str) -> bool {
    match ts_key {
        "discord" | "discord_admin" => platform == "discord",
        _ => true,
    }
}
