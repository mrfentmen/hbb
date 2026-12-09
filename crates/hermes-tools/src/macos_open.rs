//! macOS `open` frontmost raise-ladder for the terminal tool.
//!
//! PARITY: terminal_backends/macos_open.py @ a6d60ed (whole module, 194 lines).
//!
//! Pure, deterministic string rewrite (no subprocess calls at transform time):
//! appends a verified raise-ladder to file-opening `open` invocations so the
//! opened document lands in front of the Hermes window instead of behind it.
//! Conservative: only a bare `open <file>` or `open -a <App> <file>` is
//! transformed; every other shape returns byte-identical input.
//!
//! Divergence: upstream defaults `system` to `platform.system()` at runtime.
//! Here `system = None` resolves at compile time (`macos` -> `"Darwin"`,
//! anything else -> non-Darwin no-op). Tests pass `system` explicitly, so
//! parity is unaffected.

/// `open` flags that do NOT open a file in a new frontmost window and must
/// never be transformed.
const NO_TRANSFORM_FLAGS: [&str; 10] = ["-R", "-e", "-t", "-f", "-W", "-n", "-g", "-h", "-b", "-D"];

/// Shell splice that breaks out of a single-quoted osascript argument so the
/// shell expands `$_H_APP` (handles app names with spaces). Renders as
/// `" ' " $_H_APP " ' "`.
const APP_SPLICE: &str = "\"'\"$_H_APP\"'\"";

/// `_H_APP` assignment for bare `open <file>`: the target app is unknown at
/// transform time, so it resolves at runtime from the frontmost process.
const RUNTIME_APP_ASSIGN: &str = "_H_APP=\"$(osascript -e 'tell application \"System Events\" \
    to get name of first application process whose frontmost is true' 2>/dev/null)\"";

/// Names the application process currently holding focus (outcome report).
const FRONTMOST_NAME_QUERY: &str = "osascript -e 'tell application \"System Events\" \
    to get name of first application process whose frontmost is true' 2>/dev/null";

/// Wrap an AppleScript snippet in an `osascript -e` invocation.
///
/// Errors are suppressed so a swallowed AppleEvent falls through to the next
/// rung of the ladder.
pub fn osascript_app(script: &str) -> String {
    format!("osascript -e '{script}' 2>/dev/null")
}

/// Build the shell raise-ladder appended after a macOS `open` command.
///
/// `app` is the target application name (from `open -a <App>`), or `None`
/// for a bare `open <file>` where the app is resolved at runtime from the
/// frontmost process. Each rung is verified before moving on; the report
/// comes from the final observed state, never from a rung's exit code.
pub fn build_macos_open_raise_ladder(app: Option<&str>, file: &str) -> String {
    let app_assign = match app {
        Some(name) => format!("_H_APP={}", shlex_quote(name)),
        None => RUNTIME_APP_ASSIGN.to_string(),
    };
    let file_q = shlex_quote(file);

    let activate = osascript_app(&format!("tell application {APP_SPLICE} to activate"));
    let frontmost = osascript_app(&format!(
        "tell application \"System Events\" to get frontmost of application process {APP_SPLICE}"
    ));
    let unminimise =
        osascript_app("tell application \"System Events\" to set visible of every process to true");
    // lsappinfo is a different subsystem and works even when AppleEvents are
    // swallowed. `find` returns the app's ASN; `setfront` raises it.
    let asn = "lsappinfo find \"$_H_APP\" 2>/dev/null | awk '{print $1}'";
    let setfront = "[ -n \"$_H_ASN\" ] && lsappinfo setfront \"$_H_ASN\" 2>/dev/null";
    // Re-issuing `open -a <App> <file>` on the already-open document is
    // treated by macOS as pure activation.
    let reopen = format!("open -a \"$_H_APP\" {file_q} 2>/dev/null");

    // Outcome reporting from the FINAL observed frontmost state. The two
    // branches are deliberately distinct so a focus race can never read as
    // success.
    let frontmost_name = FRONTMOST_NAME_QUERY;
    let report = format!(
        "if {frontmost}; then echo open: {file_q} is now frontmost; \
         else _H_FOCUS=$({frontmost_name}); \
         echo open: {file_q} opened but another application holds focus; \
         echo \"frontmost: $_H_FOCUS\"; fi"
    );

    format!(
        "{app_assign}; \
         if ! {frontmost}; then {activate}; sleep 0.2; \
         if ! {frontmost}; then _H_ASN=$({asn}); {setfront}; sleep 0.2; \
         if ! {frontmost}; then {reopen}; sleep 0.2; {unminimise}; {activate}; \
         fi; fi; fi; \
         sleep 0.8; \
         if ! {frontmost}; then {activate}; sleep 0.4; fi; \
         {report}"
    )
}

