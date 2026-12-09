//! Parity tests for scripts/ci/check_docs_drift.py @ a6d60ed.
//!
//! Upstream has `tests/ci/test_docs_drift.py` (ratchet plus the
//! `test_detects_each_documentation_form` fixture). These tests derive from
//! that file and the script itself: dotted mentions with parent prefixes,
//! YAML fence paths, code-span-only placeholders with the two-segment
//! trailing-glob rule, slash inline-code boundaries, `compare` new/stale,
//! and the exact `failure_message` lines.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::check_docs_drift::{
    baseline_json, compare, config_leaves, dotted_mentions, docs_text_in, failure_message,
    find_gaps_with, is_documented, is_slash_missing, load_baseline_at, ok_message,
    placeholder_patterns, placeholder_sources, read_utf8_sig, single_words, stale_note,
    update_message, yaml_paths,
};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

fn upstream_docs_fixture() -> String {
    "Set `agent.max_turns` to cap a run.\n".to_string()
        + "Every `auxiliary.<task>.timeout` is in seconds; `display.pet.*` tunes the pet.\n"
        + "Per model: `providers.<id>.models.<model>.timeout_seconds`.\n"
        + "```yaml\ncompression:\n  threshold: 0.5\n```\n"
        + "This sentence has emphasis on *agent.* things.\n"
}

fn upstream_config_fixture() -> Vec<String> {
    vec![
        "agent.max_turns".to_string(),
        "auxiliary.vision.timeout".to_string(),
        "display.pet.size".to_string(),
        "compression.threshold".to_string(),
        "agent.secret_knob".to_string(),
        "auxiliary.vision.api_key".to_string(),
        "providers.nous.models.hermes.timeout_seconds".to_string(),
    ]
}

#[test]
fn upstream_form_fixture_leaves_only_two_gaps() {
    let gaps = find_gaps_with(
        &upstream_docs_fixture(),
        "",
        &upstream_config_fixture(),
        &[],
    );
    assert_eq!(
        gaps.config,
        vec![
            "agent.secret_knob".to_string(),
            "auxiliary.vision.api_key".to_string()
        ]
    );
    assert!(gaps.slash_commands.is_empty());
}

#[test]
fn config_leaves_skips_underscore_empty_dict_and_sorts() {
    let config = serde_json::json!({
        "b": {"z": 1, "a": 2},
        "_config_version": 3,
        "a": {"nested": {"leaf": true}, "empty": {}},
        "top": 1
    });
    assert_eq!(
        config_leaves(&config),
        vec![
            "a.empty".to_string(),
            "a.nested.leaf".to_string(),
            "b.a".to_string(),
            "b.z".to_string(),
            "top".to_string(),
        ]
    );
}

#[test]
fn dotted_mentions_include_parent_prefixes() {
    let mentions = dotted_mentions("see agent.max_turns and a.b.c here");
    assert!(mentions.contains("agent.max_turns"));
    assert!(mentions.contains("a.b"));
    assert!(mentions.contains("a.b.c"));
    assert!(!mentions.contains("a"));
    assert!(!mentions.contains("see"));
}

#[test]
fn single_words_need_dot_free_boundary() {
    let words = single_words("top `a.b` mid.");
    assert!(words.contains("top"));
    assert!(words.contains("mid"));
    assert!(!words.contains("a"));
    assert!(!words.contains("b"));
    let top_level: HashSet<String> = HashSet::new();
    let mut mentions = HashSet::new();
    mentions.insert("other.key".to_string());
    let mut words_only = HashSet::new();
    words_only.insert("top".to_string());
    assert!(is_documented("top", &mentions, &words_only, &[]));
    assert!(!is_documented("missing", &mentions, &words_only, &[]));
    assert!(!is_documented("top", &top_level, &top_level, &[]));
}

#[test]
fn yaml_fence_documents_nested_path() {
    let text = "before\n```yaml\ncompression:\n  threshold: 0.5\n```\nafter\n";
    let paths = yaml_paths(text);
    assert!(paths.contains("compression"));
    assert!(paths.contains("compression.threshold"));
}

#[test]
fn yaml_fence_variants_and_non_yaml_ignored() {
    let yml = "```yml\nsection:\n  key: 1\n```\n";
    let titled = "```yaml title=\"cfg\"\nsection:\n  key: 1\n```\n";
    let python = "```python\nsection.key = 1\n```\n";
    assert!(yaml_paths(yml).contains("section.key"));
    assert!(yaml_paths(titled).contains("section.key"));
    assert!(!yaml_paths(python).contains("section.key"));
    assert!(yaml_paths(python).is_empty());
}

#[test]
fn yaml_templated_and_partial_fences_document_nothing() {
    let templated = "```yaml\nkey: {{ value }}\n```\n";
    assert!(yaml_paths(templated).is_empty());
    let partial = "```yaml\nkey: [unclosed\n```\n";
    assert!(yaml_paths(partial).is_empty());
    let list_doc = "```yaml\n- one\n- two\n```\n";
    assert!(yaml_paths(list_doc).is_empty());
}

#[test]
fn placeholder_sources_need_code_spans_and_two_segments() {
    assert_eq!(
        placeholder_sources("`auxiliary.<task>.timeout`"),
        vec!["auxiliary\\.[^.]+\\.timeout".to_string()]
    );
    assert_eq!(
        placeholder_sources("`display.pet.*`"),
        vec!["display\\.pet(?:\\..+)?".to_string()]
    );
    assert!(placeholder_sources("emphasis on *agent.* things").is_empty());
    assert!(placeholder_sources("`agent.*`").is_empty());
    assert!(placeholder_sources("auxiliary.<task>.timeout without spans").is_empty());
}

