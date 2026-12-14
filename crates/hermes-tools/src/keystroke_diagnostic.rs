//! Keystroke diagnostic helpers, ported from
//! `scripts/keystroke_diagnostic.py` @ a6d60ed (81 LOC).
//!
//! Upstream is an interactive prompt_toolkit app: it binds `<any>` to append
//! `key={kp.key!r} data={kp.data!r}` lines to a history, keeps the last 20 on
//! screen under a 3-line header, and exits on `c-q` / `c-c`. The prompt_toolkit
//! event loop (`Application` + `Layout` + `Window` + `FormattedTextControl`)
//! is terminal I/O and is **not** ported.
//!
//! This module ports the pure parts: the header text, the `key=... data=...`
//! line format (Python-`repr` quoting), the 20-line history window, quit-key
//! classification, and the record-or-quit dispatch. A caller that owns a
//! terminal harness implements [`KeystrokeApp`] (invalidate/exit) and routes
//! decoded key presses through [`handle_keystroke`].
//!
//! DOCUMENTED DIVERGENCES:
//! - `kp.key` upstream is a `Keys` enum whose `repr` looks like
//!   `<Keys.ControlJ: 'c-j'>`; here the caller passes the identifier string
//!   itself (e.g. `"c-j"`), so the rendered line is `key='c-j' data='\n'`.
//! - `kp.data` upstream is the raw escape bytes as `str`; here it is the
//!   caller's `data` string, quoted with [`python_repr`] (single quotes,
//!   `\n`/`\r`/`\t`/`\\`/`\'` escapes, other controls as `\xNN`).
//! - Quit matching lowercases the key first (`"C-Q"` quits like `"c-q"`);
//!   upstream relies on prompt_toolkit's case-insensitive `c-q` binding.
//! - [`handle_keystroke`] records the stroke and then exits on a single quit
//!   key; upstream registers `<any>` and `c-q`/`c-c` as separate bindings
//!   whose joint firing order prompt_toolkit resolves internally.

/// Maximum keystrokes shown under the header (upstream `_HISTORY[-20:]`).
pub const HISTORY_LIMIT: usize = 20;

/// Separator between keys of one multi-key sequence (upstream `" | "`).
pub const SEQUENCE_SEPARATOR: &str = " | ";

/// Quit bindings (upstream `@kb.add("c-q")` / `@kb.add("c-c")`).
pub const QUIT_KEYS: [&str; 2] = ["c-q", "c-c"];

/// Plain Enter identifier (upstream docstring: Enter arrives as `c-m`).
pub const ENTER_KEY: &str = "c-m";

/// Ctrl+Enter identifier on terminals that distinguish it
/// (upstream docstring: Windows Terminal delivers Ctrl+Enter as `c-j`).
pub const CTRL_ENTER_KEY: &str = "c-j";

/// One decoded key press: the prompt_toolkit `Keys.*` identifier string and
/// the raw escape bytes the terminal sent, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    pub key: String,
    pub data: String,
}

impl KeyPress {
    pub fn new(key: impl Into<String>, data: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            data: data.into(),
        }
    }
}

/// Terminal harness seam. The interactive `Application.run()` loop lives with
/// the caller; it calls [`handle_keystroke`] per decoded sequence and honors
/// these two callbacks (upstream `event.app.invalidate()` / `event.app.exit()`).
pub trait KeystrokeApp {
    fn invalidate(&mut self);
    fn exit(&mut self);
}

/// The 3-line header plus trailing blank line (upstream `_header()`).
pub fn header_lines() -> [&'static str; 4] {
    [
        "Keystroke diagnostic — press keys to see how prompt_toolkit sees them.",
        "Try: Enter, Ctrl+Enter, Shift+Enter, Alt+Enter, Ctrl+J, Ctrl+M, arrows, Home/End.",
        "Ctrl+Q or Ctrl+C to quit. Last 20 keystrokes shown.",
        "",
    ]
}

/// Quote text the way Python `repr` quotes a `str`: single quotes with
/// backslash, quote, newline, carriage-return, and tab escapes; other
/// control characters become `\xNN`.
pub fn python_repr(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        match ch {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Render one key press (upstream `f"key={kp.key!r} data={kp.data!r}"`).
pub fn format_key_press(press: &KeyPress) -> String {
    format!(
        "key={} data={}",
        python_repr(&press.key),
        python_repr(&press.data)
    )
}

/// Render one key sequence (upstream `" | ".join(...)` over `key_sequence`).
pub fn format_keystroke(sequence: &[KeyPress]) -> String {
    sequence
        .iter()
        .map(format_key_press)
        .collect::<Vec<_>>()
        .join(SEQUENCE_SEPARATOR)
}

/// Render the full screen text: header plus at most the last 20 history lines
/// (upstream `_render_text`, `"\n".join(_header() + _HISTORY[-20:])`).
pub fn render_text(history: &[String]) -> String {
    let mut lines: Vec<&str> = header_lines().to_vec();
    let start = history.len().saturating_sub(HISTORY_LIMIT);
    lines.extend(history[start..].iter().map(String::as_str));
    lines.join("\n")
}

/// True for the quit bindings `c-q` / `c-c` (compared case-insensitively).
pub fn is_quit_key(key: &str) -> bool {
    let lowered = key.to_ascii_lowercase();
    QUIT_KEYS.contains(&lowered.as_str())
}

/// True for keys that insert a newline per the upstream docstring example
/// (`c-m` plain Enter, `c-j` Ctrl+Enter where the terminal distinguishes it).
pub fn is_newline_key(key: &str) -> bool {
    let lowered = key.to_ascii_lowercase();
    lowered == ENTER_KEY || lowered == CTRL_ENTER_KEY
}

/// Append the formatted sequence to history (upstream `_on_any` body).
pub fn record_keystroke(history: &mut Vec<String>, sequence: &[KeyPress]) {
    history.push(format_keystroke(sequence));
}

/// Dispatch one decoded sequence: record it, then exit when it is a single
/// quit key (upstream `_on_any` plus the `c-q`/`c-c` `_quit` binding).
/// Returns true when the app should quit.
pub fn handle_keystroke(
    app: &mut impl KeystrokeApp,
    history: &mut Vec<String>,
    sequence: &[KeyPress],
) -> bool {
    record_keystroke(history, sequence);
    let quit = sequence.len() == 1 && is_quit_key(&sequence[0].key);
    if quit {
        app.exit();
    } else {
        app.invalidate();
    }
    quit
}
