//! Behavior contract for `plugins/platforms/telegram/rich_code_regions.py` (@ `a6d60ed`).
//!
//! Cases are taken from the upstream rich-message regression tests
//! (`tests/plugins/platforms/telegram/test_telegram_markdown.py` and
//! `test_telegram_markdown_150997_regressions.py`): a transform that escapes prose dollars must
//! never touch dollars inside a fence, indented block, inline span or `<code>` element.

use hermes_platforms::telegram_rich_code_regions::{
    map_outside_code, rich_code_regions, strip_code,
};
use std::time::Instant;

fn escape_dollars(prose: &str) -> String {
    prose.replace('$', "\\$")
}

fn code(text: &str, html: bool) -> Vec<&str> {
    rich_code_regions(text, html)
        .into_iter()
        .map(|(start, end)| &text[start..end])
        .collect()
}

#[test]
fn spans_are_byte_offsets_into_the_original_text() {
    assert_eq!(rich_code_regions("a `x` b", true), vec![(2, 5)]);
}

#[test]
fn open_and_closed_fences_are_verbatim() {
    let streaming = "```bash\necho $5\n";
    assert_eq!(code(streaming, true), vec![streaming]);
    assert_eq!(map_outside_code(streaming, true, escape_dollars), streaming);

    let closed = "~~~\necho $5\n~~~\nthen $6";
    assert_eq!(code(closed, true), vec!["~~~\necho $5\n~~~"]);
    assert_eq!(
        map_outside_code(closed, true, escape_dollars),
        "~~~\necho $5\n~~~\nthen \\$6"
    );

    let nested = "````\n```\n$5\n```\n````\n$6";
    assert_eq!(code(nested, true), vec!["````\n```\n$5\n```\n````"]);
    assert_eq!(
        map_outside_code(nested, true, escape_dollars),
        "````\n```\n$5\n```\n````\n\\$6"
    );
}

#[test]
fn fences_behind_quote_and_list_markers_start_at_the_run() {
    for (prefix, closing) in [("> ", "> ```"), ("- ", "- ```")] {
        let text = format!("{prefix}```\necho $5\n{closing}\nthen $6");
        let expected = format!("```\necho $5\n{closing}");
        assert_eq!(code(&text, true), vec![expected.as_str()]);
    }
}

#[test]
fn indented_blocks_close_at_the_previous_break_and_lists_suppress_them() {
    let text = "text\n\n    echo $5\n\nthen $6";
    assert_eq!(code(text, true), vec!["    echo $5\n"]);
    assert_eq!(
        map_outside_code(text, true, escape_dollars),
        "text\n\n    echo $5\n\nthen \\$6"
    );

    let in_list = "text\n\n- item\n    echo $5\n";
    assert!(code(in_list, true).is_empty());
}

#[test]
fn a_leadin_fence_only_opens_when_a_later_line_closes_it() {
    let closed = "Here is the code: ```bash\necho $5\n```\nthen $6";
    assert_eq!(code(closed, true), vec!["```bash\necho $5\n```"]);
    assert_eq!(
        map_outside_code(closed, true, escape_dollars),
        "Here is the code: ```bash\necho $5\n```\nthen \\$6"
    );

    let unclosed = "Here is the code: ```bash\necho $5\n";
    assert!(code(unclosed, true).is_empty());
    assert_eq!(
        map_outside_code(unclosed, true, escape_dollars),
        "Here is the code: ```bash\necho \\$5\n"
    );
}

#[test]
fn a_midline_backtick_run_is_literal_prose() {
    let text = "Use ``` to open a fence. Cost is $5";
    assert!(code(text, true).is_empty());
    assert_eq!(
        map_outside_code(text, true, escape_dollars),
        "Use ``` to open a fence. Cost is \\$5"
    );
}

#[test]
fn inline_spans_pair_with_the_next_run_of_the_same_width() {
    assert_eq!(code("x ``y` $5 z` w", true), vec!["` $5 z`"]);

    let first = "``price=$5`` costs $5";
    assert_eq!(code(first, true), vec!["``price=$5``"]);
    assert_eq!(
        map_outside_code(first, true, escape_dollars),
        "``price=$5`` costs \\$5"
    );

    let nested_run = "`` a`b $5 `` then $7";
    assert_eq!(code(nested_run, true), vec!["`` a`b $5 ``"]);
    assert_eq!(
        map_outside_code(nested_run, true, escape_dollars),
        "`` a`b $5 `` then \\$7"
    );
}

#[test]
fn a_blank_line_ends_a_code_span() {
    let text =
        "Use $$ for the PID.\n\nA `x` span. Use $$ again. Cost is $5 vs $10.\n\n$$\nE = mc^2\n$$";
    assert_eq!(code(text, true), vec!["`x`", "$$\nE = mc^2\n$$"]);
}

#[test]
fn html_code_elements_are_regions_only_when_html_is_enabled() {
    let text = "<code>$5</code> and $6";
    assert_eq!(code(text, true), vec!["<code>$5</code>"]);
    assert!(code(text, false).is_empty());
    assert_eq!(
        map_outside_code(text, true, escape_dollars),
        "<code>$5</code> and \\$6"
    );
    assert_eq!(
        map_outside_code(text, false, escape_dollars),
        "<code>\\$5</code> and \\$6"
    );
    assert_eq!(code("<CODE> $5 </CODE>", true), vec!["<CODE> $5 </CODE>"]);
    assert_eq!(strip_code("<pre>$5</pre> and ``x``"), "<pre>$5</pre> and ");
}

#[test]
fn unmatched_backtick_runs_stay_linear() {
    let text = format!("$5 {}", "``x```".repeat(5400));
    let started = Instant::now();
    let out = map_outside_code(&text, true, escape_dollars);
    assert!(out.starts_with("\\$5 "));
    assert!(
        started.elapsed().as_secs() < 5,
        "code-region scan must not rescan the line from every unmatched run"
    );
}
