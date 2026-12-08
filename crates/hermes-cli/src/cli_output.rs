//! Shared CLI output helpers for Hermes CLI modules.
//!
//! PARITY: `hermes_cli/cli_output.py` @ b9aa928 (whole module). The print
//! helpers route through [`hermes_cli::colors`]; the prompt functions take
//! an injected line reader — the seam that makes the interactive logic
//! testable (upstream reads `input()` directly).
//!
//! Extracts the identical `print_info/success/warning/error` and `prompt()`
//! functions previously duplicated across setup.py, tools_config.py,
//! mcp_config.py, and memory_setup.py.

use crate::colors::{color, Colors};

/// Print a dim informational message.
///
/// PARITY: `print_info` (upstream lines 15-17).
pub fn print_info(text: &str) {
    println!("{}", color(&format!("  {text}"), &[Colors::DIM]));
}

/// Print a green success message with ✓ prefix.
///
/// PARITY: `print_success` (upstream lines 20-22).
pub fn print_success(text: &str) {
    println!("{}", color(&format!("✓ {text}"), &[Colors::GREEN]));
}

/// Print a yellow warning message with ⚠ prefix.
///
/// PARITY: `print_warning` (upstream lines 25-27).
pub fn print_warning(text: &str) {
    println!("{}", color(&format!("⚠ {text}"), &[Colors::YELLOW]));
}

/// Print a red error message with ✗ prefix.
///
/// PARITY: `print_error` (upstream lines 30-32).
pub fn print_error(text: &str) {
    println!("{}", color(&format!("✗ {text}"), &[Colors::RED]));
}

/// Print a bold yellow header.
///
/// PARITY: `print_header` (upstream lines 35-37).
pub fn print_header(text: &str) {
    println!("{}", color(&format!("\n  {text}"), &[Colors::YELLOW]));
}

/// Prompt the user for input with optional default.
///
/// Returns the user's input (stripped), or *default* if the user presses
/// Enter. Returns empty string on EOF.
///
/// PARITY: `prompt` (upstream lines 43-68) with the reader injected; the
/// `password` arm routes through [`crate::secret_prompt`] (the
/// `masked_secret_prompt` call), the default arm through plain line
/// reading. Python `(KeyboardInterrupt, EOFError)` → `""` becomes the
/// reader returning `None`.
pub fn prompt_from(
    question: &str,
    default: Option<&str>,
    password: bool,
    read_line: &mut dyn FnMut() -> Option<String>,
) -> String {
    let suffix = match default {
        Some(default) if !default.is_empty() => format!(" [{default}]"),
        _ => String::new(),
    };
    let _display = color(&format!("  {question}{suffix}: "), &[Colors::YELLOW]);

    if password {
        return crate::secret_prompt::masked_secret_prompt(&format!("  {question}{suffix}: "));
    }
    match read_line() {
        Some(value) => {
            let value = value.trim().to_string();
            if value.is_empty() {
                default.unwrap_or("").to_string()
            } else {
                value
            }
        }
        // `(KeyboardInterrupt, EOFError): print(); return ""`.
        None => {
            println!();
            String::new()
        }
    }
}

/// Fancy-reader failure modes for [`line_input_from`].
///
/// PARITY: `line_input` except arms (upstream lines 44-50) — KI/EOF
/// re-raise (here: `None`, matching the prompt seam's EOF convention);
/// any other prompt_toolkit runtime failure degrades to the plain reader.
#[derive(Debug, Clone, PartialEq)]
pub enum LineInputFailure {
    /// prompt_toolkit missing (`ImportError`) — use the plain reader.
    Unavailable,
    /// prompt_toolkit present but failed at runtime (e.g. macOS kqueue
    /// EINVAL on fd 0) — use the plain reader.
    Runtime(String),
    /// `KeyboardInterrupt` — propagates (caller sees `None`).
    Interrupted,
    /// `EOFError` — propagates (caller sees `None`).
    Eof,
}

