//! Parity for `plugins/platforms/telegram/telegram_latex.py` @ `a6d60ed`.
//!
//! Mirrors `tests/plugins/platforms/telegram/test_telegram_latex.py`: the 17 message cases
//! (macros in prose and inline math, code, paths, URLs, currency, adjacent macros), the rich
//! send case (bare macros map while math/code spans reach the client verbatim), and the rich
//! path/link-target controls. Executable checks are deferred to CI (agent execution disabled).

use hermes_platforms::telegram_latex::{normalize_latex_macros, replace_macros_outside};

/// Upstream `map_outside_code`: code stays verbatim; only the prose between code spans is
/// normalized. Inline backticks and fenced blocks cover every code shape in the upstream cases.
fn normalize_outside_code(input: &str) -> String {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < input.len() {
        if input.as_bytes()[i] == b'`' {
            let marker = if input[i..].starts_with("```") {
                "```"
            } else {
                "`"
            };
            if let Some(rel) = input[i + marker.len()..].find(marker) {
                let end = i + marker.len() + rel + marker.len();
                spans.push((i, end));
                i = end;
                continue;
            }
        }
        i += input[i..].chars().next().unwrap().len_utf8();
    }

    let mut out = String::new();
    let mut pos = 0;
    for (start, end) in spans {
        out.push_str(&normalize_latex_macros(&input[pos..start]));
        out.push_str(&input[start..end]);
        pos = end;
    }
    out.push_str(&normalize_latex_macros(&input[pos..]));
    out
}

#[test]
fn format_message_renders_latex_macros_as_unicode() {
    for (markdown, visible) in [
        ("Flow: A \\rightarrow B \\rightarrow C", "Flow: A → B → C"),
        (
            "If $x \\leq y$ and $y \\neq 0$ then \\alpha \\Rightarrow \\beta",
            "If x ≤ y and y ≠ 0 then α ⇒ β",
        ),
        (
            "Cost: $5 \\times 3$ items, total \\approx $15",
            "Cost: 5 × 3 items, total ≈ $15",
        ),
        ("compact $x\\leq y$ math", "compact x≤ y math"),
        // Controls: code, paths, an escaped backslash, unknown macros and currency stay as written.
        (
            "Run `a \\rightarrow b` then\n```tex\n\\to\n```",
            "Run `a \\rightarrow b` then\n```tex\n\\to\n```",
        ),
        (
            "C:\\in\\data, \\\\rightarrow, \\textbf{x}",
            "C:\\in\\data, \\\\rightarrow, \\textbf{x}",
        ),
        ("Prices $395k vs $483k", "Prices $395k vs $483k"),
        // Relative Windows paths, env-var paths, hyphenated words, link targets and bare URLs.
        (
            "Run .\\to\\file.ps1 then ..\\top\\x",
            "Run .\\to\\file.ps1 then ..\\top\\x",
        ),
        (
            "%APPDATA%\\top\\cfg and ~\\to\\x",
            "%APPDATA%\\top\\cfg and ~\\to\\x",
        ),
        ("edit \\in-place", "edit \\in-place"),
        (
            "[docs](https://e.com/?q=\\to) A \\to B",
            "[docs](https://e.com/?q=\\to) A → B",
        ),
        (
            "see https://e.com/a?x=\\in&y",
            "see https://e.com/a?x=\\in&y",
        ),
        // A currency pair keeps both dollar signs even with a space before the amount.
        ("$5 \\to $ 10", "$5 → $ 10"),
        // A digit on the next line or after a space is prose, never an amount: the math still maps.
        (
            "1. Show $x \\to y$\n2. Then $a \\le b$\n3. Done",
            "1. Show x → y\n2. Then a ≤ b\n3. Done",
        ),
        ("$\\alpha$ 3 times", "α 3 times"),
        // Adjacent macros all map, not only the first of the run.
        ("\\alpha\\beta and \\alpha\\rightarrow\\beta", "αβ and α→β"),
        // A link target with parentheses and a query keeps its macro; the prose after it maps.
        (
            "[plot](https://example.com/f(x)?q=\\alpha) A \\to B",
            "[plot](https://example.com/f(x)?q=\\alpha) A → B",
        ),
    ] {
        assert_eq!(normalize_outside_code(markdown), visible, "{markdown}");
    }
}

#[test]
fn rich_latex_keeps_paths_and_link_targets() {
    for markdown in [
        "Run .\\to\\file.ps1",
        "%APPDATA%\\top\\cfg",
        "[docs](https://e.com/?q=\\to)",
        "see https://e.com/a?x=\\in&y",
        "[plot](https://example.com/f(x)?q=\\alpha)",
        "\\alpha\\beta\\data",
        "\\alpha\\beta-file",
    ] {
        assert_eq!(
            replace_macros_outside(markdown, &[]),
            markdown,
            "{markdown}"
        );
    }
}

#[test]
fn rich_send_maps_bare_macros_and_keeps_math_for_the_client() {
    let long_formula = format!(
        "${}$",
        (0..20)
            .map(|i| format!("x_{i} \\leq y_{i}"))
            .collect::<Vec<_>>()
            .join(" + ")
    );
    let content = format!(
        "Pipeline: A \\rightarrow B\n\n| a | b |\n|---|---|\n| $x \\leq y$ | `\\to` |\n\n$$\\alpha + \\beta$$\n\n{long_formula}"
    );

    let mut kept = Vec::new();
    for needle in [
        "$x \\leq y$",
        "`\\to`",
        "$$\\alpha + \\beta$$",
        long_formula.as_str(),
    ] {
        let start = content.find(needle).expect("span in content");
        let char_index = |byte| content[..byte].chars().count();
        kept.push((char_index(start), char_index(start + needle.len())));
    }
    kept.sort_unstable();

    let markdown = replace_macros_outside(&content, &kept);
    assert!(markdown.contains("A → B"));
    assert!(!markdown.contains("\\rightarrow"));
    assert!(markdown.contains("$x \\leq y$"));
    assert!(markdown.contains("`\\to`"));
    assert!(markdown.contains("$$\\alpha + \\beta$$"));
    assert!(markdown.contains(&long_formula));
}
