//! Parity oracles for scripts/discord-voice-doctor.py @ a6d60ed (396 LOC).
//!
//! Mirrors the upstream doctor section by section against the pure
//! evaluation helpers: masking, line formatting, package aggregation,
//! opus fallback order, allow-list parsing, dotenv/config parsing, voice
//! mode counts, permission bits, guild verdicts, and Discord JSON parsing.
//!
//! Live probes (python imports, opus load, ffmpeg PATH, Discord HTTP) are
//! real code in the module; these tests pin their pure seams and recorded
//! response shapes. Live-network checks deferred to CI — agent execution
//! disabled (RULES §0.1).

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use hermes_tools::discord_voice_doctor::{
    config_path, config_warnings, env_file_path, evaluate_env, evaluate_guild,
    find_executable_in_dirs, format_check, format_guild_line, format_voice_mode_detail,
    format_warn, has_perm, header_block, hermes_home_from_override, is_admin, label_for_user_id,
    load_dotenv_file, mask, mask_username, overall_ok, parse_allowed_users, parse_bot_username,
    parse_dotenv_text, parse_guilds, parse_provider_from_yaml_text, parse_voice_config,
    probe_packages, resolve_opus_library, section_title, separator_line, summarize_voice_mode_json,
    summary_block, system_ok, voice_mode_path, voice_perm_bit, DEFAULT_STT_PROVIDER,
    DEFAULT_TTS_PROVIDER, FAIL, OK, OPUS_FALLBACK_PATHS, REQUIRED_VOICE_PERMS, VOICE_PERMS, WARN,
};

// ── mask ────────────────────────────────────────────────────────────────

#[test]
fn mask_empty_and_short_yield_stars() {
    assert_eq!(mask(""), "****");
    assert_eq!(mask("abc"), "****");
    assert_eq!(mask("1234567"), "****");
}

#[test]
fn mask_keeps_first_four_and_pads_rest() {
    assert_eq!(mask("12345678"), "1234****");
    assert_eq!(
        mask("DISCORD_TOKEN_VALUE"),
        format!("DISC{}", "*".repeat(15))
    );
    assert_eq!(mask("abcdefgh"), "abcd****");
}

#[test]
fn mask_username_keeps_first_three() {
    assert_eq!(mask_username("ab"), "ab");
    assert_eq!(mask_username("abc"), "abc");
    assert_eq!(mask_username("TestBot"), "Tes****");
}

// ── formatting ──────────────────────────────────────────────────────────

#[test]
fn check_lines_match_upstream_shapes() {
    assert_eq!(
        format_check("discord.py", true, "v2.3"),
        format!("  {OK} discord.py  (v2.3)")
    );
    assert_eq!(
        format_check("discord.py", false, "pip install discord.py[voice]"),
        format!("  {FAIL} discord.py  (pip install discord.py[voice])")
    );
    assert_eq!(format_check("ffmpeg", true, ""), format!("  {OK} ffmpeg"));
}

#[test]
fn warn_lines_match_upstream_shapes() {
    assert_eq!(
        format_warn("edge-tts", "not installed — edge TTS unavailable"),
        format!("  {WARN} edge-tts  (not installed — edge TTS unavailable)")
    );
    assert_eq!(
        format_warn("config.yaml", ""),
        format!("  {WARN} config.yaml")
    );
}

#[test]
fn sections_headers_and_summary_match_upstream() {
    assert_eq!(
        section_title("Python Packages"),
        "\n\x1b[1mPython Packages\x1b[0m"
    );
    let header = header_block();
    assert!(header.contains("Discord Voice Doctor"));
    assert!(header.contains(&"=".repeat(50)));
    assert_eq!(
        separator_line(),
        format!("\x1b[1m{}\x1b[0m", "-".repeat(50))
    );
    assert!(summary_block(true).contains("All checks passed — voice mode ready!"));
    assert!(summary_block(false).contains("Some checks failed — fix issues above."));
}

// ── packages ────────────────────────────────────────────────────────────