/// Read non-secret text with cursor editing on a real TTY.
///
/// PARITY: `line_input` (upstream lines 29-50 @ 5d59366). Setup commands
/// run outside the chat's prompt_toolkit app, so a short-lived fancy
/// prompt is safe; redirected stdio keeps the plain reader. The fancy
/// reader (prompt_toolkit) crosses the seam as an injected closure since
/// Rust has no prompt_toolkit: `Ok` wins, `Unavailable`/`Runtime` fall
/// back to `fallback_read`, `Interrupted`/`Eof` propagate as `None`.
pub fn line_input_from(
    _prompt_text: &str,
    is_tty: bool,
    fancy_read: &mut dyn FnMut() -> Result<Option<String>, LineInputFailure>,
    fallback_read: &mut dyn FnMut() -> Option<String>,
) -> Option<String> {
    if !is_tty {
        return fallback_read();
    }
    match fancy_read() {
        Ok(value) => value,
        Err(LineInputFailure::Unavailable | LineInputFailure::Runtime(_)) => fallback_read(),
        Err(LineInputFailure::Interrupted | LineInputFailure::Eof) => None,
    }
}

/// Interactive form of [`prompt_from`] reading from stdin.
pub fn prompt(question: &str, default: Option<&str>, password: bool) -> String {
    let stdin = std::io::stdin();
    prompt_from(question, default, password, &mut || {
        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(line),
            Err(_) => None,
        }
    })
}

/// Render the footer of a capped listing so a cut list never reads as the
/// whole list.
///
/// PARITY: `print_truncated` (upstream lines 31-38). `more` is the exact
/// number of hidden rows, or `None` when the caller only probed one row past
/// its cap (`LIMIT n+1`). `hint` names how to see the rest. The translation
/// functions are injected because the Rust i18n surface is a separate ledger
/// row; [`print_truncated`] passes the English catalog strings.
pub fn truncated_line(
    more: Option<i64>,
    hint: &str,
    n_more: &dyn Fn(i64) -> String,
    more_not_shown: &str,
) -> String {
    let count = match more {
        Some(more) => n_more(more),
        None => more_not_shown.to_string(),
    };
    let suffix = if hint.is_empty() {
        String::new()
    } else {
        format!(" ({hint})")
    };
    format!("  … {count}{suffix}")
}

/// Print the dim footer of a capped listing (English catalog strings).
pub fn print_truncated(more: Option<i64>, hint: &str) {
    let line = truncated_line(
        more,
        hint,
        &|count| format!("{count} more"),
        "more not shown",
    );
    println!("{}", color(&line, &[Colors::DIM]));
}

/// Prompt for a yes/no answer with localized hint and affirmative initial.
///
/// PARITY: `prompt_yes_no` (upstream lines 79-87) — the hint reflects the
/// default, an empty answer takes the default, and any other answer matches
/// the English `"y"` or the localized affirmative initial on the lowercased
/// text.
pub fn prompt_yes_no_localized(
    question: &str,
    default: bool,
    yes_hint: &str,
    no_hint: &str,
    yes_initial: &str,
    read_line: &mut dyn FnMut() -> Option<String>,
) -> bool {
    let hint = if default { yes_hint } else { no_hint };
    let answer = prompt_from(&format!("{question} ({hint})"), None, false, read_line);
    if answer.is_empty() {
        return default;
    }
    let answer = answer.to_lowercase();
    let initial = yes_initial.trim().to_lowercase();
    answer.starts_with('y') || (!initial.is_empty() && answer.starts_with(&initial))
}

/// Prompt for a yes/no answer. Returns bool.
///
/// PARITY: `prompt_yes_no` (upstream lines 79-87) with the English catalog
/// strings (`Y/n`, `y/N`, `y`).
pub fn prompt_yes_no_with(
    question: &str,
    default: bool,
    read_line: &mut dyn FnMut() -> Option<String>,
) -> bool {
    prompt_yes_no_localized(question, default, "Y/n", "y/N", "y", read_line)
}

/// Interactive form of [`prompt_yes_no_with`] reading from stdin.
pub fn prompt_yes_no(question: &str, default: bool) -> bool {
    let stdin = std::io::stdin();
    prompt_yes_no_with(question, default, &mut || {
        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(line),
            Err(_) => None,
        }
    })
}
