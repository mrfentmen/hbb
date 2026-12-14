//! macOS `open` frontmost raise-ladder for the terminal tool.
//!
//! PARITY: `terminal_backends/macos_open.py` @ a6d60ed (whole module).
//! Upstream `tools/terminal_tool_macos_open.py` @ a6d60ed is a generated shim
//! (34 LOC) that forwards to `terminal_backends.macos_open`; the real
//! behavior lives here. This module ports the real target, not the shim.
//!
//! On macOS, `open <file>` / `open -a <App> <file>` returns exit 0 and opens
//! the document, but the window can land BEHIND the Hermes desktop window,
//! so the agent reports success while the user sees nothing. The fix is a
//! pure, deterministic string rewrite (no subprocess calls at transform
//! time): append a verified raise-ladder that brings the opened app to the
//! front. The ladder checks `frontmost` and escalates, settles ~0.8s,
//! re-checks, re-asserts once, then reports from the FINAL observed state.
//!
//! Conservative: only transforms bare `open <file>` or `open -a <App>
//! <file>`. Never transforms `open` with no args, the non-file-opening
//! flags (`-R`/`-e`/`-t`/`-f`/`-W`/`-n`/`-g`/`-h`/`-b`/`-D`), `open -a
//! <App>` with no file, compound commands, or any non-`open` command.
//! The original `open` runs exactly as written.
//!
//! PORT SEAMS:
//! - Python `platform.system()` becomes an explicit `system` parameter
//!   (`Some("Darwin")` exercises the ladder, anything else is a no-op).
//!   `None` means "detect the host" via `cfg!(target_os = "macos")`.
//! - Python `shlex.split`/`shlex.quote` are reimplemented here (POSIX
//!   subset + safe-charset quote) so the transform stays dependency-free.
//! - Python returns the same `None`/string object on no-op; Rust returns
//!   `None` for `None` and `Some(original)` for a no-op string.

/// `open` flags that do NOT open a file in a new frontmost window.
pub const MACOS_OPEN_NO_TRANSFORM_FLAGS: &[&str] =
    &["-R", "-e", "-t", "-f", "-W", "-n", "-g", "-h", "-b", "-D"];

/// Shell splice that breaks out of a single-quoted osascript argument so the
/// shell expands `$_H_APP` (handles app names with spaces).
/// Renders as: `''"$_H_APP"'"'` (empty single-quoted pair elided by the shell,
/// then the double-quoted expansion, then re-entry into single quotes).
pub const APP_SPLICE: &str = "''\"$_H_APP\"'\"'";

/// Wrap an AppleScript snippet in an `osascript -e` invocation.
/// Errors are suppressed so a swallowed AppleEvent falls through to the next
/// rung of the ladder.
pub fn osascript_app(script: &str) -> String {
    format!("osascript -e '{script}' 2>/dev/null")
}

/// POSIX `shlex.quote`: leave shell-safe words bare, single-quote the rest.
fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// Minimal POSIX `shlex.split` (whitespace split + single/double quotes +
/// backslash). Returns `Err` on unbalanced quotes or a trailing backslash,
/// matching Python's `ValueError` path (caller leaves the command unchanged).
fn split_posix_shlex(input: &str) -> Result<Vec<String>, ()> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut single = false;
    let mut double = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if single {
            if c == '\'' {
                single = false;
            } else {
                cur.push(c);
            }
            continue;
        }
        if double {
            if c == '"' {
                double = false;
            } else if c == '\\' {
                match chars.peek() {
                    Some('\n') => {
                        chars.next();
                    }
                    Some('"') | Some('\\') | Some('$') | Some('`') => {
                        cur.push(chars.next().unwrap_or_default());
                    }
                    Some(_) => {
                        cur.push('\\');
                    }
                    None => return Err(()),
                }
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '\'' => {
                single = true;
                in_token = true;
            }
            '"' => {
                double = true;
                in_token = true;
            }
            '\\' => match chars.next() {
                Some('\n') => {
                    in_token = true;
                }
                Some(n) => {
                    cur.push(n);
                    in_token = true;
                }
                None => return Err(()),
            },
            c if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            _ => {
                cur.push(c);
                in_token = true;
            }
        }
    }
    if single || double {
        return Err(());
    }
    if in_token {
        tokens.push(cur);
    }
    Ok(tokens)
}

