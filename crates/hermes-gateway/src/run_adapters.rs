//! Adapter-lifecycle policy decisions from `gateway/run_adapters.py` @ a6d60ed
//! (MIT, © Nous Research): bounded-timeout selection, supervised backoff,
//! resource-claim/refusal messages, unserved-platform status, and profile
//! scope choices.
//!
//! Upstream: `tests/gateway/test_startup_connect_parallel.py`,
//! `test_launch_profile_scope_fallback.py`, `test_multiplex_adapter_registry.py`,
//! `test_multiplex_unserved_shared_ingress.py`.
//!
//! Scope: the pure decision layer of `GatewayAdapterLifecycleMixin`. The
//! connect/disconnect coroutines, reconnect watchers, handoff watcher, adapter
//! construction, and inbound handlers are not ported here: they require the
//! unported platform registry, transport adapters, session store, and runtime
//! scope types. They are not stubbed — callers apply these decisions in the
//! gateway runtime. Credential fingerprints and identity resolution are
//! injected for the same reason; this module never invents a credential or a
//! route.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// `_PLATFORM_CONNECT_TIMEOUT_SECS_DEFAULT` (`gateway/run.py:56`).
pub const PLATFORM_CONNECT_TIMEOUT_SECS_DEFAULT: f64 = 30.0;
/// `_TELEGRAM_CONNECT_TIMEOUT_SECS_DEFAULT` (`gateway/run.py:58`).
pub const TELEGRAM_CONNECT_TIMEOUT_SECS_DEFAULT: f64 = 180.0;
/// `_TELEGRAM_INITIAL_CONNECT_TIMEOUT_SECS_DEFAULT` (`gateway/run.py:65`).
pub const TELEGRAM_INITIAL_CONNECT_TIMEOUT_SECS_DEFAULT: f64 = 45.0;
/// `_ADAPTER_DISCONNECT_TIMEOUT_SECS_DEFAULT` (`gateway/run.py:66`).
pub const ADAPTER_DISCONNECT_TIMEOUT_SECS_DEFAULT: f64 = 5.0;
/// `_MAX_SUPERVISED_RESTARTS` (`gateway/run.py:3527`).
pub const MAX_SUPERVISED_RESTARTS: usize = 5;
/// `_SUPERVISED_HEALTHY_SECS` (`gateway/run.py:3529`).
pub const SUPERVISED_HEALTHY_SECS: f64 = 300.0;
/// `_SYSTEMD_BOOT_STEP_MARGIN_SECS` (`gateway/run_adapters.py:51`).
pub const SYSTEMD_BOOT_STEP_MARGIN_SECS: f64 = 30.0;

pub const TELEGRAM: &str = "telegram";
pub const WHATSAPP: &str = "whatsapp";
pub const PHOTON: &str = "photon";

/// `_UnresolvedProfileHome`: a NAMED profile whose home does not resolve.
/// Distinct from [`ProfileHome::Launch`], which is the launch profile's own
/// work (`gateway/run_adapters.py:54-65`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileHome {
    Launch,
    Unresolved,
    Path(PathBuf),
}

pub const UNRESOLVED_PROFILE_HOME: ProfileHome = ProfileHome::Unresolved;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeChoice {
    /// `contextlib.nullcontext()`: an unresolvable named profile's home is gone.
    Null,
    /// Launch profile's own scope, once this process multiplexes.
    Launch,
    /// The routed profile's scope.
    Profile,
}

/// Exclusive resource claimed by an adapter (`_adapter_credential_claim` /
/// `_adapter_listener_claim`, lines 1835-1856).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    Credential {
        platform: String,
        fingerprint: String,
    },
    Listener {
        platform: String,
        bind: String,
        port: i64,
    },
}

/// Status entry the caller publishes through `_update_platform_runtime_status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformStatus {
    pub key: String,
    pub platform_state: &'static str,
    pub error_code: &'static str,
    pub error_message: String,
}

/// `_env_timeout_override`: non-negative float from `name`, or `None` when
/// unset, blank, or unparseable. `env` is injected so tests never mutate the
/// process environment.
pub fn env_timeout_override(name: &str, env: impl Fn(&str) -> Option<String>) -> Option<f64> {
    let raw = env(name)?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    match raw.parse::<f64>() {
        Ok(value) if value.is_finite() => Some(value.max(0.0)),
        _ => {
            log::warn!("Ignoring invalid {name}={raw:?}");
            None
        }
    }
}

