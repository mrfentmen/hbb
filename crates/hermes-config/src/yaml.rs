//! Minimal YAML value model: a subset parser and serializer.
//!
//! This exists because no YAML crate is available offline in this
//! workspace (workspace dependencies are `anyhow` and `clap` only, and
//! there is no cargo/rustc in this VM to resolve new ones). The subset
//! covers everything in `research/config-shape.txt` and
//! `research/config-keys.txt`: block mappings, block sequences, nested
//! maps and lists, plain/quoted scalars, and simple flow collections.
//!
//! Supported scalar forms: null (`null`, `~`, empty), booleans
//! (`true`/`false`, `True`/`False`, `yes`/`no`, `on`/`off` — the
//! PyYAML-style spellings the upstream Python parser accepts), integers
//! (decimal, `0x` hex, `0o` octal, `_` separators), floats, single-
//! and double-quoted strings, and plain strings.
//!
//! Known divergences from upstream (Python `yaml`):
//! - Comments are dropped on write. Keys and values round-trip; comment
//!   text does not. `RULES.md` requires preserving unknown keys, which
//!   this does; comment preservation is a documented gap, not a silent
//!   one.
//! - Block scalars (`|`, `>`) are rejected with an error, not parsed.
//! - Duplicate keys are kept in document order; lookups return the last
//!   occurrence. Upstream (PyYAML) silently keeps the last too, so
//!   lookup behavior matches; the file keeps both lines on write.
//! - Tabs for indentation are rejected with an error.
//! - Anchors, aliases, tags, and multi-document files are rejected.

use std::fmt::Write as _;

