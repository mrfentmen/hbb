//! Windows hardline rules (volume wipes, drive-root deletes, power-off).
//!
//! PARITY: `approval/detection/windows_hardline.py` @ a6d60ed (78 LOC,
//! ported 1:1). Pure regex text built from the caller's command-position
//! prefix; this module needs no import back.
//!
//! The two builder functions return the exact upstream pattern strings so the
//! approval gate can compile them with its command-position anchor. Tuple
//! order mirrors upstream: `windows_hardline_patterns` returns
//! `(pattern, description)` pairs; `windows_whatif_strict_patterns` returns
//! `(description, pattern)` pairs like the upstream dict items (insertion
//! order preserved).
//!
//! DOCUMENTED DIVERGENCES:
//! - Matching uses `fancy-regex` (lookaround has no `regex`-crate support).
//!   Patterns are compiled with a `(?i)` prefix for upstream `re.IGNORECASE`.
//!   Upstream compiles the gate patterns with `re.DOTALL` too; these patterns
//!   contain no `.` that a newline must cross, so the flag changes nothing.
//! - `whatif_preview_is_real` splits statements without a regex: upstream
//!   `re.split(r'[\r\n\x85\u2028\u2029;&|]')` splits on each separator char,
//!   which is exactly `str::split` on `'\r' | '\n' | '\u{85}' | '\u{2028}' |
//!   '\u{2029}' | ';' | '&' | '|'` (empty segments kept, as in Python).
//! - A regex evaluation error fails closed (`false`): the preview is not
//!   real, so the gate keeps the hardline rule. Upstream would raise; the
//!   gate must never treat an evaluation failure as a preview.

use fancy_regex::Regex;
use once_cell::sync::Lazy;

/// Windows drive root (`C:/`, `C:/*`, `C:/*.*`; backslashes are flattened to
/// `/` by the Windows-path detection variant).
const HARDLINE_DRIVE_ROOT: &str = r"[a-z]:/+(?:\*(?:\.\*)?)?";

/// Quoted root that ENDS its shell word (past `./`, `..`, globs; a glued
/// `>nul` ends it too).
fn hardline_drive_quoted() -> String {
    format!(
        r#"["\'](?:{root})["\'](?:(?:\.\.?)?/)*(?:\.\.?)?(?:\*(?:\.\*)?)?(?=\s|$|[)`;|&<>])"#,
        root = HARDLINE_DRIVE_ROOT
    )
}

/// PowerShell `-Recurse` and its unambiguous prefixes.
const PS_RECURSE_HL: &str = r"-r(?:e(?:c(?:u(?:r(?:s(?:e)?)?)?)?)?)?\b";

/// Vetoes the drive-root rules when THIS PowerShell delete carries a literal
/// `-Include` that narrows it (`*.tmp`).
const PS_INCLUDE_NARROWS: &str = r#"(?!(?!(?:[^\r\n;&|]*\s)?(?:/s\b|--(?:\s|$)))(?:[^\r\n;&|#"\'`)]|"[^"\n]*"|'[^'\n]*')*[^\S\r\n]-inc[a-z]*(?::|\s+)["\']?(?=[^\s,;&|"\'$`(){}@]*[^\s,;&|"\'$`(){}@*?.])[^\s,;&|"\'$`(){}@]+["\']?(?!\s*,)(?:[\s;&|)]|$))"#;

/// A cmdlet name ends its token: `Stop-Computer.ps1` / `Clear-Disk-Report`
/// name other commands.
const CMDLET_END: &str = r"(?![\w.\\/-])";

/// A bare `-WhatIf` of the same invocation only previews; a
/// quote/variable/splat/subexpression/comment before it, a comma right before
/// it, or any `-WhatIf:<value>`, voids that.
const PS_NOT_WHATIF: &str = r#"(?!(?=(?:[^\r\n;&|"\'`(){}$@#]*[^\r\n;&|"\'`(){}$@#\s,])?\s+-whatif(?:\s|["\']?$))(?![^\r\n;&|"\'`(){}$@#]*-whatif:)(?![^\r\n;&|]*\s(?:clear-disk|(?:restart|stop)-computer)(?![\w.\\/-])))"#;

/// A guarded cmdlet with no real `-WhatIf` of its own.
fn whatif_guarded() -> String {
    format!(
        r"(?<![\w.\\/-])(?:clear-disk|(?:restart|stop)-computer){end}",
        end = CMDLET_END
    )
}

static WHATIF_STATEMENT_UNGUARDED_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!("(?i){}{}", whatif_guarded(), PS_NOT_WHATIF))
        .expect("windows_hardline: unguarded-whatif regex")
});

