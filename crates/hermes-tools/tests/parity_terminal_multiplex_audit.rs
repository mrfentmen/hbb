//! Static audits for the terminal multiplex (O1P 257–259).
//!
//! - 257: the multiplex code never imports registry or MCP code. The
//!   adapter contract is the exception: `TerminalTool` implements
//!   `crate::registry::ToolHandler`, so every `registry` line in
//!   `terminal.rs` must be an adapter-contract line (`crate::registry::Tool…`)
//!   and no `use` statement may name registry, MCP, or toolsets. The
//!   manifest must not depend on a toolsets/MCP crate.
//! - 258: no mock audit for the multiplex code: no `todo!`,
//!   `unimplemented!`, mock/stub/placeholder/canned marker anywhere in
//!   `terminal.rs`, tests included.
//! - 259: secret scan over the multiplex fixtures (`terminal.rs`, tests
//!   included): no credential-shaped literal. Needles are assembled with
//!   `concat!` so this file contains none verbatim.
//!
//! Checks deferred — agent execution disabled (RULES §0.1); CI is the gate.

use std::fs;
use std::path::PathBuf;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A crate source file by its path relative to the crate root.
fn source_file(rel: &str) -> String {
    let path = crate_dir().join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// True when `line` contains `prefix` followed by at least `min_body`
/// alphanumeric (plus underscore and dash) characters: the shape of a real
/// credential body rather than a mention in prose.
fn line_has_key_body(line: &str, prefix: &str, min_body: usize) -> bool {
    let mut from = 0;
    while let Some(rel) = line[from..].find(prefix) {
        let start = from + rel + prefix.len();
        let body = line[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .count();
        if body >= min_body {
            return true;
        }
        from = start;
        if from >= line.len() {
            break;
        }
    }
    false
}

/// The multiplex audit target, with guards so the scans cannot pass
/// vacuously against an empty or renamed file.
fn terminal_source() -> String {
    let text = source_file("src/terminal.rs");
    for marker in ["pub fn run(", "fn read_capped", "fn kill_tree", "mod tests"] {
        assert!(
            text.contains(marker),
            "scan guard: terminal.rs must contain {marker}"
        );
    }
    text
}

#[test]
fn task_257_multiplex_never_imports_registry_or_mcp() {
    let registry_crate = concat!("reg", "istry");
    let mcp = concat!("m", "cp");
    let toolsets_crate = concat!("hermes-", "toolsets");
    let adapter_contract = concat!("crate::", "registry::Tool");

    let text = terminal_source();
    for (n, line) in text.lines().enumerate() {
        let lower = line.to_lowercase();
        // No `use` statement imports registry, MCP, or toolsets.
        let trimmed = line.trim_start();
        if trimmed.starts_with("use ") || trimmed.starts_with("extern crate ") {
            assert!(
                !lower.contains(registry_crate),
                "registry import in multiplex source at line {}: {}",
                n + 1,
                line.trim()
            );
            assert!(
                !lower.contains(mcp),
                "mcp import in multiplex source at line {}: {}",
                n + 1,
                line.trim()
            );
        }
        // MCP has no reason to appear at all in multiplex code.
        assert!(
            !lower.contains(mcp),
            "mcp reference in multiplex source at line {}: {}",
            n + 1,
            line.trim()
        );
        // Every registry mention is the adapter contract, nothing else.
        if lower.contains(registry_crate) {
            assert!(
                line.contains(adapter_contract),
                "non-adapter registry reference in multiplex source at line {}: {}",
                n + 1,
                line.trim()
            );
        }
    }
    // The manifest must not depend on a toolsets/MCP crate.
    let manifest = source_file("Cargo.toml");
    assert!(
        !manifest.contains(toolsets_crate),
        "multiplex crate must not depend on {toolsets_crate}"
    );
}

#[test]
fn task_258_no_mock_audit_for_multiplex_code() {
    // Static scan of the multiplex source: none of the mock markers may
    // appear, in code or comments, in any casing. The needles are
    // assembled with concat! so this file contains none verbatim.
    let needles = [
        concat!("to", "do!"),
        concat!("unimplemented", "!"),
        concat!("m", "ock"),
        concat!("st", "ub"),
        concat!("place", "holder"),
        concat!("can", "ned"),
        concat!("fix", "me"),
        concat!("xx", "x"),
    ];
    let text = terminal_source();
    let lower = text.to_lowercase();
    for needle in needles {
        assert!(
            !lower.contains(needle),
            "mock marker {needle} in multiplex source"
        );
    }
}

#[test]
fn task_259_secret_scan_for_multiplex_fixtures() {
    // Static scan of the multiplex source and its in-file fixtures: no
    // credential-shaped literal anywhere. The needles are assembled with
    // concat! so this file contains none verbatim. Scan guards keep the
    // audit off a vacuous pass.
    let with_body: [(&str, usize); 7] = [
        (concat!("gh", "p_"), 30),
        (concat!("gh", "o_"), 30),
        (concat!("github_", "pat_"), 20),
        (concat!("AK", "IA"), 16),
        (concat!("AS", "IA"), 16),
        (concat!("xo", "xb-"), 10),
        (concat!("xo", "xp-"), 10),
    ];
    let pem_header = concat!("-----", "BEGIN");
    let pem_key = concat!("PRIVATE ", "KEY");

    let text = terminal_source();
    for (n, line) in text.lines().enumerate() {
        let mut hit = line.contains(pem_header) && line.contains(pem_key);
        for (needle, min_body) in with_body {
            hit = hit || line_has_key_body(line, needle, min_body);
        }
        assert!(
            !hit,
            "credential-shaped literal in multiplex fixtures at line {}: {}",
            n + 1,
            line.trim()
        );
    }
}
