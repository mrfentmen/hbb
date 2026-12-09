//! Detect background spawns routed through a ``wsl[.exe]`` launcher chain.
//!
//! PARITY: terminal_backends/process_registry_wsl.py @ a6d60ed (whole module,
//! 34 lines).
//!
//! The host PID recorded for such a spawn belongs to the short-lived launcher;
//! grandchildren inside the VM outlive it, so the entry must say so instead of
//! letting host-side hunting fail silently. Consumed by the process registry
//! (`wsl_chain` field + `wsl_note`), which is out of scope for this row.
//!
//! Divergence: upstream accepts any object and returns `False` for non-`str`
//! input (`isinstance` guard). Rust has no dynamic input here; the function
//! takes `&str`, so that arm is unrepresentable and omitted.

/// Launcher basenames that route a spawn through WSL (case-insensitive).
const WSL_LAUNCHER_NAMES: [&str; 2] = ["wsl", "wsl.exe"];

/// True when `command` routes through a ``wsl[.exe]`` launcher chain.
///
/// Mirrors upstream `_is_wsl_launcher_command`: blank input is `False`;
/// otherwise the first token of a POSIX shell split *and* the naive first
/// whitespace token are each reduced to `basename(token).strip("'\"").lower()`
/// and compared against the launcher set. The POSIX candidate is skipped when
/// quoting is unterminated (upstream `shlex` `ValueError` arm); the naive
/// candidate still applies, so `"wsl` (unterminated) is `True` via the naive
/// token `"wsl` -> strip quotes -> `wsl`.
pub fn is_wsl_launcher_command(command: &str) -> bool {
    if command.trim().is_empty() {
        return false;
    }
    let mut candidates: Vec<String> = Vec::with_capacity(2);
    if let Some(first) = posix_first_token(command) {
        candidates.push(first);
    }
    if let Some(first) = command.split_whitespace().next() {
        candidates.push(first.to_string());
    }
    candidates.iter().any(|first| {
        // POSIX shlex eats Windows backslashes, so normalize separators before
        // taking the basename (mirrors upstream `first.replace("\\", "/")`).
        let slashed = first.replace('\\', "/");
        let base = slashed.rsplit('/').next().unwrap_or(&slashed);
        let base = base.trim_matches(|c| c == '\'' || c == '"');
        let lowered = base.to_lowercase();
        WSL_LAUNCHER_NAMES.contains(&lowered.as_str())
    })
}

/// First token of a POSIX shell split (`shlex.split(posix=True,
/// comments=False)` for token 0 only). Returns `None` on unterminated quoting
/// (mirrors the upstream `ValueError` skip) and `Some("")` when the first
/// token is empty-but-quoted (`""`).
fn posix_first_token(command: &str) -> Option<String> {
    fn is_ws(c: char) -> bool {
        matches!(c, ' ' | '\t' | '\r' | '\n')
    }
    let mut chars = command.chars().peekable();
    while matches!(chars.peek(), Some(c) if is_ws(*c)) {
        chars.next();
    }
    let mut token = String::new();
    let mut any = false;
    loop {
        match chars.next() {
            None => break,
            Some(c) if is_ws(c) => break,
            Some('\'') => {
                any = true;
                loop {
                    match chars.next() {
                        None => return None,
                        Some('\'') => break,
                        Some(c) => token.push(c),
                    }
                }
            }
            Some('"') => {
                any = true;
                loop {
                    match chars.next() {
                        None => return None,
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            None => return None,
                            Some(n) if n == '"' || n == '\\' => token.push(n),
                            Some(n) => {
                                token.push('\\');
                                token.push(n);
                            }
                        },
                        Some(c) => token.push(c),
                    }
                }
            }
            Some('\\') => {
                any = true;
                match chars.next() {
                    // Trailing backslash: POSIX keeps it literally.
                    None => token.push('\\'),
                    Some('\n') => {}
                    Some(n) => token.push(n),
                }
            }
            Some(c) => {
                any = true;
                token.push(c);
            }
        }
    }
    if any {
        Some(token)
    } else {
        None
    }
}
