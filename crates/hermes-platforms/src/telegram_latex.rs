//! Port of `plugins/platforms/telegram/telegram_latex.py` (pinned `a6d60ed`).
//!
//! PARITY: known LaTeX macros in ordinary Telegram prose become the Unicode symbols they name.
//! An inline `$...$` span that held a macro loses its now-pointless dollar signs when the whole
//! conversion leaves no backslash or brace behind. Unknown macros, code, paths, escaped
//! backslashes, link targets, bare URLs and currency stay as written. Rich messages keep the
//! dollar/bracket math spans the client typesets itself and map macros only outside them.
//!
//! Divergences: upstream uses `re`; this crate has no regex dependency (Cargo is owned by
//! another lane), so the four patterns are hand-rolled scanners over UTF-8 bytes with the same
//! leftmost/non-overlapping and possessive-run behavior. `kept_spans` are Python character
//! offsets, converted here to byte offsets. Code-span exclusion stays with the caller, as
//! upstream (`map_outside_code`).

/// Upstream `_MACROS`: the only names this port maps; everything else is left verbatim.
fn macro_symbol(name: &str) -> Option<&'static str> {
    match name {
        // arrows
        "to" | "rightarrow" => Some("→"),
        "leftarrow" | "gets" => Some("←"),
        "leftrightarrow" => Some("↔"),
        "Rightarrow" => Some("⇒"),
        "Leftarrow" => Some("⇐"),
        "Leftrightarrow" => Some("⇔"),
        "longrightarrow" => Some("⟶"),
        "longleftarrow" => Some("⟵"),
        "Longrightarrow" | "implies" => Some("⟹"),
        "Longleftarrow" => Some("⟸"),
        "iff" => Some("⟺"),
        "mapsto" => Some("↦"),
        "uparrow" => Some("↑"),
        "downarrow" => Some("↓"),
        "nearrow" => Some("↗"),
        "searrow" => Some("↘"),
        // relations
        "leq" | "le" => Some("≤"),
        "geq" | "ge" => Some("≥"),
        "neq" | "ne" => Some("≠"),
        "approx" => Some("≈"),
        "equiv" => Some("≡"),
        "sim" => Some("∼"),
        "simeq" => Some("≃"),
        "cong" => Some("≅"),
        "propto" => Some("∝"),
        "ll" => Some("≪"),
        "gg" => Some("≫"),
        "perp" | "bot" => Some("⊥"),
        "parallel" => Some("∥"),
        // operators
        "times" => Some("×"),
        "div" => Some("÷"),
        "pm" => Some("±"),
        "mp" => Some("∓"),
        "cdot" => Some("·"),
        "circ" => Some("∘"),
        "bullet" => Some("•"),
        "star" => Some("⋆"),
        "oplus" => Some("⊕"),
        "otimes" => Some("⊗"),
        // sets and logic
        "in" => Some("∈"),
        "notin" => Some("∉"),
        "ni" => Some("∋"),
        "subset" => Some("⊂"),
        "supset" => Some("⊃"),
        "subseteq" => Some("⊆"),
        "supseteq" => Some("⊇"),
        "cup" => Some("∪"),
        "cap" => Some("∩"),
        "forall" => Some("∀"),
        "exists" => Some("∃"),
        "nexists" => Some("∄"),
        "emptyset" | "varnothing" => Some("∅"),
        "setminus" => Some("∖"),
        "land" | "wedge" => Some("∧"),
        "lor" | "vee" => Some("∨"),
        "neg" | "lnot" => Some("¬"),
        "top" => Some("⊤"),
        // calculus
        "infty" => Some("∞"),
        "partial" => Some("∂"),
        "nabla" => Some("∇"),
        "sum" => Some("∑"),
        "prod" => Some("∏"),
        "int" => Some("∫"),
        "oint" => Some("∮"),
        "sqrt" => Some("√"),
        // greek
        "alpha" => Some("α"),
        "beta" => Some("β"),
        "gamma" => Some("γ"),
        "delta" => Some("δ"),
        "epsilon" | "varepsilon" => Some("ε"),
        "zeta" => Some("ζ"),
        "eta" => Some("η"),
        "theta" => Some("θ"),
        "vartheta" => Some("ϑ"),
        "iota" => Some("ι"),
        "kappa" => Some("κ"),
        "lambda" => Some("λ"),
        "mu" => Some("μ"),
        "nu" => Some("ν"),
        "xi" => Some("ξ"),
        "pi" => Some("π"),
        "rho" => Some("ρ"),
        "sigma" => Some("σ"),
        "tau" => Some("τ"),
        "upsilon" => Some("υ"),
        "phi" | "varphi" => Some("φ"),
        "chi" => Some("χ"),
        "psi" => Some("ψ"),
        "omega" => Some("ω"),
        "Gamma" => Some("Γ"),
        "Delta" => Some("Δ"),
        "Theta" => Some("Θ"),
        "Lambda" => Some("Λ"),
        "Xi" => Some("Ξ"),
        "Pi" => Some("Π"),
        "Sigma" => Some("Σ"),
        "Upsilon" => Some("Υ"),
        "Phi" => Some("Φ"),
        "Psi" => Some("Ψ"),
        "Omega" => Some("Ω"),
        // misc
        "ldots" | "dots" => Some("…"),
        "cdots" => Some("⋯"),
        "langle" => Some("⟨"),
        "rangle" => Some("⟩"),
        "lceil" => Some("⌈"),
        "rceil" => Some("⌉"),
        "lfloor" => Some("⌊"),
        "rfloor" => Some("⌋"),
        "angle" => Some("∠"),
        "hbar" => Some("ℏ"),
        "ell" => Some("ℓ"),
        "aleph" => Some("ℵ"),
        "dagger" => Some("†"),
        "checkmark" => Some("✓"),
        "degree" => Some("°"),
        _ => None,
    }
}

