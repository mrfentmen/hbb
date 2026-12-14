//! Parity oracles for `scripts/ci/catalog_entry_fields.py` @ a6d60ed (139 LOC).
//!
//! Upstream has no direct unit test; its observable contract is the module
//! docstring (PR-controlled clone source printed as one JSON object) plus the
//! rejection strings in `_rejection`, `_attested` and `_requires_hermes`.
//! These tests mirror that contract branch by branch: empty/unparseable,
//! mapping gate, repo/sha/subdir gates, attested paths, requires_hermes
//! clauses, platform filtering, default lint, BAD precedence, the JSON keys,
//! and file loading (UTF-8, BOM, comments, flow/block lists, block skipping).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_catalog_entry_fields

use hermes_tools::catalog_entry_fields::{
    attested, is_plain_relative_path, is_repo_valid, is_sha_valid, load_entry_file, platforms,
    rejection, requires_hermes, source_fields,
};
use serde_json::{json, Value};
use std::path::Path;

const SHA40: &str = "0123456789abcdef0123456789abcdef01234567";
const REPO: &str = "https://github.com/o/p";

fn obj(v: Value) -> Option<Value> {
    Some(v)
}

fn fields(v: &Value) -> hermes_tools::catalog_entry_fields::SourceFields {
    source_fields(Some(v))
}

#[test]
fn valid_minimal_entry_has_empty_bad() {
    let v = json!({"repo": REPO, "sha": SHA40});
    let f = fields(&v);
    assert_eq!(f.repo, REPO);
    assert_eq!(f.sha, SHA40);
    assert_eq!(f.subdir, "");
    assert_eq!(f.attested, "");
    assert_eq!(f.default, "");
    assert_eq!(f.platforms, "");
    assert_eq!(f.requires_hermes, "");
    assert_eq!(f.bad, "");
}

#[test]
fn valid_full_entry_joins_lists_and_strips_spec() {
    let v = json!({
        "repo": REPO,
        "sha": SHA40,
        "subdir": "plugins/mcp",
        "attested_binaries": ["bin/a", "host/b/c"],
        "requires_hermes": "  >=0.19, <0.23.6  ",
        "default": true,
        "platforms": ["linux", "bogus", "windows", 123, null, "macos"],
    });
    let f = fields(&v);
    assert_eq!(f.subdir, "plugins/mcp");
    assert_eq!(f.attested, "bin/a\nhost/b/c");
    assert_eq!(f.requires_hermes, ">=0.19, <0.23.6");
    assert_eq!(f.default, "true");
    assert_eq!(f.platforms, "linux\nwindows\nmacos");
    assert_eq!(f.bad, "");
}

#[test]
fn empty_and_non_mapping_inputs_hit_first_two_verdicts() {
    assert_eq!(
        source_fields(None).bad,
        "entry yaml is empty or unparseable"
    );
    assert_eq!(
        source_fields(Some(&Value::Null)).bad,
        "entry yaml is empty or unparseable"
    );
    for v in [json!("s"), json!(["a"]), json!(1), json!(true)] {
        assert_eq!(
            fields(&v).bad,
            "entry yaml must be a mapping",
            "input: {v}"
        );
    }
    // Empty mapping still runs the repo gate (not the empty verdict).
    assert_eq!(
        fields(&json!({})).bad,
        "repo must be an https:// git URL"
    );
}

#[test]
fn repo_gate_needs_https_without_whitespace() {
    assert!(is_repo_valid(REPO));
    assert!(is_repo_valid("https://x/y?z=1"));
    for bad in [
        "",
        "http://github.com/o/p",
        "https://",
        "https://a b",
        "https://a\n::error::",
        "git@github.com:o/p.git",
        "ftp://x/y",
    ] {
        assert!(!is_repo_valid(bad), "repo: {bad:?}");
    }
    let v = json!({"repo": "http://x/y", "sha": SHA40});
    assert_eq!(fields(&v).bad, "repo must be an https:// git URL");
    // Missing repo stringifies to "" and fails the same gate.
    assert_eq!(
        fields(&json!({"sha": SHA40})).bad,
        "repo must be an https:// git URL"
    );
    // Present null stringifies to "None" and fails the same gate.
    let f = fields(&json!({"repo": null, "sha": SHA40}));
    assert_eq!(f.bad, "repo must be an https:// git URL");
    assert_eq!(f.repo, "None");
}