/// `_platform_connect_timeout_secs` (lines 160-177). An override wins; a
/// Telegram cold start gets the capped budget so `running` is not held up.
pub fn platform_connect_timeout_secs(
    platform: Option<&str>,
    initial: bool,
    override_secs: Option<f64>,
) -> f64 {
    if let Some(value) = override_secs {
        return value;
    }
    if platform != Some(TELEGRAM) {
        return PLATFORM_CONNECT_TIMEOUT_SECS_DEFAULT;
    }
    if initial {
        TELEGRAM_INITIAL_CONNECT_TIMEOUT_SECS_DEFAULT
    } else {
        TELEGRAM_CONNECT_TIMEOUT_SECS_DEFAULT
    }
}

/// `_adapter_disconnect_timeout_secs` (lines 154-158).
pub fn adapter_disconnect_timeout_secs(override_secs: Option<f64>) -> f64 {
    override_secs.unwrap_or(ADAPTER_DISCONNECT_TIMEOUT_SECS_DEFAULT)
}

/// `_supervised_backoff`: capped exponential respawn delay (line 468).
pub fn supervised_backoff(attempt: i64) -> f64 {
    (2f64).powi(attempt.min(6) as i32).min(60.0)
}

/// `_max_boot_timeout_platform`: largest initial connect budget; first wins
/// ties, as Python's `max` does (lines 996-1001).
pub fn max_boot_timeout_platform<'a>(
    platforms: impl IntoIterator<Item = &'a str>,
    timeout_for: impl Fn(&str) -> f64,
) -> Option<&'a str> {
    let mut best = None;
    let mut best_timeout = f64::NEG_INFINITY;
    for platform in platforms {
        let timeout = timeout_for(platform);
        if timeout > best_timeout {
            best = Some(platform);
            best_timeout = timeout;
        }
    }
    best
}

/// `_default_owns_platform`: live or queued-for-reconnect on the default
/// profile (line 1312).
pub fn default_owns_platform(
    platform: &str,
    live_platforms: &BTreeSet<String>,
    failed_platforms: &BTreeSet<String>,
) -> bool {
    live_platforms.contains(platform) || failed_platforms.contains(platform)
}

/// `_unserved_shared_ingress_warnings` (lines 1316-1332). WhatsApp has its own
/// per-profile remedy; a default-owned platform already serves secondaries.
pub fn unserved_shared_ingress_warnings(
    noted: &[(String, String)],
    default_owns: impl Fn(&str) -> bool,
) -> Vec<String> {
    let platforms: BTreeSet<&str> = noted
        .iter()
        .map(|(_, platform)| platform.as_str())
        .collect();
    let mut warnings = Vec::new();
    for platform in platforms {
        if platform == WHATSAPP || default_owns(platform) {
            continue;
        }
        let mut profiles: Vec<&str> = noted
            .iter()
            .filter(|(_, noted_platform)| noted_platform == platform)
            .map(|(profile, _)| profile.as_str())
            .collect();
        profiles.sort_unstable();
        warnings.push(format!(
            "{platform} is enabled in profile(s) {} but not on the default profile — the platform is not being served. Under multiplex {platform} is shared ingress: enable and configure it on the default profile, or disable it in those profiles.",
            profiles.join(", ")
        ));
    }
    warnings
}

/// `_refuse_duplicate_claim` message/code without side effects (lines
/// 1232-1269). `None` means no owner, so nothing is refused. Env-derived
/// origins name the shell variable so the two profiles are distinguishable.
pub fn duplicate_claim_refusal(
    owner: Option<&str>,
    platform: &str,
    profile_name: &str,
    kind: &str,
    owner_origin: Option<&str>,
    incoming_origin: Option<&str>,
) -> Option<PlatformStatus> {
    let owner = owner?;
    let env_derived = [owner_origin, incoming_origin]
        .iter()
        .flatten()
        .any(|origin| origin.starts_with("env "));
    let who = |name: &str, origin: Option<&str>| -> String {
        match origin {
            Some(origin) if env_derived => format!("{name} ({origin})"),
            _ => name.to_owned(),
        }
    };
    let head = format!(
        "Profile '{}' and '{}' both configure {platform} ",
        who(owner, owner_origin),
        who(profile_name, incoming_origin)
    );
    let error_message = if kind == "credential" {
        format!("{head}with the same credential. Give each profile its own {platform} credential.")
    } else {
        format!(
            "{head}sidecars on the same listener. Configure a distinct listener for profile '{profile_name}'."
        )
    };
    Some(PlatformStatus {
        key: format!("{profile_name}:{platform}"),
        platform_state: "fatal",
        error_code: if kind == "credential" {
            "duplicate_credential"
        } else {
            "duplicate_listener"
        },
        error_message,
    })
}

