//! PARITY: `plugins/platforms/telegram/telegram_clarify_multi.py` @ `a6d60ed` (129 LOC).
//!
//! Multi-select clarify on Telegram: one toggle button per choice plus Other
//! and Send, a toggle only flips the checkmark, and Send resolves with a JSON
//! array of the checked labels. The upstream module's async adapter calls are
//! seams here: this module owns the decisions and their exact payloads, while
//! the caller performs the Bot API edit, callback answer and pending-entry
//! resolution. No Python, sockets or environment are read.
//!
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::collections::BTreeSet;

pub const OTHER_LABEL: &str = "✏️ Other (type answer)";
pub const SEND_LABEL: &str = "✅ Send";
pub const MULTI_HINT: &str = "Select one or more, then tap Send.";
pub const TOAST_INVALID_CHOICE: &str = "Invalid choice.";
pub const TOAST_SELECT_ONE: &str = "Select at least one option first.";
pub const TOAST_TOGGLE_FAILED: &str = "Couldn't update the selection — tap again.";

/// A keyboard button: visible text and the callback data Telegram echoes back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardButton {
    pub text: String,
    pub callback_data: String,
}

/// The rows Telegram shows as an inline keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InlineKeyboardMarkup {
    pub rows: Vec<Vec<KeyboardButton>>,
}

/// The observable half of a pending clarify entry: choices and multi-select flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClarifyEntry {
    pub choices: Vec<String>,
    pub multi_select: bool,
}

/// Upstream `pending_multi_entry`: only a multi-select with choices qualifies.
pub fn pending_multi_entry(entry: Option<&ClarifyEntry>) -> Option<&ClarifyEntry> {
    entry.filter(|e| e.multi_select && !e.choices.is_empty())
}

fn button(text: String, callback_data: String) -> KeyboardButton {
    KeyboardButton {
        text,
        callback_data,
    }
}

/// Upstream `multi_keyboard`: a toggle row per choice, then Other and Send.
pub fn multi_keyboard(
    clarify_id: &str,
    count: usize,
    selected: &BTreeSet<usize>,
) -> InlineKeyboardMarkup {
    let mut rows = Vec::with_capacity(count + 2);
    for idx in 0..count {
        let mark = if selected.contains(&idx) {
            '☑'
        } else {
            '☐'
        };
        rows.push(vec![button(
            format!("{mark} {}", idx + 1),
            format!("cl:{clarify_id}:t{idx}"),
        )]);
    }
    rows.push(vec![button(
        OTHER_LABEL.to_string(),
        format!("cl:{clarify_id}:other"),
    )]);
    rows.push(vec![button(
        SEND_LABEL.to_string(),
        format!("cl:{clarify_id}:go"),
    )]);
    InlineKeyboardMarkup { rows }
}

/// `html.escape(text)` with quotes, matching the rich-prompt renderer.
pub fn escape_html(text: &str) -> String {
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

/// Upstream `multi_prompt_extras`: hint HTML and an empty-selection keyboard,
/// or `None` when the entry is not a multi-select.
pub fn multi_prompt_extras(
    clarify_id: &str,
    count: usize,
    entry: Option<&ClarifyEntry>,
) -> Option<(String, InlineKeyboardMarkup)> {
    pending_multi_entry(entry)?;
    Some((
        format!("\n\n<i>{}</i>", escape_html(MULTI_HINT)),
        multi_keyboard(clarify_id, count, &BTreeSet::new()),
    ))
}

/// A callback token this module owns. `other` and legacy numeric taps belong
/// to other handlers, so they do not appear here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiToken {
    Toggle(usize),
    Send,
}

/// Upstream `is_toggle` / `token != "go"` gate.
pub fn parse_multi_token(token: &str) -> Option<MultiToken> {
    if let Some(digits) = token.strip_prefix('t') {
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            return digits.parse::<usize>().ok().map(MultiToken::Toggle);
        }
    }
    (token == "go").then_some(MultiToken::Send)
}

/// What the caller must do after a callback tap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiAction {
    /// Token not owned by this module; leave it to another handler.
    None,
    /// Card and selection state must be retired: the entry is gone or changed.
    Expire,
    /// Answer the callback with this toast and change nothing else.
    Toast(String),
    /// The card now shows these ticks; answer with the selection-count toast.
    Toggle {
        markup: InlineKeyboardMarkup,
        toast: String,
    },
    /// Resolve the entry with the JSON array and replace the prompt body.
    Resolve {
        resolved_text: String,
        shown: String,
    },
}

pub fn selected_count_toast(count: usize) -> String {
    format!("Selected: {count}")
}

/// The markup showing `idx` flipped, before any edit is attempted. Upstream
/// only mutates `selected` once Telegram may show the new ticks.
pub fn toggle_markup(
    clarify_id: &str,
    entry: &ClarifyEntry,
    selected: &BTreeSet<usize>,
    idx: usize,
) -> Option<InlineKeyboardMarkup> {
    if idx >= entry.choices.len() {
        return None;
    }
    let mut next = selected.clone();
    if !next.remove(&idx) {
        next.insert(idx);
    }
    Some(multi_keyboard(clarify_id, entry.choices.len(), &next))
}

