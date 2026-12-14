//! Parity oracles for `scripts/ci/pnpm_lock.py` @ a6d60ed.
//!
//! Upstream has no direct unit file for this reader; its observable contract
//! is in `tests/ci/test_lockfile_diff.py` (section/keys/folding/version
//! checks) and `tests-js/pnpm-lock.test.mjs` (single-document + 9.0 gate).

use hermes_tools::pnpm_lock::{Node, scalar, section, section_keys, section_lines, unquote};

const MINIMAL: &str = "lockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    dependencies:\n      ms:\n        specifier: 2.1.2\n        version: 2.1.2\n";

#[test]
fn accepts_supported_version_and_reads_nested_maps() {
    let root = section(MINIMAL, "importers").expect("valid lock");
    let dot = root.get(".").expect("importer .");
    let Node::Map(dot_map) = dot else {
        panic!("importer . is a map");
    };
    let Node::Map(deps) = dot_map.get("dependencies").expect("dependencies") else {
        panic!("dependencies is a map");
    };
    let Node::Map(ms) = deps.get("ms").expect("ms entry") else {
        panic!("ms is a map");
    };
    assert_eq!(
        ms.get("specifier"),
        Some(&Node::Text("2.1.2".to_string())),
        "specifier stays raw text"
    );
    assert_eq!(
        ms.get("version"),
        Some(&Node::Text("2.1.2".to_string())),
        "version stays raw text"
    );
    assert_eq!(
        section_keys(MINIMAL, "importers").expect("keys"),
        vec![".".to_string()],
        "top-level importer key"
    );
}

#[test]
fn refuses_wrong_missing_and_double_documents() {
    let bad_version = MINIMAL.replacen("lockfileVersion: '9.0'", "lockfileVersion: '6.0'", 1);
    let err = section(&bad_version, "importers").expect_err("version 6.0 refuses");
    assert!(
        err.to_string().contains("lockfileVersion: '6.0'"),
        "unsupported version names the line: {err}"
    );

    let no_version = "importers:\n\n  .: {}\n";
    let err = section(no_version, "importers").expect_err("missing version refuses");
    assert!(
        err.to_string().contains("lockfileVersion <missing>"),
        "missing version named: {err}"
    );

    let pin = "---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    configDependencies: {}\n\n---\n";
    let err = section(&format!("{pin}{MINIMAL}"), "importers").expect_err("pin refuses");
    assert!(
        err.to_string().contains("one YAML document, found 2"),
        "pin document counted: {err}"
    );
}

#[test]
fn missing_section_is_empty() {
    let root = section(MINIMAL, "snapshots").expect("no snapshots section");
    assert!(root.is_empty(), "absent section reads empty");
    assert!(
        section_keys(MINIMAL, "snapshots")
            .expect("keys")
            .is_empty(),
        "absent keys read empty"
    );
}

#[test]
fn section_ends_at_a_foreign_top_level_key() {
    let text = "lockfileVersion: '9.0'\n\nimporters:\n\n  .: {}\n\nbit:\n  approved: []\n\nsnapshots:\n\n  ms@2.1.2: {}\n";
    assert_eq!(
        section_keys(text, "importers").expect("keys"),
        vec![".".to_string()],
        "bit: ends importers like any pnpm key"
    );
    assert_eq!(
        section_keys(text, "snapshots").expect("snapshots"),
        vec!["ms@2.1.2".to_string()],
        "snapshots still readable past bit:"
    );
}

#[test]
fn refuses_a_column_zero_line_that_is_not_a_key() {
    for stray in ["# a note", "<<<<<<< HEAD", "=======", "\tdependencies:", "- item"] {
        let broken = MINIMAL.replacen("  .:", &format!("{stray}\n  .:"), 1);
        let err = section(&broken, "importers").expect_err("stray refuses");
        assert!(
            err.to_string().contains("unreadable importers line"),
            "stray {stray:?} refused: {err}"
        );
    }
}

