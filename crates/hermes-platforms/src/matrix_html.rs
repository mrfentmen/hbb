//! Matrix outbound HTML: allowlist sanitizer and TeX (`$...$`) to
//! `data-mx-maths` expansion.
//!
//! PARITY: `plugins/platforms/matrix/adapter_html.py` @ `a6d60ed` (whole module).
//! Shared by the live adapter and the standalone sender so both emit the same
//! `formatted_body`.
//!
//! Divergence: Python's `re`/`HTMLParser` are replaced by manual scanners so
//! this crate needs no new dependency. Attribute entity decoding covers
//! numeric references and the common named references; upstream's full HTML5
//! table is not embedded. The upstream `try/except` fallback cannot trigger
//! here because the scanner is infallible.

/// One TeX span: upstream's `(tag, tex)` store entry. `tag` is `div` for
/// display math and `span` for inline math.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexEntry {
    pub tag: &'static str,
    pub tex: String,
}

const ALLOWED_TAGS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "del",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "li",
    "ol",
    "p",
    "pre",
    "s",
    "strike",
    "strong",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "ul",
];
const VOID_TAGS: &[&str] = &["br", "hr"];

fn char_at(text: &str, pos: usize) -> Option<char> {
    if pos >= text.len() {
        None
    } else {
        text[pos..].chars().next()
    }
}

fn starts_with_ci(text: &str, pos: usize, needle: &str) -> bool {
    text.get(pos..pos + needle.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(needle))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_ws(text: &str, mut pos: usize) -> usize {
    while let Some(c) = char_at(text, pos) {
        if c.is_whitespace() {
            pos += c.len_utf8();
        } else {
            break;
        }
    }
    pos
}

fn skip_ws_run(text: &str, pos: usize) -> Option<usize> {
    let end = skip_ws(text, pos);
    (end > pos).then_some(end)
}

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// Upstream `_latex_to_tokens`: replace `$$...$$` then `$...$` with opaque
/// sentinel tokens; unpaired dollars are left as text.
pub fn latex_to_tokens(text: &str) -> (String, Vec<TexEntry>) {
    if text.is_empty() || !text.contains('$') {
        return (text.to_string(), Vec::new());
    }
    let mut store = Vec::new();
    let display = replace_display(text, &mut store);
    let inline = replace_inline(&display, &mut store);
    (inline, store)
}

fn replace_display(text: &str, store: &mut Vec<TexEntry>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if bytes[i] == b'$'
            && i + 1 < text.len()
            && bytes[i + 1] == b'$'
            && i + 2 < text.len()
            && bytes[i + 2] != b'$'
            && bytes[i + 2] != b'\n'
        {
            let inner_start = i + 2;
            let mut j = inner_start;
            let mut closing = None;
            while j < text.len() {
                if bytes[j] == b'$' {
                    if j > inner_start && j + 1 < text.len() && bytes[j + 1] == b'$' {
                        closing = Some(j);
                    }
                    break;
                }
                if bytes[j] == b'\n' {
                    break;
                }
                j += 1;
            }
            if let Some(end) = closing {
                store.push(TexEntry {
                    tag: "div",
                    tex: text[inner_start..end].trim().to_string(),
                });
                out.push_str(&format!("HERMESTEXDISPLAY{}HERMESTEXEND", store.len() - 1));
                i = end + 2;
                continue;
            }
        }
        let c = char_at(text, i).unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn replace_inline(text: &str, store: &mut Vec<TexEntry>) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if bytes[i] == b'$' {
            let previous = text[..i].chars().next_back();
            let preceded_ok = previous.is_none_or(|c| c != '$' && !is_word(c));
            let first = char_at(text, i + 1);
            if preceded_ok && first.is_some_and(|c| c != '$' && c != '\n') {
                let inner_start = i + 1;
                let mut j = inner_start;
                let mut closing = None;
                while j < text.len() {
                    if bytes[j] == b'$' {
                        let next = char_at(text, j + 1);
                        if next.is_none_or(|c| !is_word(c)) {
                            closing = Some(j);
                        }
                        break;
                    }
                    if bytes[j] == b'\n' {
                        break;
                    }
                    j += 1;
                }
                if let Some(end) = closing {
                    store.push(TexEntry {
                        tag: "span",
                        tex: text[inner_start..end].trim().to_string(),
                    });
                    out.push_str(&format!("HERMESTEXINLINE{}HERMESTEXEND", store.len() - 1));
                    i = end + 1;
                    continue;
                }
            }
        }
        let c = char_at(text, i).unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

enum TokenMode {
    Maths,
    Source,
}

fn expand_tokens(input: &str, store: &[TexEntry], mode: TokenMode) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input.as_bytes()[i] == b'H' {
            if let Some(rest) = input[i..].strip_prefix("HERMESTEX") {
                let (tag_name, after_tag) = if let Some(r) = rest.strip_prefix("DISPLAY") {
                    ("DISPLAY", r)
                } else if let Some(r) = rest.strip_prefix("INLINE") {
                    ("INLINE", r)
                } else {
                    ("", "")
                };
                if !tag_name.is_empty() {
                    let digits = after_tag.bytes().take_while(|b| b.is_ascii_digit()).count();
                    if digits > 0 && after_tag[digits..].starts_with("HERMESTEXEND") {
                        if let Ok(idx) = after_tag[..digits].parse::<usize>() {
                            if let Some(entry) = store.get(idx) {
                                match mode {
                                    TokenMode::Maths => {
                                        let escaped = html_escape(&entry.tex);
                                        out.push('<');
                                        out.push_str(entry.tag);
                                        out.push_str(" data-mx-maths=\"");
                                        out.push_str(&escaped);
                                        out.push_str("\">");
                                        out.push_str(&escaped);
                                        out.push_str("</");
                                        out.push_str(entry.tag);
                                        out.push('>');
                                    }
                                    TokenMode::Source => {
                                        if entry.tag == "div" {
                                            out.push_str("$$");
                                            out.push_str(&entry.tex);
                                            out.push_str("$$");
                                        } else {
                                            out.push('$');
                                            out.push_str(&entry.tex);
                                            out.push('$');
                                        }
                                    }
                                }
                                i += "HERMESTEX".len()
                                    + tag_name.len()
                                    + digits
                                    + "HERMESTEXEND".len();
                                continue;
                            }
                        }
                    }
                }
            }
        }
        let c = char_at(input, i).unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn tokens_to_mx_maths(html: &str, store: &[TexEntry]) -> String {
    expand_tokens(html, store, TokenMode::Maths)
}

fn tokens_to_tex_source(text: &str, store: &[TexEntry]) -> String {
    expand_tokens(text, store, TokenMode::Source)
}

fn safe_url(value: &str) -> String {
    let filtered: String = value
        .chars()
        .filter(|&c| !matches!(c as u32, 0..=0x1f | 0x7f))
        .collect();
    let stripped = filtered.trim();
    let bytes = stripped.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        let mut end = 1;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'+' | b'.' | b'-'))
        {
            end += 1;
        }
        if bytes.get(end) == Some(&b':') {
            let scheme = stripped[..end].to_ascii_lowercase();
            if !matches!(scheme.as_str(), "http" | "https" | "matrix" | "mailto") {
                return String::new();
            }
        }
    }
    stripped.to_string()
}

