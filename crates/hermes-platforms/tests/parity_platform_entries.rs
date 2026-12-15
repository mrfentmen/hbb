//! Parity tests for 21 platform package entries @ 5d59366.
//!
//! Oracle: source-as-oracle (3-line re-export roots; a2a's 87-line in-init
//! register; teams' computed hint). Each entry's values are independent
//! literals harvested from its adapter's `register()`. Seam: recording ctx.
//! (Slack covered in parity_slack_entry.rs.)

use hermes_platforms::platforms;
use hermes_platforms::platforms::bluebubbles::{
    apply_env_overrides_with, Authz, PlatformConfig, AUTHZ, ENV_ENABLE_CREDENTIALS, PLATFORM_NAME,
};
use hermes_platforms::platforms::discord::adapter_authorization as authz;
use hermes_platforms::platforms::discord::adapter_thread_titles::{
    ChannelRef, ChannelView, SemanticThreadRenames, ThreadView, MAX_RECORDS,
};
use hermes_platforms::platforms::matrix::adapter_catch_up::{
    checkpoint_path, load_since, prepare_store, resolve_catch_up_window, retry_since_sync,
    select_catch_up_ids, write_checkpoint, CatchUpError, CatchUpSelection, CatchUpState,
    CheckpointOutcome, SyncFailure, OVERALL_CAP, PER_ROOM_CAP, RETRY_DELAYS,
};
use hermes_platforms::platforms::matrix::media_download::{
    download_mxc_capped, download_request, read_body_capped, MediaDownloadError,
};
use hermes_platforms::{PlatformRegistration, RecordingCtx};
use reqwest::header::HeaderMap;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Result as IoResult, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

/// Run an entry against a recording ctx; return the single registration.
fn registered(
    entry: fn(&dyn hermes_platforms::PluginCtx),
    platform_name: &str,
) -> PlatformRegistration {
    let ctx = RecordingCtx::default();
    entry(&ctx);
    let regs = ctx.registrations.lock().unwrap();
    assert_eq!(regs.len(), 1, "{platform_name}");
    assert_eq!(regs[0].name, platform_name);
    regs[0].clone()
}

/// Oracle: `plugins/platforms/a2a/__init__.py` — entry registers `a2a`.
#[test]
fn a2a_entry_registers_with_upstream_values() {
    let reg = registered(platforms::a2a::register, platforms::a2a::PLATFORM_NAME);
    assert_eq!(reg.name, "a2a");
    assert_eq!(reg.label, "A2A");
    assert_eq!(reg.required_env, Vec::<String>::new());
    assert!(reg.install_hint == ("No extra packages needed (stdlib only)"));
}

/// Oracle: `plugins/platforms/buzz/__init__.py` — entry registers `buzz`.
#[test]
fn buzz_entry_registers_with_upstream_values() {
    let reg = registered(platforms::buzz::register, platforms::buzz::PLATFORM_NAME);
    assert_eq!(reg.name, "buzz");
    assert_eq!(reg.label, "Buzz");
    assert_eq!(reg.required_env, ["BUZZ_RELAY_URL", "BUZZ_PRIVATE_KEY"]);
    assert!(reg.install_hint == ("Requires the buzz CLI binary (https://github.com/block/buzz) on PATH or at BUZZ_CLI_PATH"));
}

/// Oracle: `plugins/platforms/dingtalk/__init__.py` — entry registers `dingtalk`.
#[test]
fn dingtalk_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::dingtalk::register,
        platforms::dingtalk::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "dingtalk");
    assert_eq!(reg.label, "DingTalk");
    assert_eq!(
        reg.required_env,
        ["DINGTALK_CLIENT_ID", "DINGTALK_CLIENT_SECRET"]
    );
    assert!(reg.install_hint == ("pip install 'dingtalk-stream>=0.20' httpx"));
}

/// Oracle: `plugins/platforms/discord/__init__.py` — entry registers `discord`.
#[test]
fn discord_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::discord::register,
        platforms::discord::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "discord");
    assert_eq!(reg.label, "Discord");
    assert_eq!(reg.required_env, ["DISCORD_BOT_TOKEN"]);
    assert!(reg.install_hint == ("Run `hermes setup` to install Discord support."));
}

/// Oracle: `plugins/platforms/email/__init__.py` — entry registers `email`.
#[test]
fn email_entry_registers_with_upstream_values() {
    let reg = registered(platforms::email::register, platforms::email::PLATFORM_NAME);
    assert_eq!(reg.name, "email");
    assert_eq!(reg.label, "Email");
    assert_eq!(
        reg.required_env,
        ["EMAIL_ADDRESS", "EMAIL_PASSWORD", "EMAIL_SMTP_HOST"]
    );
    assert!(reg.install_hint == ("Email uses the Python stdlib (smtplib/imaplib) — no extra deps"));
}

/// Oracle: `plugins/platforms/feishu/__init__.py` — entry registers `feishu`.
#[test]
fn feishu_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::feishu::register,
        platforms::feishu::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "feishu");
    assert_eq!(reg.label, "Feishu / Lark");
    assert_eq!(reg.required_env, ["FEISHU_APP_ID", "FEISHU_APP_SECRET"]);
    assert!(reg.install_hint == ("Run `hermes setup` to install Feishu support."));
}

/// Oracle: `plugins/platforms/google_chat/__init__.py` — entry registers `google_chat`.
#[test]
fn google_chat_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::google_chat::register,
        platforms::google_chat::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "google_chat");
    assert_eq!(reg.label, "Google Chat");
    assert_eq!(reg.required_env, ["GOOGLE_CHAT_SERVICE_ACCOUNT_JSON"]);
    assert!(reg.install_hint == ("Run `hermes setup` to install Google Chat support."));
}

/// Oracle: `plugins/platforms/homeassistant/__init__.py` — entry registers `homeassistant`.
#[test]
fn homeassistant_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::homeassistant::register,
        platforms::homeassistant::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "homeassistant");
    assert_eq!(reg.label, "Home Assistant");
    assert_eq!(reg.required_env, ["HASS_TOKEN"]);
    assert!(reg.install_hint == ("pip install aiohttp"));
}

/// Oracle: `plugins/platforms/irc/__init__.py` — entry registers `irc`.
#[test]
fn irc_entry_registers_with_upstream_values() {
    let reg = registered(platforms::irc::register, platforms::irc::PLATFORM_NAME);
    assert_eq!(reg.name, "irc");
    assert_eq!(reg.label, "IRC");
    assert_eq!(
        reg.required_env,
        ["IRC_SERVER", "IRC_CHANNEL", "IRC_NICKNAME"]
    );
    assert!(reg.install_hint == ("No extra packages needed (stdlib only)"));
}

/// Oracle: `plugins/platforms/line/__init__.py` — entry registers `line`.
#[test]
fn line_entry_registers_with_upstream_values() {
    let reg = registered(platforms::line::register, platforms::line::PLATFORM_NAME);
    assert_eq!(reg.name, "line");
    assert_eq!(reg.label, "LINE");
    assert_eq!(
        reg.required_env,
        ["LINE_CHANNEL_ACCESS_TOKEN", "LINE_CHANNEL_SECRET"]
    );
    assert!(reg.install_hint == ("pip install aiohttp"));
}

