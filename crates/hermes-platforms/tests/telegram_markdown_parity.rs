//! Parity for `plugins/platforms/telegram/telegram_markdown.py` @ `a6d60ed`.
//!
//! Exact output strings from `tests/plugins/platforms/telegram/test_telegram_markdown.py`,
//! `test_telegram_markdown_150997_regressions.py`, `test_telegram_latex.py` and
//! `tests/gateway/test_telegram_format.py`.
//! Checks deferred — agent execution disabled (RULES §0.1).

use hermes_platforms::telegram_markdown::{
    crosses_quote, degrade_unrenderable_links, escape_mdv2, escape_rich_currency_dollars,
    link_target_renders, normalize_rich_latex, span_crosses_quote_edge, span_has_blank_line,
    span_has_newline, to_markdown_v2,
};

#[test]
fn mdv2_escapes_every_special_character() {
    let out = escape_mdv2("_*[]()~`>#+-=|{}.!\\");
    for c in "_*[]()~`>#+-=|{}.!\\".chars() {
        assert!(out.contains(&format!("\\{c}")), "{c} missing from {out}");
    }
    assert_eq!(escape_mdv2("Price is $5.00!"), "Price is $5\\.00\\!");
}

#[test]
fn expandable_quote_keeps_its_opener_and_closer() {
    for (input, expected) in [
        (
            "**> **Action Plan** 1. **Skill** - do it||",
            "**> *Action Plan* 1\\. *Skill* \\- do it||",
        ),
        (
            "**> First\n> **Second**\n> Last||",
            "**> First\n> *Second*\n> Last||",
        ),
        (
            "**> Step 1.\n> Done (ok)!||",
            "**> Step 1\\.\n> Done \\(ok\\)\\!||",
        ),
        (
            "**> First line||\n> Second line",
            "**> First line\\|\\|\n> Second line",
        ),
        (
            "> Plain quote\n**> Hidden one\n> Hidden two||",
            "> Plain quote\n**> Hidden one\n> Hidden two||",
        ),
    ] {
        assert_eq!(to_markdown_v2(input), expected, "input: {input}");
    }
}

#[test]
fn only_a_line_start_quote_opener_is_quote_syntax() {
    assert_eq!(
        to_markdown_v2("**>5 items** and **a > b**"),
        "*\\>5 items* and *a \\> b*"
    );
    assert_eq!(
        to_markdown_v2("> Line one\n> Line two"),
        "> Line one\n> Line two"
    );
    assert_eq!(
        to_markdown_v2("> not expandable||"),
        "> not expandable\\|\\|"
    );
}

#[test]
fn combined_emphasis_closes_at_different_places() {
    for (input, expected) in [
        ("***bold* rest**", "*_bold_ rest*"),
        ("***bold** rest*", "_*bold* rest_"),
        ("**a *b***", "*a _b_*"),
        ("*a **b***", "_a *b*_"),
        ("***bold italic***", "_*bold italic*_"),
        ("****bold****", "*bold*"),
        (
            "**outer *mid **deep** mid* outer**",
            "*outer _mid deep mid_ outer*",
        ),
    ] {
        assert_eq!(to_markdown_v2(input), expected, "input: {input}");
    }
}

#[test]
fn lone_star_inside_bold_stays_visible() {
    for (input, expected) in [
        ("**Result: 2*3 = 6**", "*Result: 2\\*3 \\= 6*"),
        (
            "The answer is **6*7 = 42**.",
            "The answer is *6\\*7 \\= 42*\\.",
        ),
        ("**rm -rf *.tmp**", "*rm \\-rf \\*\\.tmp*"),
        ("**glob *.py files**", "*glob \\*\\.py files*"),
        ("*a**b**c*", "_a*b*c_"),
        ("**Use \\*args**", "*Use \\\\\\*args*"),
        ("a * b * c", "a \\* b \\* c"),
        ("a**b", "a\\*\\*b"),
    ] {
        assert_eq!(to_markdown_v2(input), expected, "input: {input}");
    }
}

#[test]
fn code_spans_and_fences_stay_verbatim() {
    assert_eq!(to_markdown_v2("`a ``b-c`` d`"), "`a \\`\\`b-c\\`\\` d`");
    assert_eq!(to_markdown_v2("` ``x.y`` `"), "` \\`\\`x.y\\`\\` `");
    assert_eq!(to_markdown_v2("Use ``value`` now"), "Use `value` now");
    assert_eq!(to_markdown_v2("`orphan\n(foo)`"), "\\`orphan\n\\(foo\\)\\`");
    assert_eq!(
        to_markdown_v2("```\nif (x > 0) { return !x; }\n```"),
        "```\nif (x > 0) { return !x; }\n```"
    );
    assert_eq!(
        to_markdown_v2("Here is the code: ```python\nprint('hi')\n```"),
        "Here is the code: ```python\nprint('hi')\n```"
    );
    assert_eq!(
        to_markdown_v2("Run `rm -rf ./*` carefully"),
        "Run `rm -rf ./*` carefully"
    );
    assert_eq!(
        to_markdown_v2("Check `C:\\ProgramData\\VMware\\` path"),
        "Check `C:\\\\ProgramData\\\\VMware\\\\` path"
    );
}

