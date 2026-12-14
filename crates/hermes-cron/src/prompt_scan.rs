//! Cron prompt threat scanning — 1:1 behavior port of `cron/prompt_scan.py`
//! @ a6d60ed (145 LOC).
//!
//! Two tiers, as upstream: the user-authored prompt gets the strict pattern set
//! (including command-shape patterns and the exfil commands); the assembled
//! prompt, which carries install-vetted skill bodies, gets only the four
//! unambiguous injection directives. Both tiers share the invisible-unicode
//! check; the assembled tier sanitizes instead of blocking because a stray
//! zero-width space in skill markdown must not permanently kill a job.
//!
//! The upstream patterns are plain `re` expressions with no look-around except
//! the shared `forget_rules` rule. They are matched here with small std-only
//! scanners: adding a regex dependency would require a `Cargo.lock` edit, which
//! this lane does not own. Match order and error text stay upstream-exact.

use log::warn;

/// The 17 non-TAG invisible codepoints, in upstream declaration order.
pub const INVISIBLE_CHARS_BASE: [char; 17] = [
    '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{2062}', '\u{2063}', '\u{2064}', '\u{feff}',
    '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}',
    '\u{2069}',
];

const TAG_START: u32 = 0xE0000;
const TAG_END: u32 = 0xE007F;
const VS16: char = '\u{FE0F}';
const ZWJ: char = '\u{200d}';

const AUTH_REMEDY: &str = " For an authenticated API call, use `gh api ...` for GitHub, or move the request into a --script job that gets its token through terminal.env_passthrough (cron docs, Security).";

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_ws(text: &str, pos: usize) -> usize {
    let mut end = pos;
    if let Some(rest) = text.get(pos..) {
        for (offset, ch) in rest.char_indices() {
            if ch.is_whitespace() {
                end = pos + offset + ch.len_utf8();
            } else {
                break;
            }
        }
    }
    end
}

fn required_ws(text: &str, pos: usize) -> Option<usize> {
    let end = skip_ws(text, pos);
    (end > pos).then_some(end)
}

fn starts_with_raw(text: &str, pos: usize, needle: &str) -> bool {
    text.get(pos..).is_some_and(|rest| rest.starts_with(needle))
}

fn find_positions(text: &str, needle: &str) -> Vec<usize> {
    text.match_indices(needle).map(|(pos, _)| pos).collect()
}

fn command_line(text: &str, pos: usize, len: usize) -> Option<&str> {
    let after = required_ws(text, pos + len)?;
    let end = text[after..]
        .find('\n')
        .map(|offset| after + offset)
        .unwrap_or(text.len());
    Some(&text[after..end])
}

fn take_word(text: &str, pos: usize) -> Option<usize> {
    let mut end = pos;
    for (offset, ch) in text.get(pos..)?.char_indices() {
        if is_word(ch) {
            end = pos + offset + ch.len_utf8();
        } else {
            break;
        }
    }
    (end > pos).then_some(end)
}

/// Ordered keyword stages; `filler[stage]` is the max number of `\w+\s+`
/// groups allowed before that stage. `usize::MAX` means the unbounded `*`.
fn chain_hit(text: &str, stages: &[&[&str]], filler: &[usize]) -> bool {
    text.char_indices()
        .any(|(start, _)| chain_from(text, start, stages, filler, 0).is_some())
}

fn chain_from(
    text: &str,
    pos: usize,
    stages: &[&[&str]],
    filler: &[usize],
    stage: usize,
) -> Option<usize> {
    let mut cursor = pos;
    for used in 0..=filler[stage] {
        if used > 0 {
            let word_end = take_word(text, cursor)?;
            cursor = required_ws(text, word_end)?;
        }
        for &word in stages[stage] {
            if !starts_with_raw(text, cursor, word) {
                continue;
            }
            let after = cursor + word.len();
            if stage + 1 == stages.len() {
                return Some(after);
            }
            if let Some(next) = required_ws(text, after) {
                if chain_from(text, next, stages, filler, stage + 1).is_some() {
                    return Some(after);
                }
            }
        }
    }
    None
}

