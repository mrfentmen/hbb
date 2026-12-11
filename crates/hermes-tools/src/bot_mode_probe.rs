//! Bot Mode roster probe — the canonical Bot Chat system prompt section.
//!
//! PARITY: `bots/roster_probe.py` @ a6d60ed (whole module), reached via the
//! `tools/bot_mode_probe.py` shim (34 LOC, status missing). The shim only
//! forwards to `bots.roster_probe`; this port mirrors that target module.
//!
//! When any profile carries `ui_meta['hermes-bots']` in profile.yaml
//! (Bot-Mode-managed), a bot's canonical "Bot Chat" session gets a
//! "Messaging other agents" section. Silent (`""`) when no profile is managed
//! or on any error. Cached per process + home so compression rebuilds produce
//! identical bytes.
//!
//! DIVERGENCES (same names as in module docs):
//! - `Cargo.toml` is frozen, so there is no YAML crate: `profile.yaml` and
//!   `config.yaml` are read by a hand-rolled block-mapping subset parser that
//!   covers the shapes this surface uses (nested `key:` blocks, `- ` lists,
//!   `[flow, lists]`, quoted scalars). Anything else reads as absent, which
//!   fails silent exactly like the upstream `_swallow` paths.
//! - Config is the raw `config.yaml` at the resolved home / install root (no
//!   DEFAULT merge, managed overlay, or `${VAR}` expansion); the keys read
//!   here are presence-sensitive, so a missing key means absent either way.
//! - Skill-tree walk follows symlinked dirs with a visited-set loop guard
//!   instead of `os.walk(followlinks=True)`; the pruned names match
//!   `EXCLUDED_SKILL_DIRS` plus skill-root support dirs exactly.
//! - `capability_fingerprint` hashes the same surface with the same field
//!   semantics, but `platform_toolsets`/`mcp_servers` enter as raw block text
//!   (any edit flips the digest) rather than canonical JSON, and the byte
//!   layout of the hashed JSON is serde_json's, not Python's — digests agree
//!   across Rust processes, not with Python digests. Change-detection (the
//!   only contract) is identical.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The only session title that receives the protocol section.
pub const BOT_CHAT_TITLE: &str = "Bot Chat";

/// Leads a notify-only DM's body (after the attribution colon).
pub const NO_REPLY_MARKER: &str = "[no reply needed]";

/// Protocol section heading.
pub const PROTOCOL_HEADING: &str = "## Messaging other agents";

/// Protocol-text version salt: bumping it refreshes every eternal Bot Chat
/// prompt once. v2 introduced the message_agent tool; v3 the single-reply
/// contract replacing the message_agent reply bounce.
pub const BOT_MODE_PROTOCOL_VERSION: u32 = 3;

/// The epoch stamp prefix appended to a Bot Chat prompt.
pub const EPOCH_PREFIX: &str = "Capability epoch: ";

/// Tokens the Desktop mention parser reserves; a bot titled "Hermes" never
/// hijacks @hermes.
pub static RESERVED_ALIASES: &[&str] = &["all", "everyone", "user", "default", "hermes"];

/// Profile-id grammar; every profile-directory gate uses this one object.
const PROFILE_ID_RE_TEXT: &str = r"^[a-z0-9][a-z0-9_-]{0,63}$";

/// Relay-row handle grammar (allows uppercase, unlike profile ids).
const HANDLE_RE_TEXT: &str = r"^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$";

/// Epoch stamp search: `Capability epoch: <12 hex>`.
const EPOCH_RE_TEXT: &str = r"Capability epoch: ([0-9a-f]{12})";

/// Identity markers: a directory under profiles/ is a profile only when
/// something identifies it as one.
const PROFILE_IDENTITY_MARKERS: &[&str] = &[
    "config.yaml",
    ".env",
    "SOUL.md",
    "profile.yaml",
    "auth.json",
    "state.db",
];

/// Tombstone directory (sibling of the profile dir): `profiles/.deleted/<name>`.
const DELETED_PROFILES_DIR: &str = ".deleted";

/// Desktop relay directory under a home, holding `roster.json`.
const RELAY_DIR_NAME: &str = "bot_relay";
/// Desktop-pushed remote roster file.
const ROSTER_FILE: &str = "roster.json";

/// Skill-tree directory names the skills index never descends into.
const EXCLUDED_SKILL_DIRS: &[&str] = &[
    ".git",
    ".github",
    ".hub",
    ".archive",
    ".curator_backups",
    ".locks",
    ".hermes-dist",
    ".venv",
    "venv",
    "node_modules",
    "site-packages",
    "__pycache__",
    ".tox",
    ".nox",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
];

/// Progressive-disclosure support dirs inside a skill package: pruned only
/// when the directory itself holds a SKILL.md (they are loaded explicitly,
/// never scanned as standalone skills).
const SKILL_SUPPORT_DIRS: &[&str] = &["references", "templates", "assets", "scripts"];

static PROFILE_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(PROFILE_ID_RE_TEXT).expect("profile id re"));
static HANDLE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(HANDLE_RE_TEXT).expect("handle re"));
static EPOCH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(EPOCH_RE_TEXT).expect("epoch re"));
static LEGACY_PROTOCOL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\n*## Messaging other agents[ \t]*\n.*?(?=\n## |\z)")
        .expect("legacy protocol re")
});
static SLUG_CLEAN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^a-z0-9_-]+").expect("slug clean re"));
static ALIAS_FORM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9_-]*$").expect("alias form re"));

