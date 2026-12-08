//! Port of `plugins/platforms/telegram/telegram_entities.py` (pinned `a6d60ed`):
//! inbound text the Telegram adapter reads — rich-message flattening, hidden
//! `text_link` expansion, addressing sources, and native-quote framing.
//!
//! Upstream takes PTB objects with optional attributes. Here a message, entity
//! or quote is the Bot API JSON value the gateway already parses: a missing or
//! null field is the same as upstream's `None`. The PTB filter factory becomes
//! a predicate over that same JSON, since this crate has no filter registry.
//! Offsets are UTF-16 code units, as Telegram sends them.
//!
//! Divergence: an unexpected array or object in a rich fallback renders as
//! compact JSON rather than Python's `repr`; Bot API sends strings there.

use serde_json::{json, Value};
use std::borrow::Cow;

const MAX_RICH_DEPTH: usize = 64;
const ADDRESSING_MASK_TYPES: [&str; 5] = ["code", "pre", "url", "link", "text_link"];
const CODE_PLACEHOLDER: &str = "\u{fffc}";
const CRON_DELIVERY_PREFIX: &str = "Cronjob Response: ";

/// One `(text, entities)` pair every mention or command check reads.
#[derive(Debug, Clone, PartialEq)]
pub struct AddressingSource {
    pub text: String,
    pub entities: Vec<Value>,
}

/// Flattened text of a `rich_message` payload, empty when there is none.
///
/// `skip_code` masks code, pre, and linked-label spans with a placeholder;
/// `urls` inlines a hidden link URL after its anchor and defaults to
/// `!skip_code`.
pub fn rich_message_text(message: &Value, skip_code: bool, urls: Option<bool>) -> String {
    let mut rich = object_field(message, "rich_message");
    if rich.is_none() {
        if let Some(Value::Object(kwargs)) = object_field(message, "api_kwargs") {
            rich = kwargs.get("rich_message").filter(|value| !value.is_null());
        }
    }
    if !matches!(rich, Some(Value::Object(_))) {
        return String::new();
    }
    let blocks = rich.and_then(|value| value.get("blocks"));
    let inline_urls = urls.unwrap_or(!skip_code);
    rich_lines(blocks, "", 0, skip_code, inline_urls)
        .join("\n")
        .trim()
        .to_owned()
}

/// Plain text of a rich inline value: a string, a list of runs, or a span whose
/// content sits in `text` or `children`, falling back to a link URL, a math
/// expression, or a custom emoji's alternative text.
fn rich_inline(value: Option<&Value>, depth: usize, skip_code: bool, urls: bool) -> String {
    let Some(value) = value else {
        return String::new();
    };
    if depth > MAX_RICH_DEPTH {
        return String::new();
    }
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| rich_inline(Some(part), depth + 1, skip_code, urls))
            .collect(),
        Value::Object(_) => {
            if skip_code
                && object_field(value, "type")
                    .and_then(Value::as_str)
                    .is_some_and(masked_type)
            {
                return CODE_PLACEHOLDER.to_owned();
            }
            for key in ["text", "children"] {
                if let Some(child) = object_field(value, key) {
                    let text = rich_inline(Some(child), depth + 1, skip_code, urls);
                    let url = if urls {
                        object_field(value, "url")
                            .and_then(Value::as_str)
                            .filter(|url| !url.is_empty())
                    } else {
                        None
                    };
                    return match url {
                        Some(url) if url != text => format!("{text} ({url})"),
                        _ => text,
                    };
                }
            }
            ["url", "expression", "alternative_text"]
                .iter()
                .filter_map(|key| object_field(value, key))
                .find(|value| is_truthy(value))
                .map_or_else(String::new, py_str)
        }
        _ => String::new(),
    }
}

