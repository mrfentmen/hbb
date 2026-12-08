//! Parity tests for 21 platform package entries @ 5d59366.
//!
//! Oracle: source-as-oracle (3-line re-export roots; a2a's 87-line in-init
//! register; teams' computed hint). Each entry's values are independent
//! literals harvested from its adapter's `register()`. Seam: recording ctx.
//! (Slack covered in parity_slack_entry.rs.) Also covers the Telegram
//! spoken-wake-word gate module from the same pin.

use hermes_platforms::platforms;
use hermes_platforms::platforms::bluebubbles::{
    apply_env_overrides_with, Authz, PlatformConfig, AUTHZ, ENV_ENABLE_CREDENTIALS, PLATFORM_NAME,
};
use hermes_platforms::telegram::telegram_voice_mention::{
    admit_media, cache_inbound_voice, gate_enabled, media_size_allowed, Admission,
    VoiceMediaEvent, VoiceNote, DEFAULT_MAX_VOICE_BYTES, VOICE_MIME,
};
use hermes_platforms::{PlatformRegistration, RecordingCtx};
use serde_json::json;
use std::cell::Cell;
use std::path::PathBuf;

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

// PARITY: plugins/platforms/telegram/telegram_voice_mention.py @ a6d60ed.
// Oracle: tests/gateway/test_spoken_wake_word_gate.py's Telegram rows
// ("wake-word", "no-wake-word", "not-opted-in"): one STT call only when the
// opt-in gate runs, and the admitted event carries one .ogg clip and expects
// a reply. The wake-word matcher and STT are injected seams, not fixtures.

fn voice_extra(flag: Option<serde_json::Value>) -> serde_json::Map<String, serde_json::Value> {
    let mut extra = serde_json::Map::new();
    if let Some(flag) = flag {
        extra.insert("voice_mention_patterns".to_string(), flag);
    }
    extra
}

fn voice_admission<'a>(
    extra: &'a serde_json::Map<String, serde_json::Value>,
    caption_present: bool,
    has_mention_patterns: bool,
    spoken_gate_allows: bool,
    file_size: Option<u64>,
    already_admitted: bool,
) -> Admission<'a> {
    Admission {
        already_admitted,
        voice: Some(VoiceNote {
            file_id: "v1".to_string(),
            file_size,
        }),
        caption_present,
        has_mention_patterns,
        config_extra: extra,
        spoken_gate_allows,
        max_voice_bytes: DEFAULT_MAX_VOICE_BYTES,
    }
}

fn run_admission(
    gate: Admission<'_>,
    transcript: Option<&str>,
) -> (Option<Vec<String>>, usize, usize) {
    let fetches = Cell::new(0);
    let stts = Cell::new(0);
    let text = transcript.map(str::to_string);
    let clips = admit_media(
        gate,
        |_note| {
            fetches.set(fetches.get() + 1);
            Ok::<PathBuf, &'static str>(PathBuf::from("cache/audio/voice.ogg"))
        },
        |_path| {
            stts.set(stts.get() + 1);
            text
        },
        |spoken| spoken.to_ascii_lowercase().contains("hermes"),
    );
    (clips, fetches.get(), stts.get())
}

#[test]
fn telegram_voice_mention_wake_word_admits_and_attaches_clip() {
    let extra = voice_extra(Some(json!(true)));
    let gate = voice_admission(&extra, false, true, true, Some(68), false);
    let (clips, fetches, stts) = run_admission(gate, Some("hermes, what is on today"));
    assert_eq!(clips, Some(vec!["cache/audio/voice.ogg".to_string()]));
    assert_eq!((fetches, stts), (1, 1));

    let mut event = VoiceMediaEvent::default();
    let cached = Cell::new(0);
    cache_inbound_voice(&mut event, &clips.unwrap_or_default(), || {
        cached.set(cached.get() + 1)
    });
    assert_eq!(event.media_urls, ["cache/audio/voice.ogg"]);
    assert_eq!(event.media_types, vec![VOICE_MIME.to_string()]);
    assert!(event.reply_expected);
    assert_eq!(cached.get(), 0);
}

#[test]
fn telegram_voice_mention_non_wake_word_transcript_stays_gated() {
    let extra = voice_extra(Some(json!(true)));
    let gate = voice_admission(&extra, false, true, true, Some(68), false);
    let (clips, fetches, stts) = run_admission(gate, Some("just chatting about lunch"));
    assert_eq!(clips, None);
    assert_eq!((fetches, stts), (1, 1));
}

#[test]
fn telegram_voice_mention_closed_gates_fetch_and_transcribe_nothing() {
    let off = voice_extra(None);
    assert_eq!(
        run_admission(
            voice_admission(&off, false, true, true, Some(68), false),
            Some("hermes, what is on today")
        ),
        (None, 0, 0)
    );

    let on = voice_extra(Some(json!(true)));
    for gate in [
        voice_admission(&on, true, true, true, Some(68), false),
        voice_admission(&on, false, false, true, Some(68), false),
        voice_admission(&on, false, true, false, Some(68), false),
    ] {
        assert_eq!(
            run_admission(gate, Some("hermes, what is on today")),
            (None, 0, 0)
        );
    }
}

#[test]
fn telegram_voice_mention_oversize_note_is_never_fetched() {
    let extra = voice_extra(Some(json!(true)));
    let gate = voice_admission(
        &extra,
        false,
        true,
        true,
        Some(DEFAULT_MAX_VOICE_BYTES + 1),
        false,
    );
    assert_eq!(
        run_admission(gate, Some("hermes, what is on today")),
        (None, 0, 0)
    );
    assert!(media_size_allowed(None, DEFAULT_MAX_VOICE_BYTES));
    assert!(!media_size_allowed(
        Some(DEFAULT_MAX_VOICE_BYTES + 1),
        DEFAULT_MAX_VOICE_BYTES
    ));
}

#[test]
fn telegram_voice_mention_already_admitted_note_uses_default_cache_path() {
    let extra = voice_extra(Some(json!(false)));
    let gate = voice_admission(&extra, false, false, false, None, true);
    let (clips, fetches, stts) = run_admission(gate, Some("hermes, what is on today"));
    assert_eq!(clips, Some(Vec::new()));
    assert_eq!((fetches, stts), (0, 0));

    let mut event = VoiceMediaEvent::default();
    let cached = Cell::new(0);
    cache_inbound_voice(&mut event, &clips.unwrap_or_default(), || {
        cached.set(cached.get() + 1)
    });
    assert_eq!(cached.get(), 1);
    assert_eq!(event, VoiceMediaEvent::default());
}

#[test]
fn telegram_voice_mention_gate_flag_truthiness_matches_upstream() {
    assert!(!gate_enabled(&voice_extra(None)));
    for (value, expected) in [
        (json!(true), true),
        (json!(false), false),
        (json!(" YES "), true),
        (json!("off"), false),
        (json!(1), true),
        (json!(0), false),
        (json!(["x"]), true),
        (json!([]), false),
    ] {
        let extra = voice_extra(Some(value.clone()));
        assert_eq!(gate_enabled(&extra), expected, "{value:?}");
    }
}
