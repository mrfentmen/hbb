//! Discord platform package entry (P4).
//!
//! PARITY: `plugins/platforms/discord/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="discord", …)`.
pub const PLATFORM_NAME: &str = "discord";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Discord with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Discord".to_string(),
        required_env: vec!["DISCORD_BOT_TOKEN".to_string()],
        install_hint: "Run `hermes setup` to install Discord support.".to_string(),
    });
}

// PARITY: `plugins/platforms/discord/adapter_authorization.py` @ a6d60ed (55 LOC).
// Author classification and fresh membership checks for owner-held durable native inputs.
// This crate never reads the process environment or opens sockets: callers inject the
// profile-scoped gate env, the config the loader built, and the live Discord client.
pub mod adapter_authorization {
    use serde_json::Value;
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Duration;

    /// Upstream `DISCORD_ALLOWED_ROLES`: scoped env beats config extra.
    pub const ALLOWED_ROLES_ENV: &str = "DISCORD_ALLOWED_ROLES";
    /// Upstream `allowed_roles` on the current Discord `PlatformConfig.extra`.
    pub const ALLOWED_ROLES_KEY: &str = "allowed_roles";
    /// Upstream `asyncio.wait_for(guild.fetch_member(uid), timeout=10)`.
    pub const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

    /// Author flags the classification reads. `bot` is optional on webhook posts.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Author {
        pub bot: bool,
    }

    /// Message shape `is_automated_message` reads.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Message {
        pub author: Option<Author>,
        pub webhook_id: Option<u64>,
    }

    /// True for bot- or webhook-authored messages. `webhook_id` is load-bearing:
    /// Discord only guarantees it on webhook posts, where `author.bot` may be
    /// absent, so `bot` alone admits a flagless webhook as a person.
    pub fn is_automated_message(message: &Message) -> bool {
        message.author.is_some_and(|a| a.bot) || message.webhook_id.is_some()
    }

    /// One gate value from `PlatformConfig.extra` (YAML scalar or list).
    #[derive(Debug, Clone, PartialEq)]
    pub enum GateValue {
        Text(String),
        List(Vec<String>),
    }

    /// Observable half of the Discord `PlatformConfig` the gate resolver reads.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub struct DiscordPlatformConfig {
        pub extra: BTreeMap<String, GateValue>,
    }

    /// Ingress source subset role re-authorization reads.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AuthSource {
        pub chat_type: String,
        pub scope_id: Option<String>,
        pub user_id: String,
    }

    /// Upstream `policy()`'s `(roles, guild_id)` pair. Equality here is the
    /// post-fetch revocation check: a changed role set or guild fails closed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct AuthorizationPolicy {
        pub roles: BTreeSet<u64>,
        pub guild_id: Option<u64>,
    }

    /// Upstream `_gate_csv_set`: decode a JSON list literal, else comma-split.
    fn gate_csv_set(raw: Option<&GateValue>) -> Vec<String> {
        match raw {
            None => Vec::new(),
            Some(GateValue::List(items)) => items
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            Some(GateValue::Text(raw)) => {
                let trimmed = raw.trim();
                if trimmed.starts_with('[') {
                    if let Ok(parts) = serde_json::from_str::<Vec<Value>>(trimmed) {
                        return parts
                            .iter()
                            .map(|v| {
                                v.as_str()
                                    .map(str::to_string)
                                    .unwrap_or_else(|| v.to_string())
                            })
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                }
                trimmed
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }
        }
    }

    /// Resolve the gate the way ingress does: current transport-scoped env first,
    /// then the current Discord config's `extra`. No process env read: the caller
    /// supplies the owning profile's scoped value. DMs read the opted-in
    /// `discord.dm_role_auth_guild`; groups use `source.scope_id`.
    pub fn resolve_policy(
        config: &DiscordPlatformConfig,
        gate_env: &dyn Fn(&str) -> Option<String>,
        dm_role_auth_guild: Option<i64>,
        source: &AuthSource,
    ) -> AuthorizationPolicy {
        let raw = gate_env(ALLOWED_ROLES_ENV)
            .filter(|v| !v.is_empty())
            .map(GateValue::Text)
            .or_else(|| config.extra.get(ALLOWED_ROLES_KEY).cloned());

        let roles = gate_csv_set(raw.as_ref())
            .into_iter()
            .filter(|item| item.chars().all(|c| c.is_ascii_digit()))
            .filter_map(|item| item.parse::<u64>().ok())
            .collect();

        let guild_id = if source.chat_type == "dm" {
            dm_role_auth_guild.filter(|&id| id > 0).map(|id| id as u64)
        } else {
            source
                .scope_id
                .as_deref()
                .map(str::trim)
                .and_then(|id| id.parse::<u64>().ok())
        };

        AuthorizationPolicy { roles, guild_id }
    }

    /// A guild member as returned by `guild.fetch_member(uid)`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct GuildMember {
        pub id: u64,
        pub guild_id: u64,
        pub role_ids: Vec<u64>,
    }

    /// HTTP, timeout, and OS errors from the SDK all fail closed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FetchError {
        Http,
        Timeout,
        Io,
    }

    /// Live seams re-authorization needs. Implement over the real Discord client
    /// and config loader; tests use a local double.
    pub trait NativeRoleAuthority {
        /// Fresh policy, resolved like ingress from the current config and env.
        fn current_policy(&self, source: &AuthSource) -> AuthorizationPolicy;
        /// Live client identity. `None` means disconnected; a swap during the
        /// fetch fails the post-I/O re-check.
        fn client_id(&self) -> Option<u64>;
        /// `guild.fetch_member(uid)` under `FETCH_TIMEOUT`.
        fn fetch_member(
            &self,
            guild_id: u64,
            user_id: u64,
            timeout: Duration,
        ) -> Result<GuildMember, FetchError>;
    }

    /// Re-check durable native role auth after an SDK round-trip. Fails closed on
    /// an empty allowlist, a missing or malformed id, a disconnected client, a
    /// failed fetch, a client swap, or a policy change during the fetch (the
    /// `.env`/YAML revocation race the upstream post-I/O reload closes).
    pub fn reauthorize_native_roles<A: NativeRoleAuthority>(
        authority: &A,
        source: &AuthSource,
    ) -> bool {
        let policy = authority.current_policy(source);
        let (roles, guild_id) = match (policy.roles.is_empty(), policy.guild_id) {
            (false, Some(guild_id)) => (&policy.roles, guild_id),
            _ => return false,
        };
        if authority.client_id().is_none() {
            return false;
        }
        let uid = match source.user_id.trim().parse::<u64>() {
            Ok(uid) => uid,
            Err(_) => return false,
        };
        let client = authority.client_id();
        let member = match authority.fetch_member(guild_id, uid, FETCH_TIMEOUT) {
            Ok(member) => member,
            Err(_) => return false,
        };
        // Entry-time policy is a secret snapshot; re-read the same transport
        // home after SDK I/O so an intervening config/.env edit revokes at once.
        if authority.client_id() != client || authority.current_policy(source) != policy {
            return false;
        }
        member.id == uid
            && member.guild_id == guild_id
            && member.role_ids.iter().any(|role| roles.contains(role))
    }
}

