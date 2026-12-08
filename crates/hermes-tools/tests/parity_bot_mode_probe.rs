//! Parity tests for `bot_mode_probe` (`bots/roster_probe.py` @ a6d60ed,
//! reached via the `tools/bot_mode_probe.py` shim).
//!
//! Oracle: live Python behavior at the pin — the roster applies the same
//! identity predicate as `profile list`, the section is silent unless a
//! profile is Bot-Mode-managed, and the capability epoch flips on every
//! surface axis. All homes are real temp dirs; no mocks.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::bot_mode_probe;

fn make_home() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp home")
}

fn home_path(td: &tempfile::TempDir) -> PathBuf {
    td.path().join(".hermes")
}

fn make_bot_profile(root: &Path, name: &str, managed: bool) -> PathBuf {
    let d = root.join("profiles").join(name);
    fs::create_dir_all(&d).expect("profile dir");
    if managed {
        fs::write(
            d.join("profile.yaml"),
            "ui_meta:\n  hermes-bots:\n    shape: cloud\n    color: '#8b5cf6'\n",
        )
        .expect("profile.yaml");
    }
    d
}

fn managed_home(td: &tempfile::TempDir, name: &str) -> (PathBuf, PathBuf) {
    let home = home_path(td);
    fs::create_dir_all(&home).expect("home dir");
    let profile = make_bot_profile(&home, name, true);
    (home, profile)
}

#[test]
fn roster_excludes_infra_dirs_and_tombstones() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    for stray in ["sessions", "logs"] {
        fs::create_dir_all(home.join("profiles").join(stray).join("cron")).expect("stray dir");
    }
    // Deleted profile: tombstone at profiles/.deleted/<name>.
    make_bot_profile(&home, "ghost", true);
    fs::create_dir_all(home.join("profiles").join(".deleted")).expect("tombstone dir");
    fs::write(home.join("profiles").join(".deleted").join("ghost"), "deleted\n")
        .expect("tombstone");

    let names: Vec<String> = bot_mode_probe::roster(&home).iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(names, vec!["default".to_string(), "researcher".to_string()]);
    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.contains("`@researcher`"));
    for stray in ["sessions", "logs", "ghost"] {
        assert!(!section.contains(&format!("`@{stray}`")));
    }
}

#[test]
fn roster_excludes_dirs_failing_the_profile_id_regex() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    for stray in ["_backup_removed_20260920", ".staging-area"] {
        let d = home.join("profiles").join(stray);
        fs::create_dir_all(&d).expect("stray dir");
        fs::write(d.join("config.yaml"), "model:\n  name: test\n").expect("marker");
    }

    let names: Vec<String> = bot_mode_probe::roster(&home).iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(names, vec!["default".to_string(), "researcher".to_string()]);
    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.contains("`@researcher`"));
    assert!(!section.contains("_backup_removed_20260920"));
    assert!(!section.contains(".staging-area"));
}

#[test]
fn silent_when_no_profile_is_bot_managed() {
    let td = make_home();
    let home = home_path(&td);
    fs::create_dir_all(&home).expect("home dir");
    make_bot_profile(&home, "researcher", false);
    assert_eq!(bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true), "");
    assert!(!bot_mode_probe::is_bot_mode_managed(Some(&home)));
}

#[test]
fn emits_for_default_when_any_profile_is_managed() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    assert!(bot_mode_probe::is_bot_mode_managed(Some(&home)));

    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.starts_with("## Messaging other agents"));
    // The default's callable alias is @hermes, never @default.
    assert!(section.contains("@hermes"));
    assert!(!section.contains("@default"));
    assert!(section.contains("@researcher"));
    assert!(section.contains("message_agent"));
}

