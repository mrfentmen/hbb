//! `hermes config set|unset` approval-policy invocation pattern, ported from
//! `approval/detection/config_set.py` @ a6d60ed (33 LOC).
//!
//! Upstream defines one fragment, `_HERMES_CONFIG_SET_APPROVAL_POLICY`, used as
//! `_CMDPOS + fragment` in `:mod:approval.detection.patterns` under the rule
//! [`APPROVAL_POLICY_RULE`]. It gates writes to the agent's own approval policy
//! (`approvals.*`, `command_allowlist`) while leaving reads of the same text
//! (`grep -r 'hermes config set' docs`) ungated: the fragment is anchored to a
//! real invocation (program word, `config set|unset`, policy key), not to the
//! bare words.
//!
//! Engine seam: the fragment uses possessive quantifiers (`++`) and atomic
//! groups (`(?>...)`) so long global-option runs stay linear (upstream
//! measured 0.34s at 30 flags with a plain nested `*`). The `regex` crate
//! rejects that syntax, so this module compiles the fragment verbatim with
//! `fancy-regex` (already a hermes-tools dependency), preserving upstream
//! semantics exactly. Compiled case-insensitively like upstream `_RE_FLAGS`
//! (`re.IGNORECASE | re.DOTALL`); the dash-flag case nuance of
//! `_lower_preserving_flags` is invisible here because this fragment has no
//! case-sensitive group.
//!
//! Scope seams (belong to the patterns-table port, not this module):
//! command-position anchoring (`_CMDPOS`: sudo/env/exec wrappers, `$(...)`
//! starts), detection variants (heredoc dropping, NFKC, quote masking,
//! payload recursion), and the hardline/dangerous split. This module matches
//! one command segment anchored at its start (allowing the leading whitespace
//! `_CMDPOS` supplies) and splits chains on top-level `;`, `&&`, `||`, `|`
//! and newlines outside quotes. `sudo`/`env`-prefixed invocations and nested
//! `$(...)` payloads are left for the patterns table.

use std::sync::LazyLock;

use fancy_regex::Regex;

/// Rule description this pattern reports as in the patterns table.
///
/// PARITY: `"hermes config set approval settings"` in `DANGEROUS_PATTERNS`.
pub const APPROVAL_POLICY_RULE: &str = "hermes config set approval settings";

/// Value-taking top-level `hermes` flags: the `--profile work` subset of the
/// real parser's value-flag sets, so `hermes --profile work config set ...`
/// does not read `work` as the subcommand.
///
/// PARITY: `_HERMES_TOP_LEVEL_VALUE_FLAGS`.
const TOP_LEVEL_VALUE_FLAGS: &str = concat!(
    r"(?:--profile|-p|--config|--model|-m|--provider|--reasoning|--toolsets|-t",
    r"|--resume|-r|--skills|-s|--oneshot|-z|--usage-file|--in|--cpu-profile)",
);

/// `-p`/`--profile` is stripped from anywhere before `--`, so it can sit
/// between `config` and `set` or before the key.
///
/// PARITY: `_HERMES_PROFILE_OPTION`.
const PROFILE_OPTION: &str = r"(?:(?:-p|--profile)[ \t]+[^\s]++|--profile=[^\s]++)";

/// One shell word: bare, single-quoted, or double-quoted runs. `VAR=value`
/// assignments in front of the program may be quoted (`NOTE='a b'`).
///
/// PARITY: `_SHELL_WORD`.
const SHELL_WORD: &str = r"(?:[^\s'\"']++|'[^']*+'|\"[^\"]*+\")*+";