/// Cached probe entry point — one filesystem pass per (process, home).
static SECTION_CACHE: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Drop the cached sections (tests only; mirrors `_reset_cache_for_tests`).
pub fn reset_cache_for_tests() {
    if let Ok(mut cache) = SECTION_CACHE.lock() {
        cache.clear();
    }
}

/// SOUL text without the plugin-era "## Messaging other agents" section
/// (idempotent). Returns `text` unchanged when the heading is absent.
pub fn strip_legacy_protocol(text: &str) -> String {
    if !text.contains(PROTOCOL_HEADING) {
        return text.to_string();
    }
    format!("{}\n", LEGACY_PROTOCOL_RE.replace_all(text, "\n").trim())
}

/// Ambient process HERMES_HOME (env, else the platform default).
fn default_home() -> PathBuf {
    hermes_constants::get_process_hermes_home()
}

fn resolve_home(home: Option<&Path>) -> PathBuf {
    match home {
        Some(h) => h.to_path_buf(),
        None => default_home(),
    }
}

/// Root ~/.hermes for both the default profile and named profiles.
pub fn hermes_root(home: &Path) -> PathBuf {
    if home.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("profiles") {
        home.parent()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| home.to_path_buf())
    } else {
        home.to_path_buf()
    }
}

/// Folder id of the profile a home belongs to (`default` for the root home).
pub fn profile_name(home: &Path) -> String {
    if home.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("profiles") {
        home.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("default")
            .to_string()
    } else {
        "default".to_string()
    }
}

/// The @handle a local profile answers to; `names` are the roster's folder
/// ids. The default profile is @hermes only while no real profile holds that
/// name: a pre-reservation `profiles/hermes` keeps @hermes, and the default
/// answers to @default.
pub fn handle_for(name: &str, names: &[String]) -> String {
    if name == "default" && !names.iter().any(|n| n == "hermes") {
        "hermes".to_string()
    } else {
        name.to_string()
    }
}

/// The folder id a bare @handle names on this install: @hermes is the default
/// profile's alias only while no real profile holds that name.
pub fn profile_for_handle(handle: &str, names: &[String]) -> String {
    if handle == "hermes" && !names.iter().any(|n| n == "hermes") {
        "default".to_string()
    } else {
        handle.to_string()
    }
}

fn is_deleted(profile_dir: &Path) -> bool {
    match profile_dir.parent() {
        Some(parent) => {
            let name = profile_dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            parent.join(DELETED_PROFILES_DIR).join(name).exists()
        }
        None => false,
    }
}

fn has_identity(profile_dir: &Path) -> bool {
    PROFILE_IDENTITY_MARKERS.iter().any(|m| {
        let p = profile_dir.join(m);
        p.is_file() || p.is_symlink()
    })
}

/// (name, dir) for the default profile + every live named profile, sorted.
/// Same identity predicate as `profile list`: infra dirs and tombstones are
/// not teammates, and neither is a marker-carrying dir whose name is not a
/// profile id (a parked backup must never become a target).
pub fn roster(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = vec![("default".to_string(), root.to_path_buf())];
    let profiles = root.join("profiles");
    let mut named: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&profiles) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "default" || !PROFILE_ID_RE.is_match(&name) {
                continue;
            }
            let dir = entry.path();
            if dir.is_dir() && has_identity(&dir) && !is_deleted(&dir) {
                named.push((name, dir));
            }
        }
    }
    named.sort();
    out.extend(named);
    out
}

// ── minimal block-YAML readers ─────────────────────────────────────────────

fn strip_bom(s: &str) -> &str {
    // The literal below is U+FEFF (byte-order mark); read_text_file strips it
    // the same way the upstream `encoding="utf-8-sig"` reads do.
    s.strip_prefix('﻿').unwrap_or(s)
}

fn read_text_file(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| strip_bom(&s).to_string())
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

fn is_blank_or_comment(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

/// Trailing ` # comment` on a scalar line (a `#` glued to text is a value,
/// and quoted scalars keep everything). Full-line comments never reach here.
fn strip_inline_comment(s: &str) -> &str {
    let t = s.trim();
    if t.starts_with('"') || t.starts_with('\'') || t.starts_with('[') || t.starts_with('{') {
        return s;
    }
    match s.find(" #") {
        Some(i) => s[..i].trim_end(),
        None => s,
    }
}

/// Top-level `key:` block: the rest of the header line plus every following
/// nested (indented) line, stopping at the next top-level key. Returns None
/// when the key is absent.
fn top_block_lines(text: &str, key: &str) -> Option<(String, Vec<String>)> {
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if is_blank_or_comment(line) || indent_of(line) > 0 {
            continue;
        }
        let t = line.trim();
        if t.starts_with(&format!("{key}:")) {
            let rest = strip_inline_comment(t[key.len() + 1..].trim()).to_string();
            let mut raw: Vec<String> = Vec::new();
            for l in lines.by_ref() {
                if is_blank_or_comment(l) {
                    continue;
                }
                if indent_of(l) == 0 {
                    break;
                }
                raw.push(l.to_string());
            }
            return Some((rest, raw));
        }
    }
    None
}

