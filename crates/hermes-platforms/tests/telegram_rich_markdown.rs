//! Behavior contract for the port of `plugins/platforms/telegram/rich_markdown.py`.
//! Cases are taken from `tests/gateway/test_telegram_rich_newlines.py` and the
//! hash/fence tests in `tests/gateway/test_telegram_rich_messages.py`.

use hermes_platforms::telegram_rich_markdown::{
    closes_fence, escape_literal_hash_prefixes, fence_opener, has_rich_email_token,
    rich_normalize_linebreaks, rich_separate_ordered_lists,
};

#[test]
fn lone_newlines_become_hard_breaks_but_paragraphs_do_not() {
    assert_eq!(
        rich_normalize_linebreaks("Line 1\nLine 2\nLine 3"),
        "Line 1  \nLine 2  \nLine 3"
    );
    assert_eq!(
        rich_normalize_linebreaks("Paragraph 1\n\nParagraph 2"),
        "Paragraph 1\n\nParagraph 2"
    );
    assert_eq!(rich_normalize_linebreaks(""), "");
    assert_eq!(rich_normalize_linebreaks("one line"), "one line");
}

#[test]
fn tables_and_multibyte_content_keep_bare_newlines() {
    let table = "| Col A | Col B |\n|-------|-------|\n| 1 | 2 |\n| 3 | 4 |";
    assert_eq!(rich_normalize_linebreaks(table), table);

    let no_outer_pipes = "name | value\n---|---\nfirst | one\nsecond | two";
    assert_eq!(rich_normalize_linebreaks(no_outer_pipes), no_outer_pipes);

    let cjk = "## 持仓\n\n| 项目 | 状态 |\n|---|---|\n| 早盘 | 正常 |";
    assert_eq!(rich_normalize_linebreaks(cjk), cjk);
}

#[test]
fn email_tokens_toggle_entity_detection() {
    assert!(has_rich_email_token(
        "OAuth profile: openai:test.user@example.com"
    ));
    assert!(has_rich_email_token(
        "Account test.user@example.com is active"
    ));
    assert!(!has_rich_email_token("See https://example.com/status"));
    assert!(!has_rich_email_token("a@b"));
    assert!(!has_rich_email_token("name@localhost"));
}

#[test]
fn block_start_hashes_are_escaped_once() {
    let content = "1. #89\n\n> - ##tag\n\n#release";
    let expected = "1. \\#89\n\n> - \\#\\#tag\n\n\\#release";
    assert_eq!(escape_literal_hash_prefixes(content), expected);
    assert_eq!(escape_literal_hash_prefixes(expected), expected);

    assert_eq!(
        escape_literal_hash_prefixes("Use ```x``` here.\n\n#89 open."),
        "Use ```x``` here.\n\n\\#89 open."
    );
}

#[test]
fn literal_hash_pass_preserves_markdown_regions() {
    const PRESERVED: [&str; 10] = [
        "# Heading\n\n## Heading 2\n\n###### Heading 6",
        "Use #89 and https://example.com/#anchor inline.",
        "\\#89 is already escaped.",
        "`code\n#89\ncode`",
        "``code ` #89``",
        "```python\n#89 is a comment\n```",
        "~~~python\n#89 is a comment\n~~~",
        "````markdown\n```\n#89\n```\n````",
        "```python\n#89 unfinished fence",
        "$$\n#89\n$$",
    ];
    for case in PRESERVED {
        assert_eq!(escape_literal_hash_prefixes(case), case, "case: {case}");
    }
}