fn is_word(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn is_digit(ch: char) -> bool {
    ch.is_numeric()
}

/// Longest-name lookup at `start` (just after a backslash). The whole ASCII-letter run must be
/// a known macro, matching the `(?![A-Za-z])` guard after each alternation name.
fn macro_at(text: &str, start: usize) -> Option<(usize, &'static str)> {
    let bytes = text.as_bytes();
    let mut end = start;
    while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
        end += 1;
    }
    macro_symbol(&text[start..end]).map(|symbol| (end, symbol))
}

/// The start guard of `_MACRO_RE`: a macro run never follows a word char, drive, slash,
/// backslash, dot, tilde or `%VAR%` end.
fn prose_guard(ch: char) -> bool {
    is_word(ch) || matches!(ch, ':' | '/' | '\\' | '.' | '~' | '%')
}

/// The trailing guard of `_MACRO_RE`. Letter/hyphen extensions and a following path segment
/// (a backslash + word char that is not itself a clean macro) reject the whole run: the upstream
/// run is possessive, so it is never shortened to its leading macros.
fn run_rejected(text: &str, at: usize) -> bool {
    let Some(ch) = text[at..].chars().next() else {
        return false;
    };
    if ch.is_ascii_alphabetic() || ch == '-' {
        return true;
    }
    if ch == '\\' {
        let next_at = at + 1;
        if let Some(next) = text.get(next_at..).and_then(|tail| tail.chars().next()) {
            let clean_macro = next.is_ascii_alphabetic() && macro_at(text, next_at).is_some();
            if !clean_macro && is_word(next) {
                return true;
            }
        }
    }
    false
}

/// Upstream `_map_prose_macros`.
fn map_prose_macros(text: &str) -> String {
    if !text.contains('\\') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if text[..i].chars().next_back().is_some_and(prose_guard) {
            out.push('\\');
            i += 1;
            continue;
        }
        let mut end = i;
        let mut symbols = Vec::new();
        while let Some(next) = text.get(end..).and_then(|tail| tail.strip_prefix('\\')) {
            let start = end + 1;
            if next.is_empty() || !next.as_bytes()[0].is_ascii_alphabetic() {
                break;
            }
            let Some((after, symbol)) = macro_at(text, start) else {
                break;
            };
            symbols.push(symbol);
            end = after;
        }
        if symbols.is_empty() || run_rejected(text, end) {
            out.push('\\');
            i += 1;
            continue;
        }
        for symbol in symbols {
            out.push_str(symbol);
        }
        i = end;
    }
    out
}

/// Upstream `_outside_urls`: only the prose between matches is transformed.
fn outside_urls(text: &str, transform: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    let mut i = 0;
    while i < text.len() {
        if let Some(end) = url_at(text, i) {
            out.push_str(&transform(&text[pos..i]));
            out.push_str(&text[i..end]);
            pos = end;
            i = end;
        } else {
            i += text[i..].chars().next().unwrap().len_utf8();
        }
    }
    out.push_str(&transform(&text[pos..]));
    out
}

/// Upstream `_URL_RE`: a markdown link target (with at most one paren level), a bare
/// http/https/ftp link, or a `www.` link. Addresses keep every backslash verbatim.
fn url_at(text: &str, at: usize) -> Option<usize> {
    bracket_url_end(text, at, true)
        .or_else(|| bracket_url_end(text, at, false))
        .or_else(|| scheme_url_end(text, at, &["http://", "https://", "ftp://"]))
        .or_else(|| scheme_url_end(text, at, &["www."]))
}