#[test]
fn package_probe_maps_keys_and_critical_path() {
    let all = probe_packages(&|_| true);
    assert!(all.critical_ok());
    assert!(all.faster_whisper && all.edge_tts && all.elevenlabs_sdk);

    let no_discord = probe_packages(&|k| k != "discord");
    assert!(!no_discord.critical_ok());

    let no_aead = probe_packages(&|k| k != "nacl.aead");
    assert!(no_aead.nacl);
    assert!(!no_aead.nacl_aead);
    assert!(!no_aead.critical_ok());

    let no_davey = probe_packages(&|k| k != "davey");
    assert!(!no_davey.critical_ok());

    // Optional-only gaps keep the critical path green.
    let bare = probe_packages(&|k| !matches!(k, "faster_whisper" | "edge_tts" | "elevenlabs"));
    assert!(bare.critical_ok());
    assert!(!bare.faster_whisper && !bare.edge_tts && !bare.elevenlabs_sdk);
}

// ── system tools ────────────────────────────────────────────────────────

#[test]
fn opus_fallback_paths_match_upstream_order() {
    assert_eq!(
        OPUS_FALLBACK_PATHS,
        &[
            "/opt/homebrew/lib/libopus.dylib",
            "/usr/local/lib/libopus.dylib",
            "/usr/lib/x86_64-linux-gnu/libopus.so.0",
            "/usr/lib/aarch64-linux-gnu/libopus.so.0",
            "/usr/lib/libopus.so",
            "/usr/lib64/libopus.so",
        ]
    );
}

#[test]
fn opus_resolution_prefers_find_library_then_fallbacks() {
    let never = |_: &str| false;
    assert_eq!(
        resolve_opus_library(Some("/custom/libopus.so"), &never),
        Some("/custom/libopus.so".to_string())
    );
    // Empty find_library hit falls through to fallbacks.
    assert_eq!(resolve_opus_library(Some(""), &never), None);
    let first_only = |p: &str| p == OPUS_FALLBACK_PATHS[0];
    assert_eq!(
        resolve_opus_library(None, &first_only),
        Some(OPUS_FALLBACK_PATHS[0].to_string())
    );
    let last_only = |p: &str| p == OPUS_FALLBACK_PATHS[5];
    assert_eq!(
        resolve_opus_library(None, &last_only),
        Some(OPUS_FALLBACK_PATHS[5].to_string())
    );
}

#[test]
fn system_ok_matches_upstream_skip_semantics() {
    // Discord present: opus failure fails, ffmpeg failure fails.
    assert!(system_ok(true, true, true));
    assert!(!system_ok(true, false, true));
    assert!(!system_ok(true, true, false));
    // Discord missing: opus is a skipped warn, only ffmpeg matters.
    assert!(system_ok(false, false, true));
    assert!(!system_ok(false, false, false));
}

#[test]
fn find_executable_in_dirs_finds_exec_files_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("ffmpeg");
    fs::write(&bin, "#!/bin/sh\nexit 0\n").expect("write fake ffmpeg");
    #[cfg(unix)]
    {
        let mut perms = fs::metadata(&bin).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).expect("chmod");
    }
    let dirs = vec![dir.path().to_path_buf()];
    assert_eq!(find_executable_in_dirs("ffmpeg", &dirs), Some(bin));
    assert_eq!(find_executable_in_dirs("missing-tool", &dirs), None);
    let empty: Vec<PathBuf> = Vec::new();
    assert_eq!(find_executable_in_dirs("ffmpeg", &empty), None);
}

// ── env ─────────────────────────────────────────────────────────────────

#[test]
fn allowed_users_split_trims_and_drops_empties() {
    assert_eq!(
        parse_allowed_users("123, 456,, 789 "),
        vec!["123".to_string(), "456".to_string(), "789".to_string()]
    );
    assert!(parse_allowed_users("").is_empty());
    assert!(parse_allowed_users("   , ").is_empty());
}

#[test]
fn user_labels_mask_or_show_resolved_name() {
    assert_eq!(label_for_user_id("12345678", None), "1234****");
    assert_eq!(
        label_for_user_id("12345678", Some("SomeUser")),
        "SomeUser (1234****)"
    );
}

#[test]
fn env_ok_is_token_presence_only() {
    let ok = evaluate_env("tok123456", "1,2", "", "");
    assert!(ok.token_present && ok.ok);
    assert_eq!(ok.allowed_count, 2);
    assert!(!ok.groq_present && !ok.eleven_present);

    let missing = evaluate_env("", "1", "g12345678", "e12345678");
    assert!(!missing.token_present && !missing.ok);
    assert!(missing.groq_present && missing.eleven_present);
}

