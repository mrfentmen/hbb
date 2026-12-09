//! Parity for `plugins/platforms/matrix/adapter_html.py` @ `a6d60ed` (whole module).
//!
//! Mirrors `tests/gateway/test_matrix_latex_maths.py` and
//! `tests/plugins/platforms/matrix/test_standalone_html_sanitize.py`: TeX is
//! protected through sanitization, unsafe raw HTML/link schemes never reach the
//! Matrix client, and a TeX token inside an attribute reverts to its source
//! instead of breaking out of the quoted value.

use hermes_platforms::matrix_html::{
    latex_to_tokens, pre_sanitize_matrix_markdown, sanitize_matrix_html, TexEntry,
};

#[test]
fn inline_and_display_math_expand_with_escaped_tex() {
    let text = r"Wave: $a<b$ and $$\hat{H}\Psi = E\Psi$$";
    let (tokens, store) = latex_to_tokens(text);

    // Display pass runs first, so the display token is store index 0.
    assert_eq!(
        tokens,
        r"Wave: HERMESTEXINLINE1HERMESTEXEND and HERMESTEXDISPLAY0HERMESTEXEND"
    );
    assert_eq!(
        store,
        vec![
            TexEntry {
                tag: "div",
                tex: r"\hat{H}\Psi = E\Psi".to_string(),
            },
            TexEntry {
                tag: "span",
                tex: "a<b".to_string(),
            },
        ]
    );

    let html = sanitize_matrix_html(&format!("<p>{tokens}</p>"), &store);
    assert_eq!(
        html,
        concat!(
            "<p>Wave: <span data-mx-maths=\"a&lt;b\">a&lt;b</span> and ",
            "<div data-mx-maths=\"\\hat{H}\\Psi = E\\Psi\">",
            "\\hat{H}\\Psi = E\\Psi</div></p>"
        )
    );
}

#[test]
fn unpaired_dollars_and_unknown_tokens_pass_through() {
    let text = "Costs $5 or $10 today; HERMESTEXINLINE7HERMESTEXEND is not ours";
    let (tokens, store) = latex_to_tokens(text);

    assert_eq!(tokens, text);
    assert!(store.is_empty());
    assert_eq!(
        sanitize_matrix_html(&format!("<p>{tokens}</p>"), &store),
        format!("<p>{text}</p>")
    );
    assert_eq!(
        sanitize_matrix_html("<a href=\"HERMESTEXINLINE7HERMESTEXEND\">x</a>", &[]),
        "<a href=\"HERMESTEXINLINE7HERMESTEXEND\">x</a>"
    );
}

#[test]
fn tex_in_link_text_renders_but_tex_in_url_cannot_break_out() {
    let (text_tokens, text_store) = latex_to_tokens("the $x^2$ term and $$y$$");
    assert_eq!(
        text_tokens,
        "the HERMESTEXINLINE1HERMESTEXEND term and HERMESTEXDISPLAY0HERMESTEXEND"
    );
    assert_eq!(
        sanitize_matrix_html(
            &format!("<a href=\"https://example.com\">{text_tokens}</a>"),
            &text_store
        ),
        concat!(
            "<a href=\"https://example.com\">the <span data-mx-maths=\"x^2\">x^2</span> ",
            "term and <div data-mx-maths=\"y\">y</div></a>"
        )
    );

    for (url, restored) in [
        (
            "https://e.com/$onmouseover=alert(1)//$",
            "https://e.com/$onmouseover=alert(1)//$",
        ),
        (
            "https://e.com/$ onfocus=alert(1) autofocus tabindex=1 //$",
            // Upstream `_latex_to_tokens` strips the tex before storing it, so
            // `_tokens_to_tex_source` restores `$onfocus…$` without the space.
            "https://e.com/$onfocus=alert(1) autofocus tabindex=1 //$",
        ),
    ] {
        let (tokens, store) = latex_to_tokens(url);
        let html = sanitize_matrix_html(&format!("<a href=\"{tokens}\">x</a>"), &store);
        assert_eq!(html, format!("<a href=\"{restored}\">x</a>"), "{url}");
        assert!(!html.contains("data-mx-maths"), "{html}");
        assert!(!html.contains("<span"), "{html}");
        assert_eq!(html.matches("href=").count(), 1, "{html}");
    }
}

#[test]
fn sanitizer_allowlist_drops_scripts_unknown_tags_and_event_attrs() {
    assert_eq!(
        sanitize_matrix_html(
            "<img src=x onerror=\"alert(1)\">hi <script>alert(1)</script> <b onclick=\"x\">bold</b>",
            &[]
        ),
        "hi  <b>bold</b>"
    );
    assert_eq!(
        sanitize_matrix_html("<style>.x{}</style>after", &[]),
        "after"
    );
    assert_eq!(
        sanitize_matrix_html("<a href=\"mailto:a@example.org\">mail</a>", &[]),
        "<a href=\"mailto:a@example.org\">mail</a>"
    );
}

#[test]
fn url_scheme_allowlist_decodes_entities_in_attribute_values() {
    let html = sanitize_matrix_html(
        "<a href=\"javascript:alert(1)\">j</a> \
         <a href=\"&#x6a;avascript:alert(1)\">x</a> \
         <a href=\"data:text/html,x\">d</a> \
         <a href=\"HTTP://example.com\">ok</a> \
         <a href=\"/relative\">r</a>",
        &[],
    );
    assert_eq!(
        html,
        "<a>j</a> <a>x</a> <a>d</a> \
         <a href=\"HTTP://example.com\">ok</a> <a href=\"/relative\">r</a>"
    );
}

#[test]
fn allowed_class_void_tags_and_entities_are_preserved() {
    let html = sanitize_matrix_html(
        "<code class=\"language-rust\">let x</code> \
         <code class=\"language-rust extra\">bad</code> \
         <p><br/><hr></p> &amp; &#65;",
        &[],
    );
    assert_eq!(
        html,
        "<code class=\"language-rust\">let x</code> <code>bad</code> \
         <p><br><hr></p> &amp; &#65;"
    );
}

#[test]
fn pre_sanitizer_removes_scripts_event_attrs_and_unsafe_urls() {
    assert_eq!(
        pre_sanitize_matrix_markdown("hi <img src=x onerror=\"alert(1)\"> **bold**"),
        "hi <img src=x> **bold**"
    );
    assert_eq!(
        pre_sanitize_matrix_markdown("<script>alert(1)</script> after"),
        " after"
    );
    assert_eq!(
        pre_sanitize_matrix_markdown("<StYlE type=x>a{}</sTyLe>x"),
        "x"
    );
    assert_eq!(
        pre_sanitize_matrix_markdown("<a href=\"javascript:alert(1)\">x</a>"),
        "<a>x</a>"
    );
    assert_eq!(
        pre_sanitize_matrix_markdown("<img src='data:image/png,x'>"),
        "<img>"
    );
    assert_eq!(
        pre_sanitize_matrix_markdown("<a href=\"https://example.com\">x</a>"),
        "<a href=\"https://example.com\">x</a>"
    );
    assert_eq!(
        pre_sanitize_matrix_markdown("costs $5; &#x6a;avascript:alert(1)"),
        "costs $5; &#x6a;avascript:alert(1)"
    );
}