#[test]
fn emits_for_named_profile_with_own_handle() {
    let td = make_home();
    let (home, _) = managed_home(&td, "coder");
    let profile_dir = home.join("profiles").join("coder");

    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&profile_dir), true);
    assert!(section.contains("@coder"));
    // Teammate roster excludes self, includes default (as @hermes).
    let roster_block = section.split("Your teammates").nth(1).expect("roster block");
    assert!(roster_block.contains("`@hermes`"));
    assert!(!roster_block.contains("`@coder`"));
    // ... while the "You are" line names self.
    assert!(section.contains("You are `@coder`"));
}

#[test]
fn teammate_message_returns_one_current_turn_reply() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    let inbound = section.split("When YOU receive").nth(1).expect("inbound contract");
    let inbound = inbound.split("You are `@").next().expect("contract end");

    assert!(inbound
        .contains("return your concise, substantive reply as this turn's final response"));
    assert!(inbound.contains("transport already captures your final response"));
    assert!(inbound.contains("Use message_agent only to initiate a separate message"));
    // The FYI exit rides the transport's silence tokens, not a prose ack.
    assert!(inbound.contains("intentional silence token"));
    assert!(!inbound.contains("reply concisely via message_agent"));
    assert!(!inbound.contains("staying silent is fine"));
}

#[test]
fn roster_lines_carry_roles() {
    let td = make_home();
    let home = home_path(&td);
    fs::create_dir_all(&home).expect("home dir");
    let d = home.join("profiles").join("researcher");
    fs::create_dir_all(&d).expect("profile dir");
    fs::write(
        d.join("profile.yaml"),
        "description: Deep research and literature review\n\
         ui_meta:\n\
         \x20 hermes-bots:\n\
         \x20   title: Research Buddy\n",
    )
    .expect("profile.yaml");

    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.contains("`@researcher`"));
    assert!(section.contains("Research Buddy"));
    assert!(section.contains("Deep research and literature review"));
}

#[test]
fn soul_legacy_protocol_no_longer_suppresses_live_section() {
    let td = make_home();
    let (home, _) = managed_home(&td, "coder");
    fs::write(home.join("SOUL.md"), "# Me\n\n## Messaging other agents\nold plugin text\n")
        .expect("SOUL.md");

    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.contains("`@coder`"));
    let stripped = bot_mode_probe::strip_legacy_protocol(
        &fs::read_to_string(home.join("SOUL.md")).expect("read"),
    );
    assert_eq!(stripped, "# Me\n");
    // Idempotent: a second strip is a no-op.
    assert_eq!(bot_mode_probe::strip_legacy_protocol(&stripped), stripped);
    // No heading at all: returned unchanged, even without a trailing newline.
    assert_eq!(bot_mode_probe::strip_legacy_protocol("# Me"), "# Me");
}

#[test]
fn deterministic_across_calls_until_force_refresh() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let first = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), false);
    // Even if the filesystem changes, the cached result is byte-stable for
    // the life of the process (prompt-cache invariant).
    make_bot_profile(&home, "newbot", true);
    let second = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), false);
    assert_eq!(first, second);
    // An explicit refresh picks the new teammate up.
    let refreshed = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(refreshed.contains("`@newbot`"));
    assert_ne!(first, refreshed);
}

#[test]
fn never_raises_on_garbage() {
    let td = make_home();
    let home = home_path(&td);
    fs::create_dir_all(&home).expect("home dir");
    let bad = home.join("profiles").join("bad");
    fs::create_dir_all(&bad).expect("bad dir");
    fs::write(bad.join("profile.yaml"), "ui_meta: [unclosed").expect("bad yaml");
    assert!(bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true).is_empty());
}