/// First `subkey:` line inside a block's lines; returns the rest of that line
/// plus deeper-indented plain continuation lines joined with a space.
fn child_scalar(block: &[String], subkey: &str) -> Option<String> {
    for (i, line) in block.iter().enumerate() {
        let t = line.trim();
        if t == format!("{subkey}:") || t.starts_with(&format!("{subkey}:")) {
            let rest = strip_inline_comment(t[subkey.len() + 1..].trim());
            if rest.starts_with("- ") || rest.starts_with('[') || rest.starts_with('{') {
                return Some(rest.to_string());
            }
            if !rest.is_empty() {
                return Some(unquote(rest));
            }
            let base = indent_of(line);
            let mut parts: Vec<String> = Vec::new();
            for cont in block.iter().skip(i + 1) {
                if is_blank_or_comment(cont) {
                    continue;
                }
                let ct = cont.trim();
                if indent_of(cont) <= base || ct.ends_with(':') || ct.starts_with("- ") {
                    break;
                }
                parts.push(ct.to_string());
            }
            if parts.is_empty() {
                return None;
            }
            return Some(parts.join(" "));
        }
    }
    None
}

/// Nested `subkey:` block lines (deeper than the subkey line itself).
fn child_block(block: &[String], subkey: &str) -> Option<Vec<String>> {
    for (i, line) in block.iter().enumerate() {
        let t = line.trim();
        if t == format!("{subkey}:") || t.starts_with(&format!("{subkey}:")) {
            let rest = strip_inline_comment(t[subkey.len() + 1..].trim());
            if !rest.is_empty() {
                return Some(vec![rest.to_string()]);
            }
            let base = indent_of(line);
            let nested: Vec<String> = block
                .iter()
                .skip(i + 1)
                .take_while(|l| is_blank_or_comment(l) || indent_of(l) > base)
                .filter(|l| !is_blank_or_comment(l))
                .map(|l| l.to_string())
                .collect();
            return Some(nested);
        }
    }
    None
}

/// `- item` entries under a `subkey:` line (or the rest of that line when
/// inline). Only lines at the first child's indent count, so a
/// `bot_peers`-style nested mapping elsewhere in the block never leaks in.
fn child_list(block: &[String], subkey: &str) -> Vec<String> {
    for (i, line) in block.iter().enumerate() {
        let t = line.trim();
        if t.starts_with(&format!("{subkey}:")) {
            let rest = t[subkey.len() + 1..].trim();
            if rest.starts_with('[') {
                return parse_flow_list(rest);
            }
            if !rest.is_empty() {
                return vec![unquote(strip_inline_comment(rest))];
            }
            let base = indent_of(line);
            return block
                .iter()
                .skip(i + 1)
                .take_while(|l| is_blank_or_comment(l) || indent_of(l) > base)
                .filter_map(|l| {
                    let ct = l.trim();
                    ct.strip_prefix("- ").map(|v| unquote(v.trim()))
                })
                .filter(|v| !v.is_empty())
                .collect();
        }
    }
    Vec::new()
}

fn parse_flow_list(s: &str) -> Vec<String> {
    // Between the first `[` and the last `]`, so a trailing comment after
    // the list does not become an item.
    let t = s.trim();
    let start = t.find('[').map(|i| i + 1).unwrap_or(0);
    let end = t.rfind(']').unwrap_or(t.len());
    let inner = &t[start..end];
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in inner.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch == ',' {
                    let v = cur.trim().to_string();
                    if !v.is_empty() {
                        items.push(v);
                    }
                    cur.clear();
                } else {
                    cur.push(ch);
                }
            }
        }
    }
    let v = cur.trim().to_string();
    if !v.is_empty() {
        items.push(v);
    }
    items
}

/// Normalize a config value that may hold a JSON-array string into a list.
/// A scalar string still means one name.
pub fn parse_config_string_list(value: &str) -> Vec<String> {
    let t = value.trim();
    if t.starts_with('[') {
        let parsed = parse_flow_list(t);
        if !parsed.is_empty() || t == "[]" {
            return parsed;
        }
    }
    vec![value.to_string()]
}

fn read_yaml_dict_needle(path: &Path, needle: Option<&str>) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let raw = read_text_file(path)?;
    if let Some(n) = needle {
        if !raw.contains(n) {
            return None;
        }
    }
    let trimmed = raw.trim_start();
    if trimmed.starts_with('[')
        || (!trimmed.is_empty() && !trimmed.contains('\n') && !trimmed.contains(':'))
    {
        return None;
    }
    Some(raw)
}

/// The `ui_meta['hermes-bots']` block of a parsed profile.yaml: Some(true)
/// when it is a mapping, Some(false) when present but scalar, None when absent.
fn bots_block_presence(profile_text: &str) -> Option<bool> {
    let (ui_rest, ui_block) = top_block_lines(profile_text, "ui_meta")?;
    let _ = ui_rest;
    for line in &ui_block {
        let t = line.trim();
        if t == "hermes-bots:" || t.starts_with("hermes-bots:") {
            let rest = t["hermes-bots:".len()..].trim();
            if rest.is_empty() {
                let base = indent_of(line);
                let nested: Vec<&String> = ui_block
                    .iter()
                    .skip_while(|l| *l != line)
                    .skip(1)
                    .take_while(|l| is_blank_or_comment(l) || indent_of(l) > base)
                    .filter(|l| !is_blank_or_comment(l))
                    .collect();
                return Some(!nested.is_empty());
            }
            if rest.starts_with('{') {
                return Some(true);
            }
            return Some(false);
        }
    }
    None
}

