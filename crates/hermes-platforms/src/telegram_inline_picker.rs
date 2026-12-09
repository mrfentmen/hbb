//! Telegram inline command picker (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/inline_picker.py` (99 LOC). The BotCommand menu is
//! capped, so inline mode exposes every dispatchable command; the first query token filters the
//! catalog and the rest becomes the command argument (`@bot plan migrate auth` -> `/plan migrate
//! auth`). Results are plain data: the adapter converts them to `InlineQueryResultArticle`.
//!
//! Divergence: upstream imports `telegram_bot_commands` and `_collect_gateway_skill_entries` from
//! `hermes_cli.commands_platforms`; this crate has no command registry, so the caller supplies
//! the three row tiers (core, plugin, skill) to [`collect_inline_catalog`]. Sanitizing, clamping,
//! deduplication, ranking, pagination and truncation are the real upstream algorithms. Upstream's
//! debug logging on a missing registry belongs to the host; this module never reads env or config.

use std::collections::HashSet;

/// Telegram hard limit: max 50 results per `answerInlineQuery` call.
pub const PAGE_SIZE: usize = 50;

/// Results depend on caller auth + installed skills: never share across users, keep short.
pub const CACHE_TIME_SECONDS: u64 = 10;

/// Upstream shared Telegram/Discord command-name limit.
const CMD_NAME_LIMIT: usize = 32;
/// Upstream inline result id cap.
const RESULT_ID_LIMIT: usize = 64;
/// Upstream inline description cap.
const DESCRIPTION_LIMIT: usize = 100;
/// Upstream inline message-text cap.
const MESSAGE_TEXT_LIMIT: usize = 4096;

/// One dispatchable command as `{name, description}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub name: String,
    pub description: String,
}

/// One PTB-free inline answer, before the adapter maps it to an article.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineResult {
    /// Offset-scoped, so ids stay unique across pages.
    pub id: String,
    pub title: String,
    pub description: String,
    pub message_text: String,
}

/// Every dispatchable command, first occurrence wins: core first (menu gating), then plugin and
/// skill rows with no cap. `plugin_rows` and `skill_rows` keep the order their registry supplies
/// (upstream: sorted plugin commands, then bundles, then alphabetically scanned skills).
pub fn collect_inline_catalog(
    core_rows: &[(&str, &str)],
    plugin_rows: &[(&str, &str)],
    skill_rows: &[(&str, &str)],
) -> Vec<CatalogEntry> {
    let mut seen = HashSet::new();
    let mut catalog = Vec::new();

    for (name, description) in sanitized_rows(core_rows, usize::MAX) {
        add_entry(&mut catalog, &mut seen, name, description);
    }
    // Reserved names are claimed before the next tier is clamped, exactly as upstream does.
    let plugin_entries =
        clamp_command_names(&sanitized_rows(plugin_rows, DESCRIPTION_LIMIT), &mut seen);
    for (name, description) in plugin_entries {
        add_entry(&mut catalog, &mut seen, name, description);
    }
    let skill_entries =
        clamp_command_names(&sanitized_rows(skill_rows, DESCRIPTION_LIMIT), &mut seen);
    for (name, description) in skill_entries {
        add_entry(&mut catalog, &mut seen, name, description);
    }
    catalog
}

/// Rank `catalog` against `term`: prefix > name-substring > description. An empty term returns
/// the full catalog in collection order (the "browse" view).
pub fn filter_catalog(catalog: &[CatalogEntry], term: &str) -> Vec<CatalogEntry> {
    let lowered = term.trim().to_lowercase();
    let term = lowered.trim_start_matches('/');
    if term.is_empty() {
        return catalog.to_vec();
    }
    let norm_term = term.replace('-', "_"); // hyphens/underscores are equivalent in dispatch
    let mut prefix = Vec::new();
    let mut name_sub = Vec::new();
    let mut desc_sub = Vec::new();
    for item in catalog {
        let norm_name = item.name.to_lowercase().replace('-', "_");
        if norm_name.starts_with(norm_term.as_str()) {
            prefix.push(item.clone());
        } else if norm_name.contains(norm_term.as_str()) {
            name_sub.push(item.clone());
        } else if item.description.to_lowercase().contains(term) {
            desc_sub.push(item.clone());
        }
    }
    prefix.extend(name_sub);
    prefix.extend(desc_sub);
    prefix
}

/// One page of inline results for `query`. `next_offset == ""` means the last page.
/// `None` offset is an absent client offset; malformed and negative values start at zero.
pub fn build_inline_results(
    query: &str,
    offset: Option<&str>,
    catalog: &[CatalogEntry],
) -> (Vec<InlineResult>, String) {
    build_inline_results_paged(query, offset, catalog, PAGE_SIZE)
}