#[test]
fn placeholder_patterns_match_full_segments_only() {
    let patterns = placeholder_patterns("`auxiliary.<task>.timeout` and `display.pet.*`");
    assert_eq!(patterns.len(), 2);
    let documented: HashSet<String> = HashSet::new();
    let words: HashSet<String> = HashSet::new();
    assert!(is_documented(
        "auxiliary.vision.timeout",
        &documented,
        &words,
        &patterns
    ));
    assert!(is_documented("display.pet", &documented, &words, &patterns));
    assert!(is_documented(
        "display.pet.size",
        &documented,
        &words,
        &patterns
    ));
    assert!(!is_documented(
        "auxiliary.vision.api_key",
        &documented,
        &words,
        &patterns
    ));
    assert!(!is_documented("other.key", &documented, &words, &patterns));
}

#[test]
fn slash_detection_needs_inline_code_boundary() {
    let page = "commands: `/start` and `/stop-now`.\n";
    assert!(!is_slash_missing("start", page));
    assert!(is_slash_missing("stop", page));
    assert!(!is_slash_missing("stop-now", page));
    assert!(is_slash_missing("missing", page));
    let gaps = find_gaps_with("", page, &[], &[
        "start".to_string(),
        "missing".to_string(),
    ]);
    assert_eq!(gaps.slash_commands, vec!["missing".to_string()]);
}

#[test]
fn compare_splits_new_and_stale_sorted() {
    let gaps = hermes_tools::check_docs_drift::Gaps {
        config: vec!["b".to_string(), "a".to_string()],
        slash_commands: vec!["x".to_string()],
    };
    let baseline = hermes_tools::check_docs_drift::Gaps {
        config: vec!["a".to_string(), "old".to_string()],
        slash_commands: vec![],
    };
    let (new, stale) = compare(&gaps, &baseline);
    assert_eq!(new.config, vec!["b".to_string()]);
    assert_eq!(new.slash_commands, vec!["x".to_string()]);
    assert_eq!(stale.config, vec!["old".to_string()]);
    assert!(stale.slash_commands.is_empty());
}

#[test]
fn failure_message_matches_upstream_lines() {
    let new = hermes_tools::check_docs_drift::Gaps {
        config: vec!["agent.secret_knob".to_string()],
        slash_commands: vec!["fresh".to_string()],
    };
    let message = failure_message(&new);
    let lines: Vec<&str> = message.lines().collect();
    assert_eq!(
        lines[0],
        "Undocumented user-facing surface (docs drift ratchet):"
    );
    assert_eq!(
        lines[1],
        "  config keys (mention the dotted path, or add a YAML example, in website/docs/ -- usually user-guide/configuration.md):"
    );
    assert_eq!(lines[2], "    agent.secret_knob");
    assert_eq!(
        lines[3],
        "  slash commands (add a row to website/docs/reference/slash-commands.md):"
    );
    assert_eq!(lines[4], "    /fresh");
    assert_eq!(
        lines[5],
        "Deliberately undocumented? `python scripts/ci/check_docs_drift.py --update` adds it to the baseline; reviewers see that in the diff."
    );
}

#[test]
fn status_lines_match_upstream_format() {
    let gaps = hermes_tools::check_docs_drift::Gaps {
        config: vec!["a".to_string(), "b".to_string()],
        slash_commands: vec![],
    };
    assert_eq!(
        ok_message(&gaps),
        "docs drift: ok (2 config keys, 0 slash commands still baselined)"
    );
    assert_eq!(
        update_message(&gaps),
        "baseline: 2 config keys, 0 slash commands"
    );
    assert_eq!(
        stale_note("config", &["a".to_string()]),
        "note: 1 baselined config now documented or removed; `--update` shrinks the baseline"
    );
}

#[test]
fn baseline_json_round_trips_with_python_indent() {
    let gaps = hermes_tools::check_docs_drift::Gaps {
        config: vec!["b".to_string(), "a".to_string()],
        slash_commands: vec![],
    };
    let text = baseline_json(&gaps);
    assert!(text.ends_with("}\n"));
    assert!(text.contains("\"slash_commands\": []"));
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        parsed["config"],
        serde_json::json!(["a", "b"])
    );
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("docs_drift_baseline.json");
    fs::write(&path, &text).unwrap();
    let loaded = load_baseline_at(&path);
    assert_eq!(loaded.config, vec!["a".to_string(), "b".to_string()]);
    assert!(loaded.slash_commands.is_empty());
}

#[test]
fn load_baseline_missing_is_empty() {
    let missing = Path::new("/definitely/not/here/docs_drift_baseline.json");
    let loaded = load_baseline_at(missing);
    assert!(loaded.config.is_empty());
    assert!(loaded.slash_commands.is_empty());
}

#[test]
fn docs_text_joins_sorted_md_files_and_strips_bom() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("sub")).unwrap();
    fs::write(tmp.path().join("b.mdx"), "second").unwrap();
    fs::write(tmp.path().join("a.md"), "\u{FEFF}first").unwrap();
    fs::write(tmp.path().join("skip.txt"), "ignored").unwrap();
    fs::write(tmp.path().join("sub").join("c.md"), "third").unwrap();
    let text = docs_text_in(tmp.path()).unwrap();
    assert_eq!(text, "first\nsecond\nthird");
    let slash = tmp.path().join("slash.md");
    fs::write(&slash, "x").unwrap();
    assert_eq!(read_utf8_sig(&slash).unwrap(), "x");
}
