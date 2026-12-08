//! Parity oracles for `scripts/termux/payload_facts.py` @ a6d60ed.
//! Upstream coverage: `tests/scripts/test_termux_agent_assembly.py`
//! (bionic facts keep the fixed prefix and the TUI-only frontend).

use std::path::{Path, PathBuf};

use hermes_tools::payload_facts::{
    dependency_site, lock_path_for, parse_build_set, render_native_wheels, resolve_agent_inputs,
    tool_entries, PayloadFactsError, PAYLOAD_TOOLS, RESOURCE_ENV, TARGET,
};

#[test]
fn payload_tools_and_target_match_upstream() {
    assert_eq!(
        PAYLOAD_TOOLS,
        ["python", "node", "uv", "npm", "ffmpeg", "ripgrep"]
    );
    assert_eq!(TARGET, "linux-arm64-bionic");
    // test_termux_agent_assembly.py:58: every recorded fact keeps TARGET.
    assert_eq!(tool_entries().len(), PAYLOAD_TOOLS.len());
    for ((name, entry), want) in tool_entries().iter().zip(PAYLOAD_TOOLS.iter()) {
        assert_eq!(name, want);
        assert_eq!(entry, want);
    }
}

#[test]
fn lock_path_is_payload_app_pm_lock() {
    assert_eq!(
        lock_path_for(Path::new("/tmp/payload")),
        PathBuf::from("/tmp/payload/app/pm/lock.json")
    );
}

#[test]
fn build_set_strips_bom_and_blank_lines() {
    // Fixture in test_termux_agent_assembly.py:41: BOM-prefixed single entry.
    assert_eq!(
        parse_build_set("\u{FEFF}native-fixture\n"),
        vec!["native-fixture".to_string()]
    );
    assert_eq!(
        parse_build_set("  a  \n\n\t\nb\r\n   \n"),
        vec!["a".to_string(), "b".to_string()]
    );
    assert!(parse_build_set(" \n\t\n").is_empty());
}

#[test]
fn native_wheels_render_matches_json_dumps_plus_newline() {
    // test_termux_agent_assembly.py:56: file parses back to ["native-fixture"].
    assert_eq!(
        render_native_wheels(&["native-fixture".to_string()]),
        "[\"native-fixture\"]\n"
    );
    assert_eq!(render_native_wheels(&[]), "[]\n");
    // Python default separators use ", " between elements.
    assert_eq!(
        render_native_wheels(&["a".to_string(), "b".to_string()]),
        "[\"a\", \"b\"]\n"
    );
    assert_eq!(
        render_native_wheels(&["q\"\\".to_string()]),
        "[\"q\\\"\\\\\"]\n"
    );
}

#[test]
fn dependency_site_uses_target_pin_not_host() {
    // scripts/build/inputs.py:20-24.
    assert_eq!(
        dependency_site(
            Path::new("/p/venv"),
            "3.12.4",
            "linux-arm64-bionic"
        ),
        PathBuf::from("/p/venv/lib/python3.12/site-packages")
    );
    assert_eq!(
        dependency_site(Path::new("/p/venv"), "3.12.4+build", TARGET),
        PathBuf::from("/p/venv/lib/python3.12/site-packages")
    );
    assert_eq!(
        dependency_site(Path::new("C:/p/venv"), "3.12.4", "win32-arm64"),
        PathBuf::from("C:/p/venv/Lib/site-packages")
    );
}

#[test]
fn agent_inputs_derive_fixed_prefix_and_tui_only() {
    let payload = Path::new("/tmp/payload");
    let inputs = resolve_agent_inputs(
        payload,
        Path::new("/tmp/tui-product"),
        Some("3.12.4"),
        Some(PathBuf::from("/tmp/payload/tools/python/bin/python")),
    )
    .expect("complete pin and binary");
    assert_eq!(inputs.repo, "app");
    assert_eq!(inputs.placement, "fixed");
    assert_eq!(inputs.target, TARGET);
    assert_eq!(inputs.project, payload.join("app/pyproject.toml"));
    assert_eq!(inputs.code, payload.join("app"));
    assert_eq!(inputs.environment, payload.join("venv"));
    assert_eq!(
        inputs.site_packages,
        payload.join("venv/lib/python3.12/site-packages")
    );
    assert_eq!(inputs.tools, payload.join("tools"));
    assert_eq!(inputs.pm_runtime, payload.join("pm-runtime"));
    assert_eq!(inputs.stamp, payload.join("app/install-stamp.json"));
    assert_eq!(inputs.tui, PathBuf::from("/tmp/tui-product"));
    let names: Vec<&str> = inputs
        .resources
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        RESOURCE_ENV.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    for (name, path) in &inputs.resources {
        assert_eq!(*path, payload.join("app").join(name));
    }
}

#[test]
fn missing_python_pin_or_binary_is_the_upstream_value_error() {
    let payload = Path::new("/tmp/payload");
    let tui = Path::new("/tmp/tui-product");
    let bin = || Some(PathBuf::from("/tmp/payload/tools/python/bin/python"));
    assert_eq!(
        resolve_agent_inputs(payload, tui, None, bin()),
        Err(PayloadFactsError::MissingPythonPin)
    );
    assert_eq!(
        resolve_agent_inputs(payload, tui, Some("3.12.4"), None),
        Err(PayloadFactsError::MissingPythonPin)
    );
    let err = resolve_agent_inputs(payload, tui, None, None).expect_err("missing");
    assert_eq!(err.to_string(), "bionic Python pin/executable missing");
    assert_std_error(&err);
}

fn assert_std_error<E: std::error::Error>(_: &E) {}