/// [`build_inline_results`] with an explicit page size (upstream's keyword-only `page_size`).
pub fn build_inline_results_paged(
    query: &str,
    offset: Option<&str>,
    catalog: &[CatalogEntry],
    page_size: usize,
) -> (Vec<InlineResult>, String) {
    let trimmed = query.trim();
    let (term, args) = match trimmed.split_once(char::is_whitespace) {
        Some((first, rest)) => (first, rest.trim()),
        None => (trimmed, ""),
    };
    let matches = filter_catalog(catalog, term);
    let start = parse_offset(offset);
    let after = start.saturating_add(page_size);
    let next_offset = if matches.len() > after {
        after.to_string()
    } else {
        String::new()
    };
    let results = matches
        .iter()
        .skip(start)
        .take(page_size)
        .map(|item| {
            let title = format!("/{}", item.name);
            let message_text = if args.is_empty() {
                title.clone()
            } else {
                format!("{title} {args}")
            };
            InlineResult {
                id: truncate_chars(&format!("{start}:{}", item.name), RESULT_ID_LIMIT),
                title,
                description: truncate_chars(&item.description, DESCRIPTION_LIMIT),
                message_text: truncate_chars(&message_text, MESSAGE_TEXT_LIMIT),
            }
        })
        .collect();
    (results, next_offset)
}

fn add_entry(
    catalog: &mut Vec<CatalogEntry>,
    seen: &mut HashSet<String>,
    name: String,
    description: String,
) {
    if !name.is_empty() && seen.insert(name.clone()) {
        catalog.push(CatalogEntry { name, description });
    }
}

fn sanitized_rows(rows: &[(&str, &str)], desc_limit: usize) -> Vec<(String, String)> {
    rows.iter()
        .filter_map(|(name, description)| {
            let name = sanitize_telegram_name(name);
            (!name.is_empty()).then(|| (name, truncate_desc(description, desc_limit)))
        })
        .collect()
}

/// Telegram allows only `[a-z0-9_]`. A name that would lose letters (`中文helper` -> `helper`)
/// is omitted: it could not dispatch back to the registered command.
fn sanitize_telegram_name(raw: &str) -> String {
    let lowered = raw.to_lowercase().replace('-', "_");
    let mut kept = String::with_capacity(lowered.len());
    let mut invalid_alnum = false;
    for ch in lowered.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' {
            kept.push(ch);
        } else {
            invalid_alnum |= ch.is_alphanumeric();
        }
    }
    if invalid_alnum {
        return String::new();
    }
    let mut collapsed = String::with_capacity(kept.len());
    for ch in kept.chars() {
        if ch != '_' || !collapsed.ends_with('_') {
            collapsed.push(ch);
        }
    }
    collapsed.trim_matches('_').to_owned()
}

/// Clamp a menu description to `limit` chars with a `...` tail.
fn truncate_desc(desc: &str, limit: usize) -> String {
    if desc.chars().count() <= limit {
        return desc.to_owned();
    }
    let head: String = desc.chars().take(limit.saturating_sub(3)).collect();
    format!("{head}...")
}

/// Enforce the 32-char name limit: over-long names are truncated; on a collision with `reserved`
/// or an earlier entry a 31-char prefix + digit `0`-`9` is tried, then the entry is dropped.
fn clamp_command_names(
    rows: &[(String, String)],
    reserved: &mut HashSet<String>,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, description) in rows {
        let mut candidate = name.clone();
        if candidate.chars().count() > CMD_NAME_LIMIT {
            let prefix: String = candidate.chars().take(CMD_NAME_LIMIT).collect();
            candidate = if reserved.contains(&prefix) {
                let stem: String = candidate.chars().take(CMD_NAME_LIMIT - 1).collect();
                let alternative = (0..10)
                    .map(|digit| format!("{stem}{digit}"))
                    .find(|name| !reserved.contains(name));
                match alternative {
                    Some(name) => name,
                    None => continue,
                }
            } else {
                prefix
            };
        }
        if !reserved.insert(candidate.clone()) {
            continue;
        }
        out.push((candidate, description.clone()));
    }
    out
}

/// Client-controlled text: negatives must not slice the catalog from the tail.
fn parse_offset(offset: Option<&str>) -> usize {
    let Some(raw) = offset else {
        return 0;
    };
    let raw = raw.trim();
    let (negative, digits) = match raw.as_bytes().first() {
        Some(b'-') => (true, &raw[1..]),
        Some(b'+') => (false, &raw[1..]),
        _ => (false, raw),
    };
    let Some(magnitude) = parse_decimal(digits) else {
        return 0;
    };
    if negative {
        return 0;
    }
    usize::try_from(magnitude).unwrap_or(usize::MAX)
}

/// Python `int()` accepts single underscores between decimal digits.
fn parse_decimal(value: &str) -> Option<u128> {
    if value.is_empty() {
        return None;
    }
    let mut digits = String::with_capacity(value.len());
    let mut previous_was_digit = false;
    for ch in value.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            previous_was_digit = true;
        } else if ch == '_' && previous_was_digit {
            previous_was_digit = false;
        } else {
            return None;
        }
    }
    if previous_was_digit {
        digits.parse().ok()
    } else {
        None
    }
}

fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}