#[test]
fn folds_explicit_question_colon_pairs() {
    let text = "lockfileVersion: '9.0'\n\nsnapshots:\n\n  ? ms@2.1.2\n  : {}\n\n  ? debug@4.3.4\n  : dependencies:\n      ms: 2.1.2\n";
    let lines = section_lines(text, "snapshots").expect("folded");
    assert!(
        lines.contains(&"  ms@2.1.2: {}".to_string()),
        "empty explicit folds to one line: {lines:?}"
    );
    assert!(
        lines.contains(&"  debug@4.3.4:".to_string())
            && lines.contains(&"    dependencies:".to_string()),
        "valued explicit folds to two lines: {lines:?}"
    );
    let root = section(text, "snapshots").expect("folded section parses");
    assert!(
        matches!(root.get("ms@2.1.2"), Some(Node::Map(_))),
        "folded empty map present"
    );
}

#[test]
fn unquotes_single_double_and_plain_keys() {
    assert_eq!(unquote("'it''s'").expect("single"), "it's");
    assert_eq!(unquote("\"a\\\"b\"").expect("double"), "a\"b");
    assert_eq!(unquote("ms@2.1.2").expect("plain"), "ms@2.1.2");
    assert_eq!(scalar("{}").expect("empty"), Node::Map(Default::default()));
    assert_eq!(
        scalar("2.1.2").expect("text"),
        Node::Text("2.1.2".to_string())
    );
}

#[test]
fn reads_dash_lists_and_keeps_flow_values_raw() {
    let text = "lockfileVersion: '9.0'\n\nsnapshots:\n\n  debug@4.3.4:\n    transitivePeerDependencies:\n      - supports-color\n  semver@7.6.0:\n    dependencies: {lru-cache: 6.0.0}\n";
    let root = section(text, "snapshots").expect("lists parse");
    let Node::Map(debug) = root.get("debug@4.3.4").expect("debug") else {
        panic!("debug is a map");
    };
    assert_eq!(
        debug.get("transitivePeerDependencies"),
        Some(&Node::List(vec!["supports-color".to_string()])),
        "dash block becomes a list"
    );
    let Node::Map(semver) = root.get("semver@7.6.0").expect("semver") else {
        panic!("semver is a map");
    };
    assert_eq!(
        semver.get("dependencies"),
        Some(&Node::Text("{lru-cache: 6.0.0}".to_string())),
        "flow map stays raw text for the caller to refuse"
    );
}

#[test]
fn keys_ignore_entry_fields_but_refuse_bad_indent() {
    let text = "lockfileVersion: '9.0'\n\npackages:\n\n  ms@2.1.2:\n    resolution: {integrity: sha512-x}\n  ms@2.1.3: {}\n";
    assert_eq!(
        section_keys(text, "packages").expect("keys"),
        vec!["ms@2.1.2".to_string(), "ms@2.1.3".to_string()],
        "only two-space keys listed"
    );
    let bad = text.replacen("\n  ms@2.1.3:", "\n ms@2.1.3:", 1);
    let err = section_keys(&bad, "packages").expect_err("one-short indent refuses");
    assert!(
        err.to_string().contains("unreadable packages line"),
        "misindented key refused: {err}"
    );
    let bad_indent = MINIMAL.replacen(
        "        version: 2.1.2",
        "         version: 2.1.2",
        1,
    );
    let err = section(&bad_indent, "importers").expect_err("nine-space refuses");
    assert!(
        err.to_string().contains("unreadable importers line"),
        "bad field indent refused: {err}"
    );
}

#[test]
fn quoted_key_with_colon_space_survives() {
    let text = "lockfileVersion: '9.0'\n\npackages:\n\n  'ms@file:vendor/package: with space':\n    resolution: {integrity: sha512-x}\n";
    assert_eq!(
        section_keys(text, "packages").expect("quoted"),
        vec!["ms@file:vendor/package: with space".to_string()],
        "quoted ': ' stays inside the key"
    );
}
