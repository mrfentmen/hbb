//! Parity tests for `scripts/generate_conformance_vectors.py` @ a6d60ed.
//! Upstream: `tests/conformance/test_vector_generator.py` (95 LOC).

use std::collections::{BTreeMap, BTreeSet};

use hermes_tools::generate_conformance_vectors::{
    adversarial_entries, corpus, expect_for, format_summary, generate, Expect, GENERATED_COMMENT,
    GENERATOR_PATH, GENERATOR_VERSION, GRID, ORACLE_REPO, PLATFORMS, SCAR,
    DEFAULT_VECTORS_DIR,
};

fn corpus_input(id: &str) -> String {
    corpus()
        .into_iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("missing corpus id {id}"))
        .input
}

#[test]
fn corpus_ids_unique_and_categorized() {
    let rows = corpus();
    let ids: Vec<&str> = rows.iter().map(|row| row.id).collect();
    assert_eq!(
        ids.len(),
        ids.iter().collect::<BTreeSet<_>>().len(),
        "vector ids must be unique (runner keys on them)"
    );
    let categories: BTreeSet<&str> = rows.iter().map(|row| row.category).collect();
    assert_eq!(categories, BTreeSet::from(["adversarial", "grid", "scar"]));
    assert!(GRID.len() >= 20 && SCAR.len() >= 10 && adversarial_entries().len() >= 8);
    assert_eq!(GRID.len(), 23);
    assert_eq!(SCAR.len(), 12);
    assert_eq!(adversarial_entries().len(), 9);
    assert_eq!(rows.len(), 44);
    assert_eq!(rows.first().expect("corpus").id, "plain-text");
    assert_eq!(rows.last().expect("corpus").id, "many-fences");
}

#[test]
fn corpus_preserves_upstream_inputs_verbatim() {
    assert_eq!(corpus_input("plain-text"), "Just a plain sentence.");
    assert_eq!(
        corpus_input("fenced-code"),
        "```\nprint('hello')\n```"
    );
    assert_eq!(
        corpus_input("fenced-code-lang"),
        "```python\ndef f(x):\n    return x * 2\n```"
    );
    assert_eq!(
        corpus_input("table-simple"),
        "| name | value |\n|------|-------|\n| a    | 1     |\n| b    | 2     |"
    );
    assert_eq!(corpus_input("emoji"), "Done ✅ with 🎉 emoji 👀 test.");
    assert_eq!(
        corpus_input("mixed-document"),
        "## Report\n\nStatus: **green**. Details in `runbook.md`.\n\n- item *one*\n- item **two**\n\n```sh\nmake deploy\n```\n\nSee [dashboard](https://grafana.example.com/d/x)."
    );
    assert_eq!(
        corpus_input("mdv2-reserved-chars"),
        "Price is 3.50 (was 4.00) — save ~12%! #deal +tax = win."
    );
    assert_eq!(
        corpus_input("slack-broadcast-mention"),
        "Hey <!everyone> and <!channel> and <!here>!"
    );
    assert_eq!(
        corpus_input("backslash-in-code"),
        "`C:\\Users\\ben\\file.txt` and ```\npath = \"a\\\\b\"\n```"
    );
    assert_eq!(
        corpus_input("placeholder-injection"),
        "sneaky \x00PH0\x00 token and \x00SL1\x00 too"
    );
    assert_eq!(corpus_input("empty-string"), String::new());
    assert_eq!(corpus_input("whitespace-only"), "   \n\t\n   ");
    assert_eq!(
        corpus_input("many-fences"),
        "```\na\n```\nmid\n```\nb\n```\nend ```inline``` tail"
    );
    let long_line = corpus_input("long-line");
    assert_eq!(long_line.len(), 5 * 500);
    assert_eq!(long_line, "word ".repeat(500));
    assert!(long_line.ends_with(' '));
    let rows = corpus();
    assert!(rows[..GRID.len()].iter().all(|row| row.category == "grid"));
    assert!(
        rows[GRID.len()..GRID.len() + SCAR.len()]
            .iter()
            .all(|row| row.category == "scar")
    );
    assert!(
        rows[GRID.len() + SCAR.len()..]
            .iter()
            .all(|row| row.category == "adversarial")
    );
}

#[test]
fn expect_defaults_to_semantic_on_telegram_and_parity_elsewhere() {
    assert_eq!(expect_for("telegram", "bold"), (Expect::Semantic, None));
    assert_eq!(expect_for("slack", "bold"), (Expect::Parity, None));
    assert_eq!(expect_for("discord", "bold"), (Expect::Parity, None));
    assert_eq!(expect_for("whatsapp", "bold"), (Expect::Parity, None));
    assert_eq!(
        expect_for("telegram", "plain-text"),
        (Expect::Semantic, None)
    );
    assert_eq!(expect_for("unknown-platform", "bold"), (Expect::Parity, None));
    assert_eq!(Expect::Parity.as_str(), "parity");
    assert_eq!(Expect::Semantic.as_str(), "semantic");
    assert_eq!(Expect::Divergent.as_str(), "divergent");
}