/// A YAML value. Mappings keep insertion order so unknown keys survive
/// a load/write round-trip in place.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl Value {
    /// Look up a key in a mapping. Returns the last occurrence.
    pub fn get_key(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(pairs) => pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Look up a dotted path such as `model.default`.
    pub fn get_path(&self, path: &str) -> Option<&Value> {
        let mut cur = self;
        for part in path.split('.') {
            cur = cur.get_key(part)?;
        }
        Some(cur)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Float(f) if f.fract() == 0.0 => Some(*f as i64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

struct Line {
    indent: usize,
    text: String,
}

fn split_lines(input: &str) -> anyhow::Result<Vec<Line>> {
    let mut out = Vec::new();
    for raw in input.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.starts_with('\t') {
            anyhow::bail!("tabs are not allowed for YAML indentation");
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let text = line[indent..].trim_end().to_string();
        if text.is_empty() {
            continue;
        }
        out.push(Line { indent, text });
    }
    Ok(out)
}

struct Parser {
    lines: Vec<Line>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Line> {
        self.lines.get(self.pos)
    }

    fn parse_block(&mut self, indent: usize) -> anyhow::Result<Value> {
        let Some(line) = self.peek() else {
            return Ok(Value::Null);
        };
        if line.indent < indent {
            return Ok(Value::Null);
        }
        if line.text == "-" || line.text.starts_with("- ") {
            self.parse_list(line.indent)
        } else if find_key(&line.text).is_some() {
            self.parse_map(line.indent)
        } else {
            let text = line.text.clone();
            self.pos += 1;
            parse_inline(&text)
        }
    }

    fn parse_map(&mut self, indent: usize) -> anyhow::Result<Value> {
        let mut pairs: Vec<(String, Value)> = Vec::new();
        while let Some(line) = self.peek() {
            if line.indent != indent {
                break;
            }
            if line.text == "-" || line.text.starts_with("- ") {
                break;
            }
            let Some((key, rest)) = find_key(&line.text) else {
                anyhow::bail!("expected a mapping key at line {}", self.pos + 1);
            };
            let key = key.to_string();
            // Copy the value text: parsing the nested block below needs
            // &mut self, which cannot coexist with a borrow of the line.
            let rest = rest.to_string();
            self.pos += 1;
            if rest.trim().is_empty() {
                // Nested block, or null if the next line is not deeper.
                let value = match self.peek() {
                    Some(next) if next.indent > indent => self.parse_block(next.indent)?,
                    _ => Value::Null,
                };
                pairs.push((key, value));
            } else {
                let value = parse_inline(rest.trim())?;
                pairs.push((key, value));
            }
        }
        Ok(Value::Map(pairs))
    }

    fn parse_list(&mut self, indent: usize) -> anyhow::Result<Value> {
        let mut items: Vec<Value> = Vec::new();
        while let Some(line) = self.peek() {
            if line.indent != indent {
                break;
            }
            if line.text != "-" && !line.text.starts_with("- ") {
                break;
            }
            let after = if line.text == "-" {
                String::new()
            } else {
                line.text[2..].to_string()
            };
            self.pos += 1;
            if after.trim().is_empty() {
                // `-` followed by a deeper block, or null.
                let value = match self.peek() {
                    Some(next) if next.indent > indent => self.parse_block(next.indent)?,
                    _ => Value::Null,
                };
                items.push(value);
            } else if find_key(&after).is_some() {
                // `- key: value` starts a mapping whose first entry sits
                // at indent + 2. Rewrite it as a real line and parse the
                // mapping from there.
                self.lines.insert(
                    self.pos,
                    Line {
                        indent: indent + 2,
                        text: after,
                    },
                );
                let value = self.parse_map(indent + 2)?;
                items.push(value);
            } else {
                let value = parse_inline(after.trim())?;
                items.push(value);
            }
        }
        Ok(Value::List(items))
    }
}

/// Split `key: rest` at the first top-level colon. Returns None when the
/// text is not a mapping entry (no colon, or a colon inside quotes/flow).
fn find_key(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth -= 1,
            ':' if depth == 0 => {
                let after = &text[i + 1..];
                if after.is_empty() || after.starts_with(' ') {
                    return Some((text[..i].trim_end(), after));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Parse one inline value: quoted string, flow collection, or scalar.
pub fn parse_inline(text: &str) -> anyhow::Result<Value> {
    let text = strip_inline_comment(text);
    let text = text.trim();
    if text.is_empty() {
        return Ok(Value::Null);
    }
    if text.starts_with('|') || text.starts_with('>') {
        anyhow::bail!("block scalars (| and >) are not supported by this parser");
    }
    if let Some(rest) = text.strip_prefix('"') {
        return parse_double_quoted(rest);
    }
    if let Some(rest) = text.strip_prefix('\'') {
        return parse_single_quoted(rest);
    }
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .ok_or_else(|| anyhow::anyhow!("unterminated flow list: {text}"))?;
        return parse_flow_list(inner);
    }
    if let Some(inner) = text.strip_prefix('{') {
        let inner = inner
            .strip_suffix('}')
            .ok_or_else(|| anyhow::anyhow!("unterminated flow map: {text}"))?;
        return parse_flow_map(inner);
    }
    Ok(parse_plain_scalar(text))
}

/// Cut a trailing ` # comment` outside quotes. Plain scalars only; quoted
/// and flow values are handled by their own parsers before this is called
/// on their inner text.
fn strip_inline_comment(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '#' if i > 0 && bytes[i - 1] == b' ' => return text[..i - 1].trim_end(),
            _ => {}
        }
        i += 1;
    }
    text
}

fn parse_double_quoted(rest: &str) -> anyhow::Result<Value> {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Ok(Value::Str(out)),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('0') => out.push('\0'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => anyhow::bail!("unterminated escape in double-quoted string"),
            },
            other => out.push(other),
        }
    }
    anyhow::bail!("unterminated double-quoted string")
}

fn parse_single_quoted(rest: &str) -> anyhow::Result<Value> {
    let mut out = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                out.push('\'');
            } else {
                return Ok(Value::Str(out));
            }
        } else {
            out.push(c);
        }
    }
    anyhow::bail!("unterminated single-quoted string")
}