/// Oracle: `plugins/platforms/matrix/__init__.py` — entry registers `matrix`.
#[test]
fn matrix_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::matrix::register,
        platforms::matrix::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "matrix");
    assert_eq!(reg.label, "Matrix");
    assert_eq!(
        reg.required_env,
        ["MATRIX_HOMESERVER", "MATRIX_ACCESS_TOKEN"]
    );
    assert!(reg.install_hint == ("pip install 'mautrix[encryption]'"));
}

/// Oracle: `plugins/platforms/mattermost/__init__.py` — entry registers `mattermost`.
#[test]
fn mattermost_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::mattermost::register,
        platforms::mattermost::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "mattermost");
    assert_eq!(reg.label, "Mattermost");
    assert_eq!(reg.required_env, ["MATTERMOST_URL", "MATTERMOST_TOKEN"]);
    assert!(reg.install_hint == ("pip install aiohttp"));
}

/// Oracle: `plugins/platforms/ntfy/__init__.py` — entry registers `ntfy`.
#[test]
fn ntfy_entry_registers_with_upstream_values() {
    let reg = registered(platforms::ntfy::register, platforms::ntfy::PLATFORM_NAME);
    assert_eq!(reg.name, "ntfy");
    assert_eq!(reg.label, "ntfy");
    assert_eq!(reg.required_env, ["NTFY_TOPIC"]);
    assert!(reg.install_hint == ("pip install httpx   # already a Hermes dependency"));
}

/// Oracle: `plugins/platforms/photon/__init__.py` — entry registers `photon`.
#[test]
fn photon_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::photon::register,
        platforms::photon::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "photon");
    assert_eq!(reg.label, "iMessage via Photon");
    assert_eq!(
        reg.required_env,
        ["PHOTON_PROJECT_ID", "PHOTON_PROJECT_SECRET"]
    );
    assert!(reg.install_hint == ("Run: hermes photon setup  (logs in via device flow, creates a Spectrum project, links your phone number, installs the spectrum-ts sidecar)."));
}

/// Oracle: `plugins/platforms/raft/__init__.py` — entry registers `raft`.
#[test]
fn raft_entry_registers_with_upstream_values() {
    let reg = registered(platforms::raft::register, platforms::raft::PLATFORM_NAME);
    assert_eq!(reg.name, "raft");
    assert_eq!(reg.label, "Raft");
    assert_eq!(reg.required_env, ["RAFT_PROFILE"]);
    assert!(reg.install_hint == ("Install the Raft CLI from https://raft.build"));
}

/// Oracle: `plugins/platforms/simplex/__init__.py` — entry registers `simplex`.
#[test]
fn simplex_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::simplex::register,
        platforms::simplex::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "simplex");
    assert_eq!(reg.label, "SimpleX Chat");
    assert_eq!(reg.required_env, ["SIMPLEX_WS_URL"]);
    assert!(
        reg.install_hint
            == ("pip install websockets   # SimpleX adapter requires the websockets package")
    );
}

/// Oracle: `plugins/platforms/sms/__init__.py` — entry registers `sms`.
#[test]
fn sms_entry_registers_with_upstream_values() {
    let reg = registered(platforms::sms::register, platforms::sms::PLATFORM_NAME);
    assert_eq!(reg.name, "sms");
    assert_eq!(reg.label, "SMS (Twilio)");
    assert_eq!(
        reg.required_env,
        [
            "TWILIO_ACCOUNT_SID",
            "TWILIO_AUTH_TOKEN",
            "TWILIO_PHONE_NUMBER"
        ]
    );
    assert!(reg.install_hint == ("pip install aiohttp"));
}

/// Oracle: `plugins/platforms/teams/__init__.py` — entry registers `teams`.
#[test]
fn teams_entry_registers_with_upstream_values() {
    let reg = registered(platforms::teams::register, platforms::teams::PLATFORM_NAME);
    // Teams: only the stable prefix is pinned; upstream appends a lazy_deps-computed command.
    assert_eq!(reg.name, "teams");
    assert_eq!(reg.label, "Microsoft Teams");
    assert_eq!(
        reg.required_env,
        ["TEAMS_CLIENT_ID", "TEAMS_CLIENT_SECRET", "TEAMS_TENANT_ID"]
    );
    assert!(reg
        .install_hint
        .starts_with("Teams SDK missing — restart the gateway to auto-install, or run: "));
}

/// Oracle: `plugins/platforms/telegram/__init__.py` — entry registers `telegram`.
#[test]
fn telegram_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::telegram::register,
        platforms::telegram::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "telegram");
    assert_eq!(reg.label, "Telegram");
    assert_eq!(reg.required_env, ["TELEGRAM_BOT_TOKEN"]);
    assert!(reg.install_hint == ("Run `hermes setup` to install Telegram support."));
}

/// Oracle: `plugins/platforms/wecom/__init__.py` — entry registers `wecom`.
#[test]
fn wecom_entry_registers_with_upstream_values() {
    let reg = registered(platforms::wecom::register, platforms::wecom::PLATFORM_NAME);
    assert_eq!(reg.name, "wecom");
    assert_eq!(reg.label, "WeCom (Enterprise WeChat)");
    assert_eq!(reg.required_env, ["WECOM_BOT_ID", "WECOM_SECRET"]);
    assert!(reg.install_hint == ("Run `hermes setup` to install WeCom support."));
}

/// Oracle: `plugins/platforms/whatsapp/__init__.py` — entry registers `whatsapp`.
#[test]
fn whatsapp_entry_registers_with_upstream_values() {
    let reg = registered(
        platforms::whatsapp::register,
        platforms::whatsapp::PLATFORM_NAME,
    );
    assert_eq!(reg.name, "whatsapp");
    assert_eq!(reg.label, "WhatsApp");
    assert_eq!(reg.required_env, ["WHATSAPP_ENABLED"]);
    assert!(
        reg.install_hint
            == ("WhatsApp requires a Node.js bridge — see the WhatsApp messaging docs")
    );
}

// --- BlueBubbles gateway_env bridge (P4) ---------------------------------
//
// // PARITY: plugins/platforms/bluebubbles/gateway_env.py @ a6d60ed
// // PARITY: tests/gateway/test_bluebubbles_plugin.py @ a6d60ed
// // PARITY: gateway/platform_env.py @ a6d60ed
//
// Env values are injected as upstream's `monkeypatch.setenv` does; the
// production step takes values from the caller's scope, never the process env.

fn bb_env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_string())
    }
}

fn bb_credentials() -> Vec<(&'static str, &'static str)> {
    vec![
        ("BLUEBUBBLES_SERVER_URL", "http://127.0.0.1:1234"),
        ("BLUEBUBBLES_PASSWORD", "pw"),
    ]
}