#[test]
fn expect_overrides_match_upstream_notes() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "telegram",
            "table-simple",
            "native wraps tables into row groups; connector renders <pre> — content preserved, layout differs",
        ),
        (
            "telegram",
            "table-cjk",
            "same as table-simple (CJK width alignment is native-only)",
        ),
        (
            "telegram",
            "unclosed-fence",
            "unterminated fence: native escapes as prose, connector HTML may close the block — degraded either way, never a 400",
        ),
        (
            "telegram",
            "placeholder-injection",
            "NUL placeholder tokens are renderer-internal; each side neutralizes its own pattern",
        ),
        (
            "telegram",
            "whitespace-only",
            "native collapses to empty-ish prose, connector HTML preserves — cosmetic",
        ),
        (
            "slack",
            "placeholder-injection",
            "\\x00SL tokens are the native renderer's own placeholder alphabet; connector uses a different scheme",
        ),
        (
            "slack",
            "unclosed-fence",
            "unterminated fence handling differs; both degrade without dropping content",
        ),
        (
            "whatsapp",
            "placeholder-injection",
            "placeholder alphabets are renderer-internal",
        ),
        (
            "whatsapp",
            "unclosed-fence",
            "unterminated fence handling differs; both degrade without dropping content",
        ),
        (
            "discord",
            "table-simple",
            "native converts GFM tables to bullet groups; connector passes raw markdown through (port deferred — parity report Phase 4/oracle section)",
        ),
        ("discord", "table-cjk", "same as table-simple"),
    ];
    assert_eq!(cases.len(), 11);
    for (platform, id, note) in cases {
        assert_eq!(
            expect_for(platform, id),
            (Expect::Divergent, Some(*note)),
            "{platform}/{id}"
        );
    }
    // Overrides are scoped: same id on another platform keeps its default.
    assert_eq!(
        expect_for("slack", "table-simple"),
        (Expect::Parity, None)
    );
    assert_eq!(
        expect_for("discord", "unclosed-fence"),
        (Expect::Parity, None)
    );
    assert_eq!(
        expect_for("whatsapp", "table-simple"),
        (Expect::Parity, None)
    );
}

fn is_commit_stamp(commit: &str) -> bool {
    commit == "unknown"
        || (commit.len() == 40
            && commit
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)))
}

#[test]
fn vector_files_shape_matches_generator_contract() {
    let dir = tempfile::tempdir().expect("tempdir");
    let summary = generate(dir.path(), |platform, input| format!("{platform}:{input}"))
        .expect("generate");
    assert_eq!(summary.len(), PLATFORMS.len());
    for platform in PLATFORMS {
        assert_eq!(summary.get(platform), Some(&corpus().len()));
    }
    for platform in PLATFORMS {
        let raw = std::fs::read_to_string(dir.path().join(format!("{platform}.json")))
            .expect("platform file");
        assert!(raw.ends_with('\n'), "{platform}: trailing newline");
        assert!(
            raw.contains("GENERATED — do not hand-edit"),
            "{platform}: stamp"
        );
        let doc: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON");
        assert_eq!(doc["platform"].as_str(), Some(platform));
        assert_eq!(doc["oracle"]["repo"].as_str(), Some(ORACLE_REPO));
        assert_eq!(doc["oracle"]["generator"].as_str(), Some(GENERATOR_PATH));
        assert_eq!(
            doc["oracle"]["generator_version"].as_u64(),
            Some(GENERATOR_VERSION)
        );
        assert_eq!(doc["$comment"].as_str(), Some(GENERATED_COMMENT));
        let commit = doc["oracle"]["commit"].as_str().expect("commit str");
        assert!(is_commit_stamp(commit), "commit stamp {commit}");
        let vectors = doc["vectors"].as_array().expect("vectors array");
        assert_eq!(vectors.len(), corpus().len());
        let mut ids = BTreeSet::new();
        for vector in vectors {
            let id = vector["id"].as_str().expect("id str");
            let expect = vector["expect"].as_str().expect("expect str");
            assert!(
                ["parity", "semantic", "divergent"].contains(&expect),
                "{id}"
            );
            let (want_expect, want_note) = expect_for(platform, id);
            assert_eq!(expect, want_expect.as_str(), "{platform}/{id}");
            let want_output = format!(
                "{platform}:{}",
                vector["input"].as_str().expect("input str")
            );
            assert_eq!(
                vector["native_output"].as_str(),
                Some(want_output.as_str()),
                "{platform}/{id}"
            );
            assert!(vector["native_output"].is_string(), "{id}");
            if want_expect == Expect::Divergent {
                let note = vector["note"].as_str().expect("divergent needs a note");
                assert!(!note.is_empty(), "{platform}/{id}");
                assert_eq!(Some(note), want_note, "{platform}/{id}");
            } else {
                assert!(vector.get("note").is_none(), "{platform}/{id}: no note");
                assert_eq!(want_note, None, "{platform}/{id}");
            }
            assert!(ids.insert(id.to_string()), "duplicate id {id}");
        }
        assert_eq!(ids.len(), vectors.len());
    }
    assert_eq!(DEFAULT_VECTORS_DIR, "tests/conformance/vectors");
}

#[test]
fn summary_counts_and_format_match_main_contract() {
    let mut summary = BTreeMap::new();
    for platform in PLATFORMS {
        summary.insert(platform.to_string(), corpus().len());
    }
    let text = format_summary(&summary);
    assert_eq!(
        text,
        "discord: 44 vectors\nslack: 44 vectors\ntelegram: 44 vectors\nwhatsapp: 44 vectors\n"
    );
    assert!(format_summary(&BTreeMap::new()).is_empty());
}