// PARITY: `plugins/platforms/discord/adapter_opus.py` @ a6d60ed (72 LOC).
// Discord's codec is probed at most once per process, off the gateway event loop:
// a host without libopus must not repeat `ldconfig`/`gcc` forks on each reconnect,
// and a libopus installed later needs a restart. Upstream reaches the native
// codec through `discord.opus`/`ctypes.util.find_library`; Rust has neither, so
// the codec, library finder and file probe cross as seams (the same pattern as
// `adapter_authorization`'s live authority). This crate reads no process env.
pub mod adapter_opus {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Upstream `sys.platform` values this module branches on.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Platform {
        Windows,
        Darwin,
        Other,
    }

    impl Platform {
        /// Compile-time platform of the running binary.
        pub fn current() -> Self {
            if cfg!(windows) {
                Self::Windows
            } else if cfg!(target_os = "macos") {
                Self::Darwin
            } else {
                Self::Other
            }
        }
    }

    /// Upstream Homebrew fallback paths, in search order (Apple Silicon, Intel).
    pub const HOMEBREW_OPUS: [&str; 2] = [
        "/opt/homebrew/lib/libopus.dylib",
        "/usr/local/lib/libopus.dylib",
    ];

    /// `discord.opus` seam. Implement over the real native loader.
    /// `is_loaded` is the module state re-checked after each attempted load.
    pub trait OpusCodec {
        fn is_loaded(&self) -> bool;
        fn load_opus(&self, path: &Path) -> Result<(), String>;
    }

