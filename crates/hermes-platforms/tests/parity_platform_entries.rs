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
use hermes_platforms::telegram::telegram_ids::{
    looks_like_telegram_username, normalize_telegram_chat_id, parse_send_target,
    parse_telegram_message_id, parse_telegram_username_target, ChatId,
};
use hermes_platforms::{PlatformRegistration, RecordingCtx};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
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

// --- Telegram telegram_ids (P4) --------------------------------------------
//
// PARITY: plugins/platforms/telegram/telegram_ids.py @ a6d60ed
// PARITY: tests/gateway/test_telegram_username_chat_id.py @ a6d60ed
// The normalize table is upstream's parametrize; the target/id rows are
// derived from the module's two regexes and its reply-anchor rule.

#[test]
fn telegram_ids_normalize_returns_int_or_passthrough_string() {
    assert_eq!(
        normalize_telegram_chat_id("123456789"),
        ChatId::Int(123_456_789)
    );
    assert_eq!(
        normalize_telegram_chat_id("-1001234567890"),
        ChatId::Int(-1_001_234_567_890)
    );
    assert_eq!(
        normalize_telegram_chat_id(123_456_789),
        ChatId::Int(123_456_789)
    );
    assert_eq!(normalize_telegram_chat_id("  42 "), ChatId::Int(42));
    assert_eq!(
        normalize_telegram_chat_id("@some_user"),
        ChatId::Text("@some_user".into())
    );
    assert_eq!(
        normalize_telegram_chat_id("@a_channel"),
        ChatId::Text("@a_channel".into())
    );
    assert_eq!(
        normalize_telegram_chat_id("not_numeric"),
        ChatId::Text("not_numeric".into())
    );
}

#[test]
fn telegram_ids_username_fullmatch_and_target() {
    assert!(looks_like_telegram_username("@abcd")); // 4-char legacy handle
    assert!(looks_like_telegram_username("@some_user"));
    assert!(looks_like_telegram_username(format!("@{}", "a".repeat(32))));
    assert!(!looks_like_telegram_username("@abc")); // too short
    assert!(!looks_like_telegram_username(format!("@{}", "a".repeat(33))));
    assert!(!looks_like_telegram_username("some_user")); // no @
    assert!(!looks_like_telegram_username("@bad-name")); // hyphen
    assert_eq!(
        parse_telegram_username_target(" @some_user "),
        Some("@some_user".into())
    );
    assert_eq!(parse_telegram_username_target("not_numeric"), None);
    assert_eq!(parse_telegram_username_target("@abc"), None);
}

#[test]
fn telegram_ids_send_target_numeric_chat_and_topic() {
    assert_eq!(
        parse_send_target("-1001234567890"),
        Some(("-1001234567890".into(), None))
    );
    assert_eq!(parse_send_target("  42  "), Some(("42".into(), None)));
    assert_eq!(
        parse_send_target("-1001234567890:7"),
        Some(("-1001234567890".into(), Some("7".into())))
    );
    assert_eq!(
        parse_send_target("42:0012"),
        Some(("42".into(), Some("0012".into())))
    );
    assert_eq!(parse_send_target("42:"), None);
}

#[test]
fn telegram_ids_send_target_named_dm_topic() {
    assert_eq!(
        parse_send_target("42:general"),
        Some(("42".into(), Some("general".into())))
    );
    assert_eq!(
        parse_send_target("42:my topic"),
        Some(("42".into(), Some("my topic".into())))
    );
    assert_eq!(
        parse_send_target("42:spaced name  "),
        Some(("42".into(), Some("spaced name".into())))
    );
    assert_eq!(
        parse_send_target("42:abc"),
        Some(("42".into(), Some("abc".into())))
    );
}

#[test]
fn telegram_ids_send_target_username_and_unmatched() {
    assert_eq!(
        parse_send_target(" @some_user "),
        Some(("@some_user".into(), None))
    );
    assert_eq!(parse_send_target("@abc"), None);
    assert_eq!(parse_send_target("not_numeric"), None); // generic rules decide
    assert_eq!(parse_send_target("42:gen:eric"), None); // colon in named topic
    assert_eq!(parse_send_target("-42:general"), None); // named topic id positive
    assert_eq!(parse_send_target("   "), None);
}

#[test]
fn telegram_ids_message_id_only_positive_ascii_digits() {
    assert_eq!(parse_telegram_message_id(41), Some(41));
    assert_eq!(parse_telegram_message_id(" 007 "), Some(7));
    assert_eq!(parse_telegram_message_id(0), None);
    assert_eq!(parse_telegram_message_id(-5), None);
    assert_eq!(parse_telegram_message_id(true), None);
    assert_eq!(parse_telegram_message_id(""), None);
    assert_eq!(parse_telegram_message_id("{\"kind\":\"loop-tick\"}"), None);
    assert_eq!(parse_telegram_message_id("+5"), None);
    assert_eq!(parse_telegram_message_id("４２"), None); // non-ASCII digits
}