// TIER: oracle — upstream `test_apply_env_overrides_bluebubbles` pins these six fields.
// PARITY: tests/gateway/test_bluebubbles_plugin.py::TestBlueBubblesConfigLoading @ a6d60ed
#[test]
fn bluebubbles_env_overrides_write_exact_extra_fields() {
    let mut pairs = bb_credentials();
    pairs.extend([
        ("BLUEBUBBLES_WEBHOOK_PORT", "9999"),
        ("BLUEBUBBLES_REQUIRE_MENTION", "true"),
        ("BLUEBUBBLES_MENTION_PATTERNS", r#"["(?i)^amos\\b"]"#),
    ]);
    let mut config = PlatformConfig::default();

    apply_env_overrides_with(&bb_env(&pairs), &mut config);

    assert!(config.enabled);
    assert_eq!(config.extra["server_url"], json!("http://127.0.0.1:1234"));
    assert_eq!(config.extra["password"], json!("pw"));
    assert_eq!(config.extra["webhook_port"], json!(9999));
    assert_eq!(config.extra["require_mention"], json!(true));
    assert_eq!(config.extra["mention_patterns"], json!(["(?i)^amos\\b"]));
}

// TIER: derived — both credential env names must be non-empty before any step runs.
// PARITY: gateway/platform_env.py::EnvCred.__call__ @ a6d60ed
#[test]
fn bluebubbles_blank_credential_skips_all_overrides() {
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&[]), &mut config);
    assert_eq!(config, PlatformConfig::default());

    let pairs = [
        ("BLUEBUBBLES_SERVER_URL", "http://127.0.0.1:1234"),
        ("BLUEBUBBLES_PASSWORD", ""),
    ];
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&pairs), &mut config);
    assert_eq!(config, PlatformConfig::default());
}

// TIER: derived — defaults appear only when a variable is UNSET; empty is a value.
// PARITY: gateway/config.py::_getenv_str @ a6d60ed
#[test]
fn bluebubbles_defaults_apply_only_to_unset_variables() {
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&bb_credentials()), &mut config);
    assert_eq!(config.extra["server_url"], json!("http://127.0.0.1:1234"));
    assert_eq!(config.extra["webhook_host"], json!("127.0.0.1"));
    assert_eq!(config.extra["webhook_port"], json!(8645));
    assert_eq!(config.extra["webhook_path"], json!("/bluebubbles-webhook"));
    assert_eq!(config.extra["send_read_receipts"], json!(true));
    assert_eq!(config.extra["require_mention"], json!(false));
    assert!(!config.extra.contains_key("mention_patterns"));

    let mut pairs = bb_credentials();
    pairs.extend([
        ("BLUEBUBBLES_SERVER_URL", "http://127.0.0.1:1234///"),
        ("BLUEBUBBLES_WEBHOOK_PORT", "not-a-port"),
        ("BLUEBUBBLES_WEBHOOK_HOST", ""),
        ("BLUEBUBBLES_SEND_READ_RECEIPTS", " YES "),
        ("BLUEBUBBLES_REQUIRE_MENTION", " TRUE "),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&pairs), &mut config);
    assert_eq!(config.extra["server_url"], json!("http://127.0.0.1:1234"));
    assert_eq!(config.extra["webhook_host"], json!(""));
    assert_eq!(config.extra["webhook_port"], json!(8645));
    assert_eq!(config.extra["send_read_receipts"], json!(true));
    assert_eq!(config.extra["require_mention"], json!(false));
}

// TIER: derived — JSON wins, otherwise comma/newline CSV; an empty list is not written.
// PARITY: gateway/platform_env.py::mention_patterns @ a6d60ed
#[test]
fn bluebubbles_mention_patterns_accept_json_or_csv() {
    let mut pairs = bb_credentials();
    pairs.push(("BLUEBUBBLES_MENTION_PATTERNS", "amos,\n hermes ,, "));
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&pairs), &mut config);
    assert_eq!(config.extra["mention_patterns"], json!(["amos", "hermes"]));

    let mut pairs = bb_credentials();
    pairs.push(("BLUEBUBBLES_MENTION_PATTERNS", ""));
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&pairs), &mut config);
    assert!(!config.extra.contains_key("mention_patterns"));
}

// TIER: derived — home_step runs after the credential gate and reads its own env names.
// PARITY: gateway/platform_env.py::env_home_channel @ a6d60ed
#[test]
fn bluebubbles_home_channel_follows_its_own_env_names() {
    let mut pairs = bb_credentials();
    pairs.extend([
        ("BLUEBUBBLES_HOME_CHANNEL", "chat-1"),
        ("BLUEBUBBLES_HOME_CHANNEL_NAME", "Family"),
        ("BLUEBUBBLES_HOME_CHANNEL_THREAD_ID", "thread-9"),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&pairs), &mut config);
    let home = config.home_channel.as_ref().expect("home channel");
    assert_eq!(home.platform, "bluebubbles");
    assert_eq!(home.chat_id, "chat-1");
    assert_eq!(home.name, "Family");
    assert_eq!(home.thread_id.as_deref(), Some("thread-9"));

    let mut pairs = bb_credentials();
    pairs.extend([
        ("BLUEBUBBLES_HOME_CHANNEL", "chat-2"),
        ("BLUEBUBBLES_HOME_CHANNEL_THREAD_ID", ""),
    ]);
    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&pairs), &mut config);
    let home = config.home_channel.as_ref().expect("home channel");
    assert_eq!(home.name, "Home");
    assert_eq!(home.thread_id, None);

    let mut config = PlatformConfig::default();
    apply_env_overrides_with(&bb_env(&bb_credentials()), &mut config);
    assert_eq!(config.home_channel, None);
}

// TIER: unit — declaration names consumed by the gateway when the plugin is parked.
// PARITY: plugins/platforms/bluebubbles/gateway_env.py::ENV_ENABLE_CREDENTIALS / AUTHZ @ a6d60ed
#[test]
fn bluebubbles_declarations_match_upstream_names() {
    assert_eq!(PLATFORM_NAME, "bluebubbles");
    assert_eq!(
        ENV_ENABLE_CREDENTIALS,
        ["BLUEBUBBLES_SERVER_URL", "BLUEBUBBLES_PASSWORD"]
    );
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "BLUEBUBBLES_ALLOWED_USERS",
            allow_all_env: "BLUEBUBBLES_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
}

// --- Discord adapter_authorization (P4) -----------------------------------
//
// PARITY: plugins/platforms/discord/adapter_authorization.py @ a6d60ed
// PARITY: tests/plugins/platforms/test_discord_reauthorize_allowed_roles.py @ a6d60ed
//
// Env values are injected as upstream's monkeypatch does; production code
// never reads the process environment or opens a socket.

fn authz_config(value: authz::GateValue) -> authz::DiscordPlatformConfig {
    let mut extra = BTreeMap::new();
    extra.insert(authz::ALLOWED_ROLES_KEY.to_string(), value);
    authz::DiscordPlatformConfig { extra }
}

fn authz_source(chat_type: &str, scope_id: Option<&str>, user_id: &str) -> authz::AuthSource {
    authz::AuthSource {
        chat_type: chat_type.to_string(),
        scope_id: scope_id.map(str::to_string),
        user_id: user_id.to_string(),
    }
}