/// One line per paragraph-like block and per table row; a list item's label
/// prefixes its first line.
fn rich_lines(
    blocks: Option<&Value>,
    prefix: &str,
    depth: usize,
    skip_code: bool,
    urls: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    if depth > MAX_RICH_DEPTH {
        return lines;
    }
    let Some(Value::Array(blocks)) = blocks else {
        return lines;
    };
    let mut prefix = prefix.to_owned();
    for block in blocks {
        if !matches!(block, Value::Object(_)) {
            continue;
        }
        if skip_code
            && object_field(block, "type")
                .and_then(Value::as_str)
                .is_some_and(masked_type)
        {
            lines.push(format!("{prefix}{CODE_PLACEHOLDER}"));
            prefix.clear();
            continue;
        }
        for key in ["text", "summary", "expression"] {
            if let Some(child) = block.get(key) {
                lines.push(format!(
                    "{}{}",
                    prefix,
                    rich_inline(Some(child), 0, skip_code, urls)
                ));
                prefix.clear();
            }
        }
        if let Some(Value::Array(cells)) = block.get("cells") {
            for row in cells {
                if let Value::Array(row) = row {
                    let parts: Vec<String> = row
                        .iter()
                        .filter(|cell| matches!(cell, Value::Object(_)))
                        .map(|cell| rich_inline(object_field(cell, "text"), 0, skip_code, urls))
                        .collect();
                    lines.push(parts.join(" | "));
                }
            }
        }
        if let Some(Value::Array(items)) = block.get("items") {
            for item in items {
                if !matches!(item, Value::Object(_)) {
                    continue;
                }
                let label = object_field(item, "label")
                    .filter(|value| is_truthy(value))
                    .map_or_else(|| "-".to_owned(), py_str);
                let nested = match object_field(item, "blocks") {
                    Some(value) if is_truthy(value) => Cow::Borrowed(value),
                    _ => Cow::Owned(json!([item])),
                };
                lines.extend(rich_lines(
                    Some(nested.as_ref()),
                    &format!("{label} "),
                    depth + 1,
                    skip_code,
                    urls,
                ));
            }
        }
        if let Some(nested) = object_field(block, "blocks").filter(|value| is_truthy(value)) {
            lines.extend(rich_lines(
                Some(nested),
                &prefix,
                depth + 1,
                skip_code,
                urls,
            ));
        }
    }
    lines
}

/// Every `(text, entities)` pair the wake-word and group-reply rules read.
///
/// For a text-less, caption-less message the rich blocks are flattened with
/// code and linked labels masked and hidden URLs left out, and the mention and
/// command entities Telegram would have sent for that plain text are
/// synthesized.
pub fn addressing_sources(message: &Value) -> Vec<AddressingSource> {
    let text = message_text(message, "text");
    let caption = message_text(message, "caption");
    let mut sources = vec![
        AddressingSource {
            text: text.clone(),
            entities: entities(message, "entities").to_vec(),
        },
        AddressingSource {
            text: caption.clone(),
            entities: entities(message, "caption_entities").to_vec(),
        },
    ];
    if text.is_empty() && caption.is_empty() {
        let rich = rich_message_text(message, true, None);
        sources.push(AddressingSource {
            text: rich.clone(),
            entities: rich_addressing_entities(&rich),
        });
    }
    sources
}

/// Text the wake-word patterns and group `?`/`/` reply rules read: text,
/// caption, else rich blocks with code kept and hidden link URLs left out.
pub fn addressing_text(message: &Value) -> String {
    for key in ["text", "caption"] {
        if let Some(text) = truthy_string(object_field(message, key)) {
            return text.to_owned();
        }
    }
    rich_message_text(message, false, Some(false))
}

/// A PTB-style `rich_message` filter: claims a rich-only message, but leaves a
/// media message with rich content to the media handler.
pub fn rich_message_filter(message: &Value) -> bool {
    let no_text = object_field(message, "text")
        .and_then(Value::as_str)
        .map_or(true, str::is_empty);
    let no_attachment =
        object_field(message, "effective_attachment").map_or(true, |value| !is_truthy(value));
    no_text && no_attachment && !rich_message_text(message, false, None).is_empty()
}