fn is_language_class(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("language-") else {
        return false;
    };
    (1..=64).contains(&rest.chars().count())
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '.' | '-'))
}

fn safe_attrs(tag: &str, attrs: &[(String, Option<String>)], store: &[TexEntry]) -> String {
    let mut out = String::new();
    for (key, value) in attrs {
        let attr = key.to_ascii_lowercase();
        let raw = tokens_to_tex_source(value.as_deref().unwrap_or(""), store);
        if tag == "a" && attr == "href" {
            let href = safe_url(&raw);
            if !href.is_empty() {
                out.push_str(" href=\"");
                out.push_str(&html_escape(&href));
                out.push('"');
            }
        } else if tag == "code" && attr == "class" && is_language_class(&raw) {
            out.push_str(" class=\"");
            out.push_str(&html_escape(&raw));
            out.push('"');
        }
    }
    out
}

/// HTML5 references relevant to URL obfuscation; upstream uses the full
/// `html.unescape` table.
fn decode_reference(text: &str, pos: usize) -> Option<(char, usize)> {
    let rest = &text[pos + 1..];
    let semi = rest.find(';')?;
    if semi == 0 || semi > 40 {
        return None;
    }
    let body = &rest[..semi];
    if let Some(hex) = body
        .strip_prefix('#')
        .and_then(|b| b.strip_prefix('x').or_else(|| b.strip_prefix('X')))
    {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code).map(|c| (c, pos + 1 + semi + 1));
    }
    if let Some(decimal) = body.strip_prefix('#') {
        let code = decimal.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| (c, pos + 1 + semi + 1));
    }
    let decoded = match body {
        "amp" | "AMP" => '&',
        "lt" | "LT" => '<',
        "gt" | "GT" => '>',
        "quot" | "QUOT" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "Tab" => '\t',
        "NewLine" => '\n',
        "colon" => ':',
        "sol" => '/',
        "semi" => ';',
        "exclamation" => '!',
        "num" => '#',
        "percnt" => '%',
        "period" => '.',
        "plus" => '+',
        "lowbar" => '_',
        "hyphen" => '-',
        "equals" => '=',
        "lpar" => '(',
        "rpar" => ')',
        "dollar" => '$',
        "commat" => '@',
        "ast" => '*',
        _ => return None,
    };
    Some((decoded, pos + 1 + semi + 1))
}