fn authz_member(role_ids: &[u64]) -> authz::GuildMember {
    authz::GuildMember {
        id: 42,
        guild_id: 222_222,
        role_ids: role_ids.to_vec(),
    }
}

/// State mutation at fetch time, proving the post-I/O re-check rather than
/// just the entry-time verdict.
#[derive(Clone, Copy)]
enum OnFetch {
    Nothing,
    SwapClient(u64),
    RevokeRoles,
}

struct FakeRoleAuthority {
    config: RefCell<authz::DiscordPlatformConfig>,
    env: RefCell<BTreeMap<String, String>>,
    dm_guild: Option<i64>,
    client_id: Cell<Option<u64>>,
    result: RefCell<Result<authz::GuildMember, authz::FetchError>>,
    fetch_calls: Cell<usize>,
    last_timeout: Cell<Option<Duration>>,
    on_fetch: Cell<OnFetch>,
}

fn role_authority(
    roles: authz::GateValue,
    result: Result<authz::GuildMember, authz::FetchError>,
) -> FakeRoleAuthority {
    FakeRoleAuthority {
        config: RefCell::new(authz_config(roles)),
        env: RefCell::new(BTreeMap::new()),
        dm_guild: None,
        client_id: Cell::new(Some(7)),
        result: RefCell::new(result),
        fetch_calls: Cell::new(0),
        last_timeout: Cell::new(None),
        on_fetch: Cell::new(OnFetch::Nothing),
    }
}

impl authz::NativeRoleAuthority for FakeRoleAuthority {
    fn current_policy(&self, source: &authz::AuthSource) -> authz::AuthorizationPolicy {
        let config = self.config.borrow();
        let env = self.env.borrow();
        authz::resolve_policy(&config, &|key| env.get(key).cloned(), self.dm_guild, source)
    }

    fn client_id(&self) -> Option<u64> {
        self.client_id.get()
    }

    fn fetch_member(
        &self,
        _guild_id: u64,
        _user_id: u64,
        timeout: Duration,
    ) -> Result<authz::GuildMember, authz::FetchError> {
        self.fetch_calls.set(self.fetch_calls.get() + 1);
        self.last_timeout.set(Some(timeout));
        match self.on_fetch.get() {
            OnFetch::Nothing => {}
            OnFetch::SwapClient(id) => self.client_id.set(Some(id)),
            OnFetch::RevokeRoles => {
                self.config.borrow_mut().extra.insert(
                    authz::ALLOWED_ROLES_KEY.to_string(),
                    authz::GateValue::Text("9".into()),
                );
            }
        }
        self.result.borrow().clone()
    }
}

// TIER: oracle — is_automated_message admits flagless webhooks, not just bot flags.
// PARITY: adapter_authorization.py::is_automated_message @ a6d60ed
#[test]
fn discord_automated_message_counts_bot_and_flagless_webhook() {
    use authz::{Author, Message};
    assert!(authz::is_automated_message(&Message {
        author: Some(Author { bot: true }),
        webhook_id: None,
    }));
    assert!(authz::is_automated_message(&Message {
        author: Some(Author { bot: false }),
        webhook_id: Some(123),
    }));
    assert!(authz::is_automated_message(&Message {
        author: None,
        webhook_id: Some(123),
    }));
    assert!(!authz::is_automated_message(&Message {
        author: Some(Author { bot: false }),
        webhook_id: None,
    }));
    assert!(!authz::is_automated_message(&Message {
        author: None,
        webhook_id: None,
    }));
}

// TIER: oracle — flat and extra role gates authorize and pin the SDK timeout.
// PARITY: test_discord_reauthorize_allowed_roles.py::test_flat_platforms_allowed_roles_authorize
#[test]
fn discord_allowed_role_authorizes_group_member() {
    let a = role_authority(
        authz::GateValue::List(vec!["2".into()]),
        Ok(authz_member(&[2])),
    );
    assert!(authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
    assert_eq!(a.fetch_calls.get(), 1);
    assert_eq!(a.last_timeout.get(), Some(authz::FETCH_TIMEOUT));
}

// TIER: derived — a member without an allowed role is refused.
#[test]
fn discord_member_without_an_allowed_role_is_denied() {
    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[3])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// TIER: oracle — scoped env wins over config extra; JSON list literals parse.
// PARITY: test_discord_reauthorize_allowed_roles.py::test_scoped_env_allowlist_wins_over_config
#[test]
fn discord_scoped_env_allowlist_beats_config_extra() {
    let a = role_authority(
        authz::GateValue::List(vec!["2".into()]),
        Ok(authz_member(&[2])),
    );
    a.env
        .borrow_mut()
        .insert(authz::ALLOWED_ROLES_ENV.to_string(), "9".into());
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));

    let a = role_authority(
        authz::GateValue::List(vec!["2".into()]),
        Ok(authz_member(&[3])),
    );
    a.env.borrow_mut().insert(
        authz::ALLOWED_ROLES_ENV.to_string(),
        r#"["3", "9"]"#.to_string(),
    );
    assert!(authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// TIER: derived — every missing/malformed precondition fails closed.
#[test]
fn discord_missing_policy_or_malformed_ids_fail_closed() {
    for roles in [
        authz::GateValue::Text("".into()),
        authz::GateValue::Text("x".into()),
    ] {
        let a = role_authority(roles, Ok(authz_member(&[2])));
        assert!(!authz::reauthorize_native_roles(
            &a,
            &authz_source("group", Some("222222"), "42")
        ));
    }

    for source in [
        authz_source("group", None, "42"),
        authz_source("group", Some("not-a-guild"), "42"),
        authz_source("group", Some("222222"), "not-a-user"),
    ] {
        let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
        assert!(!authz::reauthorize_native_roles(&a, &source));
    }

    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    a.client_id.set(None);
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// TIER: derived — SDK failures and mismatched member identities fail closed.
#[test]
fn discord_fetch_errors_and_mismatched_member_fail_closed() {
    for err in [
        authz::FetchError::Http,
        authz::FetchError::Timeout,
        authz::FetchError::Io,
    ] {
        let a = role_authority(authz::GateValue::Text("2".into()), Err(err));
        assert!(!authz::reauthorize_native_roles(
            &a,
            &authz_source("group", Some("222222"), "42")
        ));
    }

    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    a.result.borrow_mut().as_mut().unwrap().id = 7;
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));

    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    a.result.borrow_mut().as_mut().unwrap().guild_id = 999;
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// TIER: oracle — a role removed from config during the SDK call revokes at once.
// PARITY: test_discord_reauthorize_allowed_roles.py::test_role_removed_from_yaml_after_the_first_reauthorization
#[test]
fn discord_role_revoked_during_fetch_is_denied() {
    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    a.on_fetch.set(OnFetch::RevokeRoles);
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// TIER: derived — a swapped live client during the SDK call fails the re-check.
#[test]
fn discord_client_swap_during_fetch_is_denied() {
    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    a.on_fetch.set(OnFetch::SwapClient(99));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// TIER: oracle — DMs use discord.dm_role_auth_guild, not the DM channel scope_id.
// PARITY: gateway tests for _read_dm_role_auth_guild @ a6d60ed
#[test]
fn discord_dm_role_auth_uses_the_opted_in_guild_not_scope_id() {
    let mut a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    a.dm_guild = Some(222_222);
    assert!(authz::reauthorize_native_roles(
        &a,
        &authz_source("dm", Some("555"), "42")
    ));

    let a = role_authority(authz::GateValue::Text("2".into()), Ok(authz_member(&[2])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &authz_source("dm", Some("222222"), "42")
    ));
}

// TIER: derived — gate CSV is a set of digit-only ids, JSON list or comma form.
#[test]
fn discord_roles_are_a_set_of_digit_only_values() {
    let a = role_authority(
        authz::GateValue::Text(r#"["2", "2", "x", "3"]"#.into()),
        Ok(authz_member(&[3])),
    );
    assert!(authz::reauthorize_native_roles(
        &a,
        &authz_source("group", Some("222222"), "42")
    ));
}

// --- Matrix size-capped media downloads (P4) -------------------------------
//
// PARITY: plugins/platforms/matrix/media_download.py @ a6d60ed
// PARITY: tests/gateway/test_matrix_media_download_cap.py @ a6d60ed
//
// The cap helper is driven over a scripted chunk reader (a local test double
// in this file); the loopback probe drives the real blocking client.

/// A body reader that yields one scripted chunk per read, like aiohttp's
/// `iter_chunked`; `reads` lets the tests prove where the reader stopped.
struct Chunked<'a> {
    chunks: &'a [&'a [u8]],
    reads: usize,
}

// Marked-synthetic test token: never a credential.
const TOKEN: &str = "synthetic-token";

impl Read for Chunked<'_> {
    fn read(&mut self, buf: &mut [u8]) -> IoResult<usize> {
        let Some(chunk) = self.chunks.get(self.reads) else {
            return Ok(0);
        };
        self.reads += 1;
        let len = chunk.len().min(buf.len());
        buf[..len].copy_from_slice(&chunk[..len]);
        Ok(len)
    }
}

fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(
            *name,
            value
                .parse()
                .unwrap_or_else(|_| panic!("header value: {value}")),
        );
    }
    map
}