#[test]
fn dotenv_parses_keys_quotes_comments_and_export() {
    let map = parse_dotenv_text(
        "# comment\nDISCORD_BOT_TOKEN=tok12345678\nexport GROQ_API_KEY=\"g-key\" # inline\nEMPTY=\nBADLINE\n",
    );
    assert_eq!(
        map.get("DISCORD_BOT_TOKEN").map(String::as_str),
        Some("tok12345678")
    );
    assert_eq!(map.get("GROQ_API_KEY").map(String::as_str), Some("g-key"));
    assert_eq!(map.get("EMPTY").map(String::as_str), Some(""));
    assert!(!map.contains_key("BADLINE"));
}

#[test]
fn dotenv_file_missing_reads_empty_and_present_file_parses() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("nope.env");
    assert!(load_dotenv_file(&missing).is_empty());

    let file = dir.path().join(".env");
    fs::write(&file, "DISCORD_BOT_TOKEN=tok12345678\n").expect("write dotenv");
    let map = load_dotenv_file(&file);
    assert_eq!(
        map.get("DISCORD_BOT_TOKEN").map(String::as_str),
        Some("tok12345678")
    );
}

#[test]
fn hermes_paths_resolve_under_home() {
    let home: PathBuf = hermes_home_from_override(Some("/tmp/x"), "/home/u");
    assert_eq!(home, PathBuf::from("/tmp/x"));
    let home = hermes_home_from_override(None, "/home/u");
    assert_eq!(home, PathBuf::from("/home/u/.hermes"));
    assert_eq!(env_file_path(&home), home.join(".env"));
    assert_eq!(config_path(&home), home.join("config.yaml"));
    assert_eq!(voice_mode_path(&home), home.join("gateway_voice_mode.json"));
}

// ── config ──────────────────────────────────────────────────────────────

#[test]
fn provider_scan_reads_sections_with_defaults() {
    let cfg = parse_voice_config("stt:\n  provider: groq\ntts:\n  provider: elevenlabs\n");
    assert_eq!(cfg.stt_provider, "groq");
    assert_eq!(cfg.tts_provider, "elevenlabs");

    let empty = parse_voice_config("# nothing\n");
    assert_eq!(empty.stt_provider, DEFAULT_STT_PROVIDER);
    assert_eq!(empty.tts_provider, DEFAULT_TTS_PROVIDER);

    assert_eq!(
        parse_provider_from_yaml_text("stt:\n  provider: \"mistral\" # comment\n", "stt"),
        Some("mistral".to_string())
    );
    assert_eq!(
        parse_provider_from_yaml_text("stt:\n  backend: x\n", "stt"),
        None
    );
    // Provider under the wrong section does not leak across.
    assert_eq!(
        parse_provider_from_yaml_text("tts:\n  provider: edge\n", "stt"),
        None
    );
}

#[test]
fn config_warnings_match_upstream_lines_in_order() {
    assert_eq!(
        config_warnings("groq", "elevenlabs", false, false, true),
        vec![
            "STT config says groq but GROQ_API_KEY is missing".to_string(),
            "TTS config says elevenlabs but ELEVENLABS_API_KEY is missing".to_string(),
        ]
    );
    assert_eq!(
        config_warnings("mistral", "mistral", true, true, false),
        vec![
            "STT config says mistral but MISTRAL_API_KEY is missing".to_string(),
            "TTS config says mistral but MISTRAL_API_KEY is missing".to_string(),
        ]
    );
    assert!(config_warnings("local", "edge", false, false, false).is_empty());
    assert!(config_warnings("groq", "edge", true, false, false).is_empty());
}

// ── voice mode ──────────────────────────────────────────────────────────