fn unescape_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        if char_at(value, i) == Some('&') {
            if let Some((c, end)) = decode_reference(value, i) {
                out.push(c);
                i = end;
                continue;
            }
        }
        let c = char_at(value, i).unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn parse_entity(text: &str, pos: usize) -> Option<(String, usize, bool)> {
    if char_at(text, pos) != Some('&') {
        return None;
    }
    if char_at(text, pos + 1) == Some('#') {
        let hex = matches!(char_at(text, pos + 2), Some('x' | 'X'));
        let mut p = pos + 2 + usize::from(hex);
        let digits_start = p;
        while let Some(c) = char_at(text, p) {
            if (hex && c.is_ascii_hexdigit()) || (!hex && c.is_ascii_digit()) {
                p += 1;
            } else {
                break;
            }
        }
        if p == digits_start {
            return None;
        }
        let delimiter = char_at(text, p)?;
        if delimiter.is_ascii_hexdigit() {
            return None;
        }
        let name = text[pos + 2..p].to_string();
        let end = if delimiter == ';' { p + 1 } else { p };
        return Some((name, end, true));
    }
    if !char_at(text, pos + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut p = pos + 2;
    while let Some(c) = char_at(text, p) {
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
            p += 1;
        } else {
            break;
        }
    }
    let delimiter = char_at(text, p)?;
    if delimiter.is_ascii_alphanumeric() {
        return None;
    }
    let name = text[pos + 1..p].to_string();
    let end = if delimiter == ';' { p + 1 } else { p };
    Some((name, end, false))
}

fn tag_name_from(text: &str) -> String {
    let mut p = 0;
    while let Some(c) = char_at(text, p) {
        if c.is_whitespace() || c == '/' || c == '>' || c == '\0' {
            break;
        }
        p += c.len_utf8();
    }
    text[..p].to_ascii_lowercase()
}

type StartTag = (usize, String, Vec<(String, Option<String>)>, bool);

fn parse_start_tag(html: &str, start: usize) -> Option<StartTag> {
    let bytes = html.as_bytes();
    let mut quote = None;
    let mut j = start + 1;
    while j < bytes.len() {
        match quote {
            Some(q) => {
                if bytes[j] == q {
                    quote = None;
                }
            }
            None => match bytes[j] {
                b'\'' | b'"' => quote = Some(bytes[j]),
                b'>' => break,
                _ => {}
            },
        }
        j += 1;
    }
    if j >= bytes.len() {
        return None;
    }
    let close = j;
    let mut p = start + 1;
    let name_start = p;
    while let Some(c) = char_at(html, p) {
        if c.is_whitespace() || c == '/' || c == '>' || c == '\0' {
            break;
        }
        p += c.len_utf8();
    }
    if p == name_start {
        return None;
    }
    let tag = html[name_start..p].to_ascii_lowercase();

    let mut attrs = Vec::new();
    let mut k = p;
    while k < close {
        if let Some(c) = char_at(html, k) {
            if c.is_whitespace() || c == '/' {
                k += c.len_utf8();
                continue;
            }
        }
        let attr_start = k;
        while let Some(c) = char_at(html, k) {
            if c.is_whitespace() || matches!(c, '=' | '>' | '/' | '\'' | '"' | '<') {
                break;
            }
            k += c.len_utf8();
        }
        if k == attr_start {
            k += 1;
            continue;
        }
        let name = html[attr_start..k].to_ascii_lowercase();
        k = skip_ws(html, k);
        let mut value = None;
        if char_at(html, k) == Some('=') {
            k = skip_ws(html, k + 1);
            if let Some(q @ ('\'' | '"')) = char_at(html, k) {
                k += 1;
                let value_start = k;
                while k < close && char_at(html, k) != Some(q) {
                    k += char_at(html, k).unwrap().len_utf8();
                }
                let raw = html[value_start..k].to_string();
                if k < close {
                    k += 1;
                }
                value = Some(unescape_attr(&raw));
            } else {
                let value_start = k;
                while k < close {
                    let c = char_at(html, k).unwrap();
                    if c.is_whitespace() || c == '>' {
                        break;
                    }
                    k += c.len_utf8();
                }
                value = Some(unescape_attr(&html[value_start..k]));
            }
        }
        attrs.push((name, value));
    }
    let self_closing = bytes[close - 1] == b'/';
    Some((close + 1, tag, attrs, self_closing))
}