// TIER: oracle — upstream test_under_cap_body_is_returned_with_auth_header.
#[test]
fn matrix_media_under_cap_is_returned_with_auth_and_v1_url() {
    let request = download_request(
        "http://127.0.0.1:1",
        Some(TOKEN),
        None,
        "mxc://example.org/ok",
        true,
    );
    assert_eq!(
        request.url,
        "http://127.0.0.1:1/_matrix/client/v1/media/download/example.org/ok"
    );
    assert_eq!(request.query, [("allow_redirect", "true".to_string())]);
    let expected = format!("Bearer {TOKEN}");
    assert_eq!(request.authorization.as_deref(), Some(expected.as_str()));

    let mut chunks = Chunked {
        chunks: &[b"abc", b"def"],
        reads: 0,
    };
    let body = read_body_capped(&HeaderMap::new(), &mut chunks, 10).expect("under cap");
    assert_eq!(body, b"abcdef");
    assert_eq!(chunks.reads, 2);
}

// TIER: derived — upstream get_download_url's unauthenticated branch.
#[test]
fn matrix_media_unauthenticated_uses_v3_path_without_auth() {
    let request = download_request(
        "http://127.0.0.1:1/",
        Some(TOKEN),
        Some("@hermes:example.org"),
        "mxc://example.org/ok",
        false,
    );
    assert_eq!(
        request.url,
        "http://127.0.0.1:1/_matrix/media/v3/download/example.org/ok"
    );
    assert_eq!(request.authorization, None);
    assert_eq!(request.query, [("allow_redirect", "true".to_string())]);
}

// TIER: derived — the user_id param rides only the authenticated branch.
#[test]
fn matrix_media_authenticated_adds_user_id_param() {
    let request = download_request(
        "http://127.0.0.1:1",
        None,
        Some("@hermes:example.org"),
        "mxc://example.org/ok",
        true,
    );
    assert_eq!(
        request.query,
        [
            ("allow_redirect", "true".to_string()),
            ("user_id", "@hermes:example.org".to_string()),
        ]
    );
    assert_eq!(request.authorization, None);
}

// TIER: oracle — upstream test_stream_without_content_length_stops_once_cap_is_crossed.
#[test]
fn matrix_media_stream_stops_when_cap_crossed() {
    let mut chunks = Chunked {
        chunks: &[b"12345", b"67890", b"!", b"never-read"],
        reads: 0,
    };
    let err = read_body_capped(&HeaderMap::new(), &mut chunks, 10).expect_err("over cap");
    assert_eq!(err, MediaDownloadError::BodyTooLarge { limit: 10 });
    assert_eq!(err.to_string(), "media exceeds Matrix limit (> 10 bytes)");
    assert_eq!(chunks.reads, 3);
}

// TIER: oracle — upstream test_oversized_content_length_is_rejected_before_reading.
#[test]
fn matrix_media_declared_length_rejected_before_reading() {
    let mut chunks = Chunked {
        chunks: &[b"x"],
        reads: 0,
    };
    let header = headers(&[("Content-Length", "11")]);
    let err = read_body_capped(&header, &mut chunks, 10).expect_err("declared over cap");
    assert_eq!(
        err,
        MediaDownloadError::DeclaredTooLarge {
            declared: 11,
            limit: 10,
        }
    );
    assert_eq!(
        err.to_string(),
        "media exceeds Matrix limit (11 > 10 bytes)"
    );
    assert_eq!(chunks.reads, 0);
}

// TIER: derived — upstream's int() fallback to zero for malformed headers,
// and a body exactly at the cap is kept.
#[test]
fn matrix_media_bad_declared_length_falls_back_to_body_cap() {
    for value in ["not-a-number", " 10 ", "-1"] {
        let mut chunks = Chunked {
            chunks: &[b"12345", b"67890"],
            reads: 0,
        };
        let header = headers(&[("content-length", value)]);
        let body = read_body_capped(&header, &mut chunks, 10).expect("exact cap");
        assert_eq!(body, b"1234567890");
        assert_eq!(chunks.reads, 2);
    }
}

// TIER: derived — the cap helper's two checks are independent: a small
// declared length does not excuse an oversized stream.
#[test]
fn matrix_media_underreported_length_still_stops_the_stream() {
    let mut chunks = Chunked {
        chunks: &[b"12345", b"67890", b"!"],
        reads: 0,
    };
    let header = headers(&[("Content-Length", "1")]);
    let err = read_body_capped(&header, &mut chunks, 10).expect_err("underreported size");
    assert_eq!(err, MediaDownloadError::BodyTooLarge { limit: 10 });
    assert_eq!(chunks.reads, 3);
}

