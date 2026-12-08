//! Parity oracles for `skills/productivity/microsoft-office/scripts/docx_common.py`
//! @ a6d60ed (92 LOC).
//!
//! Upstream pins are `skills/productivity/microsoft-office/tests/test_docx_skill.py`
//! (`TestTemplate::test_fill_everywhere_non_ascii` split runs / tables /
//! header+footer, `TestTemplate::test_strict_fails_on_unfilled` remaining
//! scan, `TestEdit::test_replace_preserves_formatting`, and the nested-table
//! plus first/even header text test). Fixtures are in-memory only: no
//! `python-docx`, no live services. Tier: `unit`.

use hermes_tools::docx_common::{
    Container, Document, Paragraph, Section, Table, all_texts, dedup_part_names,
    for_each_paragraph_mut, iter_all_paragraphs, paragraph_count, replace_everywhere,
    replace_in_runs, MAX_COLLAPSE_STEPS,
};

const NON_ASCII: &str = "Фамилия — ‘test’";

fn para_runs(runs: &[&str]) -> Paragraph {
    Paragraph::with_runs(runs.iter().map(|s| s.to_string()).collect())
}

fn cell_with(texts: Vec<Paragraph>, nested: Vec<Table>) -> hermes_tools::docx_common::Cell {
    hermes_tools::docx_common::Cell {
        paragraphs: texts,
        tables: nested,
    }
}

fn table_from_cells(rows: Vec<Vec<hermes_tools::docx_common::Cell>>) -> Table {
    Table {
        rows: rows
            .into_iter()
            .map(|cells| hermes_tools::docx_common::Row { cells })
            .collect(),
    }
}

#[test]
fn within_run_replace_preserves_other_runs() {
    // test_replace_preserves_formatting: "boldbit" -> "REPLACED" keeps bold run.
    let mut para = para_runs(&["plain ", "boldbit", " italicbit", " underbit"]);
    let n = para.replace("boldbit", "REPLACED");
    assert_eq!(n, 1);
    assert_eq!(para.runs, vec!["plain ", "REPLACED", " italicbit", " underbit"]);
    assert_eq!(para.text(), "plain REPLACED italicbit underbit");
}

#[test]
fn within_run_counts_every_occurrence() {
    let mut para = para_runs(&["aa aa aa"]);
    assert_eq!(para.replace("aa", "b"), 3);
    assert_eq!(para.text(), "b b b");
}

#[test]
fn split_run_token_collapses_into_starting_run() {
    // Template fixture: "Dear {{na" + "me}}, hello." with non-ASCII value.
    let mut para = para_runs(&["Dear {{na", "me}}, hello."]);
    let n = para.replace("{{name}}", NON_ASCII);
    assert_eq!(n, 1);
    assert_eq!(para.text(), format!("Dear {NON_ASCII}, hello."));
    assert_eq!(para.runs[0], format!("Dear {NON_ASCII}"));
    assert_eq!(para.runs[1], ", hello.");
}

#[test]
fn cross_run_match_inside_three_runs() {
    let mut para = para_runs(&["Hel", "lo wo", "rld"]);
    assert_eq!(para.replace("Hello world", "Hi"), 1);
    assert_eq!(para.text(), "Hi");
    assert_eq!(para.runs[0], "Hi");
    assert_eq!(para.runs[1], "");
    assert_eq!(para.runs[2], "");
}

#[test]
fn empty_or_absent_needle_changes_nothing() {
    let mut para = para_runs(&["abc", "def"]);
    assert_eq!(para.replace("", "X"), 0);
    assert_eq!(para.replace("missing", "X"), 0);
    assert_eq!(para.runs, vec!["abc", "def"]);
}

#[test]
fn self_containing_replacement_terminates_at_cap() {
    // Upstream would loop forever (find "a", replace "aa"); the cap stops it.
    let mut runs = vec!["a".to_string()];
    let n = replace_in_runs(&mut runs, "a", "aa");
    assert_eq!(n, 1 + MAX_COLLAPSE_STEPS);
    assert_eq!(runs.concat().len(), 2 + MAX_COLLAPSE_STEPS);
    assert!(runs.concat().chars().all(|ch| ch == 'a'));
}