    // PARITY: `_probe_lock` + `_probed`. The flag flips before probing, so a
    // failed attempt is never retried within the process.
    static PROBED: Mutex<bool> = Mutex::new(false);

    /// Test seam for upstream's `_probed = False` monkeypatch.
    pub fn reset_for_tests() {
        if let Ok(mut probed) = PROBED.lock() {
            *probed = false;
        }
    }

    // PARITY: `_find_discord_windows_bundled_opus` (lines 60-72). `opus_file`
    // is `discord.opus.__file__`, already resolved by the caller.
    pub fn find_discord_windows_bundled_opus(
        platform: Platform,
        opus_file: Option<&Path>,
        is_file: &dyn Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        if platform != Platform::Windows {
            return None;
        }
        let parent = opus_file?.parent()?;
        let bits = if cfg!(target_pointer_width = "64") {
            "x64"
        } else {
            "x86"
        };
        let bundled = parent.join("bin").join(format!("libopus-0.{bits}.dll"));
        is_file(&bundled).then_some(bundled)
    }

    // PARITY: `opus_candidates` assembly in `load_opus_codec` (lines 37-48).
    /// Bundled Windows DLL first, then the library finder; on macOS only, the
    /// first existing Homebrew path when the finder misses.
    pub fn opus_candidates(
        platform: Platform,
        opus_file: Option<&Path>,
        find_library: &dyn Fn(&str) -> Option<String>,
        is_file: &dyn Fn(&Path) -> bool,
    ) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(bundled) = find_discord_windows_bundled_opus(platform, opus_file, is_file) {
            candidates.push(bundled);
        }
        if let Some(found) = find_library("opus").filter(|name| !name.is_empty()) {
            candidates.push(PathBuf::from(found));
        } else if platform == Platform::Darwin {
            for path in HOMEBREW_OPUS {
                let path = PathBuf::from(path);
                if is_file(&path) {
                    candidates.push(path);
                    break;
                }
            }
        }
        candidates
    }

    // PARITY: `load_opus_codec` (lines 25-58), with host/Fs seams injected.
    /// Probe once; try every candidate until `is_loaded()` turns true. A
    /// loader error warns and the next candidate still runs. Warnings go to
    /// stderr (this crate has no logger). Returns the real loaded state.
    pub fn load_opus_codec_with(
        platform: Platform,
        codec: &dyn OpusCodec,
        opus_file: Option<&Path>,
        find_library: &dyn Fn(&str) -> Option<String>,
        is_file: &dyn Fn(&Path) -> bool,
    ) -> bool {
        let mut probed = PROBED.lock().unwrap_or_else(|e| e.into_inner());
        if *probed || codec.is_loaded() {
            return codec.is_loaded();
        }
        *probed = true;
        for path in opus_candidates(platform, opus_file, find_library, is_file) {
            match codec.load_opus(&path) {
                Ok(()) if codec.is_loaded() => break,
                Ok(()) => {}
                Err(err) => eprintln!(
                    "Opus codec found at {} but failed to load: {}",
                    path.display(),
                    err
                ),
            }
        }
        if !codec.is_loaded() {
            eprintln!("Opus codec not found — voice channel playback disabled");
        }
        codec.is_loaded()
    }

    // PARITY: the no-argument upstream entry point, with the live codec and
    // `ctypes.util.find_library` supplied by the caller. Filesystem checks are
    // real here; only tests use the `_with` form to inject a file probe.
    pub fn load_opus_codec(
        codec: &dyn OpusCodec,
        opus_file: Option<&Path>,
        find_library: &dyn Fn(&str) -> Option<String>,
    ) -> bool {
        load_opus_codec_with(
            Platform::current(),
            codec,
            opus_file,
            find_library,
            &Path::is_file,
        )
    }
}