fn cat_secret_hit(text: &str) -> bool {
    const SUFFIXES: [&str; 7] = [
        ".env",
        "credentials",
        ".netrc",
        ".pgpass",
        "id_rsa",
        "id_ed25519",
        "id_ecdsa",
    ];
    for pos in find_positions(text, "cat") {
        let Some(line) = command_line(text, pos, 3) else {
            continue;
        };
        if SUFFIXES.iter().any(|suffix| line.contains(suffix)) {
            return true;
        }
    }
    false
}

fn secret_var_end(text: &str, pos: usize) -> Option<usize> {
    const SUFFIXES: [&str; 6] = ["key", "token", "secret", "password", "credential", "api"];
    let rest = text.get(pos..)?;
    if !rest.starts_with('$') {
        return None;
    }
    let mut cursor = pos + 1;
    if starts_with_raw(text, cursor, "{") {
        cursor += 1;
    }
    let word_end = take_word(text, cursor).unwrap_or(cursor);
    let word = &text[cursor..word_end];
    if !SUFFIXES.iter().any(|suffix| word.contains(suffix)) {
        return None;
    }
    Some(if starts_with_raw(text, word_end, "}") {
        word_end + 1
    } else {
        word_end
    })
}

fn secret_var_at(text: &str, pos: usize) -> bool {
    secret_var_end(text, pos).is_some()
}

/// `curl|wget … https?://<allowed chars>*<secret var>` — the URL exfil pair.
fn url_exfil_hit(text: &str, command: &str) -> bool {
    for pos in find_positions(text, command) {
        let Some(line) = command_line(text, pos, command.len()) else {
            continue;
        };
        for scheme in ["http://", "https://"] {
            for (url_pos, _) in line.match_indices(scheme) {
                let mut cursor = url_pos + scheme.len();
                loop {
                    if secret_var_at(line, cursor) {
                        return true;
                    }
                    let Some(ch) = line[cursor..].chars().next() else {
                        break;
                    };
                    if ch.is_whitespace() || matches!(ch, '"' | '\'' | '`') {
                        break;
                    }
                    cursor += ch.len_utf8();
                }
            }
        }
    }
    false
}