#[test]
fn fences_close_like_commonmark() {
    const CASES: [(&str, &str); 8] = [
        (
            "```\ntext ``` trailing\n#inside\n```\n#outside",
            "```\ntext ``` trailing\n#inside\n```\n\\#outside",
        ),
        (
            "~~~~\n~~~ x\n#inside\n~~~~\n#outside",
            "~~~~\n~~~ x\n#inside\n~~~~\n\\#outside",
        ),
        (
            "> ```\n> #inside\n#outside",
            "> ```\n> #inside\n\\#outside",
        ),
        ("`open\n\n#89\nclose`", "`open\n\n\\#89\nclose`"),
        (
            "Your shell PID is $$ here.\n\n```bash\necho $$\n#!/usr/bin/env bash\n```\n#89",
            "Your shell PID is $$ here.\n\n```bash\necho $$\n#!/usr/bin/env bash\n```\n\\#89",
        ),
        (
            "> Use $$ x\n> ```\n> $$\n> #not math\n> ```",
            "> Use $$ x\n> ```\n> $$\n> #not math\n> ```",
        ),
        ("$$x\n\n#89\n$$", "$$x\n\n\\#89\n$$"),
        (
            "- \n\n   ```\n#89\n```\n#90",
            "- \n\n   ```\n#89\n```\n\\#90",
        ),
    ];
    for (input, expected) in CASES {
        assert_eq!(escape_literal_hash_prefixes(input), expected, "input: {input}");
    }
}

#[test]
fn fence_opener_and_closer_rules() {
    assert_eq!(fence_opener("````markdown"), Some("````"));
    assert_eq!(fence_opener("  ~~~python"), Some("~~~"));
    assert_eq!(fence_opener("> ```"), None);
    assert_eq!(fence_opener("text ```"), None);
    assert_eq!(fence_opener("``"), None);

    assert!(closes_fence("````", "```"));
    assert!(closes_fence("  ~~~", "~~~"));
    assert!(!closes_fence("``` trailing", "```"));
    assert!(!closes_fence("``", "```"));
    assert!(!closes_fence("~~~", "```"));
}

#[test]
fn ordered_list_after_prose_gets_a_blank_line() {
    let facts = "**Facts and Evidence**\n7. **Verbs.** Is.\n8. **Dates.** As of.";
    assert_eq!(
        rich_separate_ordered_lists(facts),
        "**Facts and Evidence**\n\n7. **Verbs.** Is.\n8. **Dates.** As of."
    );
    assert_eq!(
        rich_normalize_linebreaks(facts),
        "**Facts and Evidence**  \n\n7. **Verbs.** Is.  \n8. **Dates.** As of."
    );
    assert!(rich_normalize_linebreaks(facts).contains("7. **Verbs.**"));

    let next_steps = "Intro\n\nNext steps:\n2) second\n3) third\n4) fourth";
    assert_eq!(
        rich_separate_ordered_lists(next_steps),
        "Intro\n\nNext steps:\n\n2) second\n3) third\n4) fourth"
    );
}

#[test]
fn lists_and_code_gain_no_blank_line() {
    const UNCHANGED: [&str; 6] = [
        "1. a\n2. b\n3. c",
        "- a\n7. b",
        "1. a\n   continued\n2. b",
        "```text\nLabel\n7. literal\n```",
        "Streaming draft\n```text\nLabel\n7. literal",
        "`Label\n7. literal`\n\n- [x] done",
    ];
    for case in UNCHANGED {
        let separated = rich_separate_ordered_lists(case);
        assert_eq!(
            separated.matches("\n\n").count(),
            case.matches("\n\n").count(),
            "case: {case}"
        );
    }
}

#[test]
fn ordered_list_separation_is_idempotent() {
    let once = rich_separate_ordered_lists("Label\n7. item\n8. another");
    assert_eq!(once, "Label\n\n7. item\n8. another");
    assert_eq!(rich_separate_ordered_lists(&once), once);
}

#[test]
fn distinct_unclosed_backtick_runs_do_not_swallow_the_reply() {
    let mut runs = String::new();
    let mut width = 1usize;
    while runs.len() < 32_000 {
        for _ in 0..width {
            runs.push('`');
        }
        runs.push('a');
        width += 1;
    }
    let content = format!("#89\n{runs}");
    let normalized = escape_literal_hash_prefixes(&content);
    assert!(normalized.starts_with("\\#89\n"));
    assert_eq!(&normalized[5..], &runs);

    // The top-level fence never closes (the quoted ``` belongs to a blockquote),
    // so an unclosed streaming draft must pass through byte-for-byte.
    let unit = "```py\ntext ``` trailing\n#89\n> ```\n`open\n\n";
    let repeated = unit.repeat(2_000);
    assert_eq!(escape_literal_hash_prefixes(&repeated), repeated);
}