#[test]
fn fingerprint_changes_on_each_capability_axis() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let base = bot_mode_probe::capability_fingerprint(Some(&home));

    // New skill installed.
    let skill = home.join("skills").join("web").join("scraping");
    fs::create_dir_all(&skill).expect("skill dir");
    fs::write(skill.join("SKILL.md"), "---\nname: scraping\n---\n").expect("skill");
    let after_skill = bot_mode_probe::capability_fingerprint(Some(&home));
    assert_ne!(after_skill, base);

    // Toolset pin changed (the key `hermes tools enable/disable` writes).
    fs::write(
        home.join("config.yaml"),
        "platform_toolsets:\n  desktop: [hermes-desktop, computer_use]\n",
    )
    .expect("config");
    let after_tools = bot_mode_probe::capability_fingerprint(Some(&home));
    assert_ne!(after_tools, after_skill);

    // Global suppression changed.
    fs::write(
        home.join("config.yaml"),
        "platform_toolsets:\n  desktop: [hermes-desktop, computer_use]\n\
         agent:\n\
         \x20 disabled_toolsets: [computer_use]\n",
    )
    .expect("config");
    let after_disabled = bot_mode_probe::capability_fingerprint(Some(&home));
    assert_ne!(after_disabled, after_tools);

    // MCP server added.
    fs::write(
        home.join("config.yaml"),
        "platform_toolsets:\n  desktop: [hermes-desktop, computer_use]\n\
         agent:\n\
         \x20 disabled_toolsets: [computer_use]\n\
         mcp_servers:\n\
         \x20 github:\n\
         \x20   preset: github\n",
    )
    .expect("config");
    let after_mcp = bot_mode_probe::capability_fingerprint(Some(&home));
    assert_ne!(after_mcp, after_disabled);

    // SOUL edited.
    fs::write(home.join("SOUL.md"), "# New identity\n").expect("soul");
    let after_soul = bot_mode_probe::capability_fingerprint(Some(&home));
    assert_ne!(after_soul, after_mcp);

    // Teammate added to the roster.
    make_bot_profile(&home, "coder", true);
    assert_ne!(bot_mode_probe::capability_fingerprint(Some(&home)), after_soul);
}

#[test]
fn fingerprint_changes_when_model_vision_override_flips() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let config = home.join("config.yaml");

    fs::write(&config, "model:\n  supports_vision: true\n").expect("config");
    let vision_enabled = bot_mode_probe::capability_fingerprint(Some(&home));
    let stamped = format!("system stuff\n\n{}", bot_mode_probe::epoch_line(Some(&home)));
    assert_eq!(vision_enabled, bot_mode_probe::capability_fingerprint(Some(&home)));
    assert!(!bot_mode_probe::stored_prompt_capability_stale(&stamped, Some(&home)));

    fs::write(&config, "model:\n  supports_vision: false\n").expect("config");
    let vision_disabled = bot_mode_probe::capability_fingerprint(Some(&home));
    assert_ne!(vision_disabled, vision_enabled);
    assert!(bot_mode_probe::stored_prompt_capability_stale(&stamped, Some(&home)));

    let restamped = format!("system stuff\n\n{}", bot_mode_probe::epoch_line(Some(&home)));
    assert!(!bot_mode_probe::stored_prompt_capability_stale(&restamped, Some(&home)));
    fs::write(&config, "model:\n  supports_vision: true\n").expect("config");
    assert_ne!(bot_mode_probe::capability_fingerprint(Some(&home)), vision_disabled);
}

#[test]
fn vision_override_spellings_share_one_fingerprint() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let config = home.join("config.yaml");

    fs::write(&config, "model:\n  supports_vision: true\n").expect("config");
    let enabled = bot_mode_probe::capability_fingerprint(Some(&home));
    fs::write(&config, "model:\n  supports_vision: yes\n").expect("config");
    assert_eq!(bot_mode_probe::capability_fingerprint(Some(&home)), enabled);
    fs::write(&config, "model:\n  supports_vision: false\n").expect("config");
    assert_ne!(bot_mode_probe::capability_fingerprint(Some(&home)), enabled);
}

