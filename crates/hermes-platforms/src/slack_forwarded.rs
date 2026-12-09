//! Port of `plugins/platforms/slack/adapter_forwarded.py` (pinned `a6d60ed`):
//! Slack forwarded (`is_share`) and linked (`is_msg_unfurl`) messages as text.
//!
//! A pasted permalink unfurl of somebody else's message is the only copy the bot gets when it
//! cannot read the source conversation; an unfurl of one of the bot's own user ids stays skipped.
//! All forwards in one post share one body budget. The elision marker comes from the same template
//! as `agent.compression_marker.elide`; byte counts are character counts, like Python `len`.
//!
//! Divergence: Python accepts any callable and any collection; here `render_blocks` is a function
//! over JSON blocks and own ids are a `HashSet<String>`. Non-string scalar names use Python-like
//! stringification (`True` for a true bool), but real Slack payloads carry strings.

use std::collections::HashSet;

use serde_json::{Map, Value};

/// Upstream `SLACK_FORWARDS_MAX_CHARS`: one budget for every forward in a message.
pub const SLACK_FORWARDS_MAX_CHARS: usize = 8000;
/// Widest marker (`999,999,999,999` on both counts) used to floor the body budget.
pub const ELISION_MARKER_MAX_LEN: usize = 115;

const DEDUPE_MIN_CHARS: usize = 20;
const FILE_URL_KEYS: [&str; 2] = ["url_private_download", "url_private"];
const QUOTED_NOTE: &str = "(content quoted in the message above)";

/// Python truthiness for a JSON value; a missing key and `null` are both false.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// `str(value or "")` for the fields upstream stringifies before rendering.
fn str_or_empty(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(items)) if items.is_empty() => String::new(),
        Some(Value::Object(map)) if map.is_empty() => String::new(),
        Some(other) => other.to_string(),
    }
}

/// First truthy key, stringified. Upstream chains these with `or`.
fn first_text(att: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| {
            let value = att.get(*key);
            truthy(value).then(|| str_or_empty(value))
        })
        .unwrap_or_default()
}

/// `re.sub(r"[\r\n\[\]]+", " ", s).strip()` for user-controlled names and links.
fn inline(value: Option<&Value>) -> String {
    sanitize(&str_or_empty(value))
}

fn sanitize(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut space = false;
    for ch in raw.chars() {
        if matches!(ch, '\r' | '\n' | '[' | ']') {
            space = true;
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(ch);
        }
    }
    if space {
        out.push(' ');
    }
    out.trim().to_string()
}

fn grouped_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn elision_marker(omitted: usize, total: usize) -> String {
    format!(
        "⟪HERMES-CONTEXT-COMPRESSION: {} of {} chars omitted here by Hermes's context compressor.⟫",
        grouped_count(omitted),
        grouped_count(total)
    )
}

fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// `agent.compression_marker.elide`: head plus a marker with accurate counts, never over `limit`.
pub fn elide(text: &str, limit: usize) -> String {
    let total = char_len(text);
    if total <= limit {
        return text.to_owned();
    }
    let marker = elision_marker(total, total);
    let marker_len = char_len(&marker);
    if limit < marker_len {
        return marker;
    }
    let kept: String = text.chars().take(limit - marker_len).collect();
    let kept = kept.trim_end();
    let omitted = total - char_len(kept);
    format!("{kept}{}", elision_marker(omitted, total))
}

/// Compact text marker for one Slack file; a hostile filename cannot fake context structure.
pub fn slack_file_marker(file: &Value) -> String {
    let name = sanitize(&first_text(file, &["name", "title", "id"]));
    let name = if name.is_empty() {
        "file".to_string()
    } else {
        name
    };
    let mimetype = str_or_empty(file.get("mimetype"));
    for kind in ["image", "video", "audio"] {
        if mimetype.starts_with(&format!("{kind}/")) {
            return format!("[{kind}: {name}]");
        }
    }
    if mimetype.is_empty() {
        format!("[file: {name}]")
    } else {
        format!("[file: {name} ({mimetype})]")
    }
}

/// Slack marks a forward with `is_share`; a bare unfurl is not one.
pub fn is_forward(att: &Value) -> bool {
    att.is_object() && truthy(att.get("is_share"))
}

