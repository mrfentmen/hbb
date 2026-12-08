//! Parity oracles for `scripts/dump_desktop_slash_registry.py` @ a6d60ed,
//! plus `tests/hermes_cli/test_desktop_slash_registry.py` coverage shape.
//! Name lookup itself (`resolve_command`) stays in the `hermes-cli` lane.

use std::path::Path;

use hermes_tools::dump_desktop_slash_registry::{
    check_exit, check_file, classify_args, desktop_surface_registry, is_fresh, render_registry,
    stale_hint, usage_exit, usage_line, write_registry, wrote_line, DesktopCommand, DumpAction,
};

fn sample() -> Vec<DesktopCommand<'static>> {
    vec![
        DesktopCommand {
            name: "b",
            aliases: &["a"],
            desktop: Some("terminal"),
        },
        DesktopCommand {
            name: "c",
            aliases: &[],
            desktop: None,
        },
    ]
}

#[test]
fn render_sorts_keys_with_two_space_indent_and_trailing_newline() {
    let rendered = render_registry(&sample());
    assert_eq!(
        rendered,
        "{\n  \"/a\": \"terminal\",\n  \"/b\": \"terminal\",\n  \"/c\": null\n}\n"
    );
}

#[test]
fn rendered_output_parses_back_to_the_registry_map() {
    let rendered = render_registry(&sample());
    let value: serde_json::Value =
        serde_json::from_str(&rendered).expect("rendered dump is valid JSON");
    assert_eq!(value["/a"], serde_json::Value::String("terminal".to_string()));
    assert_eq!(value["/c"], serde_json::Value::Null);
}

#[test]
fn empty_and_blank_desktop_render_null_like_desktop_or_none() {
    let commands = vec![
        DesktopCommand {
            name: "offered",
            aliases: &[],
            desktop: None,
        },
        DesktopCommand {
            name: "blank",
            aliases: &[],
            desktop: Some(""),
        },
    ];
    let registry = desktop_surface_registry(&commands);
    assert!(registry["/offered"].is_none());
    assert!(registry["/blank"].is_none());
    assert!(render_registry(&commands).contains("\"/blank\": null"));
}

#[test]
fn aliases_expand_with_the_canonical_disposition() {
    let commands = vec![DesktopCommand {
        name: "prompt",
        aliases: &["compose"],
        desktop: Some("terminal"),
    }];
    let registry = desktop_surface_registry(&commands);
    assert_eq!(registry["/prompt"], Some("terminal".to_string()));
    assert_eq!(registry["/compose"], Some("terminal".to_string()));
}

#[test]
fn later_commands_win_a_key_collision_like_the_dict_comprehension() {
    let commands = vec![
        DesktopCommand {
            name: "dup",
            aliases: &[],
            desktop: Some("terminal"),
        },
        DesktopCommand {
            name: "dup",
            aliases: &[],
            desktop: None,
        },
    ];
    assert!(desktop_surface_registry(&commands)["/dup"].is_none());
}

#[test]
fn every_input_name_and_alias_has_a_slash_key() {
    let commands = sample();
    let registry = desktop_surface_registry(&commands);
    for cmd in &commands {
        for key in std::iter::once(cmd.name).chain(cmd.aliases.iter().copied()) {
            let slash = format!("/{key}");
            assert!(registry.contains_key(&slash), "{slash}");
            assert!(slash.starts_with('/'));
        }
    }
}

#[test]
fn empty_registry_renders_like_python_empty_dict() {
    assert_eq!(render_registry(&[]), "{}\n");
}

#[test]
fn bom_prefixed_committed_text_counts_as_fresh() {
    let expected = render_registry(&sample());
    assert!(is_fresh(&format!("\u{FEFF}{expected}"), &expected));
    assert!(is_fresh(&expected, &expected));
    assert!(!is_fresh("{}", &expected));
    assert_eq!(check_exit(&expected, &expected), 0);
    assert_eq!(check_exit("{}", &expected), 1);
}

#[test]
fn classify_args_maps_main_branches() {
    assert_eq!(classify_args(&[]), DumpAction::Write);
    assert_eq!(classify_args(&["--check"]), DumpAction::Check);
    assert_eq!(classify_args(&["--other"]), DumpAction::Usage);
    assert_eq!(classify_args(&["a", "b"]), DumpAction::Usage);
    assert_eq!(usage_line(), "usage: dump_desktop_slash_registry.py [--check]");
    assert_eq!(usage_exit(), 2);
}

#[test]
fn stale_hint_prefers_the_root_relative_path() {
    let root = Path::new("/repo");
    let under = Path::new("/repo/apps/desktop/src/lib/desktop-slash-registry.json");
    assert_eq!(
        stale_hint(under, root),
        "apps/desktop/src/lib/desktop-slash-registry.json is stale \u{2014} run scripts/dump_desktop_slash_registry.py"
    );
    let outside = Path::new("/tmp/other.json");
    assert_eq!(
        stale_hint(outside, root),
        "/tmp/other.json is stale \u{2014} run scripts/dump_desktop_slash_registry.py"
    );
}

#[test]
fn wrote_line_reports_the_root_relative_path() {
    let root = Path::new("/repo");
    let out = Path::new("/repo/apps/desktop/src/lib/desktop-slash-registry.json");
    assert_eq!(
        wrote_line(out, root),
        "wrote apps/desktop/src/lib/desktop-slash-registry.json"
    );
}

#[test]
fn check_file_round_trip_write_then_stale_then_missing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let out = dir.path().join("desktop-slash-registry.json");
    let expected = render_registry(&sample());
    assert!(!check_file(&out, &expected).expect("missing file is stale"));
    write_registry(&out, &expected).expect("write dump");
    assert!(check_file(&out, &expected).expect("fresh after write"));
    std::fs::write(&out, "{}\n").expect("overwrite with drift");
    assert!(!check_file(&out, &expected).expect("drift is stale"));
}