static WHATIF_OTHER_HARDLINE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?<![\w.\\/$-])(?:format-volume|format(?:\.com)?|remove-item|ri|rm|rd|rmdir|del|erase|mkfs(?:\.\w+)?|dd|kill|shutdown|reboot|halt|poweroff|init|telinit|systemctl)(?![\w-])",
    )
    .expect("windows_hardline: other-hardline regex")
});

/// Whether every guarded cmdlet in `command` previews: each statement naming
/// one carries its own real `-WhatIf` and no other destructive verb appears
/// anywhere (the `-WhatIf` exemption is per statement). PowerShell also ends
/// a statement at NEL, U+2028 and U+2029, so those split too.
pub fn whatif_preview_is_real(command: &str) -> bool {
    match WHATIF_OTHER_HARDLINE_RE.is_match(command) {
        Ok(true) => return false,
        Ok(false) => {}
        // Fail closed: an evaluation failure is not a proven preview.
        Err(_) => return false,
    }
    for stmt in command.split(|c: char| {
        matches!(
            c,
            '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}' | ';' | '&' | '|'
        )
    }) {
        match WHATIF_STATEMENT_UNGUARDED_RE.is_match(stmt) {
            Ok(true) => return false,
            Ok(false) => {}
            Err(_) => return false,
        }
    }
    true
}

/// Command-position prefix plus an optional powershell/pwsh/cmd launcher and
/// its switches. `-File` is not skipped: its operand is a script path, not
/// code. PowerShell's tokenizer also reads a bare CR as a statement break.
pub fn win_cmdpos(cmdpos: &str) -> String {
    format!(
        r#"(?:\r[^\S\r]*|{cmdpos})(?:(?:[^\s;&|"\'`]*[\\/])?(?:powershell|pwsh|cmd)(?:\.exe)?(?:[^\S\r\n]+(?:-(?!f(?:i(?:le?)?)?(?:[\s:]|$))|/)[^\s"\']+(?:[^\S\r\n]+\w+(?=[^\S\r\n]+[-/"\']))?)*[^\S\r\n]+["\']?)?"#,
        cmdpos = cmdpos
    )
}

/// The `-WhatIf`-exempt rules without the exemption, keyed by description
/// (see [`whatif_preview_is_real`]). Returns `(description, pattern)` pairs
/// in upstream dict order.
pub fn windows_whatif_strict_patterns(cmdpos: &str) -> Vec<(String, String)> {
    let win = win_cmdpos(cmdpos);
    vec![
        (
            "system shutdown/reboot (PowerShell)".to_string(),
            format!(r"{win}(?:restart|stop)-computer{end}", end = CMDLET_END),
        ),
        (
            "wipe disk (Clear-Disk)".to_string(),
            format!(r"{win}clear-disk{end}", end = CMDLET_END),
        ),
    ]
}

/// The Windows analogues of the shutdown / mkfs / dd / root-rm hardline
/// rules, anchored at `cmdpos`. Returns `(pattern, description)` pairs in
/// upstream order.
pub fn windows_hardline_patterns(cmdpos: &str) -> Vec<(String, String)> {
    let win = win_cmdpos(cmdpos);
    let quoted = hardline_drive_quoted();
    vec![
        (
            format!(
                r"{win}(?:restart|stop)-computer{end}{not_whatif}",
                not_whatif = PS_NOT_WHATIF
            ),
            "system shutdown/reboot (PowerShell)".to_string(),
        ),
        (
            format!(r"{win}format-volume{end}", end = CMDLET_END),
            "format filesystem (Format-Volume)".to_string(),
        ),
        (
            format!(r"{win}format(?:\.com)?\s+[a-z]:"),
            "format drive (format.com)".to_string(),
        ),
        (
            format!(r"{win}clear-disk{end}{not_whatif}", not_whatif = PS_NOT_WHATIF, end = CMDLET_END),
            "wipe disk (Clear-Disk)".to_string(),
        ),
        (
            format!(
                r#"{win}(?:remove-item|ri|rm|rd|rmdir|del|erase)\b(?=[^\r\n;&|]*\s(?:/s\b|{recurse})){narrows}[^\r\n;&|]*[\s,](?:{quoted}|{root}(?:\s|$|[)`;|&"\'<>,]))"#,
                recurse = PS_RECURSE_HL,
                narrows = PS_INCLUDE_NARROWS,
                quoted = quoted,
                root = HARDLINE_DRIVE_ROOT,
            ),
            "recursive delete of drive root".to_string(),
        ),
        (
            format!(
                r#"{cmdpos}rm\s+{narrows}(?:-[^\s]*\s+)*(?:{quoted}|{root}(?:\s|$|[)`;|&<>]))"#,
                cmdpos = cmdpos,
                narrows = PS_INCLUDE_NARROWS,
                quoted = quoted,
                root = HARDLINE_DRIVE_ROOT,
            ),
            "recursive delete of drive root".to_string(),
        ),
    ]
}