/// Build the shell raise-ladder appended after a macOS `open` command.
///
/// `app` is the target application name from `open -a <App>`, or `None` for
/// a bare `open <file>` where the app is resolved at runtime from the
/// frontmost process.
pub fn build_macos_open_raise_ladder(app: Option<&str>, file: &str) -> String {
    let app_assign = match app {
        Some(name) => format!("_H_APP={}", shell_quote(name)),
        None => "_H_APP=\"$(osascript -e 'tell application \"System Events\" to get name of first application process whose frontmost is true' 2>/dev/null)\"".to_string(),
    };
    let file_q = shell_quote(file);

    let activate = osascript_app(&format!("tell application {APP_SPLICE} to activate"));
    let frontmost = osascript_app(&format!(
        "tell application \"System Events\" to get frontmost of application process {APP_SPLICE}"
    ));
    let unminimise =
        osascript_app("tell application \"System Events\" to set visible of every process to true");
    let asn = "lsappinfo find \"$_H_APP\" 2>/dev/null | awk '{print $1}'";
    let setfront = "[ -n \"$_H_ASN\" ] && lsappinfo setfront \"$_H_ASN\" 2>/dev/null";
    let reopen = format!("open -a \"$_H_APP\" {file_q} 2>/dev/null");

    let frontmost_name = "osascript -e 'tell application \"System Events\" to get name of first application process whose frontmost is true' 2>/dev/null";
    let report = format!(
        "if {frontmost}; then echo open: {file_q} is now frontmost; \
else _H_FOCUS=$({frontmost_name}); \
echo open: {file_q} opened but another application holds focus; \
echo \"frontmost: $_H_FOCUS\"; fi"
    );

    format!(
        "{app_assign}; if ! {frontmost}; then {activate}; sleep 0.2; \
if ! {frontmost}; then _H_ASN=$({asn}); {setfront}; sleep 0.2; \
if ! {frontmost}; then {reopen}; sleep 0.2; {unminimise}; {activate}; fi; fi; fi; \
sleep 0.8; if ! {frontmost}; then {activate}; sleep 0.4; fi; {report}"
    )
}

/// Append a frontmost raise-ladder to a macOS `open` command.
///
/// `system` is the platform as data (`Some("Darwin")` exercises the ladder,
/// anything else is a pure no-op). `None` detects the host
/// (`cfg!(target_os = "macos")`). `None` command returns `None`; a no-op
/// string returns `Some(original)`.
pub fn transform_macos_open_command(
    command: Option<&str>,
    system: Option<&str>,
) -> Option<String> {
    let is_darwin = match system {
        Some(s) => s == "Darwin",
        None => cfg!(target_os = "macos"),
    };
    if !is_darwin {
        return command.map(|s| s.to_string());
    }
    let cmd = match command {
        None => return None,
        Some(c) => c,
    };
    let tokens = match split_posix_shlex(cmd) {
        Ok(t) => t,
        Err(()) => return Some(cmd.to_string()),
    };
    if tokens.is_empty() || tokens[0] != "open" {
        return Some(cmd.to_string());
    }
    let args = &tokens[1..];
    if args.is_empty() {
        return Some(cmd.to_string());
    }
    let first = &args[0];
    let (app, file): (Option<&str>, &str) = if first.starts_with('-') {
        if MACOS_OPEN_NO_TRANSFORM_FLAGS.contains(&first.as_str()) {
            return Some(cmd.to_string());
        }
        if first.as_str() == "-a" {
            if args.len() < 3 {
                return Some(cmd.to_string());
            }
            let app = &args[1];
            let file = &args[2];
            if file.starts_with('-') {
                return Some(cmd.to_string());
            }
            if tokens.len() != 4 {
                return Some(cmd.to_string());
            }
            (Some(app.as_str()), file.as_str())
        } else {
            return Some(cmd.to_string());
        }
    } else {
        if tokens.len() != 2 {
            return Some(cmd.to_string());
        }
        (None, first.as_str())
    };

    let ladder = build_macos_open_raise_ladder(app, file);
    Some(format!("{cmd}; {ladder}"))
}
