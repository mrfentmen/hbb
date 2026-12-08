//! Partial private-key prints for agent.redact: a `head`/`tail` of a key file
//! keeps one armor line.
//!
//! PARITY: `agent/redact_partial_keys.py` @ a6d60ed (whole module, lines
//! 1-42). `agent/redact.py` line 35 imports the helper and line 1028 gates on
//! `"PRIVATE KEY-----" in text`.
//!
//! A partial print keeps only one armor line: `head` of a key file has BEGIN
//! plus body lines, `tail` has body plus END. The full-block pattern needs
//! both, so those body lines leaked verbatim. Walks lines instead of
//! regex-backtracking over the run, so a megabyte base64 blob with a stray
//! armor line elsewhere stays linear. A body slice with no armor at all is
//! invisible to any shape rule; secret-source values cover that case through
//! exact-line registration.

use std::sync::LazyLock;

use regex::Regex;

/// A partial print keeps only one armor line: `head` of a key file has BEGIN +
/// body, `tail` has body + END. The full-block pattern needs both, so those
/// body lines leaked verbatim.
///
/// PARITY: `_PRIVATE_KEY_ARMOR_RE` (upstream line 7, compiled once at module
/// level).
static _PRIVATE_KEY_ARMOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-----(BEGIN|END)[A-Z ]*PRIVATE KEY-----").unwrap());

fn armor_line(line: &str) -> Option<bool> {
    let captures = _PRIVATE_KEY_ARMOR_RE.captures(line)?;
    Some(&captures[1] == "BEGIN")
}

/// PARITY: `_PEM_BODY_LINE_RE` (upstream line 9), fullmatch semantics: a
/// base64 run of 16+ chars that is not a pure-hex line (a digest in docs, not
/// key material), with optional surrounding horizontal whitespace.
fn pem_body_line(line: &str) -> bool {
    let trimmed = line.strip_suffix("\r").unwrap_or(line);
    let trimmed = trimmed.trim_matches(|c| c == ' ' || c == '\t');
    if trimmed.len() < 16 {
        return false;
    }
    // (?![0-9A-Fa-f]+[ \t]*$): a pure-hex line is a digest, not key material.
    if !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == ' ' || c == '\t')
    {
        return false;
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=')
}

/// PARITY: `_PEM_TRAILER_RE` (upstream line 10), fullmatch semantics: a short
/// base64 run (1-15) with up to two `=`, or a bare `==`/`=` — ecdsa can end
/// on a bare `==`.
fn pem_trailer(line: &str) -> bool {
    let trimmed = line.strip_suffix("\r").unwrap_or(line);
    let trimmed = trimmed.trim_matches(|c| c == ' ' || c == '\t');
    if trimmed.is_empty() {
        return false;
    }
    let base64ish = |c: char| c.is_ascii_alphanumeric() || c == '+' || c == '/';
    if trimmed.chars().all(|c| c == '=') {
        return trimmed.len() <= 2;
    }
    let padding = trimmed.chars().rev().take_while(|c| *c == '=').count();
    if padding > 2 {
        return false;
    }
    let body = &trimmed[..trimmed.len() - padding];
    (1..=15).contains(&body.len()) && body.chars().all(base64ish)
}

/// Mask the base64 body run next to a lone BEGIN (forward) or END (backward)
/// armor line.
///
/// Walks lines instead of regex-backtracking over the run, so a megabyte
/// base64 blob with a stray armor line elsewhere stays linear. A body slice
/// with no armor at all is invisible to any shape rule; secret-source values
/// cover that case through exact-line registration.
///
/// PARITY: `_redact_partial_private_keys` (upstream lines 13-42). Forward,
/// only a padded line after the run is consumed (an unpadded short word like
/// `echo $?` output stays); a key's last body line can be short (ed25519 with
/// a 30-35 char comment ends on `QFBgc=`), handled by the backward trailer
/// step and the forward padded-trailer step.
pub fn redact_partial_private_keys(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut drop: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut replaced: Vec<(usize, &'static str)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(is_begin) = armor_line(line) else {
            continue;
        };
        let step: isize = if is_begin { 1 } else { -1 };
        let mut j = i as isize + step;
        // Backward from END: a bare/short padded trailer line can sit between
        // END and the body run (ecdsa ends on a bare `==`).
        if step < 0
            && j > 0
            && (j as usize) < lines.len()
            && pem_trailer(lines[j as usize])
            && j >= 1
            && pem_body_line(lines[(j - 1) as usize])
        {
            drop.insert(j as usize);
            j -= 1; // a key's last body line can be short: ed25519 ends on `QFBgc=`
        }
        while 0 <= j
            && (j as usize) < lines.len()
            && !drop.contains(&(j as usize))
            && pem_body_line(lines[j as usize])
        {
            drop.insert(j as usize);
            j += step;
        }
        // Forward, only a padded line: an unpadded short word after the run is
        // output (`echo $?`, `done`).
        if step > 0 && i as isize + 1 < j && (j as usize) < lines.len() {
            let line_j = lines[j as usize];
            let trimmed = line_j.trim_end();
            if pem_trailer(line_j) && trimmed.ends_with('=') {
                drop.insert(j as usize);
            }
        }
        if j != i as isize + step {
            replaced.push((i, "[REDACTED PRIVATE KEY]"));
        }
    }
    if drop.is_empty() && replaced.is_empty() {
        return text.to_owned();
    }
    let mut lines: Vec<&str> = lines;
    for (i, marker) in replaced {
        lines[i] = marker;
    }
    lines
        .into_iter()
        .enumerate()
        .filter(|(k, _)| !drop.contains(k))
        .map(|(_, line)| line)
        .collect::<Vec<&str>>()
        .join("\n")
}