#[test]
fn fingerprint_changes_when_model_context_length_override_changes() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let config = home.join("config.yaml");

    fs::write(&config, "model:\n  context_length: 32768\n").expect("config");
    let narrow = bot_mode_probe::capability_fingerprint(Some(&home));
    fs::write(&config, "model:\n  context_length: 131072\n").expect("config");
    assert_ne!(bot_mode_probe::capability_fingerprint(Some(&home)), narrow);
    fs::write(&config, "model:\n  context_length: 32768\n").expect("config");
    assert_eq!(bot_mode_probe::capability_fingerprint(Some(&home)), narrow);
}

#[test]
fn stored_prompt_staleness() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");

    let stamped = format!("system stuff\n\n{}", bot_mode_probe::epoch_line(Some(&home)));
    // Unchanged surface: not stale (cache preserved).
    assert!(!bot_mode_probe::stored_prompt_capability_stale(&stamped, Some(&home)));

    // Capability change: stale exactly once.
    let skill = home.join("skills").join("new-skill");
    fs::create_dir_all(&skill).expect("skill dir");
    fs::write(skill.join("SKILL.md"), "---\nname: new-skill\n---\n").expect("skill");
    assert!(bot_mode_probe::stored_prompt_capability_stale(&stamped, Some(&home)));
    let restamped = format!("system stuff\n\n{}", bot_mode_probe::epoch_line(Some(&home)));
    assert!(!bot_mode_probe::stored_prompt_capability_stale(&restamped, Some(&home)));

    // Prompts without a stamp (every non-Bot-Chat session) are never stale.
    assert!(!bot_mode_probe::stored_prompt_capability_stale("ordinary prompt", Some(&home)));
    assert!(!bot_mode_probe::stored_prompt_capability_stale("", Some(&home)));
}

#[test]
fn legacy_bot_chat_upgrade() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");

    let legacy = "old prompt with no protocol and no stamp";
    // Legacy Bot Chat on a managed install: upgrade once.
    assert!(bot_mode_probe::stored_bot_chat_prompt_needs_upgrade(legacy, Some(&home)));

    // A rebuilt prompt (stamped) never re-fires.
    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    let upgraded = format!("{legacy}\n\n{section}\n\n{}", bot_mode_probe::epoch_line(Some(&home)));
    assert!(!bot_mode_probe::stored_bot_chat_prompt_needs_upgrade(&upgraded, Some(&home)));

    // SOUL-era prompt (frozen roster rode in from SOUL.md, no stamp): upgrade once.
    assert!(bot_mode_probe::stored_bot_chat_prompt_needs_upgrade(
        "prompt containing\n## Messaging other agents\nfrom SOUL",
        Some(&home)
    ));

    // Unmanaged install: probe silent, never upgrades.
    let td2 = make_home();
    let home2 = home_path(&td2);
    fs::create_dir_all(&home2).expect("home2");
    assert!(!bot_mode_probe::stored_bot_chat_prompt_needs_upgrade(legacy, Some(&home2)));
}

#[test]
fn peer_paragraph_lists_registered_peers() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    fs::write(
        home.join("config.yaml"),
        "bot_peers:\n  spark:\n    url: http://spark.lan:8377\n  homelab:\n    url: http://homelab.lan:8377\n",
    )
    .expect("config");

    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.contains("`homelab`") && section.contains("`spark`"));
}

#[test]
fn fingerprint_changes_when_a_peer_is_registered() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");

    let before = bot_mode_probe::capability_fingerprint(Some(&home));
    fs::write(home.join("config.yaml"), "bot_peers:\n  spark:\n    url: http://spark.lan:8377\n")
        .expect("config");
    assert_ne!(bot_mode_probe::capability_fingerprint(Some(&home)), before);
}

#[test]
fn roster_resolves_default_to_root_home_over_stray_directory() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    // A stray profiles/default/ directory must not shadow the reserved root home.
    let stray = home.join("profiles").join("default");
    fs::create_dir_all(&stray).expect("stray dir");
    fs::write(stray.join("state.db"), b"").expect("marker");

    let found: HashMap<String, PathBuf> =
        bot_mode_probe::roster(&home).into_iter().collect();
    assert_eq!(found.get("default"), Some(&home));
    assert_eq!(found.get("researcher"), Some(&home.join("profiles").join("researcher")));
    assert_eq!(found.len(), 2);
}

