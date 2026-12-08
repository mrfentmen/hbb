//! Resolved-prompt edits that keep the request visible.
//!
//! PARITY: `plugins.platforms.telegram.telegram_resolved_prompt.py` @ a6d60ed.
//!
//! Replacing an approval or slash-confirm prompt with only the decision erases
//! what was approved in a shared chat. This module keeps the prompt's own HTML
//! rendering, drops the now-moot deadline line, and appends the decision. A
//! rejected HTML edit falls back to a decision-only MarkdownV2 edit that still
//! clears the buttons; a network failure leaves the prompt alone because the
//! first edit may have landed.
//!
//! Divergences: upstream's async `query.message.text_html` and adapter methods
//! become a caller-supplied `Option<&str>` plus a [`MessageRef`] and the
//! [`PromptEditor`] seam (implemented by the real [`TelegramAdapter`]). The
//! full upstream `to_markdown_v2` conversion is a separate row; decisions are
//! plain text, so the fallback escapes MarkdownV2 reserved characters only.

use crate::adapter::{MessageRef, PlatformError};
use crate::telegram::TelegramAdapter;

/// Observable outcome of one resolved-prompt edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedPromptOutcome {
    /// Prompt body kept; decision appended in HTML; buttons cleared.
    PromptKept,
    /// Body missing or HTML edit rejected; decision-only edit attempted.
    DecisionOnly,
    /// Network failure; no fallback, because the first edit may have landed.
    NetworkKept,
}

/// The two edit operations the resolved-prompt path needs.
pub trait PromptEditor {
    /// HTML edit with the keyboard removed.
    fn edit_html(&self, target: &MessageRef, text: &str) -> Result<(), PlatformError>;
    /// Decision-only MarkdownV2 edit with the keyboard removed; failures are
    /// non-fatal upstream and stay non-fatal here.
    fn edit_markdown_quiet(&self, target: &MessageRef, text: &str);
}

impl PromptEditor for TelegramAdapter {
    fn edit_html(&self, target: &MessageRef, text: &str) -> Result<(), PlatformError> {
        self.edit_text(target, text, "HTML")
    }

    fn edit_markdown_quiet(&self, target: &MessageRef, text: &str) {
        let _ = self.edit_text(target, text, "MarkdownV2");
    }
}

/// `html.escape` with `quote=True`: the escaping `text_html` itself uses.
pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// Escape MarkdownV2 reserved characters in plain-text decisions.
pub fn escape_markdown_v2(text: &str) -> String {
    const SPECIAL: &str = "\\_*[]()~`>#+-=|{}.!";
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if SPECIAL.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Append *decision* to the prompt and drop its buttons. When the prompt has
/// no readable body, or the HTML edit is rejected, the adapter's decision-only
/// edit runs instead. Errors other than BadRequest (HTTP 400/409/422) and
/// network failures propagate, as they do upstream.
pub fn edit_keeping_prompt(
    editor: &impl PromptEditor,
    target: &MessageRef,
    message_html: Option<&str>,
    deadline_line: &str,
    decision: &str,
) -> Result<ResolvedPromptOutcome, PlatformError> {
    if let Some(body) = message_html.filter(|body| !body.is_empty()) {
        let body = body.replace(deadline_line, "");
        let text = format!("{body}\n\n— {}", escape_html(decision));
        match editor.edit_html(target, &text) {
            Ok(()) => return Ok(ResolvedPromptOutcome::PromptKept),
            Err(PlatformError::InvalidInput(_)) => {}
            Err(PlatformError::Transport(_)) => return Ok(ResolvedPromptOutcome::NetworkKept),
            Err(err) => return Err(err),
        }
    }
    editor.edit_markdown_quiet(target, &escape_markdown_v2(decision));
    Ok(ResolvedPromptOutcome::DecisionOnly)
}