/// Every bot user id this adapter posts as, across separately installed workspaces.
pub fn own_bot_ids(primary: Option<&str>, per_team: &Map<String, Value>) -> HashSet<String> {
    let mut ids = HashSet::new();
    if let Some(id) = primary {
        if !id.is_empty() {
            ids.insert(id.to_string());
        }
    }
    for value in per_team.values() {
        let id = str_or_empty(Some(value));
        if !id.is_empty() {
            ids.insert(id);
        }
    }
    ids
}

/// Someone else's message sent by pasting its permalink; our own unfurls stay skipped.
pub fn is_linked_message(att: &Value, own_ids: &HashSet<String>) -> bool {
    if !att.is_object() || truthy(att.get("is_share")) || !truthy(att.get("is_msg_unfurl")) {
        return false;
    }
    let author = str_or_empty(att.get("author_id"));
    !author.is_empty() && !own_ids.contains(&author)
}

/// A forward or a linked message: content the user is pointing the agent at.
pub fn is_shared_message(att: &Value, own_ids: &HashSet<String>) -> bool {
    is_forward(att) || is_linked_message(att, own_ids)
}

fn file_id(file: &Value) -> Option<String> {
    let id = file.get("id");
    truthy(id).then(|| str_or_empty(id))
}

/// Event files plus the files of forwarded messages, deduped by id; first copy wins.
pub fn files_with_forwarded(files: Option<&[Value]>, attachments: Option<&[Value]>) -> Vec<Value> {
    let mut merged: Vec<Value> = files
        .unwrap_or(&[])
        .iter()
        .filter(|file| file.is_object())
        .cloned()
        .collect();
    let mut seen: HashSet<String> = merged.iter().filter_map(file_id).collect();

    for att in attachments.unwrap_or(&[]) {
        if !is_forward(att) {
            continue;
        }
        let Some(list) = att.get("files").and_then(Value::as_array) else {
            continue;
        };
        for file in list {
            if !file.is_object() {
                continue;
            }
            match file_id(file) {
                Some(id) if seen.contains(&id) => continue,
                Some(id) => {
                    seen.insert(id);
                }
                None => {}
            }
            merged.push(file.clone());
        }
    }
    merged
}

fn forward_blocks(att: &Value) -> Vec<&Value> {
    let mut blocks: Vec<&Value> = Vec::new();
    if let Some(entries) = att.get("message_blocks").and_then(Value::as_array) {
        for entry in entries {
            if let Some(message) = entry.get("message") {
                if let Some(list) = message.get("blocks").and_then(Value::as_array) {
                    blocks.extend(list.iter().filter(|block| block.is_object()));
                }
            }
        }
    }
    if blocks.is_empty() {
        if let Some(list) = att.get("blocks").and_then(Value::as_array) {
            blocks.extend(list.iter().filter(|block| block.is_object()));
        }
    }
    blocks
}

fn block_text<F: Fn(&[Value]) -> String + ?Sized>(block: &Value, render_blocks: &F) -> String {
    let kind = str_or_empty(block.get("type"));
    if !matches!(kind.as_str(), "section" | "header" | "context") {
        return render_blocks(std::slice::from_ref(block))
            .trim()
            .to_string();
    }
    let mut items: Vec<&Value> = Vec::new();
    if let Some(text) = block.get("text") {
        items.push(text);
    }
    if let Some(fields) = block.get("fields").and_then(Value::as_array) {
        items.extend(fields);
    }
    if let Some(elements) = block.get("elements").and_then(Value::as_array) {
        items.extend(elements);
    }
    let mut lines = Vec::new();
    for item in items {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
    }
    lines.join("\n")
}

fn decode_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The original's blocks in order, else its `text`, else Slack's `fallback`.
pub fn forward_body<F: Fn(&[Value]) -> String + ?Sized>(att: &Value, render_blocks: &F) -> String {
    let body = forward_blocks(att)
        .iter()
        .map(|block| block_text(block, render_blocks))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if !body.is_empty() {
        return body;
    }
    let text = decode_entities(&str_or_empty(att.get("text")));
    let text = text.trim();
    if !text.is_empty() {
        return text.to_string();
    }
    str_or_empty(att.get("fallback")).trim().to_string()
}

fn file_line(att: &Value) -> String {
    let Some(files) = att.get("files").and_then(Value::as_array) else {
        return String::new();
    };
    let markers: Vec<String> = files
        .iter()
        .filter(|file| file.is_object())
        .map(|file| {
            let mut marker = slack_file_marker(file);
            let downloadable = FILE_URL_KEYS.iter().any(|key| truthy(file.get(*key)))
                || str_or_empty(file.get("file_access")) == "check_file_info";
            if !downloadable {
                marker.push_str(" (not downloadable)");
            }
            marker
        })
        .collect();
    if markers.is_empty() {
        String::new()
    } else {
        format!("Files: {}", markers.join(" "))
    }
}