#[test]
fn blockquote_edges_are_not_crossed() {
    for input in ["> **a\nb**", "> **a\n> b**", "> [`\n`]()"] {
        assert!(to_markdown_v2(input).contains('\n'), "input: {input}");
    }
    for (input, expected) in [("a\nb", "a\nb"), ("a**b**\nc", "a*b*\nc")] {
        assert_eq!(to_markdown_v2(input), expected);
    }
}

#[test]
fn span_edges_answer_the_character_rule() {
    for (text, start, end, newline, blank, quote) in [
        ("a\nb", 0, 1, false, false, false),
        ("a\nb", 0, 2, true, false, false),
        ("a\n\nb", 0, 2, true, false, false),
        ("a\n\nb", 0, 3, true, true, false),
        ("> a\nb", 0, 4, true, false, true),
        ("a\n> b", 0, 4, true, false, true),
        ("a\nb\n> c", 2, 4, true, false, true),
        ("a\nb\nc", 0, 5, true, false, false),
    ] {
        assert_eq!(
            span_has_newline(text, start, end),
            newline,
            "{text:?} {start}..{end}"
        );
        assert_eq!(
            span_has_blank_line(text, start, end),
            blank,
            "{text:?} {start}..{end}"
        );
        assert_eq!(
            span_crosses_quote_edge(text, start, end),
            quote,
            "{text:?} {start}..{end}"
        );
    }
    let long = "a".repeat(32000);
    let text = format!("{long}[docs](https://127.0.0.1)");
    assert!(!crosses_quote(&text, 32000, 32049));
}

#[test]
fn unrenderable_link_targets_degrade_to_their_label() {
    for (input, expected) in [
        (
            "Already underway in [Long-Term Fix](Long-Term Fix).",
            "Already underway in Long\\-Term Fix\\.",
        ),
        ("See [Run](@session:default/20260101_abc).", "See Run\\."),
        (
            "[Docs](https://127.0.0.1/a_b)",
            "[Docs](https://127.0.0.1/a_b)",
        ),
        (
            "[me](tg://user?id=1) [w](127.0.0.1)",
            "[me](tg://user?id=1) [w](127.0.0.1)",
        ),
        (
            "[Hello!](https://127.0.0.1)",
            "[Hello\\!](https://127.0.0.1)",
        ),
    ] {
        assert_eq!(to_markdown_v2(input), expected, "input: {input}");
    }
    assert!(link_target_renders("https://127.0.0.1/a_b"));
    assert!(link_target_renders("127.0.0.1/docs?q=1"));
    assert!(!link_target_renders("Long-Term Fix"));
    assert!(!link_target_renders("@session:default/20260101_abc"));
    assert_eq!(
        degrade_unrenderable_links("use ``[k](v w)`` then [x](y)"),
        "use ``[k](v w)`` then x"
    );
}

#[test]
fn bare_urls_reach_the_chat_as_literal_text() {
    for url in [
        "http://127.0.0.1:5173/?token=abc123",
        "https://127.0.0.1/web/*/127.0.0.1/*",
        "http://127.0.0.1/p?t=a*b*c",
        "https://127.0.0.1/a~~b~~c",
        "http://127.0.0.1/x||y||z",
        "https://127.0.0.1/a*;b*c",
        "https://127.0.0.1/a**,b**c",
    ] {
        let out = to_markdown_v2(&format!("Open {url} now"));
        let unescaped = String::from_utf8(
            out.as_bytes()
                .iter()
                .copied()
                .filter(|b| *b != b'\\')
                .collect(),
        )
        .unwrap();
        assert!(unescaped.contains(url), "{url} -> {out}");
    }
    let https = concat!("http", "s://");
    assert_eq!(
        to_markdown_v2("*https://127.0.0.1/*"),
        format!("_{https}127\\.0\\.0\\.1/_")
    );
    assert_eq!(
        to_markdown_v2("**bold https://127.0.0.1/**"),
        format!("*bold {https}127\\.0\\.0\\.1/*")
    );
    assert_eq!(
        to_markdown_v2("*Open https://127.0.0.1/web/* now* and https://127.0.0.1/*"),
        format!("_Open {https}127\\.0\\.0\\.1/web/\\* now_ and {https}127\\.0\\.0\\.1/\\*")
    );
}