#[test]
fn sha_gate_checks_type_then_exact_lowercase_hex() {
    assert!(is_sha_valid(SHA40));
    for bad in [
        "",
        "ABCDEF0123456789abcdef0123456789abcdef01",
        "0123456789abcdef0123456789abcdef0123456",
        "0123456789abcdef0123456789abcdef012345678",
        "gggggggggggggggggggggggggggggggggggggggg",
        "main",
        "-123456789abcdef0123456789abcdef0123456",
    ] {
        assert!(!is_sha_valid(bad), "sha: {bad:?}");
    }
    // Missing key defaults to "" (a string) so the length verdict fires.
    assert_eq!(
        fields(&json!({"repo": REPO})).bad,
        "sha must be exactly 40 lowercase hex characters"
    );
    for raw in [json!(123), json!(null), json!(true), json!(["a"])] {
        let v = json!({"repo": REPO, "sha": raw.clone()});
        assert_eq!(fields(&v).bad, "sha must be a string", "sha: {raw}");
    }
    // Numeric sha stringifies for the SHA output but still fails the type gate.
    let f = fields(&json!({"repo": REPO, "sha": 123}));
    assert_eq!(f.sha, "123");
    assert_eq!(f.bad, "sha must be a string");
}

#[test]
fn subdir_empty_and_root_shapes_pass() {
    assert!(is_plain_relative_path("plugin"));
    assert!(is_plain_relative_path("plugins/mcp"));
    assert!(is_plain_relative_path("a-b_c.d/e"));
    for bad in ["/a", "a/", "a//b", "/removed.yaml", "a/../b", "../a", "a/./b", ".", "..", "a b"] {
        assert!(!is_plain_relative_path(bad), "subdir: {bad:?}");
    }
    // Missing and explicit null both mean the repo root.
    for v in [
        json!({"repo": REPO, "sha": SHA40}),
        json!({"repo": REPO, "sha": SHA40, "subdir": null}),
        json!({"repo": REPO, "sha": SHA40, "subdir": ""}),
    ] {
        assert_eq!(fields(&v).bad, "", "input: {v}");
        assert_eq!(fields(&v).subdir, "");
    }
    // Non-strings fail the type gate and yield an empty SUBDIR.
    for raw in [json!(0), json!(false), json!(["a"])] {
        let f = fields(&json!({"repo": REPO, "sha": SHA40, "subdir": raw}));
        assert_eq!(f.bad, "subdir must be a string");
        assert_eq!(f.subdir, "");
    }
    // Bad segments fail the path gate.
    let f = fields(&json!({"repo": REPO, "sha": SHA40, "subdir": "a/../b"}));
    assert_eq!(
        f.bad,
        "subdir must be a relative path without '.' or '..' segments"
    );
}

#[test]
fn attested_needs_plain_relative_paths() {
    assert_eq!(attested(Some(&json!({}))), (Vec::new(), String::new()));
    assert_eq!(
        attested(Some(&json!({"attested_binaries": "x"}))),
        (Vec::new(), String::new())
    );
    assert_eq!(
        attested(Some(&json!({"attested_binaries": []}))),
        (Vec::new(), String::new())
    );
    let (paths, bad) =
        attested(Some(&json!({"attested_binaries": ["bin/a", "h/b/c"]})));
    assert_eq!(paths, vec!["bin/a".to_string(), "h/b/c".to_string()]);
    assert_eq!(bad, "");
    for (item, repr) in [
        ("a/../b", "'a/../b'"),
        ("/abs", "'/abs'"),
        ("a b", "'a b'"),
        ("", "''"),
    ] {
        let (paths, bad) =
            attested(Some(&json!({"attested_binaries": [item]})));
        assert!(paths.is_empty());
        assert_eq!(
            bad,
            format!("attested_binaries entry {repr} is not a plain relative path")
        );
    }
    let (paths, bad) = attested(Some(&json!({"attested_binaries": [123]})));
    assert!(paths.is_empty());
    assert_eq!(
        bad,
        "attested_binaries entry 123 is not a plain relative path"
    );
    let (paths, bad) = attested(Some(&json!({"attested_binaries": [null]})));
    assert!(paths.is_empty());
    assert_eq!(
        bad,
        "attested_binaries entry None is not a plain relative path"
    );
    // One bad entry discards the good ones.
    let (paths, bad) =
        attested(Some(&json!({"attested_binaries": ["bin/a", "a/../b"]})));
    assert!(paths.is_empty());
    assert!(!bad.is_empty());
}