/// UTF-16 code-unit length of `text`, the unit Telegram uses in entity offsets.
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Byte index in `text` for a UTF-16 offset, or `None` if it splits a pair.
pub fn utf16_byte_index(text: &str, utf16_offset: usize) -> Option<usize> {
    let mut units = 0;
    let mut bytes = 0;
    for character in text.chars() {
        if units == utf16_offset {
            return Some(bytes);
        }
        let width = character.len_utf16();
        if units + width > utf16_offset {
            return None;
        }
        units += width;
        bytes += character.len_utf8();
    }
    (units == utf16_offset).then_some(bytes)
}

/// Message text (or caption) with every hidden `text_link` URL inlined after
/// its anchor. Malformed entities are skipped; an anchor that already reads as
/// its URL, or text already carrying the inline form, is left untouched.
pub fn expand_link_entities(message: &Value) -> String {
    if let Some(text) = truthy_string(object_field(message, "text")) {
        return expand_links(text, entities(message, "entities"));
    }
    let caption = truthy_string(object_field(message, "caption")).unwrap_or("");
    if caption.is_empty() {
        return rich_message_text(message, false, None);
    }
    expand_links(caption, entities(message, "caption_entities"))
}

/// A native partial quote with the replied-to message's hidden links inlined,
/// led by the delivery header when the reply is a wrapped cron delivery.
pub fn expand_quote_link_entities(quote: &Value, replied: &Value) -> String {
    let text = expand_quote_links(quote, replied);
    let source = replied_source(replied);
    if !text.is_empty()
        && source.starts_with(CRON_DELIVERY_PREFIX)
        && !text.starts_with(CRON_DELIVERY_PREFIX)
    {
        let first_line = source.split(['\n', '\r']).next().unwrap_or("");
        return format!("{first_line}\n…\n{text}");
    }
    text
}

fn expand_links(text: &str, entities: &[Value]) -> String {
    let total = utf16_len(text);
    let mut links = Vec::new();
    for entity in entities {
        if entity_type(entity) != "text_link" {
            continue;
        }
        let url = object_field(entity, "url")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if url.is_empty() {
            continue;
        }
        let Some(offset) = parse_i64(object_field(entity, "offset")) else {
            continue;
        };
        let length = parse_i64(object_field(entity, "length")).unwrap_or(0);
        if offset < 0
            || length <= 0
            || offset
                .checked_add(length)
                .is_none_or(|end| end > total as i64)
        {
            continue;
        }
        let Some(start) = utf16_byte_index(text, offset as usize) else {
            continue;
        };
        let Some(end) = utf16_byte_index(text, (offset + length) as usize) else {
            continue;
        };
        if end <= start || text[start..end].trim() == url {
            continue;
        }
        links.push((start, end, url.to_owned()));
    }
    links.sort_by(|left, right| right.cmp(left));
    let mut expanded = text.to_owned();
    for (_start, end, url) in links {
        let inline = format!(" ({url})");
        if expanded[end..].starts_with(&inline) {
            continue;
        }
        expanded.insert_str(end, &inline);
    }
    expanded
}

fn expand_quote_links(quote: &Value, replied: &Value) -> String {
    let Some(text) = truthy_string(object_field(quote, "text")) else {
        return String::new();
    };
    let source = replied_source(replied);
    let Some(position) = parse_i64(object_field(quote, "position")) else {
        return text.to_owned();
    };
    if !(0..=utf16_len(source) as i64).contains(&position) {
        return text.to_owned();
    }
    let Some(start) = utf16_byte_index(source, position as usize) else {
        return text.to_owned();
    };
    let entities = if truthy_string(object_field(replied, "text")).is_some() {
        entities(replied, "entities")
    } else {
        entities(replied, "caption_entities")
    };
    if entities.is_empty() {
        return text.to_owned();
    }
    let end = start + text.len();
    if end > source.len() || &source[start..end] != text {
        return text.to_owned();
    }
    let quote_end = position as usize + utf16_len(text);
    let shifted: Vec<Value> = entities
        .iter()
        .filter_map(|entity| {
            let offset = parse_i64(object_field(entity, "offset"))?;
            let length = parse_i64(object_field(entity, "length")).unwrap_or(0);
            if position <= offset && offset.saturating_add(length) <= quote_end as i64 {
                Some(json!({
                    "type": object_field(entity, "type")
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new())),
                    "offset": offset - position,
                    "length": length,
                    "url": object_field(entity, "url").cloned().unwrap_or(Value::Null),
                }))
            } else {
                None
            }
        })
        .collect();
    expand_links(text, &shifted)
}