#[test]
fn non_ascii_needle_and_runs() {
    let mut para = para_runs(&["Фам", "илия — ‘", "test’ rest"]);
    assert_eq!(para.replace("Фамилия — ‘test’", "X"), 1);
    assert_eq!(para.text(), "X rest");
}

#[test]
fn iteration_covers_body_tables_nested_and_headers() {
    // Mirrors the nested-table + header-variant text test plus template fill.
    let nested = table_from_cells(vec![vec![cell_with(vec![para_runs(&["nested-only"])], vec![])]]);
    let outer = table_from_cells(vec![vec![cell_with(
        vec![para_runs(&["outer"]), para_runs(&["after-nested"])],
        vec![nested],
    )]]);
    let doc = Document {
        body: Container {
            paragraphs: vec![para_runs(&["body"])],
            tables: vec![outer],
        },
        sections: vec![Section {
            header: Some(Container::with_paragraphs(vec![para_runs(&["H: x"])])),
            footer: Some(Container::with_paragraphs(vec![para_runs(&["F: y"])])),
            first_page_header: Some(Container::with_paragraphs(vec![para_runs(&[
                "first-header",
            ])])),
            first_page_footer: None,
            even_page_header: Some(Container::with_paragraphs(vec![para_runs(&["even-header"])])),
            even_page_footer: None,
        }],
    };
    let texts = all_texts(&doc, true);
    assert_eq!(
        texts,
        vec!["body", "outer", "after-nested", "nested-only", "H: x", "F: y", "first-header", "even-header"]
    );
    assert_eq!(paragraph_count(&doc, true), 8);
    // Body-only skips every header/footer slot.
    assert_eq!(all_texts(&doc, false), vec!["body", "outer", "after-nested", "nested-only"]);
}

#[test]
fn none_slots_are_skipped() {
    let doc = Document {
        body: Container::with_paragraphs(vec![para_runs(&["b"])]),
        sections: vec![Section::default()],
    };
    assert_eq!(all_texts(&doc, true), vec!["b"]);
}

#[test]
fn replace_everywhere_honors_body_only() {
    let mut doc = Document {
        body: Container::with_paragraphs(vec![para_runs(&["Dear {{name}}"])]),
        sections: vec![Section {
            header: Some(Container::with_paragraphs(vec![para_runs(&["H: {{name}}"])])),
            ..Section::default()
        }],
    };
    let n = replace_everywhere(&mut doc, "{{name}}", NON_ASCII, false);
    assert_eq!(n, 1);
    assert_eq!(all_texts(&doc, true)[0], format!("Dear {NON_ASCII}"));
    assert_eq!(all_texts(&doc, true)[1], "H: {{name}}");
    let n2 = replace_everywhere(&mut doc, "{{name}}", NON_ASCII, true);
    assert_eq!(n2, 1);
    assert_eq!(all_texts(&doc, true)[1], format!("H: {NON_ASCII}"));
}

#[test]
fn mutable_iteration_order_matches_immutable() {
    let mut doc = Document {
        body: Container::with_paragraphs(vec![para_runs(&["a"]), para_runs(&["b"])]),
        sections: vec![],
    };
    let mut seen = Vec::new();
    for_each_paragraph_mut(&mut doc, true, |para| seen.push(para.text()));
    let back = all_texts(&doc, true);
    assert_eq!(seen, vec!["a", "b"]);
    assert_eq!(back, seen);
    // Paragraph refs follow the same order.
    let refs = iter_all_paragraphs(&doc, true);
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].text(), "a");
}

#[test]
fn dedup_part_names_body_first_and_stable() {
    let parts = vec![
        "word/header1.xml".to_string(),
        "word/footer1.xml".to_string(),
        "word/header1.xml".to_string(),
        "word/document.xml".to_string(),
    ];
    assert_eq!(
        dedup_part_names("word/document.xml", &parts),
        vec!["word/document.xml", "word/header1.xml", "word/footer1.xml"]
    );
    assert_eq!(dedup_part_names("word/document.xml", &[]), vec!["word/document.xml"]);
}