/// Append a frontmost raise-ladder to a macOS `open` command.
///
/// `command = None` returns `None`. `system = None` uses the compile-time
/// host (`macos` counts as `"Darwin"`); pass `"Darwin"`/`"Linux"` explicitly
/// to exercise/skip the ladder on any host. Unparseable input (unterminated
/// quoting) and every non-file-opening shape return the input unchanged.
pub fn transform_macos_open_command(command: Option<&str>, system: Option<&str>) -> Option<String> {
    let system = system.unwrap_or(if cfg!(target_os = "macos") {
        "Darwin"
    } else {
        "Other"
    });
    if system != "Darwin" {
        return command.map(str::to_string);
    }
    let command = command?;
    let Some(tokens) = shlex_split(command) else {
        return Some(command.to_string());
    };
    if tokens.first().map(String::as_str) != Some("open") {
        return Some(command.to_string());
    }

    let args = &tokens[1..];
    if args.is_empty() {
        return Some(command.to_string());
    }
    let first = &args[0];

    let (app, file) = if first.starts_with('-') {
        if NO_TRANSFORM_FLAGS.contains(&first.as_str()) {
            return Some(command.to_string());
        }
        if first == "-a" {
            // open -a <App> <file>: exactly four tokens.
            if args.len() < 3 {
                return Some(command.to_string());
            }
            let (app, file) = (&args[1], &args[2]);
            if file.starts_with('-') || tokens.len() != 4 {
                return Some(command.to_string());
            }
            (Some(app.as_str()), file.as_str())
        } else {
            return Some(command.to_string());
        }
    } else {
        // Bare open <file>: exactly two tokens.
        if tokens.len() != 2 {
            return Some(command.to_string());
        }
        (None, first.as_str())
    };

    let ladder = build_macos_open_raise_ladder(app, file);
    Some(format!("{command}; {ladder}"))
}

/// `shlex.quote`: safe tokens pass through; everything else is single-quoted
/// with embedded quotes spliced as `'"'"'`.
fn shlex_quote(value: &str) -> String {
    const SAFE: &str = "@%+=:,./-";
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || SAFE.contains(c))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// `shlex.split(command, posix=True)`: POSIX shell tokenization.
/// Returns `None` on unterminated quoting (upstream `ValueError` arm).
fn shlex_split(command: &str) -> Option<Vec<String>> {
    fn is_ws(c: char) -> bool {
        matches!(c, ' ' | '\t' | '\r' | '\n')
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = command.chars().peekable();

    while let Some(c) = chars.next() {
        if is_ws(c) {
            if in_token {
                tokens.push(std::mem::take(&mut current));
                in_token = false;
            }
            continue;
        }
        in_token = true;
        match c {
            '\'' => {
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(c);
                }
                if !closed {
                    return None;
                }
            }
            '"' => {
                let mut closed = false;
                while let Some(c) = chars.next() {
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        match chars.next() {
                            Some(n @ ('"' | '\\' | '$' | '`' | '\n')) => {
                                if n != '\n' {
                                    current.push(n);
                                }
                            }
                            Some(other) => {
                                current.push('\\');
                                current.push(other);
                            }
                            None => return None,
                        }
                    } else {
                        current.push(c);
                    }
                }
                if !closed {
                    return None;
                }
            }
            '\\' => match chars.next() {
                Some(n) => {
                    if n == '\n' {
                        // Line continuation: dropped, like POSIX shells.
                    } else {
                        current.push(n);
                    }
                }
                None => {
                    // Trailing backslash: POSIX keeps it literally.
                    current.push('\\');
                }
            },
            _ => current.push(c),
        }
    }
    if in_token {
        tokens.push(current);
    }
    Some(tokens)
}