#[test]
fn requires_hermes_accepts_only_comparator_clauses() {
    assert_eq!(
        requires_hermes(Some(&json!({}))),
        (String::new(), String::new())
    );
    assert_eq!(
        requires_hermes(Some(&json!({"requires_hermes": null}))),
        (String::new(), String::new())
    );
    assert_eq!(
        requires_hermes(Some(&json!({"requires_hermes": "   "}))),
        (String::new(), String::new())
    );
    for spec in [
        ">=0.19",
        ">= 0.19",
        "==1.0",
        "!=2",
        ">1",
        "<=2.3.4",
        ">=0.19, <1.0",
        ">=0.19,<1.0",
        ">=0.19, <1.0, ==2.0.1",
    ] {
        assert_eq!(
            requires_hermes(Some(&json!({"requires_hermes": spec}))),
            (spec.trim().to_string(), String::new()),
            "spec: {spec:?}"
        );
    }
    assert_eq!(
        requires_hermes(Some(&json!({"requires_hermes": 1}))),
        (
            String::new(),
            "requires_hermes must be a string".to_string()
        )
    );
    for spec in ["foo", "0.19", "=>0.19", ">=x", ">=1,,<2", ">=1, "] {
        assert_eq!(
            requires_hermes(Some(&json!({"requires_hermes": spec}))),
            (
                String::new(),
                "requires_hermes must be comparator clauses like '>=0.19'".to_string()
            ),
            "spec: {spec:?}"
        );
    }
}

#[test]
fn platforms_filters_to_known_names_in_order() {
    assert!(platforms(Some(&json!({}))).is_empty());
    assert!(platforms(Some(&json!({"platforms": "linux"}))).is_empty());
    assert_eq!(
        platforms(Some(&json!({"platforms": ["linux", "bogus", "windows", 1, null, "macos", "Linux"]}))),
        vec!["linux".to_string(), "windows".to_string(), "macos".to_string()]
    );
}

#[test]
fn default_true_or_nonempty_string_counts() {
    for v in [
        json!({"repo": REPO, "sha": SHA40, "default": true}),
        json!({"repo": REPO, "sha": SHA40, "default": ">=0.19"}),
        json!({"repo": REPO, "sha": SHA40, "default": "false"}),
        json!({"repo": REPO, "sha": SHA40, "default": "  x  "}),
    ] {
        assert_eq!(fields(&v).default, "true", "input: {v}");
    }
    for v in [
        json!({"repo": REPO, "sha": SHA40}),
        json!({"repo": REPO, "sha": SHA40, "default": false}),
        json!({"repo": REPO, "sha": SHA40, "default": ""}),
        json!({"repo": REPO, "sha": SHA40, "default": "   "}),
        json!({"repo": REPO, "sha": SHA40, "default": 1}),
        json!({"repo": REPO, "sha": SHA40, "default": null}),
    ] {
        assert_eq!(fields(&v).default, "", "input: {v}");
    }
}

#[test]
fn bad_prefers_rejection_then_attested_then_requires() {
    let both = json!({
        "repo": "http://x/y",
        "sha": SHA40,
        "attested_binaries": ["../evil"],
        "requires_hermes": "bogus",
    });
    assert_eq!(fields(&both).bad, "repo must be an https:// git URL");
    let attested_and_requires = json!({
        "repo": REPO,
        "sha": SHA40,
        "attested_binaries": ["../evil"],
        "requires_hermes": "bogus",
    });
    assert_eq!(
        fields(&attested_and_requires).bad,
        "attested_binaries entry '../evil' is not a plain relative path"
    );
    let only_requires = json!({
        "repo": REPO,
        "sha": SHA40,
        "requires_hermes": "bogus",
    });
    assert_eq!(
        fields(&only_requires).bad,
        "requires_hermes must be comparator clauses like '>=0.19'"
    );
}