fn parse_plain_scalar(text: &str) -> Value {
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" | "yes" | "Yes" | "YES" | "on" | "On" | "ON" => {
            return Value::Bool(true)
        }
        "false" | "False" | "FALSE" | "no" | "No" | "NO" | "off" | "Off" | "OFF" => {
            return Value::Bool(false)
        }
        ".inf" | ".Inf" | ".INF" => return Value::Float(f64::INFINITY),
        "-.inf" | "-.Inf" | "-.INF" => return Value::Float(f64::NEG_INFINITY),
        ".nan" | ".NaN" | ".NAN" => return Value::Float(f64::NAN),
        _ => {}
    }
    let cleaned: String = text.chars().filter(|c| *c != '_').collect();
    if let Ok(n) = cleaned.parse::<i64>() {
        return Value::Int(n);
    }
    if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        if let Ok(n) = i64::from_str_radix(hex, 16) {
            return Value::Int(n);
        }
    }
    if let Some(oct) = cleaned
        .strip_prefix("0o")
        .or_else(|| cleaned.strip_prefix("0O"))
    {
        if let Ok(n) = i64::from_str_radix(oct, 8) {
            return Value::Int(n);
        }
    }
    if let Ok(f) = cleaned.parse::<f64>() {
        // Only accept as float if it actually looks numeric: a plain
        // word such as "local" must stay a string, and Rust's float
        // parser already rejects those, so this is safe.
        return Value::Float(f);
    }
    Value::Str(text.to_string())
}