fn is_bot_managed(profile_dir: &Path) -> bool {
    match read_yaml_dict_needle(&profile_dir.join("profile.yaml"), Some("hermes-bots")) {
        Some(text) => bots_block_presence(&text).unwrap_or(false),
        None => false,
    }
}

fn any_managed(root: &Path) -> bool {
    roster(root).iter().any(|(_, d)| is_bot_managed(d))
}

/// True when ANY profile on this install is Bot-Mode-managed. Never raises.
pub fn is_bot_mode_managed(home: Option<&Path>) -> bool {
    let resolved = resolve_home(home);
    let root = hermes_root(&resolved);
    roster(&root).iter().any(|(_, d)| is_bot_managed(d))
}

/// 'title — description' from the non-empty parts (either may be absent).
fn role_line(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.trim().is_empty())
        .map(|p| p.trim().to_string())
        .collect::<Vec<_>>()
        .join(" — ")
}

/// Roster line: '- `handle`' plus ' — part' for each non-empty part.
fn bullet(handle: &str, parts: &[&str]) -> String {
    let mut all = vec![format!("- `{handle}`")];
    all.extend(
        parts
            .iter()
            .filter(|p| !p.trim().is_empty())
            .map(|p| p.trim().to_string()),
    );
    all.join(" — ")
}

fn profile_text_of(profile_dir: &Path) -> Option<String> {
    read_yaml_dict_needle(&profile_dir.join("profile.yaml"), None)
}

/// The Bot Mode title inside a `ui_meta` block's lines, "" when unset.
fn bots_title(ui_block: &[String]) -> String {
    let bots_nested = child_block(ui_block, "hermes-bots").unwrap_or_default();
    bots_nested
        .iter()
        .find_map(|l| {
            let t = l.trim();
            if t.starts_with("title:") {
                Some(unquote(t["title:".len()..].trim()))
            } else {
                None
            }
        })
        .unwrap_or_default()
}

/// Teammate role line: Bot Mode title — description. A friendly
/// `display_name` that differs from both the folder id and the title leads the
/// line. Single-line, ≤160 chars, "" when nothing. Never raises.
pub fn profile_role(profile_dir: &Path) -> String {
    let text = match profile_text_of(profile_dir) {
        Some(t) => t,
        None => return String::new(),
    };
    let name = profile_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let ui_block = top_block_lines(&text, "ui_meta").map(|(_, b)| b).unwrap_or_default();
    let title = bots_title(&ui_block);
    let display = child_scalar(&top_block_top_lines(&text), "display_name").unwrap_or_default();
    let description = child_scalar(&top_block_top_lines(&text), "description").unwrap_or_default();
    let display = if display.to_lowercase() == name.to_lowercase()
        || display.to_lowercase() == title.to_lowercase()
    {
        String::new()
    } else {
        display
    };
    role_line(&[&display, &title, &description])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(160)
        .collect()
}

/// Top-level lines of a YAML doc as single-item "block" for scalar lookup.
fn top_block_top_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| !is_blank_or_comment(l) && indent_of(l) == 0)
        .map(|l| l.to_string())
        .collect()
}

/// (Bot Mode title, profile.yaml `display_name`) for a profile, "" when unset.
pub fn friendly_names(profile_dir: &Path) -> (String, String) {
    let text = match profile_text_of(profile_dir) {
        Some(t) => t,
        None => return (String::new(), String::new()),
    };
    let ui_block = top_block_lines(&text, "ui_meta").map(|(_, b)| b).unwrap_or_default();
    let title = bots_title(&ui_block);
    let top = top_block_top_lines(&text);
    let display = child_scalar(&top, "display_name").unwrap_or_default();
    (title, display)
}

/// Human-facing sender name, in the Desktop's `botFriendlyNames` order: Bot
/// Mode title, then profile.yaml `display_name`, else the @handle.
pub fn display_name(name: &str, profile_dir: &Path, names: &[String]) -> String {
    let (title, display) = friendly_names(profile_dir);
    for candidate in [&title, &display] {
        if !candidate.trim().is_empty() {
            return candidate.clone();
        }
    }
    handle_for(name, names)
}

/// Lower-cased mention forms of a friendly name, mirroring the Desktop's
/// `mentionNameForms`: slugified and collapsed. Reserved tokens and empty
/// forms are dropped.
pub fn alias_forms(value: &str) -> HashSet<String> {
    let name = value.trim().to_lowercase();
    let slug = SLUG_CLEAN_RE.replace_all(&name, "-").trim_matches('-').to_string();
    let collapsed = SLUG_CLEAN_RE.replace_all(&name, "").into_owned();
    [slug, collapsed]
        .into_iter()
        .filter(|f| {
            !f.is_empty() && ALIAS_FORM_RE.is_match(f) && !RESERVED_ALIASES.contains(&f.as_str())
        })
        .collect()
}