/// One forward as the agent reads it. `body` is supplied by the shared-budget caller.
pub fn forward_section<F: Fn(&[Value]) -> String + ?Sized>(
    att: &Value,
    render_blocks: &F,
    limit: usize,
    body: Option<&str>,
) -> String {
    let who = sanitize(&first_text(
        att,
        &["author_name", "author_subname", "author_id"],
    ));
    let where_ = if truthy(att.get("channel_name")) {
        format!(" in #{}", inline(att.get("channel_name")))
    } else {
        String::new()
    };
    let kind = if is_forward(att) {
        "Forwarded"
    } else {
        "Linked"
    };
    let from = if who.is_empty() {
        String::new()
    } else {
        format!(" from {who}")
    };
    let header = format!("{kind} Slack message{from}{where_}");
    let link = inline(att.get("from_url"));
    let body = match body {
        Some(body) => body.to_string(),
        None => forward_body(att, render_blocks),
    };
    let files = file_line(att);

    if body.is_empty() && files.is_empty() {
        let suffix = if link.is_empty() {
            String::new()
        } else {
            format!(": {link}")
        };
        return format!("[{header} is present but its content is not available{suffix}]");
    }

    let mut lines = vec![format!("[{header}]")];
    if !link.is_empty() {
        lines.push(format!("Link: {link}"));
    }
    let elided = elide(&body, limit.max(ELISION_MARKER_MAX_LEN));
    if !elided.is_empty() {
        lines.push(elided);
    }
    if !files.is_empty() {
        lines.push(files);
    }
    lines.push("[End of forwarded message]".to_string());
    lines.join("\n")
}

fn message_refs(att: &Value) -> HashSet<String> {
    let mut refs = HashSet::new();
    let url = str_or_empty(att.get("from_url"));
    let base = url.split_once('?').map_or(url.as_str(), |(head, _)| head);
    if !base.is_empty() {
        refs.insert(base.to_string());
    }
    if truthy(att.get("channel_id")) && truthy(att.get("ts")) {
        refs.insert(format!(
            "{}/{}",
            str_or_empty(att.get("channel_id")),
            str_or_empty(att.get("ts"))
        ));
    }
    refs
}

fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every forward and linked message, rendered under one body budget, in source order.
pub fn shared_message_sections<F: Fn(&[Value]) -> String + ?Sized>(
    attachments: &[Value],
    render_blocks: &F,
    own_ids: &HashSet<String>,
    seen_text: &str,
) -> Vec<String> {
    let mut atts: Vec<&Value> = attachments.iter().filter(|att| is_forward(att)).collect();
    atts.extend(
        attachments
            .iter()
            .filter(|att| is_linked_message(att, own_ids)),
    );

    let mut budget = SLACK_FORWARDS_MAX_CHARS;
    let flat_seen = normalize_whitespace(seen_text);
    let mut seen_refs: HashSet<String> = HashSet::new();
    let mut sections = Vec::new();

    for att in atts {
        if is_forward(att) {
            seen_refs.extend(message_refs(att));
        } else if !message_refs(att).is_disjoint(&seen_refs) {
            continue;
        }
        let mut body = forward_body(att, render_blocks);
        let flat_body = normalize_whitespace(&body);
        if char_len(&body) >= DEDUPE_MIN_CHARS && flat_seen.contains(flat_body.as_str()) {
            body = QUOTED_NOTE.to_string();
        }
        let body_len = char_len(&body);
        sections.push(forward_section(att, render_blocks, budget, Some(&body)));
        budget = budget.saturating_sub(body_len);
    }
    sections
}

/// Append every forward and linked message to the user's own words.
pub fn append_forwards<F: Fn(&[Value]) -> String + ?Sized>(
    text: &str,
    attachments: &[Value],
    render_blocks: &F,
    own_ids: &HashSet<String>,
) -> String {
    let sections = shared_message_sections(attachments, render_blocks, own_ids, text);
    if sections.is_empty() {
        return text.to_string();
    }
    format!("{}\n\n{}", text.trim(), sections.join("\n\n"))
        .trim()
        .to_string()
}