fn split_flow(inner: &str) -> anyhow::Result<Vec<String>> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    let mut cur = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if in_single {
            cur.push(c);
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            cur.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        match c {
            '\'' => {
                in_single = true;
                cur.push(c);
            }
            '"' => {
                in_double = true;
                cur.push(c);
            }
            '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if depth != 0 || in_single || in_double {
        anyhow::bail!("unbalanced flow collection: [{inner}]");
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    Ok(parts)
}

fn parse_flow_list(inner: &str) -> anyhow::Result<Value> {
    let mut items = Vec::new();
    for part in split_flow(inner)? {
        items.push(parse_inline(&part)?);
    }
    Ok(Value::List(items))
}

fn parse_flow_map(inner: &str) -> anyhow::Result<Value> {
    let mut pairs = Vec::new();
    for part in split_flow(inner)? {
        let Some((key, rest)) = find_key(&part) else {
            anyhow::bail!("expected key: value in flow map: {part}");
        };
        let key = parse_inline(key.trim())?;
        let Value::Str(key) = key else {
            anyhow::bail!("flow map keys must be strings: {part}");
        };
        pairs.push((key, parse_inline(rest.trim())?));
    }
    Ok(Value::Map(pairs))
}

/// Parse a whole YAML document. The top level must be a mapping; an
/// empty document parses as an empty mapping.
pub fn parse_document(input: &str) -> anyhow::Result<Value> {
    let lines = split_lines(input)?;
    if lines.is_empty() {
        return Ok(Value::Map(Vec::new()));
    }
    let mut parser = Parser { lines, pos: 0 };
    let value = parser.parse_block(0)?;
    if parser.pos != parser.lines.len() {
        anyhow::bail!(
            "unexpected content after the top-level mapping at line {}",
            parser.pos + 1
        );
    }
    match value {
        Value::Map(_) => Ok(value),
        _ => anyhow::bail!("config.yaml must be a mapping at the top level"),
    }
}

/// Serialize a value as block YAML. Unknown keys are preserved because
/// the mapping is written out in document order, exactly as parsed.
pub fn to_yaml(value: &Value) -> String {
    let mut out = String::new();
    write_block(value, 0, &mut out);
    out
}

fn write_block(value: &Value, indent: usize, out: &mut String) {
    match value {
        Value::Map(pairs) => {
            for (key, val) in pairs {
                write_indent(indent, out);
                let _ = write!(out, "{}:", quote_key(key));
                write_value_inline_or_block(val, indent, out);
            }
        }
        Value::List(items) => {
            for item in items {
                write_indent(indent, out);
                out.push('-');
                write_list_item(item, indent, out);
            }
        }
        _ => {
            write_indent(indent, out);
            out.push_str(&format_scalar(value));
            out.push('\n');
        }
    }
}

fn write_value_inline_or_block(value: &Value, indent: usize, out: &mut String) {
    match value {
        Value::Map(pairs) if pairs.is_empty() => {
            // An empty map must serialize as {} — not ~, which would
            // re-parse as null and change the value's type.
            out.push_str(" {}");
            out.push('\n');
        }
        Value::List(items) if items.is_empty() => {
            out.push_str(" []");
            out.push('\n');
        }
        Value::Map(pairs) if !pairs.is_empty() => {
            out.push('\n');
            write_block(value, indent + 2, out);
        }
        Value::List(items) if !items.is_empty() => {
            out.push('\n');
            write_block(value, indent + 2, out);
        }
        _ => {
            out.push(' ');
            out.push_str(&format_scalar(value));
            out.push('\n');
        }
    }
}

fn write_list_item(item: &Value, indent: usize, out: &mut String) {
    match item {
        Value::Map(pairs) if pairs.is_empty() => {
            out.push_str(" {}");
            out.push('\n');
        }
        Value::List(items) if items.is_empty() => {
            out.push_str(" []");
            out.push('\n');
        }
        Value::Map(pairs) if !pairs.is_empty() => {
            // First pair on the dash line, the rest at indent + 2.
            let (first_key, first_val) = &pairs[0];
            let _ = write!(out, " {}:", quote_key(first_key));
            write_value_inline_or_block(first_val, indent + 2, out);
            for (key, val) in &pairs[1..] {
                write_indent(indent + 2, out);
                let _ = write!(out, "{}:", quote_key(key));
                write_value_inline_or_block(val, indent + 2, out);
            }
        }
        Value::List(_) => {
            out.push('\n');
            write_block(item, indent + 2, out);
        }
        _ => {
            out.push(' ');
            out.push_str(&format_scalar(item));
            out.push('\n');
        }
    }
}

fn write_indent(indent: usize, out: &mut String) {
    for _ in 0..indent {
        out.push(' ');
    }
}

fn format_scalar(value: &Value) -> String {
    match value {
        Value::Null => "~".to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(f) => {
            if f.is_nan() {
                ".nan".to_string()
            } else if f.is_infinite() {
                if *f > 0.0 {
                    ".inf".to_string()
                } else {
                    "-.inf".to_string()
                }
            } else {
                // `1.0` must not serialize as `1`: it would re-parse as
                // an integer and the value's type would change.
                let s = format!("{f}");
                if s.contains('.') {
                    s
                } else {
                    format!("{s}.0")
                }
            }
        }
        Value::Str(s) => quote_str(s),
        Value::Map(_) | Value::List(_) => "~".to_string(),
    }
}

fn quote_key(key: &str) -> String {
    // Keys are usually plain identifiers; quote only when the plain form
    // would not round-trip.
    if needs_quoting(key) {
        format!("\"{}\"", key.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        key.to_string()
    }
}

fn quote_str(s: &str) -> String {
    if needs_quoting(s) {
        let escaped = s
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\t', "\\t")
            .replace('\r', "\\r");
        format!("\"{escaped}\"")
    } else {
        s.to_string()
    }
}

fn needs_quoting(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    // Anything that would re-parse as a non-string must be quoted.
    if !matches!(parse_plain_scalar(s), Value::Str(_)) {
        return true;
    }
    if s.contains(": ") || s.contains(" #") || s.contains('\n') || s.contains('\t') {
        return true;
    }
    let first = s.chars().next().unwrap_or(' ');
    if "-?:,[]{}#&*!|>'\"%@`".contains(first) || first.is_whitespace() {
        return true;
    }
    if s.ends_with(':') || s.ends_with(' ') {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Value {
        parse_document(text).expect("parse should succeed")
    }

    #[test]
    fn parses_nested_maps_lists_and_scalars() {
        let v = parse(
            "model:\n  default: zai-glm-5-3-flash\n  provider: custom\n  base_url: https://example.invalid\nagent:\n  max_turns: 150\n  verbose: false\n  reasoning_effort: low\nterminal:\n  backend: local\n  timeout: 30\nplugins:\n  enabled:\n    - a\n    - b\n",
        );
        assert_eq!(
            v.get_path("model.default").and_then(Value::as_str),
            Some("zai-glm-5-3-flash")
        );
        assert_eq!(
            v.get_path("agent.max_turns").and_then(Value::as_i64),
            Some(150)
        );
        assert_eq!(
            v.get_path("agent.verbose").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            v.get_path("terminal.backend").and_then(Value::as_str),
            Some("local")
        );
        assert_eq!(
            v.get_path("plugins.enabled"),
            Some(&Value::List(vec![
                Value::Str("a".to_string()),
                Value::Str("b".to_string())
            ]))
        );
    }

    #[test]
    fn unknown_keys_round_trip() {
        let text = "model:\n  default: x\nmystery_section:\n  odd_key: 42\n  nested:\n    - 1\n    - two\n";
        let v = parse(text);
        let out = to_yaml(&v);
        let v2 = parse(&out);
        assert_eq!(v, v2);
        assert_eq!(
            v2.get_path("mystery_section.odd_key")
                .and_then(Value::as_i64),
            Some(42)
        );
    }

    #[test]
    fn quoted_and_flow_values() {
        let v = parse("a: \"with: colon\"\nb: 'it''s'\nc: [1, two, true]\nd: {x: 1, y: z}\n");
        assert_eq!(v.get_key("a").and_then(Value::as_str), Some("with: colon"));
        assert_eq!(v.get_key("b").and_then(Value::as_str), Some("it's"));
        assert_eq!(
            v.get_key("c"),
            Some(&Value::List(vec![
                Value::Int(1),
                Value::Str("two".to_string()),
                Value::Bool(true),
            ]))
        );
        assert_eq!(v.get_path("d.x").and_then(Value::as_i64), Some(1));
    }

    #[test]
    fn malformed_yaml_errors() {
        assert!(parse_document("a: [1, 2\n").is_err());
        assert!(parse_document("a: \"unterminated\n").is_err());
        assert!(parse_document("- just\n- a\n- list\n").is_err());
        assert!(parse_document("\ta: 1\n").is_err());
    }

    #[test]
    fn empty_document_is_empty_map() {
        assert_eq!(parse(""), Value::Map(Vec::new()));
        assert_eq!(parse("# only a comment\n"), Value::Map(Vec::new()));
    }

    #[test]
    fn list_of_maps_round_trips() {
        let text = "items:\n  - name: one\n    count: 1\n  - name: two\n    count: 2\n";
        let v = parse(text);
        let out = to_yaml(&v);
        assert_eq!(parse(&out), v);
    }

    #[test]
    fn float_one_point_zero_keeps_its_type() {
        let v = parse("threshold: 1.0\nratio: 0.5\n");
        let out = to_yaml(&v);
        assert!(out.contains("threshold: 1.0"), "got: {out}");
        assert_eq!(parse(&out), v);
    }

    #[test]
    fn empty_collections_round_trip() {
        let v = parse("a: []\nb: {}\nc:\n  - []\n  - {}\n");
        let out = to_yaml(&v);
        assert_eq!(parse(&out), v);
    }

    #[test]
    fn trailing_garbage_is_rejected() {
        assert!(parse_document("a: 1\n  b: 2\n").is_err());
    }
}