/// The mention and bot-command entities Telegram would send for flattened
/// rich text, with UTF-16 offsets and lengths.
fn rich_addressing_entities(text: &str) -> Vec<Value> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    for start in 0..chars.len() {
        if chars[start] != '/' || (start > 0 && !chars[start - 1].is_whitespace()) {
            continue;
        }
        let mut end = start + 1;
        while end < chars.len() && is_entity_char(chars[end]) && end - start - 1 < 64 {
            end += 1;
        }
        if end == start + 1 || (end < chars.len() && is_entity_char(chars[end])) {
            continue;
        }
        let mut matched = end;
        if end < chars.len() && chars[end] == '@' {
            let mut bot = end + 1;
            while bot < chars.len() && is_entity_char(chars[bot]) && bot - end < 32 {
                bot += 1;
            }
            if bot - end - 1 < 2
                || (bot < chars.len()
                    && (is_entity_char(chars[bot])
                        || matches!(chars[bot], '@' | '/' | '\\')))
            {
                continue;
            }
            matched = bot;
        } else if end < chars.len() && matches!(chars[end], '@' | '/' | '\\') {
            continue;
        }
        found.push(entity_value("bot_command", &chars, start, matched));
    }
    for start in 0..chars.len() {
        if chars[start] != '@'
            || (start > 0
                && matches!(
                    chars[start - 1],
                    character if character.is_ascii_alphanumeric()
                        || matches!(character, '_' | '`' | '/')
                ))
        {
            continue;
        }
        let mut end = start + 1;
        while end < chars.len() && is_entity_char(chars[end]) && end - start - 1 < 31 {
            end += 1;
        }
        if end - start - 1 < 2 || (end < chars.len() && is_word_char(chars[end])) {
            continue;
        }
        found.push(entity_value("mention", &chars, start, end));
    }
    found.sort_by_key(|entity| {
        entity
            .get("offset")
            .and_then(Value::as_u64)
            .unwrap_or_default()
    });
    found
}

fn entity_value(kind: &str, chars: &[char], start: usize, end: usize) -> Value {
    json!({
        "type": kind,
        "offset": chars[..start].iter().map(|c| c.len_utf16()).sum::<usize>(),
        "length": chars[start..end].iter().map(|c| c.len_utf16()).sum::<usize>(),
    })
}

fn is_entity_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn masked_type(kind: &str) -> bool {
    ADDRESSING_MASK_TYPES.contains(&kind)
}

fn object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .as_object()
        .and_then(|fields| fields.get(key))
        .filter(|value| !value.is_null())
}

fn truthy_string(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn message_text(message: &Value, key: &str) -> String {
    truthy_string(object_field(message, key))
        .unwrap_or("")
        .to_owned()
}

fn entities<'a>(message: &'a Value, key: &str) -> &'a [Value] {
    match object_field(message, key) {
        Some(Value::Array(values)) => values.as_slice(),
        _ => &[],
    }
}

fn replied_source(replied: &Value) -> &str {
    truthy_string(object_field(replied, "text"))
        .or_else(|| truthy_string(object_field(replied, "caption")))
        .unwrap_or("")
}

fn entity_type(entity: &Value) -> String {
    let kind = object_field(entity, "type").map_or_else(String::new, py_str);
    kind.rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
}

fn parse_i64(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map_or(true, |number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(values) => !values.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(flag) => {
            if *flag {
                "True".to_owned()
            } else {
                "False".to_owned()
            }
        }
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).unwrap_or_default(),
    }
}