fn find_cdata_end(html: &str, from: usize, tag: &str) -> Option<usize> {
    let mut search = from;
    while let Some(rel) = html[search..].find('<') {
        let lt = search + rel;
        let mut p = skip_ws(html, lt + 1);
        if char_at(html, p) != Some('/') {
            search = lt + 1;
            continue;
        }
        p = skip_ws(html, p + 1);
        if !starts_with_ci(html, p, tag) {
            search = lt + 1;
            continue;
        }
        p = skip_ws(html, p + tag.len());
        if char_at(html, p) == Some('>') {
            return Some(p + 1);
        }
        search = lt + 1;
    }
    None
}

struct Sanitizer<'a> {
    parts: Vec<String>,
    skip_tags: Vec<&'static str>,
    store: &'a [TexEntry],
}

impl Sanitizer<'_> {
    fn emit(&mut self, text: String) {
        if self.skip_tags.is_empty() {
            self.parts.push(text);
        }
    }

    fn emit_data(&mut self, data: &str) {
        let escaped = html_escape(data);
        self.emit(tokens_to_mx_maths(&escaped, self.store));
    }

    fn emit_entity(&mut self, name: &str) {
        self.emit(format!("&{name};"));
    }

    fn emit_charref(&mut self, name: &str) {
        self.emit(format!("&#{name};"));
    }

    fn start_tag(&mut self, tag: &str, attrs: Vec<(String, Option<String>)>) {
        if tag == "script" || tag == "style" {
            self.skip_tags
                .push(if tag == "script" { "script" } else { "style" });
            return;
        }
        if !self.skip_tags.is_empty() || !ALLOWED_TAGS.contains(&tag) {
            return;
        }
        if VOID_TAGS.contains(&tag) {
            self.emit(format!("<{tag}>"));
        } else {
            let attrs = safe_attrs(tag, &attrs, self.store);
            self.emit(format!("<{tag}{attrs}>"));
        }
    }

    fn end_tag(&mut self, tag: &str) {
        if tag == "script" || tag == "style" {
            if !self.skip_tags.is_empty() {
                self.skip_tags.pop();
            }
            return;
        }
        if !self.skip_tags.is_empty() || !ALLOWED_TAGS.contains(&tag) || VOID_TAGS.contains(&tag) {
            return;
        }
        self.emit(format!("</{tag}>"));
    }

    fn feed(&mut self, html: &str) {
        let bytes = html.as_bytes();
        let mut i = 0;
        while i < html.len() {
            if let Some(tag) = self.skip_tags.last().copied() {
                match find_cdata_end(html, i, tag) {
                    Some(end) => {
                        self.skip_tags.pop();
                        i = end;
                    }
                    None => break,
                }
                continue;
            }
            match bytes[i] {
                b'<' => {
                    if html[i..].starts_with("<!--") {
                        match html[i + 4..].find("-->") {
                            Some(rel) => i += 4 + rel + 3,
                            None => break,
                        }
                    } else if html[i..].starts_with("<!") || html[i..].starts_with("<?") {
                        match html[i + 2..].find('>') {
                            Some(rel) => i += 2 + rel + 1,
                            None => break,
                        }
                    } else if html[i..].starts_with("</") {
                        let Some(rel) = html[i + 2..].find('>') else {
                            break;
                        };
                        let close = i + 2 + rel;
                        let name = tag_name_from(&html[i + 2..close]);
                        self.end_tag(&name);
                        i = close + 1;
                    } else if char_at(html, i + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
                        match parse_start_tag(html, i) {
                            Some((end, tag, attrs, self_closing)) => {
                                self.start_tag(&tag, attrs);
                                if self_closing {
                                    self.end_tag(&tag);
                                }
                                i = end;
                            }
                            None => {
                                self.emit_data("<");
                                i += 1;
                            }
                        }
                    } else {
                        self.emit_data("<");
                        i += 1;
                    }
                }
                b'&' => match parse_entity(html, i) {
                    Some((name, end, is_char)) => {
                        if is_char {
                            self.emit_charref(&name);
                        } else {
                            self.emit_entity(&name);
                        }
                        i = end;
                    }
                    None => {
                        self.emit_data("&");
                        i += 1;
                    }
                },
                _ => {
                    let next = html[i..]
                        .find(['<', '&'])
                        .map(|rel| i + rel)
                        .unwrap_or(html.len());
                    self.emit_data(&html[i..next]);
                    i = next;
                }
            }
        }
    }

    fn get_html(self) -> String {
        self.parts.concat()
    }
}