#[test]
fn voice_mode_counts_on_off_and_total() {
    let summary = summarize_voice_mode_json(r#"{"a": "all", "b": "off", "c": "off", "d": "solo"}"#)
        .expect("parse");
    assert_eq!(summary.on, 1);
    assert_eq!(summary.off, 2);
    assert_eq!(summary.total, 4);
    assert_eq!(format_voice_mode_detail(&summary), "1 on, 2 off, 4 total");
}

#[test]
fn voice_mode_rejects_non_object_json() {
    assert_eq!(
        summarize_voice_mode_json("{bad json"),
        Err("parse error".to_string())
    );
    assert_eq!(
        summarize_voice_mode_json("[1, 2]"),
        Err("parse error".to_string())
    );
    let empty = summarize_voice_mode_json("{}").expect("empty object");
    assert_eq!((empty.on, empty.off, empty.total), (0, 0, 0));
}

// ── permissions ─────────────────────────────────────────────────────────

#[test]
fn voice_perm_table_matches_upstream_bits() {
    assert_eq!(VOICE_PERMS.len(), 14);
    assert_eq!(voice_perm_bit("Connect"), Some(20));
    assert_eq!(voice_perm_bit("Speak"), Some(21));
    assert_eq!(voice_perm_bit("View Channel"), Some(10));
    assert_eq!(voice_perm_bit("Send Messages"), Some(11));
    assert_eq!(voice_perm_bit("Send Voice Messages"), Some(46));
    assert_eq!(voice_perm_bit("Nope"), None);
    assert_eq!(
        REQUIRED_VOICE_PERMS,
        &["Connect", "Speak", "View Channel", "Send Messages"]
    );
}

#[test]
fn admin_bit_and_perm_checks() {
    assert!(is_admin(1u64 << 3));
    assert!(!is_admin(0));
    assert!(has_perm(1u64 << 20, 20));
    assert!(!has_perm(1u64 << 20, 21));
}

#[test]
fn guild_verdicts_match_upstream_branches() {
    let admin = evaluate_guild("AdminGuild", 1u64 << 3);
    assert!(admin.admin && admin.missing.is_empty());
    assert_eq!(admin.has.len(), 14);
    assert!(format_guild_line(&admin).contains("Administrator (all permissions)"));

    // Connect + Speak only: missing View Channel and Send Messages.
    let partial = evaluate_guild("Partial", (1u64 << 20) | (1u64 << 21));
    assert!(!partial.admin);
    assert_eq!(
        partial.missing,
        vec!["View Channel".to_string(), "Send Messages".to_string()]
    );
    let line = format_guild_line(&partial);
    assert!(line.contains("missing View Channel, Send Messages"));

    // All four required plus extras: clean bill.
    let full = evaluate_guild(
        "Full",
        (1u64 << 10) | (1u64 << 11) | (1u64 << 20) | (1u64 << 21) | (1u64 << 25),
    );
    assert!(full.missing.is_empty());
    let line = format_guild_line(&full);
    assert!(line.contains("Connect") && line.contains("Use VAD"));
}

// ── discord JSON ────────────────────────────────────────────────────────

#[test]
fn bot_username_parses_and_rejects_malformed() {
    assert_eq!(
        parse_bot_username(r#"{"username": "VoiceBot", "id": "1"}"#),
        Ok("VoiceBot".to_string())
    );
    assert_eq!(parse_bot_username("{}"), Err("parse error".to_string()));
    assert_eq!(parse_bot_username("nope"), Err("parse error".to_string()));
}

#[test]
fn guild_list_parses_numbers_and_numeric_strings() {
    let guilds = parse_guilds(
        r#"[{"name": "A", "permissions": "8"}, {"name": "B", "permissions": 104324673}]"#,
    )
    .expect("parse");
    assert_eq!(guilds.len(), 2);
    assert_eq!(guilds[0].name, "A");
    assert_eq!(guilds[0].permissions, 8);
    assert_eq!(guilds[1].permissions, 104324673);

    assert_eq!(parse_guilds("[]"), Ok(vec![]));
    assert_eq!(parse_guilds("{}"), Err("parse error".to_string()));
    assert_eq!(
        parse_guilds(r#"[{"name": "A"}]"#),
        Err("parse error".to_string())
    );
    assert_eq!(
        parse_guilds(r#"[{"permissions": 8}]"#),
        Err("parse error".to_string())
    );
}

// ── overall ─────────────────────────────────────────────────────────────

#[test]
fn overall_ok_ands_all_sections_configs_never_fail() {
    assert!(overall_ok(true, true, true, true));
    assert!(!overall_ok(false, true, true, true));
    assert!(!overall_ok(true, false, true, true));
    assert!(!overall_ok(true, true, false, true));
    assert!(!overall_ok(true, true, true, false));
}