#[test]
fn remote_roster_paragraph_and_fingerprint() {
    let td = make_home();
    let (home, _) = managed_home(&td, "researcher");
    let before = bot_mode_probe::capability_fingerprint(Some(&home));

    let relay = home.join("bot_relay");
    fs::create_dir_all(&relay).expect("relay dir");
    fs::write(
        relay.join("roster.json"),
        r#"{"agents": [{"profile": "x", "handle": "Xena", "connection_id": "c1",
            "connection_label": "Desk", "title": "Helper", "description": "helps"}]}"#,
    )
    .expect("roster");

    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(section.contains("OTHER connected machines"));
    assert!(section.contains("@Xena"));
    assert_ne!(bot_mode_probe::capability_fingerprint(Some(&home)), before);

    // Malformed relay roster reads as empty, never raises.
    fs::write(relay.join("roster.json"), "not json").expect("bad roster");
    let section = bot_mode_probe::get_bot_mode_protocol_section(Some(&home), true);
    assert!(!section.contains("OTHER connected machines"));
}

#[test]
fn alias_forms_mirror_desktop_mention_forms() {
    // Slugified and collapsed forms, lower-cased.
    let forms = bot_mode_probe::alias_forms("Dr. Foo");
    assert!(forms.contains("dr-foo"));
    assert!(forms.contains("drfoo"));
    // Reserved tokens and empty forms are dropped.
    for reserved in ["all", "everyone", "user", "default", "hermes", ""] {
        assert!(!bot_mode_probe::alias_forms(reserved).contains(reserved));
    }
    let hermes_title: HashSet<String> = bot_mode_probe::alias_forms("Hermes");
    assert!(hermes_title.is_empty());
    assert!(bot_mode_probe::alias_forms("").is_empty());
}

#[test]
fn handle_mapping_reserves_hermes_for_default() {
    let names = vec!["default".to_string(), "researcher".to_string()];
    assert_eq!(bot_mode_probe::handle_for("default", &names), "hermes");
    assert_eq!(bot_mode_probe::handle_for("researcher", &names), "researcher");
    assert_eq!(bot_mode_probe::profile_for_handle("hermes", &names), "default");
    // A pre-reservation profiles/hermes keeps @hermes; default answers to @default.
    let taken = vec!["default".to_string(), "hermes".to_string()];
    assert_eq!(bot_mode_probe::handle_for("default", &taken), "default");
    assert_eq!(bot_mode_probe::profile_for_handle("hermes", &taken), "hermes");
}

#[test]
fn friendly_display_name_leads_roster_role() {
    let td = make_home();
    let home = home_path(&td);
    fs::create_dir_all(&home).expect("home dir");
    let d = home.join("profiles").join("scribe");
    fs::create_dir_all(&d).expect("profile dir");
    fs::write(
        d.join("profile.yaml"),
        "display_name: Maia\ndescription: writes docs\n\
         ui_meta:\n\
         \x20 hermes-bots:\n\
         \x20   title: Scribe\n",
    )
    .expect("profile.yaml");

    // Renamed primary signs with the display name; folder id stays addressable.
    let names = vec!["default".to_string(), "scribe".to_string()];
    assert_eq!(
        bot_mode_probe::display_name("scribe", &d, &names),
        "Scribe".to_string()
    );
    let role = bot_mode_probe::profile_role(&d);
    assert!(role.starts_with("Maia"));
    assert!(role.contains("Scribe"));
    let taken = bot_mode_probe::local_taken_forms(&home);
    assert!(taken.contains("scribe"));
    assert!(taken.contains("maia"));
}