fn bracket_url_end(text: &str, at: usize, allow_nested: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&b']') || bytes.get(at + 1) != Some(&b'(') {
        return None;
    }
    let mut k = at + 2;
    let mut nested = false;
    while k < bytes.len() {
        match bytes[k] {
            b'\n' => return None,
            b'(' => {
                // The simple alternative allows `(`; the paren-aware one allows one level only.
                if allow_nested {
                    if nested {
                        return None;
                    }
                    nested = true;
                }
            }
            b')' => {
                if nested {
                    nested = false;
                } else {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

fn scheme_url_end(text: &str, at: usize, prefixes: &[&str]) -> Option<usize> {
    for prefix in prefixes {
        let body = at + prefix.len();
        if body <= text.len()
            && text
                .get(at..body)
                .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        {
            let mut k = body;
            while k < text.len() {
                let ch = text[k..].chars().next().unwrap();
                if ch.is_whitespace() || ch == '<' || ch == '>' {
                    break;
                }
                k += ch.len_utf8();
            }
            if k > body {
                return Some(k);
            }
        }
    }
    None
}

/// Upstream `_INLINE_MATH_RE` substitution: a `$...$` span with 1..=120 non-newline chars,
/// not preceded by backslash, dollar or a word char, and not followed by a word char or dollar.
fn substitute_inline_math(text: &str) -> String {
    if !text.contains('$') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        if ch != '$' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if text[..i]
            .chars()
            .next_back()
            .is_some_and(|prev| prev == '\\' || prev == '$' || is_word(prev))
        {
            out.push('$');
            i += 1;
            continue;
        }
        let Some(rel) = text[i + 1..].find('$') else {
            out.push('$');
            i += 1;
            continue;
        };
        let close = i + 1 + rel;
        let body = &text[i + 1..close];
        let body_len = body.chars().count();
        if body_len == 0
            || body_len > 120
            || body.contains('\n')
            || text[close + 1..]
                .chars()
                .next()
                .is_some_and(|next| is_word(next) || next == '$')
        {
            out.push('$');
            i += 1;
            continue;
        }
        out.push_str(&inline_math_value(body, text, close + 1));
        i = close + 1;
    }
    out
}

/// Upstream `_AMOUNT_AFTER_RE`: an optional space/tab then a digit right after the span is a
/// currency pair, but only when the span itself starts with a digit.
fn amount_after(text: &str, pos: usize) -> bool {
    let bytes = text.as_bytes();
    let mut at = pos;
    if at < bytes.len() && (bytes[at] == b' ' || bytes[at] == b'\t') {
        at += 1;
    }
    at < bytes.len() && text[at..].chars().next().is_some_and(is_digit)
}

/// Upstream `_MATH_MACRO_RE` substitution: inside a confirmed math span a macro may follow a
/// letter, but not another backslash.
fn replace_math_macros(body: &str) -> String {
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            let ch = body[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let start = i + 1;
        if !body[..i].ends_with('\\') && start < bytes.len() && bytes[start].is_ascii_alphabetic() {
            if let Some((end, symbol)) = macro_at(body, start) {
                out.push_str(symbol);
                i = end;
                continue;
            }
        }
        out.push('\\');
        i += 1;
    }
    out
}

fn inline_math_value(body: &str, whole: &str, after_close: usize) -> String {
    if body.chars().next().is_some_and(is_digit) && amount_after(whole, after_close) {
        return format!("${body}$");
    }
    let converted = replace_math_macros(body);
    if converted.contains('\\') || converted.contains('{') {
        format!("${converted}$")
    } else {
        converted.trim().to_string()
    }
}

/// Upstream `_replace_macros`.
fn replace_macros(text: &str) -> String {
    if text.contains('\\') {
        outside_urls(text, map_prose_macros)
    } else {
        text.to_string()
    }
}

/// Map known LaTeX macros in *prose* (code already excluded by the caller) to Unicode, as
/// upstream `normalize_latex_macros`.
pub fn normalize_latex_macros(prose: &str) -> String {
    if !prose.contains('\\') {
        return prose.to_string();
    }
    outside_urls(prose, |part| {
        map_prose_macros(&substitute_inline_math(part))
    })
}

/// Rich-message variant: map macros outside *kept_spans* (math/code spans the rich client
/// typesets itself, sorted `(start, end)` character offsets), as upstream
/// `replace_macros_outside`. No inline-math handling: spans are kept verbatim.
pub fn replace_macros_outside(prose: &str, kept_spans: &[(usize, usize)]) -> String {
    let mut offsets = Vec::new();
    offsets.push(0);
    for ch in prose.chars() {
        let last = *offsets.last().unwrap();
        offsets.push(last + ch.len_utf8());
    }
    let last = offsets.len() - 1;
    let mut out = String::with_capacity(prose.len());
    let mut pos = 0;
    for &(start, end) in kept_spans {
        let start = offsets[start.min(last)];
        let end = offsets[end.min(last)];
        if start < pos || end <= start {
            continue;
        }
        out.push_str(&replace_macros(&prose[pos..start]));
        out.push_str(&prose[start..end]);
        pos = end;
    }
    out.push_str(&replace_macros(&prose[pos..]));
    out
}