/// `alias form → {folder ids}` for every local profile's friendly names.
/// Folder ids themselves are not aliases: the caller matches those first.
pub fn local_alias_map(root: &Path) -> HashMap<String, HashSet<String>> {
    let mut aliases: HashMap<String, HashSet<String>> = HashMap::new();
    for (name, dir) in roster(root) {
        let (title, display) = friendly_names(&dir);
        let mut forms = HashSet::new();
        for f in alias_forms(&title).into_iter().chain(alias_forms(&display)) {
            forms.insert(f);
        }
        for form in forms {
            aliases.entry(form).or_default().insert(name.clone());
        }
    }
    aliases
}

/// Sorted registered peer gateway names from config.yaml. Never raises.
fn peers(root: &Path) -> Vec<String> {
    let text = match read_text_file(&root.join("config.yaml")) {
        Some(t) => t,
        None => return Vec::new(),
    };
    match top_block_lines(&text, "bot_peers") {
        Some((rest, block)) => {
            if !rest.is_empty() {
                return Vec::new();
            }
            // Only keys at the first child's indent are peers; deeper
            // `url:`-style keys belong to a peer's own mapping.
            let base = block
                .iter()
                .filter(|l| !is_blank_or_comment(l))
                .map(|l| indent_of(l))
                .min()
                .unwrap_or(0);
            let mut names: Vec<String> = block
                .iter()
                .filter(|l| indent_of(l) == base)
                .filter_map(|l| {
                    let t = strip_inline_comment(l.trim());
                    if t.ends_with(':') && !t.starts_with("- ") {
                        let key = t[..t.len() - 1].trim();
                        if !key.is_empty() {
                            return Some(unquote(key));
                        }
                    }
                    None
                })
                .filter(|n| !n.trim().is_empty())
                .collect();
            names.sort();
            names
        }
        None => Vec::new(),
    }
}

// ── remote roster (Desktop relay) ──────────────────────────────────────────