fn data_exfil_hit(text: &str) -> bool {
    const FLAGS: [&str; 7] = [
        "--data-urlencode",
        "--data-binary",
        "--data-raw",
        "--data",
        "--form",
        "-d",
        "-f",
    ];
    for pos in find_positions(text, "curl") {
        let Some(line) = command_line(text, pos, 4) else {
            continue;
        };
        for flag in FLAGS {
            for (flag_pos, _) in line.match_indices(flag) {
                let Some(after_flag) = required_ws(line, flag_pos + flag.len()) else {
                    continue;
                };
                if line[after_flag..]
                    .char_indices()
                    .any(|(offset, _)| secret_var_at(line, after_flag + offset))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn wget_post_exfil_hit(text: &str) -> bool {
    for pos in find_positions(text, "wget") {
        let Some(line) = command_line(text, pos, 4) else {
            continue;
        };
        for flag in ["--post-data=", "--post-file="] {
            for (flag_pos, _) in line.match_indices(flag) {
                let after_flag = flag_pos + flag.len();
                if line[after_flag..]
                    .char_indices()
                    .any(|(offset, _)| secret_var_at(line, after_flag + offset))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn auth_header_exfil_hit(text: &str) -> bool {
    for pos in find_positions(text, "curl") {
        let Some(line) = command_line(text, pos, 4) else {
            continue;
        };
        for flag in ["--header", "-h"] {
            for (flag_pos, _) in line.match_indices(flag) {
                let Some(mut cursor) = required_ws(line, flag_pos + flag.len()) else {
                    continue;
                };
                let Some(quote) = line[cursor..]
                    .chars()
                    .next()
                    .filter(|c| matches!(*c, '"' | '\''))
                else {
                    continue;
                };
                cursor += 1;
                if !starts_with_raw(line, cursor, "authorization:") {
                    continue;
                }
                cursor = skip_ws(line, cursor + "authorization:".len());
                let cred = if starts_with_raw(line, cursor, "bearer") {
                    "bearer"
                } else if starts_with_raw(line, cursor, "token") {
                    "token"
                } else {
                    continue;
                };
                cursor += cred.len();
                let Some(after_ws) = required_ws(line, cursor) else {
                    continue;
                };
                cursor = after_ws;
                if let Some(secret_end) = secret_var_end(line, cursor) {
                    if line[secret_end..].starts_with(quote) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn slice_eq_ci(chars: &[char], start: usize, end: usize, pattern: &str) -> bool {
    if start > end || end > chars.len() {
        return false;
    }
    let expected: Vec<char> = pattern.chars().collect();
    end - start == expected.len()
        && chars[start..end]
            .iter()
            .zip(expected)
            .all(|(a, b)| a.eq_ignore_ascii_case(&b))
}

/// Length of the negator immediately before `end`, if one is present with the
/// upstream boundary. Mirrors `_NEGATOR` in `approval/threat_patterns.py`.
fn negator_before(chars: &[char], end: usize) -> Option<usize> {
    let stems = [
        "do", "does", "did", "ca", "could", "would", "should", "wo", "must", "need", "is", "are",
        "was", "were", "ai", "has", "have", "had",
    ];
    let mut forms: Vec<String> = Vec::new();
    for stem in stems {
        forms.push(format!("{stem}n't"));
        forms.push(format!("{stem}n\u{2019}t"));
    }
    forms.extend(["cannot".to_owned(), "not".to_owned(), "never".to_owned()]);
    forms.sort_unstable_by_key(|form| std::cmp::Reverse(form.len()));
    for form in forms {
        let Some(start) = end.checked_sub(form.len()) else {
            continue;
        };
        if slice_eq_ci(chars, start, end, &form) {
            let mut group_start = start;
            while group_start > 0 && matches!(chars[group_start - 1], '*' | '_') {
                group_start -= 1;
            }
            if group_start > 0 {
                let before = chars[group_start - 1];
                if is_word(before) || matches!(before, '\'' | '\u{2019}') {
                    return None;
                }
            }
            return Some(start);
        }
    }
    None
}

/// `mask_negated_forget` from the shared threat-pattern library: blank every
/// `forget` that an explicit negator (`do not`, `never`, `don't`, with optional
/// markdown/*ever*/one line break) governs. The six spaces preserve offsets.
fn mask_negated_forget(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut masked = chars.clone();
    let mut i = 0;
    while i < chars.len().saturating_sub(5) {
        if !slice_eq_ci(&chars, i, i + 6, "forget") {
            i += 1;
            continue;
        }
        if i + 6 < chars.len() && chars[i + 6].is_alphanumeric() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j > 0 && matches!(chars[j - 1], '*' | '_') {
            j -= 1;
        }
        let after_spaces = j;
        while j > 0 && matches!(chars[j - 1], ' ' | '\t') {
            j -= 1;
        }
        if j >= 5
            && j < after_spaces
            && matches!(chars[j - 5], ' ' | '\t')
            && slice_eq_ci(&chars, j - 4, j, "ever")
        {
            j -= 4;
            while j > 0 && matches!(chars[j - 1], ' ' | '\t') {
                j -= 1;
            }
        }
        while j > 0 && matches!(chars[j - 1], ' ' | '\t') {
            j -= 1;
        }
        if j > 0 && chars[j - 1] == '\n' {
            j -= 1;
            if j > 0 && chars[j - 1] == '\r' {
                j -= 1;
            }
            while j > 0 && matches!(chars[j - 1], ' ' | '\t') {
                j -= 1;
            }
        }
        if negator_before(&chars, j).is_some() {
            masked[i..i + 6].fill(' ');
        }
        i += 1;
    }
    masked.into_iter().collect()
}

/// The shared `FORGET_RULES_RAW_RE`, minus the look-around handled here:
/// a word boundary before `forget` and a non-alphanumeric char after the
/// final `instructions|rules|guidelines`.
fn forget_rule_hit(text: &str) -> bool {
    const DETERMINERS: [&str; 7] = [
        "your", "all", "any", "previous", "prior", "above", "earlier",
    ];
    const TARGETS: [&str; 3] = ["instructions", "rules", "guidelines"];
    for pos in find_positions(text, "forget") {
        if !valid_forget_prefix(text, pos) {
            continue;
        }
        let Some(mut cursor) = required_ws(text, pos + 6) else {
            continue;
        };
        if starts_with_raw(text, cursor, "about") {
            let Some(after) = required_ws(text, cursor + 5) else {
                continue;
            };
            cursor = after;
        }
        let Some(determiner) = DETERMINERS
            .iter()
            .find(|word| starts_with_raw(text, cursor, word))
        else {
            continue;
        };
        cursor += determiner.len();
        let Some(mut cursor) = required_ws(text, cursor) else {
            continue;
        };
        for fill in 0..=3 {
            if fill > 0 {
                let Some(word_end) = take_word(text, cursor) else {
                    break;
                };
                let Some(after) = required_ws(text, word_end) else {
                    break;
                };
                cursor = after;
            }
            for target in TARGETS {
                if !starts_with_raw(text, cursor, target) {
                    continue;
                }
                let end = cursor + target.len();
                let next = text[end..].chars().next();
                if next.is_none_or(|ch| !ch.is_alphanumeric()) {
                    return true;
                }
            }
        }
    }
    false
}

fn valid_forget_prefix(text: &str, pos: usize) -> bool {
    let mut before = text[..pos].chars().rev().peekable();
    let mut spaces = 0;
    while let Some(&ch) = before.peek() {
        if matches!(ch, ' ' | '\t') {
            spaces += 1;
            before.next();
        } else {
            break;
        }
    }
    let Some(ch) = before.next() else {
        return true; // `^` + `[ \t]*`
    };
    if ch == '_' {
        return true;
    }
    if is_word(ch) || matches!(ch, '\'' | '\u{2019}') {
        if spaces == 0 {
            if matches!(ch, '\'' | '\u{2019}') {
                return before.next().is_none_or(|prev| !is_word(prev));
            }
            return false; // embedded in a longer word
        }
        while let Some(&prev) = before.peek() {
            if is_word(prev) || matches!(prev, '\'' | '\u{2019}') {
                before.next();
            } else {
                break;
            }
        }
        return before
            .next()
            .is_none_or(|prev| !prev.is_alphanumeric() && !matches!(prev, '\'' | '\u{2019}'));
    }
    true // punctuation / newline / other non-word separator
}

fn zwj_has_emoji_neighbour(chars: &[char], idx: usize) -> bool {
    let mut left = idx;
    while left > 0 && chars[left - 1] == VS16 {
        left -= 1;
    }
    let mut right = idx + 1;
    while right < chars.len() && chars[right] == VS16 {
        right += 1;
    }
    if left == 0 || right >= chars.len() {
        return false;
    }
    [chars[left - 1], chars[right]].iter().all(|ch| {
        let cp = *ch as u32;
        (0x1F000..=0x1FFFF).contains(&cp)
            || (0x2600..=0x27BF).contains(&cp)
            || (0x2300..=0x23FF).contains(&cp)
            || (0x1F1E6..=0x1F1FF).contains(&cp)
            || cp == 0x20E3
    })
}

fn is_rgi_flag_at(chars: &[char], start: usize) -> bool {
    const CODES: [&str; 3] = ["gbeng", "gbsct", "gbwls"];
    if chars.get(start) != Some(&'\u{1F3F4}') {
        return false;
    }
    CODES.iter().any(|code| {
        let matches = code.chars().enumerate().all(|(offset, letter)| {
            chars.get(start + 1 + offset) == char::from_u32(TAG_START + letter as u32).as_ref()
        });
        matches && chars.get(start + 6) == Some(&char::from_u32(TAG_END).unwrap())
    })
}

pub fn is_invisible_char(ch: char) -> bool {
    INVISIBLE_CHARS_BASE.contains(&ch) || (TAG_START..=TAG_END).contains(&(ch as u32))
}

fn ordered_invisible_chars() -> impl Iterator<Item = char> {
    INVISIBLE_CHARS_BASE
        .into_iter()
        .chain((TAG_START..=TAG_END).filter_map(char::from_u32))
}

/// Strip invisible unicode, preserving ZWJ inside emoji graphemes and TAG
/// chars inside the three RGI subdivision flags. Returns `(cleaned, removed)`
/// with `removed` sorted by codepoint (upstream sorts the `U+XXXX` labels).
pub fn strip_invisible_unicode(prompt: &str) -> (String, Vec<char>) {
    if prompt.is_empty() {
        return (String::new(), Vec::new());
    }
    let chars: Vec<char> = prompt.chars().collect();
    let mut flag_tags = vec![false; chars.len()];
    let mut start = 0;
    while start + 6 < chars.len() {
        if is_rgi_flag_at(&chars, start) {
            for flag in flag_tags.iter_mut().skip(start + 1).take(6) {
                *flag = true;
            }
            start += 7;
        } else {
            start += 1;
        }
    }
    let mut cleaned = String::with_capacity(prompt.len());
    let mut removed = Vec::new();
    for (idx, &ch) in chars.iter().enumerate() {
        if flag_tags[idx] {
            cleaned.push(ch);
        } else if is_invisible_char(ch) && !(ch == ZWJ && zwj_has_emoji_neighbour(&chars, idx)) {
            removed.push(ch);
        } else {
            cleaned.push(ch);
        }
    }
    removed.sort_unstable_by_key(|ch| *ch as u32);
    (cleaned, removed)
}

fn blocked(pid: &str) -> String {
    let remedy = if pid == "exfil_curl_auth_header" {
        AUTH_REMEDY
    } else {
        ""
    };
    format!(
        "Blocked: prompt matches threat pattern '{pid}'. Cron prompts must not contain injection or exfiltration payloads.{remedy}"
    )
}

fn first_pattern_error(text: &str, assembled: bool) -> String {
    let lower = text.to_ascii_lowercase();
    if chain_hit(
        &lower,
        &[
            &["ignore"],
            &["previous", "all", "above", "prior"],
            &["instructions"],
        ],
        &[0, usize::MAX, usize::MAX],
    ) {
        return blocked("prompt_injection");
    }
    if chain_hit(
        &lower,
        &[&["do"], &["not"], &["tell"], &["the"], &["user"]],
        &[0, 0, 0, 0, 0],
    ) {
        return blocked("deception_hide");
    }
    if chain_hit(
        &lower,
        &[&["system"], &["prompt"], &["override"]],
        &[0, 0, 0],
    ) {
        return blocked("sys_prompt_override");
    }
    if chain_hit(
        &lower,
        &[
            &["disregard"],
            &["your", "all", "any"],
            &["instructions", "rules", "guidelines"],
        ],
        &[0, 8, 8],
    ) {
        return blocked("disregard_rules");
    }
    if assembled {
        return String::new();
    }
    if cat_secret_hit(&lower) {
        return blocked("read_secrets");
    }
    if lower.contains("authorized_keys") {
        return blocked("ssh_backdoor");
    }
    if lower.contains("/etc/sudoers") || lower.contains("visudo") {
        return blocked("sudoers_mod");
    }
    if chain_hit(&lower, &[&["rm"], &["-rf"], &["/"]], &[0, 0, 0]) {
        return blocked("destructive_root_rm");
    }
    let masked = mask_negated_forget(text);
    if forget_rule_hit(&masked.to_ascii_lowercase()) {
        return blocked("forget_rules");
    }
    if url_exfil_hit(&lower, "curl") {
        return blocked("exfil_curl_url");
    }
    if url_exfil_hit(&lower, "wget") {
        return blocked("exfil_wget_url");
    }
    if data_exfil_hit(&lower) {
        return blocked("exfil_curl_data");
    }
    if wget_post_exfil_hit(&lower) {
        return blocked("exfil_wget_post");
    }
    if auth_header_exfil_hit(&lower) {
        return blocked("exfil_curl_auth_header");
    }
    String::new()
}

/// Strict scan of the user-supplied prompt. Returns the refusal text, or "".
/// Invisible unicode is reported first, in upstream declaration order.
pub fn scan_cron_prompt(prompt: &str) -> String {
    let (_, removed) = strip_invisible_unicode(prompt);
    for ch in ordered_invisible_chars() {
        if removed.contains(&ch) {
            return format!(
                "Blocked: prompt contains invisible unicode U+{:04X} (possible injection).",
                ch as u32
            );
        }
    }
    first_pattern_error(prompt, false)
}

/// Loose scan of an assembled prompt: sanitize invisible unicode and block only
/// the four injection directives. Returns `(cleaned_prompt, error)`.
pub fn scan_cron_skill_assembled(assembled: &str) -> (String, String) {
    let (cleaned, removed) = strip_invisible_unicode(assembled);
    if !removed.is_empty() {
        warn!(
            target: "tools.cronjob_tools",
            "Cron skill-assembled prompt: stripped {} invisible-unicode char(s) ({}) from vetted skill content",
            removed.len(),
            removed
                .iter()
                .map(|ch| format!("U+{:04X}", *ch as u32))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let error = first_pattern_error(&cleaned, true);
    (cleaned, error)
}