// TIER: oracle — real loopback GETs pin the versions probe, v1 URL, auth
// header, query and streamed body. No packet leaves this machine.
#[test]
fn matrix_media_download_over_loopback_uses_cap_and_auth() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = thread::spawn(move || {
        let responses = [
            concat!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n",
                "Connection: close\r\n\r\n",
                r#"{"versions":["v1.11"]}"#
            )
            .to_string(),
            concat!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n",
                "Connection: close\r\n\r\nabcdef"
            )
            .to_string(),
        ];
        let mut requests = Vec::new();
        for response in responses {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte).expect("read request") == 0 {
                    break;
                }
                request.push(byte[0]);
                assert!(request.len() < 8192, "request header too long");
            }
            requests.push(String::from_utf8_lossy(&request).into_owned());
            stream
                .write_all(response.as_bytes())
                .expect("write response");
        }
        requests
    });

    let client = reqwest::blocking::Client::new();
    let base = format!("http://127.0.0.1:{port}");
    let body = download_mxc_capped(
        &client,
        &base,
        Some(TOKEN),
        None,
        "mxc://example.org/ok",
        10,
    )
    .expect("capped download");
    assert_eq!(body, b"abcdef");

    let requests = server.join().expect("server thread");
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with("GET /_matrix/client/versions "));
    assert!(requests[1].contains("/_matrix/client/v1/media/download/example.org/ok"));
    assert!(requests[1].contains("allow_redirect=true"));
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("bearer synthetic-token"));
}

// Parity for plugins/platforms/discord/adapter_thread_titles.py @ a6d60ed (inventory key
// `plugins.platforms.discord.adapter_thread_titles`). The caller owns the REST edit and the
// gateway event delivery; these tests drive the real record lifecycle and chat-name rendering.

const OPENING: &str = "what broke?";
const TITLE: &str = "Database outage";

#[test]
fn discord_thread_titles_hermes_title_keeps_the_replaced_name() {
    let mut renames = SemanticThreadRenames::default();
    let result: Result<(), ()> = renames.attempt("800", OPENING, TITLE, |_| Ok(()));
    assert_eq!(result, Ok(()));
    renames.observe_event("800", TITLE);

    // A cache that has not caught up with the edit still reads as the pre-title turn.
    assert_eq!(renames.display_name("800", OPENING), OPENING);
    assert_eq!(renames.display_name("800", TITLE), OPENING);
}

#[test]
fn discord_thread_titles_moderator_rename_retires_the_record() {
    let mut renames = SemanticThreadRenames::default();
    let _: Result<(), ()> = renames.attempt("800", OPENING, TITLE, |_| Ok(()));
    renames.observe_event("800", TITLE);
    renames.observe_event("800", "Renamed by a moderator");
    assert_eq!(
        renames.display_name("800", "Renamed by a moderator"),
        "Renamed by a moderator"
    );
    assert_eq!(renames.display_name("800", TITLE), TITLE);
}

#[test]
fn discord_thread_titles_restoring_the_title_after_a_moderator_edit_shows_as_itself() {
    let mut renames = SemanticThreadRenames::default();
    let _: Result<(), ()> = renames.attempt("800", OPENING, TITLE, |_| Ok(()));
    renames.observe_event("800", TITLE);
    // Equal text is not edit provenance: this is a moderator's change, not Hermes's step.
    renames.observe_event("800", OPENING);
    assert_eq!(renames.display_name("800", TITLE), TITLE);
}

#[test]
fn discord_thread_titles_moderator_round_trip_during_the_edit_retires_the_record() {
    let mut renames = SemanticThreadRenames::default();
    let result: Result<(), ()> = renames.attempt("800", OPENING, TITLE, |active| {
        for event in [TITLE, OPENING, TITLE] {
            active.observe_event("800", event);
        }
        Ok(())
    });
    assert_eq!(result, Ok(()));
    assert_eq!(renames.display_name("800", TITLE), TITLE);
}

#[test]
fn discord_thread_titles_failed_edit_drops_its_record_but_keeps_a_newer_one() {
    let mut renames = SemanticThreadRenames::default();
    let failed: Result<(), &str> =
        renames.attempt("800", OPENING, TITLE, |_| Err("REST edit failed"));
    assert_eq!(failed, Err("REST edit failed"));
    assert_eq!(renames.display_name("800", TITLE), TITLE);

    let nested: Result<(), &str> = renames.attempt("800", OPENING, TITLE, |active| {
        let _: Result<(), &str> = active.attempt("800", OPENING, TITLE, |_| Ok(()));
        Err("outer edit failed")
    });
    assert_eq!(nested, Err("outer edit failed"));
    assert_eq!(renames.display_name("800", TITLE), OPENING);
}

#[test]
fn discord_thread_titles_evicts_the_oldest_record_over_the_cap() {
    let mut renames = SemanticThreadRenames::default();
    for index in 0..MAX_RECORDS {
        let _: Result<(), ()> =
            renames.attempt(&format!("thread-{index}"), "old", "new", |_| Ok(()));
    }
    let _: Result<(), ()> = renames.attempt("newest", "old", "new", |_| Ok(()));
    assert_eq!(renames.display_name("thread-0", "new"), "new");
    assert_eq!(renames.display_name("newest", "new"), "old");
}

#[test]
fn discord_thread_titles_render_forum_guild_and_parent_context() {
    let mut renames = SemanticThreadRenames::default();
    let _: Result<(), ()> = renames.attempt("800", OPENING, TITLE, |_| Ok(()));
    renames.observe_event("800", TITLE);

    let forum = ThreadView {
        id: "800".into(),
        name: TITLE.into(),
        parent_name: Some("ops".into()),
        guild_name: Some("Hermes Server".into()),
        forum_parent: true,
        topic: Some("topic".into()),
    };
    let (chat_name, topic) = renames.guild_channel_labels(&ChannelRef::Thread(forum.clone()));
    assert_eq!(chat_name, "Hermes Server / ops / what broke?");
    assert_eq!(topic.as_deref(), Some("topic"));

    let channel = ChannelRef::Thread(ThreadView {
        forum_parent: false,
        ..forum
    });
    assert_eq!(
        renames.guild_channel_labels(&channel).0,
        "Hermes Server / #ops / what broke?"
    );

    let parent_only = ThreadView {
        id: "801".into(),
        name: "plain".into(),
        parent_name: Some("ops".into()),
        guild_name: None,
        forum_parent: false,
        topic: None,
    };
    assert_eq!(renames.format_thread_chat_name(&parent_only), "ops / plain");

    let fallback = ThreadView {
        id: "802".into(),
        name: String::new(),
        parent_name: None,
        guild_name: None,
        forum_parent: false,
        topic: None,
    };
    assert_eq!(renames.format_thread_chat_name(&fallback), "802");

    let guild = ChannelRef::Guild(ChannelView {
        id: "700".into(),
        name: "general".into(),
        guild_name: Some("Hermes Server".into()),
        topic: None,
    });
    assert_eq!(
        renames.guild_channel_labels(&guild).0,
        "Hermes Server / #general"
    );
}

// --- Discord gateway_env bridge (P4) -------------------------------------
//
// PARITY: plugins/platforms/discord/gateway_env.py @ a6d60ed
//
// Declaration surface only: the EnvCred/home/reply steps are the
// gateway.platform_env seam (bluebubbles precedent ports the names too).