/// Upstream `_sanitize_matrix_html`: allowlist-sanitize `html`, expanding TeX
/// tokens only in text nodes (a token in an attribute reverts to its source).
pub fn sanitize_matrix_html(html: &str, tex_store: &[TexEntry]) -> String {
    let mut sanitizer = Sanitizer {
        parts: Vec::new(),
        skip_tags: Vec::new(),
        store: tex_store,
    };
    sanitizer.feed(html);
    sanitizer.get_html()
}

fn script_block_end(input: &str, start: usize) -> Option<usize> {
    let mut p = skip_ws(input, start + 1);
    let tag = if starts_with_ci(input, p, "script") {
        "script"
    } else if starts_with_ci(input, p, "style") {
        "style"
    } else {
        return None;
    };
    p += tag.len();
    if char_at(input, p).is_some_and(is_word) {
        return None;
    }
    let open_end = p + input[p..].find('>')? + 1;
    let mut search = open_end;
    while let Some(rel) = input[search..].find('<') {
        let lt = search + rel;
        let mut q = skip_ws(input, lt + 1);
        if char_at(input, q) != Some('/') {
            search = lt + 1;
            continue;
        }
        q = skip_ws(input, q + 1);
        if !starts_with_ci(input, q, tag) {
            search = lt + 1;
            continue;
        }
        q = skip_ws(input, q + tag.len());
        if char_at(input, q) == Some('>') {
            return Some(q + 1);
        }
        search = lt + 1;
    }
    None
}

fn attr_value(input: &str, pos: usize) -> Option<(usize, String)> {
    let mut p = skip_ws(input, pos);
    if char_at(input, p) != Some('=') {
        return None;
    }
    p = skip_ws(input, p + 1);
    if let Some(q @ ('\'' | '"')) = char_at(input, p) {
        if let Some(rel) = input[p + 1..].find(q) {
            let end = p + 1 + rel + 1;
            return Some((end, input[p + 1..end - 1].to_string()));
        }
    }
    let start = p;
    while let Some(c) = char_at(input, p) {
        if c.is_whitespace() || c == '>' {
            break;
        }
        p += c.len_utf8();
    }
    if p == start {
        return None;
    }
    Some((p, input[start..p].to_string()))
}

fn on_attr_end(input: &str, pos: usize) -> Option<usize> {
    let mut p = skip_ws_run(input, pos)?;
    if !starts_with_ci(input, p, "on") {
        return None;
    }
    p += 2;
    let name_start = p;
    while let Some(c) = char_at(input, p) {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
            p += 1;
        } else {
            break;
        }
    }
    if p == name_start {
        return None;
    }
    attr_value(input, p).map(|(end, _)| end)
}

fn unsafe_url_attr_end(input: &str, pos: usize) -> Option<usize> {
    let mut p = skip_ws_run(input, pos)?;
    let name = if starts_with_ci(input, p, "href") {
        "href"
    } else if starts_with_ci(input, p, "src") {
        "src"
    } else {
        return None;
    };
    p += name.len();
    let (end, value) = attr_value(input, p)?;
    let lower = value.to_ascii_lowercase();
    (lower.contains("javascript:") || lower.contains("data:") || lower.contains("vbscript:"))
        .then_some(end)
}

fn strip_matches(input: &str, matcher: impl Fn(&str, usize) -> Option<usize>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if let Some(end) = matcher(input, i) {
            i = end;
            continue;
        }
        let c = char_at(input, i).unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Upstream `_pre_sanitize_matrix_markdown`: remove unsafe raw HTML before
/// Markdown conversion can escape it.
pub fn pre_sanitize_matrix_markdown(text: &str) -> String {
    let without_blocks = strip_matches(text, script_block_end);
    let without_handlers = strip_matches(&without_blocks, on_attr_end);
    strip_matches(&without_handlers, unsafe_url_attr_end)
}
