//! Detect background spawns routed through a `wsl[.exe]` launcher chain.
//!
//! PARITY: `terminal_backends/process_registry_wsl.py` @ a6d60ed — pure
//! predicate, no I/O.
//!
//! The host PID recorded for such a spawn belongs to the short-lived launcher;
//! grandchildren inside the VM outlive it, so the registry entry must carry a
//! marker instead of letting host-side hunting fail silently.

/// True when `command` routes through a `wsl[.exe]` launcher chain.
pub fn is_wsl_launcher_command(command: &str) -> bool {
    if command.trim().is_empty() {
        return false;
    }

    // Python checks both the POSIX-shlex first token and the naive first token:
    // shlex eats Windows backslashes, so paths need the naive form as well.
    let mut candidates: Vec<String> = Vec::new();
    if let Some(first) = shlex_first_token(command) {
        candidates.push(first);
    }
    if let Some(first) = command.split_whitespace().next() {
        candidates.push(first.to_owned());
    }

    candidates.iter().any(|first| {
        let path = first.replace('\\', "/");
        let base = path.rsplit('/').next().unwrap_or("");
        let base = base.trim_matches(|c| c == '\'' || c == '"').to_lowercase();
        matches!(base.as_str(), "wsl" | "wsl.exe")
    })
}

/// First token from `shlex.split(command, posix=True)`, or `None` when shlex
/// would raise `ValueError` (unterminated quote or trailing backslash). The
/// whole string is scanned: a bad tail invalidates the candidate too.
fn shlex_first_token(command: &str) -> Option<String> {
    let mut chars = command.chars();
    let mut first = None;
    let mut token = String::new();
    let mut in_token = false;

    while let Some(ch) = chars.next() {
        if !in_token {
            if is_shlex_whitespace(ch) {
                continue;
            }
            in_token = true;
        }
        match ch {
            '\\' => token.push(chars.next()?),
            '\'' => loop {
                match chars.next()? {
                    '\'' => break,
                    c => token.push(c),
                }
            },
            '"' => loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => {
                        let escaped = chars.next()?;
                        // POSIX shlex keeps the backslash except before these
                        // characters; an escaped newline is a line continuation.
                        if escaped == '\n' {
                            continue;
                        }
                        if !matches!(escaped, '$' | '`' | '"' | '\\') {
                            token.push('\\');
                        }
                        token.push(escaped);
                    }
                    c => token.push(c),
                }
            },
            c if is_shlex_whitespace(c) => {
                if first.is_none() {
                    first = Some(std::mem::take(&mut token));
                }
                token.clear();
                in_token = false;
            }
            c => token.push(c),
        }
    }

    if in_token && first.is_none() {
        first = Some(token);
    }
    first
}

fn is_shlex_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}
