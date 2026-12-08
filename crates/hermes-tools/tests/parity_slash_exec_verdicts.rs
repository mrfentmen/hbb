//! Parity oracles for `scripts/dump_slash_exec_verdicts.py` @ a6d60ed.
//! Upstream oracle: `tests/hermes_cli/test_slash_exec_verdicts.py`
//! (catalog `slash_exec` is the owner's verdict; committed dump matches).
//! Evidence tier: unit (pure verdict tables + JSON shape, no gateway).

use std::collections::BTreeMap;

use hermes_tools::slash_exec_verdicts::{
    bare_verdict, check, command_verdict, render, route_argv, verdicts, SlashCommand, Verdict,
    OUT_REL, STALE_HINT, USAGE,
};

fn registry() -> Vec<SlashCommand> {
    vec![
        SlashCommand::new("status", &["st"]),
        SlashCommand::new("title", &[]),
        SlashCommand::new("cron", &[]),
        SlashCommand::new("handoff", &[]),
        SlashCommand::new("skills", &[]),
    ]
}

#[test]
fn read_control_and_refused_bare_verdicts() {
    assert_eq!(bare_verdict("status"), Verdict::Read);
    assert_eq!(bare_verdict("title"), Verdict::Control);
    assert_eq!(bare_verdict("goal"), Verdict::Control);
    assert_eq!(bare_verdict("plan"), Verdict::Control);
    assert_eq!(bare_verdict("approvals"), Verdict::Control);
    assert_eq!(bare_verdict("approve"), Verdict::Control);
    assert_eq!(bare_verdict("toolsets"), Verdict::Read);
    assert_eq!(bare_verdict("cron"), Verdict::Read);
    assert_eq!(bare_verdict("handoff"), Verdict::Refused);
    assert_eq!(bare_verdict("worktree"), Verdict::Refused);
}

#[test]
fn alias_shares_canonical_verdict_and_key_is_slash_prefixed() {
    let map = verdicts(&registry());
    assert_eq!(map["/status"], true);
    assert_eq!(map["/st"], true);
    assert_eq!(map["/handoff"], false);
    assert!(!map.contains_key("status"));
}

#[test]
fn cron_write_form_is_control_while_bare_and_list_read() {
    assert_eq!(command_verdict("cron", "").unwrap(), Verdict::Read);
    assert_eq!(command_verdict("cron", "list").unwrap(), Verdict::Read);
    assert_eq!(
        command_verdict("cron", "list --all").unwrap(),
        Verdict::Read
    );
    assert_eq!(
        command_verdict("cron", "add hourly echo hi").unwrap(),
        Verdict::Control
    );
}

#[test]
fn arg_gated_forms_match_upstream_tables() {
    // _READ_ARGUMENTS write forms fall through to refused for these names.
    assert_eq!(command_verdict("usage", "reset").unwrap(), Verdict::Refused);
    assert_eq!(
        command_verdict("kanban", "create").unwrap(),
        Verdict::Refused
    );
    assert_eq!(command_verdict("kanban", "list").unwrap(), Verdict::Read);
    assert_eq!(
        command_verdict("kanban", "--board mine list").unwrap(),
        Verdict::Read
    );
    // _CONTROL_ARGUMENTS.
    assert_eq!(
        command_verdict("model", "--runtime").unwrap(),
        Verdict::Control
    );
    assert_eq!(command_verdict("model", "").unwrap(), Verdict::Refused);
    assert_eq!(
        command_verdict("skills", "approve").unwrap(),
        Verdict::Control
    );
    assert_eq!(command_verdict("skills", "pending").unwrap(), Verdict::Read);
    // _REFUSED_ARGUMENTS.
    assert_eq!(command_verdict("voice", "tts").unwrap(), Verdict::Refused);
    assert_eq!(command_verdict("voice", "list").unwrap(), Verdict::Control);
    assert_eq!(
        command_verdict("platforms", "pause x").unwrap(),
        Verdict::Refused
    );
    assert_eq!(command_verdict("platforms", "").unwrap(), Verdict::Read);
    // Unclosed quotes propagate like AuthorityRefusal(invalid_params).
    assert!(command_verdict("cron", "add 'oops").is_err());
    assert!(command_verdict("kanban", "show 'oops").is_err());
}

#[test]
fn render_is_sorted_indented_and_newline_terminated() {
    let rendered = render(&registry());
    assert!(rendered.ends_with('\n'));
    assert!(!rendered.ends_with("\n\n"));
    let parsed: BTreeMap<String, bool> =
        serde_json::from_str(&rendered).expect("rendered dump parses");
    let keys: Vec<&String> = parsed.keys().collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    // Indent-2 shape like json.dumps(indent=2).
    assert!(rendered.contains("{\n  \"/cron\""));
    assert_eq!(parsed["/status"], true);
    assert_eq!(parsed["/handoff"], false);
}

#[test]
fn check_and_arg_routing_mirror_main() {
    let commands = registry();
    let rendered = render(&commands);
    assert!(check(&rendered, &commands));
    assert!(!check("{}", &commands));
    assert_eq!(route_argv(&[], None, &rendered), Ok(true));
    assert_eq!(route_argv(&["--check"], Some(&rendered), &rendered), Ok(false));
    assert_eq!(route_argv(&["--check"], Some("{}"), &rendered), Err(1));
    assert_eq!(route_argv(&["--check"], None, &rendered), Err(1));
    assert_eq!(route_argv(&["--bogus"], None, &rendered), Err(2));
    assert_eq!(OUT_REL, "apps/shared/src/slash-exec-verdicts.json");
    assert!(STALE_HINT.contains("is stale"));
    assert!(USAGE.contains("[--check]"));
}