/// Why a keyboard edit failed, reduced to the classifier's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleErrorKind {
    Refused,
    Flood,
    Unsent,
    ServerError,
    Lost,
    Local,
}

impl ToggleErrorKind {
    /// `MAY_HAVE_DELIVERED` from `telegram_send_errors.py`.
    pub fn may_have_delivered(self) -> bool {
        matches!(self, ToggleErrorKind::Lost | ToggleErrorKind::ServerError)
    }
}

/// The outcome of the caller's `edit_message_reply_markup` attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleEdit {
    Applied,
    /// Telegram answered "message is not modified": the card already shows it.
    NotModified,
    Failed(ToggleErrorKind),
}

/// Upstream `_toggle` after the edit returns: retire on a reset/timeout that
/// replaced the entry, refuse a pick Telegram could not show, otherwise adopt
/// the flip and report the new count.
pub fn finish_toggle(
    clarify_id: &str,
    entry: &ClarifyEntry,
    selected: &mut BTreeSet<usize>,
    idx: usize,
    edit: ToggleEdit,
    pending_unchanged: bool,
) -> MultiAction {
    if !pending_unchanged {
        selected.clear();
        return MultiAction::Expire;
    }
    let adopt = match edit {
        ToggleEdit::Applied | ToggleEdit::NotModified => true,
        ToggleEdit::Failed(kind) => kind.may_have_delivered(),
    };
    if !adopt {
        return MultiAction::Toast(TOAST_TOGGLE_FAILED.to_string());
    }
    if !selected.remove(&idx) {
        selected.insert(idx);
    }
    MultiAction::Toggle {
        markup: multi_keyboard(clarify_id, entry.choices.len(), selected),
        toast: selected_count_toast(selected.len()),
    }
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < '\u{20}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `json.dumps(labels, ensure_ascii=False)`: non-ASCII stays literal.
pub fn json_array(labels: &[String]) -> String {
    let body = labels
        .iter()
        .map(|s| json_string(s))
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{body}]")
}

/// Upstream `handle_multi_token` without the async adapter calls.
pub fn handle_multi_token(
    token: &str,
    entry: Option<&ClarifyEntry>,
    selected: &mut BTreeSet<usize>,
) -> MultiAction {
    let Some(MultiTokenRequest { clarify_id, kind }) = parse_callback_token(token) else {
        return MultiAction::None;
    };
    let Some(entry) = pending_multi_entry(entry) else {
        selected.clear();
        return MultiAction::Expire;
    };
    match kind {
        MultiToken::Toggle(idx) => {
            if idx >= entry.choices.len() {
                return MultiAction::Toast(TOAST_INVALID_CHOICE.to_string());
            }
            if !selected.remove(&idx) {
                selected.insert(idx);
            }
            MultiAction::Toggle {
                markup: multi_keyboard(clarify_id, entry.choices.len(), selected),
                toast: selected_count_toast(selected.len()),
            }
        }
        MultiToken::Send => send_resolution(clarify_id, entry, selected),
    }
}

struct MultiTokenRequest<'a> {
    clarify_id: &'a str,
    kind: MultiToken,
}

/// Parse `cl:<id>:<token>`, the callback shape the keyboard emits.
fn parse_callback_token(data: &str) -> Option<MultiTokenRequest<'_>> {
    let rest = data.strip_prefix("cl:")?;
    let split = rest.rfind(':')?;
    let kind = parse_multi_token(&rest[split + 1..])?;
    Some(MultiTokenRequest {
        clarify_id: &rest[..split],
        kind,
    })
}

/// The Send branch: one JSON-array answer per checked label, or a toast that
/// leaves the prompt armed. Caller clears both state maps on `Resolve`.
pub fn send_resolution(
    clarify_id: &str,
    entry: &ClarifyEntry,
    selected: &BTreeSet<usize>,
) -> MultiAction {
    let labels: Vec<String> = selected
        .iter()
        .filter(|&&idx| idx < entry.choices.len())
        .map(|&idx| entry.choices[idx].trim().to_string())
        .collect();
    if labels.is_empty() {
        return MultiAction::Toast(TOAST_SELECT_ONE.to_string());
    }
    let _ = clarify_id; // the caller resolves by id; no payload depends on it
    MultiAction::Resolve {
        resolved_text: json_array(&labels),
        shown: labels.join(", "),
    }
}

/// The two observable outputs of `resolve_clarify_choice` after the gateway
/// resolution: the callback toast and the HTML prompt body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveAction {
    /// Entry was evicted between ask and tap: show the expired notice instead.
    Expire,
    Done {
        toast: String,
        body: String,
    },
}

pub fn resolve_clarify_result(
    resolved: bool,
    message_text: &str,
    user_display: &str,
    shown: &str,
) -> ResolveAction {
    if !resolved {
        return ResolveAction::Expire;
    }
    let shortened: String = shown.chars().take(60).collect();
    ResolveAction::Done {
        toast: format!("✓ {shortened}"),
        body: format!(
            "❓ {}\n\n<b>{}:</b> {}",
            escape_html(message_text),
            escape_html(user_display),
            escape_html(shown)
        ),
    }
}