#[test]
fn rich_dollars_escape_currency_but_keep_math_and_code() {
    for (input, expected) in [
        (
            "API $395k vs UI $483k **88k gap**",
            "API \\$395k vs UI \\$483k **88k gap**",
        ),
        ("R$ 1.000 e R$ 2.000", "R\\$ 1.000 e R\\$ 2.000"),
        ("US$ 1,200 vs US$ 900", "US\\$ 1,200 vs US\\$ 900"),
        (
            "costs $5, area $x^2$, $$E=mc^2$$",
            "costs \\$5, area $x^2$, $$E=mc^2$$",
        ),
        ("run `echo $1 $2` then \\$3", "run `echo $1 $2` then \\$3"),
        ("$2+2$ costs $5 vs $6", "$2+2$ costs \\$5 vs \\$6"),
        ("$3.5\\times10^3$ vs $4", "$3.5\\times10^3$ vs \\$4"),
        ("$$x^2=16$$ so $4$, not $-4$", "$$x^2=16$$ so $4$, not $-4$"),
        ("$2x$ but $5$6", "$2x$ but \\$5\\$6"),
        ("``price=$5`` costs $5", "``price=$5`` costs \\$5"),
        ("Price $5 (`$` or `$6`).", "Price \\$5 (`$` or `$6`)."),
        ("$$x=1$$ so $2 + 2$", "$$x=1$$ so $2 + 2$"),
        ("$$x=1$$ so $2[x+1]$", "$$x=1$$ so $2[x+1]$"),
        ("$$x=1$$ so $5! = 120$", "$$x=1$$ so $5! = 120$"),
        ("$5 - $3 = $2", "\\$5 - \\$3 = \\$2"),
        ("$1,000-$2,000", "\\$1,000-\\$2,000"),
        ("$5 и 10$", "\\$5 и 10$"),
        ("```bash\necho $5\n", "```bash\necho $5\n"),
        ("~~~\necho $5\n~~~\nthen $6", "~~~\necho $5\n~~~\nthen \\$6"),
        (
            "text\n\n    echo $5\n\nthen $6",
            "text\n\n    echo $5\n\nthen \\$6",
        ),
        ("<code>$5</code> and $6", "<code>$5</code> and \\$6"),
        (
            "Use ``` to open a fence. Cost is $5",
            "Use ``` to open a fence. Cost is \\$5",
        ),
        (
            "Use $$ for the PID. A `x` span. Cost is $5. Use $$ again.",
            "Use $$ for the PID. A `x` span. Cost is \\$5. Use $$ again.",
        ),
    ] {
        assert_eq!(
            escape_rich_currency_dollars(input),
            expected,
            "input: {input}"
        );
    }
}

#[test]
fn rich_latex_keeps_math_code_paths_and_link_targets() {
    assert_eq!(
        normalize_rich_latex("Pipeline: A \\rightarrow B"),
        "Pipeline: A → B"
    );
    assert_eq!(normalize_rich_latex("$x \\leq y$"), "$x \\leq y$");
    assert_eq!(normalize_rich_latex("`a \\to`"), "`a \\to`");
    for input in [
        "Run .\\to\\file.ps1",
        "%APPDATA%\\top\\cfg",
        "[docs](https://127.0.0.1/?q=\\to)",
        "see https://127.0.0.1/a?x=\\in&y",
        "[plot](https://127.0.0.1/f(x)?q=\\alpha)",
        "\\alpha\\beta\\data",
        "\\alpha\\beta-file",
    ] {
        assert_eq!(normalize_rich_latex(input), input, "input: {input}");
    }
}

#[test]
fn headers_strike_and_spoiler_convert() {
    assert_eq!(to_markdown_v2("# Title"), "*Title*");
    assert_eq!(to_markdown_v2("## **Important**"), "*Important*");
    assert_eq!(
        to_markdown_v2("This is ~~deleted~~ text"),
        "This is ~deleted~ text"
    );
    assert_eq!(to_markdown_v2("||secret||"), "||secret||");
    assert_eq!(to_markdown_v2("****"), "\\*\\*\\*\\*");
    assert_eq!(to_markdown_v2("unmatched * star"), "unmatched \\* star");
}

#[test]
fn tables_become_bold_headings_and_bullet_groups() {
    let out = to_markdown_v2("Data:\n\n| Col1 | Col2 |\n|------|------|\n| A    | B    |\n");
    assert!(out.contains("*A*"), "{out}");
    assert!(!out.contains("• Col1: A"), "{out}");
    assert!(out.contains("• Col2: B"), "{out}");
    assert!(!out.contains("```"), "{out}");
    assert!(!out.contains("\\|"), "{out}");
}