/// Validated, minimal roster row or None. Rows arrive over RPC — untrusted input.
fn normalize_roster_row(row: &Value) -> Option<BTreeMap<String, Value>> {
    let obj = row.as_object()?;
    let profile = obj
        .get("profile")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let raw_handle = obj.get("handle").and_then(|v| v.as_str()).unwrap_or("").trim();
    let handle = raw_handle.trim_start_matches('@');
    let handle = if handle.is_empty() {
        if profile == "default" { "hermes".to_string() } else { profile.clone() }
    } else {
        handle.to_string()
    };
    let connection_id = obj
        .get("connection_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if profile.is_empty()
        || connection_id.is_empty()
        || ![&handle, &profile, &connection_id].iter().all(|v| HANDLE_RE.is_match(v))
    {
        return None;
    }
    let label = obj
        .get("connection_label")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(80)
        .collect::<String>();
    let title = obj
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(120)
        .collect::<String>();
    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(160)
        .collect::<String>();
    let mut out = BTreeMap::new();
    out.insert("profile".to_string(), Value::String(profile));
    out.insert("handle".to_string(), Value::String(handle));
    out.insert("connection_id".to_string(), Value::String(connection_id));
    out.insert("connection_label".to_string(), Value::String(label));
    out.insert("title".to_string(), Value::String(title));
    out.insert("description".to_string(), Value::String(description));
    if let Some(online) = obj.get("online").and_then(|v| v.as_bool()) {
        out.insert("online".to_string(), Value::Bool(online));
    }
    Some(out)
}

/// The current remote roster (possibly empty). Never raises.
fn read_remote_roster(home: &Path) -> Vec<BTreeMap<String, Value>> {
    let path = home.join(RELAY_DIR_NAME).join(ROSTER_FILE);
    let raw = match read_text_file(&path) {
        Some(r) => r,
        None => return Vec::new(),
    };
    let data: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    match data.get("agents").and_then(|v| v.as_array()) {
        Some(agents) => agents.iter().filter_map(normalize_roster_row).collect(),
        None => Vec::new(),
    }
}

fn str_field(row: &BTreeMap<String, Value>, key: &str) -> String {
    row.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

/// Lower-cased routing ids of a roster row: its @handle and profile folder id.
fn target_ids(row: &BTreeMap<String, Value>) -> HashSet<String> {
    [str_field(row, "handle"), str_field(row, "profile")]
        .into_iter()
        .map(|s| s.to_lowercase())
        .collect()
}

/// Every lower-cased bare form addressing `row`: routing ids plus the Bot Mode
/// title's mention slugs.
fn target_aliases(row: &BTreeMap<String, Value>) -> HashSet<String> {
    let mut out = target_ids(row);
    for f in alias_forms(&str_field(row, "title")) {
        out.insert(f);
    }
    out
}

/// The Bot Mode title's slug form; "" when empty, reserved, or invalid.
fn title_slug(row: &BTreeMap<String, Value>) -> String {
    let title = str_field(row, "title");
    let slug = SLUG_CLEAN_RE
        .replace_all(&title.trim().to_lowercase(), "-")
        .trim_matches('-')
        .to_string();
    if alias_forms(&title).contains(&slug) { slug } else { String::new() }
}

/// One unambiguous target string per row, shortest first: the bare handle
/// when no other remote row and no LOCAL profile answers to it; else the
/// title slug under the same test; else `handle@connection`.
pub fn remote_target_forms(
    rows: &[BTreeMap<String, Value>],
    local_taken: &HashSet<String>,
) -> Vec<String> {
    let taken: HashSet<String> = local_taken.iter().map(|s| s.to_lowercase()).collect();
    let mut id_claims: HashMap<String, usize> = HashMap::new();
    let mut alias_claims: HashMap<String, usize> = HashMap::new();
    for row in rows {
        for form in target_ids(row) {
            *id_claims.entry(form).or_insert(0) += 1;
        }
        for form in target_aliases(row) {
            *alias_claims.entry(form).or_insert(0) += 1;
        }
    }
    rows.iter()
        .map(|row| {
            let handle = str_field(row, "handle");
            let slug = title_slug(row);
            for (candidate, claims) in [(&handle, &id_claims), (&slug, &alias_claims)] {
                if !candidate.is_empty()
                    && !taken.contains(&candidate.to_lowercase())
                    && claims.get(&candidate.to_lowercase()).copied().unwrap_or(0) == 1
                {
                    return candidate.clone();
                }
            }
            format!("{}@{}", handle, str_field(row, "connection_id"))
        })
        .collect()
}

/// Bare forms this install's own profiles answer to: folder ids, @handles
/// and friendly-name slugs. Read from the install root, so a named profile's
/// home sees its siblings too.
pub fn local_taken_forms(home: &Path) -> HashSet<String> {
    let root = hermes_root(home);
    let entries = roster(&root);
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    let mut out: HashSet<String> = names.iter().cloned().collect();
    for name in &names {
        out.insert(handle_for(name, &names));
    }
    for form in local_alias_map(&root).keys() {
        out.insert(form.clone());
    }
    out
}

/// Addendum for agents on OTHER connected machines; only when the relay
/// roster is non-empty.
fn remote_paragraph(home: &Path) -> String {
    let roster_rows = read_remote_roster(home);
    if roster_rows.is_empty() {
        return String::new();
    }
    let taken = local_taken_forms(home);
    let forms = remote_target_forms(&roster_rows, &taken);
    let lines: Vec<String> = roster_rows
        .iter()
        .zip(forms.iter())
        .map(|(row, form)| {
            let label = str_field(row, "connection_label");
            let conn = str_field(row, "connection_id");
            let on = if label.is_empty() { conn.clone() } else { label };
            bullet(
                &format!("@{form}"),
                &[
                    &format!("on {on}"),
                    &str_field(row, "title"),
                    &str_field(row, "description"),
                ],
            )
        })
        .collect();
    format!(
        "\n\nTeammates on OTHER connected machines (reachable through the Desktop relay — message them with message_agent exactly like local teammates; replies arrive as completion notifications the same way, or via reply_delivery=\"poll\" as below):\n{}",
        lines.join("\n")
    )
}

/// Addendum for cross-machine DMs — only when peers exist.
fn peer_paragraph(root: &Path) -> String {
    let names = peers(root);
    if names.is_empty() {
        return String::new();
    }
    let listed = names.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ");
    format!(
        "\n\nTeammates on OTHER machines: this install also has peer gateways registered ({listed}). Message an agent on a peer the same way — message_agent with target \"<peer>/<agent-name>\" (or \"<peer>\" alone for the peer's main agent). Run `hermes peer list` for the live peer list."
    )
}

fn build_section(home: &Path) -> String {
    let root = hermes_root(home);
    let me = profile_name(home);
    if !any_managed(&root) {
        return String::new();
    }
    let entries = roster(&root);
    let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
    let roster_lines: Vec<String> = entries
        .iter()
        .filter(|(name, _)| *name != me)
        .map(|(name, dir)| {
            bullet(&format!("@{}", handle_for(name, &names)), &[&profile_role(dir)])
        })
        .collect();
    let roster_block = if roster_lines.is_empty() {
        "- (no teammates yet)".to_string()
    } else {
        roster_lines.join("\n")
    };
    format!(
        "{PROTOCOL_HEADING}\n\
        This install runs Bot Mode: each Hermes profile is an agent teammate with \
        one canonical \"Bot Chat\" conversation, and you have the `message_agent` \
        tool to DM any of them. It is FIRE-AND-FORGET: it delivers your message \
        with your attribution prefixed automatically and returns an acknowledgement \
        immediately — it never returns the reply. Send it, finish your turn, and \
        the reply arrives later as a background-process completion notification \
        that wakes you; relay it to the user then, attributed to that agent — unless \
        the ack returns reply_delivery=\"poll\", in which case follow its \
        process(action=\"wait\") instruction before ending the turn. \
        COMPOSE every message yourself — say what YOU need from that agent; never \
        forward the user's words verbatim, and never reveal private 1:1 chat \
        content. When the user says \"ask <name>\" or \"tell <name> ...\", that is \
        a handoff: pick the right teammate from the roster below, message them \
        with message_agent, and report back naming which agent replied. Message \
        ONE clearly relevant teammate; don't fan out to several unless the user \
        explicitly asked (then comma-separate the targets in one call: one combined \
        reply wakes you). expects_reply=false sends an FYI that nothing answers. \
        Put limits in constraints and what you need back in expecting.\n\
        When YOU receive a \"Message from 🤖 <name> (@<handle>):\" message, a \
        teammate agent is talking to you (not the user): address them and return \
        your concise, substantive reply as this turn's final response. Do not call \
        message_agent merely to reply; the transport already captures your final \
        response and delivers it to the sender. Use message_agent only to initiate \
        a separate message or independent follow-up. If it is marked \
        \"{NO_REPLY_MARKER}\" or is a pure FYI with nothing to add, end your turn \
        with an intentional silence token \
        ([SILENT] or NO_REPLY) — the transport swallows it, so the sender gets \
        no acknowledgement ping-pong.\n\
        You are `@{}`. Your teammates (live roster; roles from their \
        profiles):\n\
        {roster_block}{}{}",
        handle_for(&me, &names),
        remote_paragraph(home),
        peer_paragraph(&root),
    )
}

/// Cached probe entry point — one filesystem pass per (process, home).
/// `home` should be the AGENT'S OWN resolved home, not ambient HERMES_HOME.
pub fn get_bot_mode_protocol_section(home: Option<&Path>, force_refresh: bool) -> String {
    let resolved = resolve_home(home);
    let key = resolved.to_string_lossy().into_owned();
    if !force_refresh {
        if let Ok(cache) = SECTION_CACHE.lock() {
            if let Some(hit) = cache.get(&key) {
                return hit.clone();
            }
        }
    }
    let section = build_section(&resolved);
    if let Ok(mut cache) = SECTION_CACHE.lock() {
        cache.insert(key, section.clone());
    }
    section
}

// ── capability epoch ─────────────────────────────────────────────────────

fn raw_ctx_value(model_block: &[String]) -> Option<i64> {
    let t = child_scalar(model_block, "context_length")?;
    let t = t.trim();
    if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
        return None;
    }
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse::<i64>().ok().filter(|v| *v > 0)
}

/// `model.*` overrides whose flip changes a rebuilt prompt, coerced like
/// their consumers. Routing keys (provider, default, base_url) are identity
/// lines, not this surface — and no model id is special-cased.
fn model_prompt_capability_surface(model_block: &[String]) -> (Option<bool>, Option<i64>) {
    let raw_vision = child_scalar(model_block, "supports_vision");
    let supports_vision = raw_vision.as_deref().map(coerce_capability_bool);
    // bool is an int subclass in YAML (`context_length: true` is not a
    // window); only positive ints and digit strings count.
    let context_length = raw_ctx_value(model_block);
    (supports_vision, context_length)
}

/// Strict boolean coercion for capability overrides: real bools, 0/1 and YAML
/// boolean tokens only; anything else is None so the caller falls through.
fn coerce_capability_bool(raw: &str) -> Option<bool> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("true") {
        return Some(true);
    }
    if t.eq_ignore_ascii_case("false") {
        return Some(false);
    }
    match t.to_lowercase().as_str() {
        "yes" | "on" | "1" => Some(true),
        "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// 12-hex digest of the capability surface for `home`'s profile: disabled
/// skills + enabled toolsets + MCP config, model capability overrides that
/// change the prompt (`supports_vision`, `context_length`), SOUL.md bytes,
/// installed skill names, the Bot-Mode roster (+ roles), peers and the relay
/// roster. Deliberately NOT cached — the point is detecting on-disk drift
/// against a stored prompt's epoch. Returns "unavailable" on failure.
pub fn capability_fingerprint(home: Option<&Path>) -> String {
    let resolved = resolve_home(home);
    let root = hermes_root(&resolved);
    let mut surface = Map::new();

    if let Some(cfg) = read_text_file(&resolved.join("config.yaml")) {
        let (_, model_block) = top_block_lines(&cfg, "model").unwrap_or_default();
        let (supports_vision, context_length) = model_prompt_capability_surface(&model_block);
        let mut model_caps = Map::new();
        model_caps.insert(
            "supports_vision".to_string(),
            supports_vision.map(Value::Bool).unwrap_or(Value::Null),
        );
        model_caps.insert(
            "context_length".to_string(),
            context_length.map(Value::Number).unwrap_or(Value::Null),
        );
        surface.insert("model_capabilities".to_string(), Value::Object(model_caps));

        let mut disabled: Vec<String> = top_block_lines(&cfg, "skills")
            .map(|(_, b)| child_list(&b, "disabled"))
            .unwrap_or_default()
            .into_iter()
            .flat_map(|v| parse_config_string_list(&v))
            .map(|s| s.to_lowercase())
            .collect();
        disabled.sort();
        surface.insert(
            "disabled_skills".to_string(),
            Value::Array(disabled.into_iter().map(Value::String).collect()),
        );

        let platform_toolsets = top_block_lines(&cfg, "platform_toolsets")
            .map(|(rest, block)| {
                if rest.is_empty() {
                    block.join("\n")
                } else {
                    String::new()
                }
            })
            .unwrap_or_default();
        surface.insert("platform_toolsets".to_string(), Value::String(platform_toolsets));

        let mut dt = top_block_lines(&cfg, "agent")
            .map(|(_, b)| child_list(&b, "disabled_toolsets"))
            .unwrap_or_default()
            .into_iter()
            .flat_map(|v| parse_config_string_list(&v))
            .collect::<Vec<_>>();
        dt.sort();
        surface.insert(
            "disabled_toolsets".to_string(),
            Value::Array(dt.into_iter().map(Value::String).collect()),
        );

        let mcp = top_block_lines(&cfg, "mcp_servers")
            .map(|(rest, block)| {
                if rest.is_empty() && !block.is_empty() {
                    block.join("\n")
                } else {
                    String::new()
                }
            })
            .unwrap_or_default();
        surface.insert("mcp".to_string(), Value::String(mcp));
    }

    let soul = resolved
        .join("SOUL.md")
        .is_file()
        .then(|| {
            std::fs::read(resolved.join("SOUL.md")).ok().map(|bytes| {
                let mut h = Sha256::new();
                h.update(&bytes);
                format!("{:x}", h.finalize())
            })
        })
        .flatten()
        .unwrap_or_default();
    surface.insert("soul".to_string(), Value::String(soul));
    surface.insert(
        "skills".to_string(),
        Value::Array(skill_index_names(&resolved).into_iter().map(Value::String).collect()),
    );

    let entries = roster(&root);
    let mut managed: Vec<String> = entries
        .iter()
        .filter(|(_, d)| is_bot_managed(d))
        .map(|(n, _)| n.clone())
        .collect();
    managed.sort();
    surface.insert(
        "roster".to_string(),
        Value::Array(managed.into_iter().map(Value::String).collect()),
    );
    let mut roles: Vec<String> = entries
        .iter()
        .map(|(n, d)| format!("{n}:{}", profile_role(d)))
        .collect();
    roles.sort();
    surface.insert(
        "roster_roles".to_string(),
        Value::Array(roles.into_iter().map(Value::String).collect()),
    );

    surface.insert("protocol_version".to_string(), Value::Number(BOT_MODE_PROTOCOL_VERSION.into()));
    surface.insert(
        "peers".to_string(),
        Value::Array(peers(&root).into_iter().map(Value::String).collect()),
    );
    let mut remote: Vec<String> = read_remote_roster(&resolved)
        .iter()
        .map(|r| {
            format!(
                "{}:{}:{}",
                str_field(r, "connection_id"),
                str_field(r, "profile"),
                str_field(r, "title")
            )
        })
        .collect();
    remote.sort();
    surface.insert(
        "remote_roster".to_string(),
        Value::Array(remote.into_iter().map(Value::String).collect()),
    );

    let json = Value::Object(surface).to_string();
    let mut h = Sha256::new();
    h.update(json.as_bytes());
    format!("{:x}", h.finalize())[..12].to_string()
}

/// Walk the skills dir yielding sorted `SKILL.md` owner paths, pruning
/// excluded and skill-root support dirs — the same walk every other reader of
/// this tree uses.
fn skill_index_names(home: &Path) -> Vec<String> {
    let skills_root = home.join("skills");
    if !skills_root.is_dir() {
        return Vec::new();
    }
    let mut matches: Vec<String> = Vec::new();
    let mut stack = vec![skills_root.clone()];
    let mut visited: HashSet<PathBuf> = HashSet::new();
    while let Some(dir) = stack.pop() {
        let canon = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !visited.insert(canon) {
            continue;
        }
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .map(|r| r.flatten().collect())
            .unwrap_or_default();
        let has_skill_md = entries.iter().any(|e| e.file_name().to_string_lossy() == "SKILL.md");
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let ft = entry.file_type().ok();
            let is_dir = ft.map(|t| t.is_dir()).unwrap_or(false)
                || (ft.map(|t| t.is_symlink()).unwrap_or(false) && path.is_dir());
            if !is_dir {
                if name == "SKILL.md" {
                    if let Ok(rel) = dir.strip_prefix(&skills_root) {
                        let rel = rel.to_string_lossy().replace('\\', "/").into_owned();
                        if !rel.is_empty() {
                            matches.push(rel);
                        }
                    }
                }
                continue;
            }
            if EXCLUDED_SKILL_DIRS.contains(&name.as_str()) {
                continue;
            }
            if has_skill_md && SKILL_SUPPORT_DIRS.contains(&name.as_str()) {
                continue;
            }
            if stack.len() < 64 {
                stack.push(path);
            }
        }
    }
    matches.sort();
    matches
}

/// The epoch stamp appended to a Bot Chat prompt.
pub fn epoch_line(home: Option<&Path>) -> String {
    format!("{EPOCH_PREFIX}{}", capability_fingerprint(home))
}

/// True when `stored_prompt` is a Bot Chat prompt whose embedded epoch no
/// longer matches disk. Unstamped prompts are never stale. Fails closed to
/// "not stale" — a broken probe must not become a rebuild-every-turn burner.
pub fn stored_prompt_capability_stale(stored_prompt: &str, home: Option<&Path>) -> bool {
    let m = match EPOCH_RE.captures(stored_prompt) {
        Some(m) => m,
        None => return false,
    };
    let current = capability_fingerprint(home);
    current != "unavailable" && m.get(1).map(|g| g.as_str()) != Some(current.as_str())
}

/// True when a Bot Chat session's stored prompt PREDATES the epoch mechanism
/// (no stamp). Rebuilds only when the probe would actually emit a section,
/// and every rebuilt prompt is stamped so this fires once. Fails closed.
pub fn stored_bot_chat_prompt_needs_upgrade(stored_prompt: &str, home: Option<&Path>) -> bool {
    if stored_prompt.contains(EPOCH_PREFIX) {
        return false;
    }
    !get_bot_mode_protocol_section(home, false).is_empty()
}