#[test]
fn rejection_function_matches_upstream_order() {
    let data = json!({"repo": REPO, "sha": SHA40});
    assert_eq!(
        rejection(Some(&data), REPO, Some(&json!(SHA40)), None, ""),
        ""
    );
    assert_eq!(
        rejection(None, "", None, None, ""),
        "entry yaml is empty or unparseable"
    );
    assert_eq!(
        rejection(Some(&json!([])), "", None, None, ""),
        "entry yaml must be a mapping"
    );
}

#[test]
fn json_value_uses_upstream_keys_in_order() {
    let f = fields(&json!({"repo": REPO, "sha": SHA40}));
    let v = f.to_json_value();
    let map = v.as_object().expect("object");
    let keys: Vec<&str> = map.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "REPO",
            "SHA",
            "SUBDIR",
            "ATTESTED",
            "DEFAULT",
            "PLATFORMS",
            "REQUIRES_HERMES",
            "BAD"
        ]
    );
    assert_eq!(map["REPO"], json!(REPO));
    assert_eq!(map["SHA"], json!(SHA40));
    assert_eq!(map["BAD"], json!(""));
}

#[test]
fn loader_reads_entry_with_blocks_flows_and_comments() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("entry.yaml");
    let text = r#"# leading comment
name: demo
repo: https://github.com/o/p # trailing comment
sha: 0123456789abcdef0123456789abcdef01234567
subdir: plugins/mcp
description: >-
  Multi-line
  block scalar.
requires_hermes: ">=0.19, <1.0"
default: true
platforms: [linux, bogus, macos]
attested_binaries:
  - bin/a
  - host/b/c
capabilities:
  provides_tools: []
"#;
    std::fs::write(&path, text).expect("write");
    let loaded = load_entry_file(&path).expect("loads");
    let f = source_fields(obj(loaded).as_ref());
    assert_eq!(f.bad, "");
    assert_eq!(f.repo, REPO);
    assert_eq!(f.subdir, "plugins/mcp");
    assert_eq!(f.attested, "bin/a\nhost/b/c");
    assert_eq!(f.platforms, "linux\nmacos");
    assert_eq!(f.requires_hermes, ">=0.19, <1.0");
    assert_eq!(f.default, "true");
}

#[test]
fn loader_handles_empty_missing_and_broken_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty = dir.path().join("empty.yaml");
    std::fs::write(&empty, "").expect("write");
    assert_eq!(load_entry_file(&empty), Some(Value::Null));

    let blanks = dir.path().join("blanks.yaml");
    std::fs::write(&blanks, "# only a comment\n\n").expect("write");
    assert_eq!(load_entry_file(&blanks), Some(Value::Null));

    assert_eq!(load_entry_file(Path::new("/nonexistent-entry-xyz.yaml")), None);

    let broken = dir.path().join("broken.yaml");
    std::fs::write(&broken, "repo: [unclosed\n").expect("write");
    assert_eq!(load_entry_file(&broken), None);

    let tabbed = dir.path().join("tabbed.yaml");
    std::fs::write(&tabbed, "repo: https://x/y\n\tsubdir: x\n").expect("write");
    assert_eq!(load_entry_file(&tabbed), None);
}

#[test]
fn loader_treats_explicit_empty_subdir_as_root_and_parses_block_lists() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("root.yaml");
    std::fs::write(
        &path,
        format!("repo: {REPO}\nsha: {SHA40}\nsubdir:\nplatforms:\n  - windows\n  - linux\n"),
    )
    .expect("write");
    let loaded = load_entry_file(&path).expect("loads");
    let f = source_fields(obj(loaded).as_ref());
    assert_eq!(f.bad, "");
    assert_eq!(f.subdir, "");
    assert_eq!(f.platforms, "windows\nlinux");
}

#[test]
fn loader_strips_one_bom() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("bom.yaml");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(format!("repo: {REPO}\nsha: {SHA40}\n").as_bytes());
    std::fs::write(&path, bytes).expect("write");
    let loaded = load_entry_file(&path).expect("loads");
    assert_eq!(source_fields(obj(loaded).as_ref()).bad, "");
}