#[test]
fn discord_gateway_env_declarations_match_upstream_names() {
    use hermes_platforms::platforms::discord::gateway_env::{
        CREDENTIAL_TOKEN_ENV, ENV_ENABLE_CREDENTIALS, HOME_CHANNEL_ENV, PLATFORM_NAME,
        REPLY_MODE_ENV,
    };
    assert_eq!(PLATFORM_NAME, "discord");
    assert_eq!(ENV_ENABLE_CREDENTIALS, ["DISCORD_BOT_TOKEN"]);
    assert_eq!(CREDENTIAL_TOKEN_ENV, "DISCORD_BOT_TOKEN");
    assert_eq!(HOME_CHANNEL_ENV, "DISCORD_HOME_CHANNEL");
    assert_eq!(REPLY_MODE_ENV, "DISCORD_REPLY_TO_MODE");
}

#[test]
fn discord_gateway_env_authz_matches_upstream() {
    use hermes_platforms::platforms::discord::gateway_env::{Authz, AUTHZ};
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "DISCORD_ALLOWED_USERS",
            allow_all_env: "DISCORD_ALLOW_ALL_USERS",
            allow_bots_env: "DISCORD_ALLOW_BOTS",
            allowlist_suppresses_pairing: true,
        }
    );
}

// --- Email gateway_env bridge (P4) ---------------------------------------
//
// PARITY: plugins/platforms/email/gateway_env.py @ a6d60ed
//
// Declaration surface only: the EnvCred/home steps are the
// gateway.platform_env seam (bluebubbles precedent ports the names too).

#[test]
fn email_gateway_env_declarations_match_upstream_names() {
    use hermes_platforms::platforms::email::gateway_env::{
        CREDENTIAL_ENV, ENV_ENABLE_CREDENTIALS, FIXED_FIELDS, HOME_CHANNEL_ENV, PLATFORM_NAME,
    };
    assert_eq!(PLATFORM_NAME, "email");
    assert_eq!(
        ENV_ENABLE_CREDENTIALS,
        [
            "EMAIL_ADDRESS",
            "EMAIL_PASSWORD",
            "EMAIL_IMAP_HOST",
            "EMAIL_SMTP_HOST"
        ]
    );
    assert_eq!(CREDENTIAL_ENV, ENV_ENABLE_CREDENTIALS);
    assert_eq!(
        FIXED_FIELDS,
        [
            ("address", "EMAIL_ADDRESS"),
            ("imap_host", "EMAIL_IMAP_HOST"),
            ("smtp_host", "EMAIL_SMTP_HOST")
        ]
    );
    assert_eq!(HOME_CHANNEL_ENV, "EMAIL_HOME_ADDRESS");
}

#[test]
fn email_gateway_env_authz_matches_upstream() {
    use hermes_platforms::platforms::email::gateway_env::{Authz, AUTHZ};
    assert_eq!(
        AUTHZ,
        Authz {
            allowed_users_env: "EMAIL_ALLOWED_USERS",
            allow_all_env: "EMAIL_ALLOW_ALL_USERS",
            allowlist_suppresses_pairing: true,
        }
    );
}

// Parity for plugins/platforms/matrix/adapter_catch_up.py @ a6d60ed (inventory key
// `plugins.platforms.matrix.adapter_catch_up`): an opt-in startup replay resumes from a durable
// cursor, excludes rooms the bot itself joined inside the window, and never falls past a throttled
// cursor. No mautrix/gateway orchestration exists in this crate; these tests drive the real
// checkpoint, selection and retry policy with a scripted client seam.

const CATCH_UP_NOW: f64 = 1_800_000_000.0;
const CATCH_UP_USER: &str = "@bot:example.org";
const CATCH_UP_ROOM: &str = "!active:example.org";

static NEXT_STORE: AtomicU64 = AtomicU64::new(0);

struct TempStore(PathBuf);