/// `_note_unserved_secondary_platform` status decision (lines 1271-1310).
/// Returns `None` when already noted or served through the default's shared
/// adapter. The caller logs the matching reason and publishes the status.
pub fn note_unserved_secondary_platform(
    noted: &mut BTreeSet<(String, String)>,
    profile_name: &str,
    platform: &str,
    default_owns: impl Fn(&str) -> bool,
) -> Option<PlatformStatus> {
    if !noted.insert((profile_name.to_owned(), platform.to_owned())) {
        return None;
    }
    if platform != WHATSAPP && default_owns(platform) {
        return None;
    }
    let key = format!("{profile_name}:{platform}");
    if platform == WHATSAPP {
        return Some(PlatformStatus {
            key,
            platform_state: "disabled",
            error_code: "whatsapp_unpaired",
            error_message: format!(
                "WhatsApp is not paired; pair it: hermes -p {profile_name} whatsapp"
            ),
        });
    }
    Some(PlatformStatus {
        key,
        platform_state: "disabled",
        error_code: "multiplex_shared_ingress",
        error_message: "not served under multiplex (shared ingress owned by default)".to_owned(),
    })
}

/// `_adapter_listener_claim`: only a Photon sidecar's bind+port is exclusive
/// (lines 1845-1856). Non-Photon, blank bind, or unparsable port → `None`.
pub fn listener_claim(platform: &str, bind: Option<&str>, port: Option<&str>) -> Option<Claim> {
    if platform != PHOTON {
        return None;
    }
    let bind = bind?.trim();
    if bind.is_empty() {
        return None;
    }
    let port = port?.trim().parse::<i64>().ok()?;
    Some(Claim::Listener {
        platform: platform.to_owned(),
        bind: bind.to_lowercase(),
        port,
    })
}

/// `_adapter_credential_claim`: the fingerprint comes from the owning
/// runtime's real credential reader (`_adapter_credential_fingerprint`).
pub fn credential_claim(platform: &str, fingerprint: Option<String>) -> Option<Claim> {
    fingerprint.map(|fingerprint| Claim::Credential {
        platform: platform.to_owned(),
        fingerprint,
    })
}

/// `_scope_or_null` decision: which scope the caller must bind for one body
/// (lines 1621-1640). The caller owns the actual scope object.
pub fn scope_choice(profile_home: &ProfileHome) -> ScopeChoice {
    match profile_home {
        ProfileHome::Unresolved => ScopeChoice::Null,
        ProfileHome::Launch => ScopeChoice::Launch,
        ProfileHome::Path(_) => ScopeChoice::Profile,
    }
}

/// `_routed_runtime_home` (lines 1696-1703): a secondary bot's event runs in
/// its route's runtime, except when no identity resolved or the named home is
/// gone.
pub fn routed_runtime_home(
    identity_runtime_home: Option<PathBuf>,
    profile_home: ProfileHome,
) -> ProfileHome {
    if identity_runtime_home.is_none() || profile_home == UNRESOLVED_PROFILE_HOME {
        return profile_home;
    }
    ProfileHome::Path(identity_runtime_home.expect("identity home checked"))
}

/// `_credential_claim_origin` env-name subset (`gateway/config.py:502-508`).
pub fn platform_token_env_name(platform: &str) -> Option<&'static str> {
    match platform {
        TELEGRAM => Some("TELEGRAM_BOT_TOKEN"),
        "discord" => Some("DISCORD_BOT_TOKEN"),
        "slack" => Some("SLACK_BOT_TOKEN"),
        "mattermost" => Some("MATTERMOST_TOKEN"),
        "matrix" => Some("MATRIX_ACCESS_TOKEN"),
        _ => None,
    }
}