/// The invocation fragment, anchored at the segment start.
///
/// PARITY: `_HERMES_CONFIG_SET_APPROVAL_POLICY`, plus the leading `\s*+`
/// `_CMDPOS` supplies before the program word.
static INVOCATION: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(
        concat!(
            r"(?is)^\s*+",
            r"(?>(?:\w++{shell}[ \t]+)*)",
            r"(?:(?:(?:[a-z]:)?[^\s:]*?/)?(?:ai\.)?hermes(?:\.exe)?\b",
            r"|(?:(?:[a-z]:)?[^\s:]*?/)?python[0-9.]*(?:\.exe)?\b",
            r"[ \t]+(?:-[^\s]+[ \t]+)*?-m[ \t]*hermes_cli\.main\b)",
            r"(?>(?:[ \t]+(?:{flags}[ \t]+[^\s]++|--?[\w-]++(?:=[^\s]++)?))*)",
            r"[ \t]+config(?>(?:[ \t]+{profile})*)",
            r"[ \t]+(?:set|unset)\b[ \t]*",
            r"(?>(?:(?:{profile}|--?[\w-]++)[ \t]+)*)",
            r"[\"']?(?:approvals(?:\.[\w.-]++)*|command_allowlist)\b",
        ),
        shell = SHELL_WORD,
        flags = TOP_LEVEL_VALUE_FLAGS,
        profile = PROFILE_OPTION,
    );
    Regex::new(&pattern).expect("config-set approval-policy pattern compiles")
});

/// True when one command segment IS a `hermes config set|unset` write to the
/// approval policy (`approvals.*` or `command_allowlist`).
///
/// PARITY: `_HERMES_CONFIG_SET_APPROVAL_POLICY` searched at a `_CMDPOS`
/// command start. The segment must already be split from chains; leading
/// whitespace is allowed.
pub fn invocation_matches(segment: &str) -> bool {
    INVOCATION.is_match(segment).unwrap_or(false)
}

/// Byte ranges of top-level command segments: split on `;`, `&`, `|`, and
/// newlines outside single/double quotes. Empty segments are skipped by the
/// caller.
fn split_segments(command: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    let mut quote: Option<char> = None;
    let mut chars = command.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            ';' | '\n' => {
                segments.push(&command[start..i]);
                start = i + 1;
            }
            '&' | '|' => {
                // `&&` and `||` are one separator, not two.
                while chars.peek().is_some_and(|&(_, n)| n == c) {
                    chars.next();
                }
                segments.push(&command[start..i]);
                start = chars.peek().map_or(command.len(), |&(j, _)| j);
            }
            _ => {}
        }
    }
    segments.push(&command[start..]);
    segments
}

/// True for a Windows drive-letter or UNC backslash path shape, the gate
/// upstream uses before yielding the backslash-flattened detection variant.
///
/// PARITY: `re.search(r"(?:[A-Za-z]:|\\\\)[\\\\]", command) or
/// re.search(r"[A-Za-z]:\\\\", command)` in `_single_command_detection_variants`.
fn looks_like_windows_path(command: &str) -> bool {
    let bytes = command.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
            return true;
        }
        if b.is_ascii_alphabetic()
            && i + 2 < bytes.len()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
        {
            return true;
        }
        i += 1;
    }
    false
}

/// True when the full command invokes `hermes config set|unset` on an
/// approval-policy key in any top-level segment.
///
/// PARITY: the `"hermes config set approval settings"` rule firing in
/// `detect_dangerous_command` (i.e. `_policy_rule_fires` in
/// `tests/approval/test_approval_hermes_config_set.py`). Reads of the text
/// (`grep -r 'hermes config set' docs`), quoted prose, and non-policy keys
/// (`model.default`, `display.language`) do not match. A Windows
/// drive-qualified program (`C:\...\hermes.exe`) is matched via the
/// backslash-flattened variant, as upstream yields it.
pub fn command_writes_approval_policy(command: &str) -> bool {
    let flattened;
    let variants: &[&str] = if looks_like_windows_path(command) {
        flattened = command.replace('\\', "/");
        &[command, &flattened]
    } else {
        &[command]
    };
    variants.iter().any(|variant| {
        split_segments(variant)
            .into_iter()
            .filter(|segment| !segment.trim().is_empty())
            .any(invocation_matches)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_description_matches_upstream_table() {
        assert_eq!(APPROVAL_POLICY_RULE, "hermes config set approval settings");
    }
}