impl TempStore {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "hbb-matrix-catchup-{}-{}",
            std::process::id(),
            NEXT_STORE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempStore {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn catch_up_event(index: usize, age: i64, kind: &str, sender: &str) -> Value {
    json!({
        "event_id": format!("$event{index}"),
        "type": kind,
        "origin_server_ts": (CATCH_UP_NOW as i64 - age) * 1000,
        "sender": sender,
        "content": {"msgtype": "m.text", "body": format!("hello {index}")},
    })
}

#[test]
fn matrix_catch_up_checkpoint_survives_restart_and_rejects_foreign_accounts() {
    let store = TempStore::new();
    assert_eq!(load_since(store.path(), CATCH_UP_USER), None);

    let saved_at = CATCH_UP_NOW - 120.0;
    assert_eq!(
        write_checkpoint(store.path(), CATCH_UP_USER, "s0", saved_at),
        CheckpointOutcome::Saved
    );
    assert_eq!(
        load_since(store.path(), CATCH_UP_USER),
        Some(("s0".to_owned(), saved_at))
    );
    assert_eq!(load_since(store.path(), "@other:example.org"), None);

    let path = checkpoint_path(store.path());
    let raw = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("\u{feff}{raw}")).unwrap();
    assert_eq!(
        load_since(store.path(), CATCH_UP_USER),
        Some(("s0".to_owned(), saved_at))
    );

    for invalid in [
        json!({"user_id": CATCH_UP_USER, "next_batch": "", "saved_at": saved_at}),
        json!({"user_id": CATCH_UP_USER, "next_batch": "s0", "saved_at": "not a number"}),
        json!({"user_id": CATCH_UP_USER, "next_batch": "s0", "saved_at": true}),
    ] {
        fs::write(&path, invalid.to_string()).unwrap();
        assert_eq!(load_since(store.path(), CATCH_UP_USER), None, "{invalid}");
    }
}

#[test]
fn matrix_catch_up_window_clamps_the_configured_seconds() {
    for (raw, expected) in [
        (json!(0), 0),
        (json!(-1), 0),
        (json!(50), 50),
        (json!(3600), 3600),
        (json!(90000), 86400),
        (json!("soon"), 0),
        (json!(true), 1),
    ] {
        let mut extra = BTreeMap::new();
        extra.insert("catch_up_window_seconds".to_owned(), raw);
        assert_eq!(
            resolve_catch_up_window(&extra.into_iter().collect()),
            expected
        );
    }
}

#[test]
fn matrix_catch_up_selects_only_offline_events_outside_the_window() {
    let sync = json!({"rooms": {"join": {
        CATCH_UP_ROOM: {"timeline": {"events": [
            catch_up_event(0, 60, "m.room.message", "@alice:example.org"),
            catch_up_event(2, 60, "m.room.encrypted", "@alice:example.org"),
        ]}},
        "!other:example.org": {"timeline": {"events": [
            catch_up_event(1, 3601, "m.room.message", "@alice:example.org"),
        ]}},
    }}});
    let selection = select_catch_up_ids(
        &sync,
        CATCH_UP_NOW,
        3600,
        PER_ROOM_CAP,
        CATCH_UP_NOW - 120.0,
        CATCH_UP_USER,
    );
    assert_eq!(
        selection.ids,
        BTreeSet::from(["$event0".to_owned(), "$event2".to_owned()])
    );
    assert!(!selection.ids.contains("$event1"));
    assert!(selection.limited_rooms.is_empty());
    assert!(!selection.overflow);
}

#[test]
fn matrix_catch_up_skips_rooms_we_joined_and_applies_the_caps() {
    let own_join = json!({
        "type": "m.room.member",
        "state_key": CATCH_UP_USER,
        "content": {"membership": "join"},
        "unsigned": {"prev_content": {"membership": "invite"}},
        "origin_server_ts": (CATCH_UP_NOW as i64 - 60) * 1000,
    });
    let sync = json!({"rooms": {"join": {
        CATCH_UP_ROOM: {"timeline": {
            "limited": true,
            "events": [catch_up_event(0, 60, "m.room.message", "@alice:example.org"), own_join],
        }},
    }}});
    let selection = select_catch_up_ids(
        &sync,
        CATCH_UP_NOW,
        3600,
        PER_ROOM_CAP,
        CATCH_UP_NOW - 120.0,
        CATCH_UP_USER,
    );
    assert!(selection.ids.is_empty());
    assert_eq!(selection.limited_rooms, vec![CATCH_UP_ROOM.to_owned()]);

    let own_sender = catch_up_event(9, 60, "m.room.message", CATCH_UP_USER);
    let sync = json!({"rooms": {"join": {
        CATCH_UP_ROOM: {"timeline": {"events": [own_sender]}},
    }}});
    assert!(select_catch_up_ids(
        &sync,
        CATCH_UP_NOW,
        3600,
        PER_ROOM_CAP,
        CATCH_UP_NOW - 120.0,
        CATCH_UP_USER,
    )
    .ids
    .is_empty());

    let events: Vec<Value> = (0..25)
        .map(|i| catch_up_event(i, 60, "m.room.message", "@alice:example.org"))
        .collect();
    let sync = json!({"rooms": {"join": {
        CATCH_UP_ROOM: {"timeline": {"events": events}},
    }}});
    let capped = select_catch_up_ids(
        &sync,
        CATCH_UP_NOW,
        3600,
        PER_ROOM_CAP,
        CATCH_UP_NOW - 120.0,
        CATCH_UP_USER,
    );
    assert_eq!(capped.ids.len(), PER_ROOM_CAP);
    assert!(capped.ids.contains("$event24"));
    assert!(capped.overflow);

    let mut rooms = serde_json::Map::new();
    for room in 0..6 {
        let events: Vec<Value> = (0..20)
            .map(|i| catch_up_event(room * 20 + i, 60, "m.room.message", "@alice:example.org"))
            .collect();
        rooms.insert(
            format!("!room{room}:example.org"),
            json!({"timeline": {"events": events}}),
        );
    }
    let sync = json!({"rooms": {"join": rooms}});
    let overall = select_catch_up_ids(
        &sync,
        CATCH_UP_NOW,
        3600,
        PER_ROOM_CAP,
        CATCH_UP_NOW - 120.0,
        CATCH_UP_USER,
    );
    assert_eq!(overall.ids.len(), OVERALL_CAP);
    assert!(overall.overflow);
}

#[test]
fn matrix_catch_up_retries_a_throttled_cursor_and_keeps_it_on_failure() {
    let sleeps = RefCell::new(Vec::new());
    let mut calls = 0;
    let throttled = retry_since_sync(
        || {
            calls += 1;
            Err::<Value, _>(SyncFailure::RateLimited {
                status: Some(429),
                errcode: Some("M_LIMIT_EXCEEDED".to_owned()),
            })
        },
        |delay| sleeps.borrow_mut().push(delay),
    );
    assert_eq!(throttled, Err(CatchUpError::RateLimited));
    assert_eq!(calls, RETRY_DELAYS.len() + 1);
    assert_eq!(*sleeps.borrow(), RETRY_DELAYS.to_vec());

    sleeps.borrow_mut().clear();
    calls = 0;
    let failures = [
        SyncFailure::RateLimited {
            status: Some(429),
            errcode: None,
        },
        SyncFailure::Http { status: 502 },
        SyncFailure::Http { status: 502 },
    ];
    let mixed = retry_since_sync(
        || {
            let result = if calls < failures.len() {
                Err(failures[calls].clone())
            } else {
                Ok(json!({"next_batch": "s1"}))
            };
            calls += 1;
            result
        },
        |delay| sleeps.borrow_mut().push(delay),
    );
    let data = mixed.expect("the fourth try succeeds").expect("sync data");
    assert_eq!(data["next_batch"], "s1");
    assert_eq!(calls, RETRY_DELAYS.len() + 1);
    assert_eq!(*sleeps.borrow(), RETRY_DELAYS.to_vec());

    sleeps.borrow_mut().clear();
    calls = 0;
    let rejected = retry_since_sync(
        || {
            calls += 1;
            Err::<Value, _>(SyncFailure::Http { status: 400 })
        },
        |delay| sleeps.borrow_mut().push(delay),
    );
    assert_eq!(rejected, Ok(None));
    assert_eq!(calls, 1);
    assert!(sleeps.borrow().is_empty());
}

#[test]
fn matrix_catch_up_reports_startup_grace_drops_once_per_phase() {
    let mut state = CatchUpState::new(3600);
    assert_eq!(state.drops(), (0, 0.0, f64::INFINITY));
    let selection = CatchUpSelection {
        ids: BTreeSet::from(["$replay".to_owned()]),
        ..Default::default()
    };
    state.arm(&selection);
    assert!(state.take_exemption("$replay"));
    assert!(!state.take_exemption("$replay"));

    state.count_drop(1200.0);
    state.count_drop(360.0);
    assert_eq!(state.drops(), (2, 1200.0, 360.0));
    assert_eq!(
        state.report_initial_sync(true),
        Some((2, 1200.0, 360.0, true))
    );
    assert_eq!(state.drops(), (0, 0.0, f64::INFINITY));

    state.count_drop(600.0);
    assert_eq!(state.flush_backlog(), Some((1, 600.0, 600.0, true)));
    assert_eq!(state.flush_backlog(), None);
    state.start_connect();
    assert_eq!(state.drops(), (0, 0.0, f64::INFINITY));

    let mut disabled = CatchUpState::new(0);
    disabled.count_drop(60.0);
    assert_eq!(
        disabled.report_initial_sync(false),
        Some((1, 60.0, 60.0, false))
    );
}

#[test]
fn matrix_catch_up_send_only_adapter_leaves_the_cursor_alone() {
    let store = TempStore::new();
    write_checkpoint(store.path(), CATCH_UP_USER, "s0", CATCH_UP_NOW - 120.0);

    assert!(!prepare_store(store.path(), 3600, false));
    assert_eq!(
        load_since(store.path(), CATCH_UP_USER),
        Some(("s0".to_owned(), CATCH_UP_NOW - 120.0))
    );

    assert!(!prepare_store(store.path(), 0, true));
    assert_eq!(load_since(store.path(), CATCH_UP_USER), None);

    write_checkpoint(store.path(), CATCH_UP_USER, "s0", CATCH_UP_NOW - 120.0);
    assert!(prepare_store(store.path(), 3600, true));
    assert_eq!(
        load_since(store.path(), CATCH_UP_USER),
        Some(("s0".to_owned(), CATCH_UP_NOW - 120.0))
    );
}
