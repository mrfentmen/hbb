//! Behavior contract for `plugins/platforms/telegram/rich_parts.py` @ `a6d60ed`.
//!
//! Cases are taken from `tests/gateway/test_telegram_rich_oversized_parts.py`
//! for the pure splitting path: oversized rich content is delivered in
//! `sendRichMessage`-sized parts, no part ends inside a fence, `<details>` or
//! table, and the parts reproduce the original content exactly.
//! The adapter-coupled send/edit/resume path has no Rust seam in this crate
//! and is documented as a divergence in the production module.

use hermes_platforms::telegram_rich_parts::{details_balanced, fitting_parts, split_rich_parts};

fn char_len(text: &str) -> usize {
    text.chars().count()
}

#[test]
fn fences_and_tables_stay_whole_inside_a_smaller_limit() {
    let fence = format!(
        "```python\n{}\n```",
        (0..40)
            .map(|index| format!("print({index})"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let table = [
        vec!["| a | b |".to_string(), "|---|---|".to_string()],
        (0..30)
            .map(|index| format!("| {index} | value {index} |"))
            .collect(),
    ]
    .concat()
    .join("\n");
    let content = ["intro paragraph", &fence, &table, "closing paragraph"].join("\n\n");

    let parts = split_rich_parts(&content, 700);

    assert!(parts.iter().all(|part| char_len(part) <= 700));
    let fence_parts: Vec<&String> = parts.iter().filter(|part| part.contains("```")).collect();
    assert_eq!(fence_parts.len(), 1);
    assert_eq!(fence_parts[0].matches("```").count(), 2);
    assert!(fence_parts[0].contains("print(39)"));
    let table_parts: Vec<&String> = parts
        .iter()
        .filter(|part| part.contains("| a | b |"))
        .collect();
    assert_eq!(table_parts.len(), 1);
    assert!(table_parts[0].contains("| 29 | value 29 |"));
    assert_eq!(parts.join("\n\n"), content);
}

#[test]
fn an_oversized_fence_is_closed_and_reopened_with_its_language() {
    let fence = format!(
        "```python\n{}\n```",
        (0..80)
            .map(|index| format!("value = {index}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(char_len(&fence) > 300);

    let parts = split_rich_parts(&fence, 300);

    assert!(parts.len() >= 2);
    for part in parts {
        assert!(char_len(&part) <= 300);
        assert_eq!(part.matches("```").count(), 2);
        assert!(part.lines().next().unwrap().starts_with("```python"));
    }
}

#[test]
fn an_oversized_table_repeats_its_header_in_every_part() {
    let table = format!(
        "| n | v |\n|---|---|\n{}",
        (0..80)
            .map(|index| format!("| {index} | {} |", index * index))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(char_len(&table) > 300);

    let parts = split_rich_parts(&table, 300);

    assert!(parts.len() >= 2);
    for part in parts {
        assert!(char_len(&part) <= 300);
        let mut lines = part.lines();
        assert_eq!(lines.next(), Some("| n | v |"));
        assert_eq!(lines.next(), Some("|---|---|"));
    }
}

#[test]
fn an_oversized_paragraph_is_cut_on_line_boundaries() {
    let content = format!("{}\n{}\n{}", "x".repeat(90), "y".repeat(90), "z".repeat(90));

    let parts = split_rich_parts(&content, 100);

    assert!(parts.iter().all(|part| char_len(part) <= 100));
    let trimmed: Vec<String> = parts.iter().map(|part| part.trim().to_string()).collect();
    assert_eq!(trimmed, vec!["x".repeat(90), "y".repeat(90), "z".repeat(90)]);
}

#[test]
fn content_within_the_cap_is_returned_unchanged() {
    let content = "<details><summary>small</summary>\nbody\n</details>";

    assert_eq!(split_rich_parts(content, 4096), vec![content.to_string()]);
}

#[test]
fn a_four_backtick_fence_holding_a_triple_backtick_example_stays_one_fence() {
    let inner = "```python\nprint('hi')\n```";
    let repeated = (0..30)
        .map(|index| format!("step {index}: see the example below"))
        .collect::<Vec<_>>()
        .join("\n");
    let fence = format!("````markdown\n{repeated}\n{inner}\n{repeated}\n````");

    let content = ["intro paragraph", &fence, "closing paragraph"].join("\n\n");

    let whole = split_rich_parts(&content, char_len(&fence) + 10);
    let kept: Vec<&String> = whole.iter().filter(|part| part.contains("````markdown")).collect();
    assert_eq!(kept, vec![&fence]);

    let parts = split_rich_parts(&fence, 600);
    assert!(parts.len() >= 2);
    for part in parts {
        assert!(char_len(&part) <= 600);
        let mut lines = part.lines();
        assert_eq!(lines.next(), Some("````markdown"));
        assert_eq!(lines.last(), Some("````"));
    }
}

#[test]
fn an_oversized_details_element_is_closed_and_reopened() {
    let body = (0..120)
        .map(|index| format!("- row {index}: fine"))
        .collect::<Vec<_>>()
        .join("\n");
    let content = format!("<details><summary>Build log</summary>\n\n{body}\n\n</details>");

    let parts = split_rich_parts(&content, 600);

    assert!(parts.len() >= 2);
    for part in parts {
        assert!(char_len(&part) <= 600);
        assert!(part.starts_with("<details><summary>Build log</summary>"));
        assert_eq!(part.matches("<details").count(), 1);
        assert_eq!(part.matches("</details>").count(), 1);
    }
}

#[test]
fn a_table_without_outer_pipes_repeats_its_header_in_every_part() {
    let rows = (0..3000)
        .map(|index| format!("name{index} | value {index} with some padding text"))
        .collect::<Vec<_>>()
        .join("\n");
    let content = format!("name | value\n---|---\n{rows}");

    let parts = split_rich_parts(&content, 32_000);

    assert!(parts.len() > 1);
    for part in parts {
        assert!(part.starts_with("name | value\n---|---\n"));
    }
}

#[test]
fn nested_details_stay_in_one_block_and_balance_is_reported() {
    let content = concat!(
        "<details><summary>Outer</summary>\n\n",
        "<details><summary>Inner</summary>\nbody\n</details>\n\n",
        "</details>"
    );
    assert!(details_balanced(content));
    assert_eq!(split_rich_parts(content, 4096), vec![content.to_string()]);
    assert!(!details_balanced("<details><summary>open</summary>"));
}

#[test]
fn fitting_parts_retries_a_smaller_budget_when_sent_markdown_grows() {
    let lines: Vec<String> = (0..40).map(|_| "a".repeat(100)).collect();
    let content = lines.join("\n\n");
    let cap = 1000;
    assert!(char_len(&content) > cap);

    // Model normalization adding 100 chars to every sent part: a cap-sized
    // part overflows, so the same split at 7/8 of the cap must be chosen.
    let parts = fitting_parts(&content, cap, |part| char_len(part) + 100 <= cap)
        .expect("a smaller budget still fits the real sent-markdown check");

    assert!(parts.len() > 1);
    assert!(parts.iter().all(|part| char_len(&part) <= cap * 7 / 8));
    assert_eq!(parts.join("\n\n"), content);
    assert_eq!(fitting_parts("short", cap, |_| true), None);
}
