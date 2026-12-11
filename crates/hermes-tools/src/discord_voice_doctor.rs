//! Discord Voice Doctor — diagnostic checks for voice channel support.
//!
//! PARITY: scripts/discord-voice-doctor.py @ a6d60ed (396 LOC, ported 1:1
//! for the observable surfaces; process/network effects stay behind the same
//! call shapes upstream uses).
//!
//! The script checks Python packages, system tools (opus, ffmpeg),
//! environment variables, `config.yaml` STT/TTS providers, the
//! `gateway_voice_mode.json` state file, and Discord bot permissions.
//! This module owns the pure evaluation, formatting, and file/HTTP helpers
//! so the checks are unit-testable without a token, a guild, or a mic.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - `import discord` / `import nacl` / `import davey` probes become
//!   [`probe_packages`] over an injected `import_available` closure.
//!   Production passes [`python_import_probe_key`]; tests inject fakes.
//! - `discord.opus.load_opus` mutates interpreter state; here
//!   [`resolve_opus_library`] / [`first_existing_opus_candidate`] only
//!   resolve the path a host would load, without touching process state.
//! - `hermes_cli.env_loader.load_hermes_dotenv` becomes the minimal
//!   `KEY=VALUE` reader [`parse_dotenv_text`] / [`load_dotenv_file`]
//!   (blank lines, `#` comments, `export ` prefix, single/double quotes;
//!   no shell expansion). Full dotenv merge lives in the CLI crate.
//! - `hermes_yaml.safe_load` becomes the minimal section/provider scan
//!   [`parse_voice_config`]; only `stt.provider` / `tts.provider` are read.
//!   Full YAML merge and defaults live in the CLI config crate.
//! - Discord HTTP uses reqwest blocking with the upstream timeouts
//!   (5 s bot/guilds, 3 s username lookup); transport failures map to the
//!   same warn paths (`timeout`, `cannot reach`, `HTTP {code}`).

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Green check symbol (upstream `OK`).
pub const OK: &str = "\x1b[92m✓\x1b[0m";
/// Red cross symbol (upstream `FAIL`).
pub const FAIL: &str = "\x1b[91m✗\x1b[0m";
/// Yellow bang symbol (upstream `WARN`).
pub const WARN: &str = "\x1b[93m!\x1b[0m";

/// Base URL for Discord REST calls (upstream hard-codes the v10 paths).
pub const DISCORD_API_BASE: &str = "https://discord.com/api/v10";
/// Timeout for bot-login and guild-list calls (upstream `timeout=5`).
pub const DISCORD_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout for per-user username resolution (upstream `timeout=3`).
pub const DISCORD_USER_TIMEOUT: Duration = Duration::from_secs(3);

/// Default STT provider when `config.yaml` omits `stt.provider`.
pub const DEFAULT_STT_PROVIDER: &str = "local";
/// Default TTS provider when `config.yaml` omits `tts.provider`.
pub const DEFAULT_TTS_PROVIDER: &str = "edge";

/// Platform opus fallback paths, in upstream probe order.
pub const OPUS_FALLBACK_PATHS: &[&str] = &[
    "/opt/homebrew/lib/libopus.dylib",
    "/usr/local/lib/libopus.dylib",
    "/usr/lib/x86_64-linux-gnu/libopus.so.0",
    "/usr/lib/aarch64-linux-gnu/libopus.so.0",
    "/usr/lib/libopus.so",
    "/usr/lib64/libopus.so",
];

/// Voice permission name and bit, in upstream table order (already bit-sorted).
pub const VOICE_PERMS: &[(&str, u32)] = &[
    ("Priority Speaker", 8),
    ("Stream", 9),
    ("View Channel", 10),
    ("Send Messages", 11),
    ("Embed Links", 14),
    ("Attach Files", 15),
    ("Read Message History", 16),
    ("Connect", 20),
    ("Speak", 21),
    ("Mute Members", 22),
    ("Deafen Members", 23),
    ("Move Members", 24),
    ("Use VAD", 25),
    ("Send Voice Messages", 46),
];

/// Permissions that fail a guild when missing (upstream `REQUIRED_PERMS`).
pub const REQUIRED_VOICE_PERMS: &[&str] = &["Connect", "Speak", "View Channel", "Send Messages"];

/// Mask a secret: first 4 chars plus `*` padding, or `****` when short.
///
/// PARITY: upstream `mask` — `****` when empty or shorter than 8 chars,
/// else `value[:4]` plus one `*` per remaining char (length in chars).
pub fn mask(value: &str) -> String {
    let len = value.chars().count();
    if len < 8 {
        return "****".to_string();
    }
    let head: String = value.chars().take(4).collect();
    format!("{head}{}", "*".repeat(len - 4))
}

/// Mask a bot username: first 3 chars plus `*` padding.
///
/// PARITY: `bot_name[:3] + '*' * (len(bot_name) - 3)`; short names pass
/// through unchanged (negative repeat is empty in Python).
pub fn mask_username(name: &str) -> String {
    let len = name.chars().count();
    if len <= 3 {
        return name.to_string();
    }
    let head: String = name.chars().take(3).collect();
    format!("{head}{}", "*".repeat(len - 3))
}

/// Render one `check()` line: `  {OK|FAIL} {label}` plus `  ({detail})`.
///
/// PARITY: upstream `check` (symbol, label, optional detail).
pub fn format_check(label: &str, ok: bool, detail: &str) -> String {
    let symbol = if ok { OK } else { FAIL };
    if detail.is_empty() {
        format!("  {symbol} {label}")
    } else {
        format!("  {symbol} {label}  ({detail})")
    }
}

/// Render one `warn()` line: `  {!} {label}` plus `  ({detail})`.
///
/// PARITY: upstream `warn`.
pub fn format_warn(label: &str, detail: &str) -> String {
    if detail.is_empty() {
        format!("  {WARN} {label}")
    } else {
        format!("  {WARN} {label}  ({detail})")
    }
}

/// Render a section header (upstream prints a leading blank line).
///
/// PARITY: upstream `section`.
pub fn section_title(title: &str) -> String {
    format!("\n\x1b[1m{title}\x1b[0m")
}

/// Render the `main()` banner block.
pub fn header_block() -> String {
    let rule = "=".repeat(50);
    format!(
        "\n\x1b[1m{rule}\x1b[0m\n\x1b[1m  Discord Voice Doctor\x1b[0m\n\x1b[1m{rule}\x1b[0m"
    )
}

/// Render the `main()` separator rule.
pub fn separator_line() -> String {
    format!("\x1b[1m{}\x1b[0m", "-".repeat(50))
}

/// Render the `main()` summary block.
pub fn summary_block(all_ok: bool) -> String {
    if all_ok {
        format!("  {OK} \x1b[92mAll checks passed — voice mode ready!\x1b[0m")
    } else {
        format!("  {FAIL} \x1b[91mSome checks failed — fix issues above.\x1b[0m")
    }
}

/// Presence of the Python packages the doctor probes.
///
/// PARITY: `check_packages` import attempts; `nacl_aead` is the
/// `nacl.secret.Aead(bytes(32))` construction check (needs >= 1.5.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PackageReport {
    pub discord: bool,
    pub nacl: bool,
    pub nacl_aead: bool,
    pub davey: bool,
    pub faster_whisper: bool,
    pub edge_tts: bool,
    pub elevenlabs_sdk: bool,
}

impl PackageReport {
    /// Critical path: discord.py + PyNaCl(Aead) + davey (upstream `ok`).
    pub fn critical_ok(&self) -> bool {
        self.discord && self.nacl && self.nacl_aead && self.davey
    }
}

/// Build a [`PackageReport`] from an import probe.
///
/// The probe receives `discord`, `nacl`, `nacl.aead`, `davey`,
/// `faster_whisper`, `edge_tts`, `elevenlabs`. Production passes
/// [`python_import_probe_key`]; tests inject fakes.
pub fn probe_packages(import_available: &dyn Fn(&str) -> bool) -> PackageReport {
    PackageReport {
        discord: import_available("discord"),
        nacl: import_available("nacl"),
        nacl_aead: import_available("nacl") && import_available("nacl.aead"),
        davey: import_available("davey"),
        faster_whisper: import_available("faster_whisper"),
        edge_tts: import_available("edge_tts"),
        elevenlabs_sdk: import_available("elevenlabs"),
    }
}

/// Real `python3 -c "import …"` probe for one [`probe_packages`] key.
///
/// `nacl.aead` runs the upstream construction check
/// (`nacl.secret.Aead(bytes(32))`); every other key imports by name.
/// Any spawn failure, non-zero exit, or missing `python3` is `false`.
pub fn python_import_probe_key(key: &str) -> bool {
    let code = if key == "nacl.aead" {
        "import nacl.secret; nacl.secret.Aead(bytes(32))".to_string()
    } else {
        format!("import {key}")
    };
    Command::new("python3")
        .arg("-c")
        .arg(code)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Resolve the opus library a host would load.
///
/// PARITY: `ctypes.util.find_library("opus")` first, then the six
/// platform fallback paths in order. Returns the `find_library` hit when
/// non-empty, else the first fallback where `exists` holds.
pub fn resolve_opus_library(
    find_library: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    if let Some(hit) = find_library {
        if !hit.is_empty() {
            return Some(hit.to_string());
        }
    }
    for candidate in OPUS_FALLBACK_PATHS {
        if exists(candidate) {
            return Some((*candidate).to_string());
        }
    }
    None
}

/// First fallback opus path present on this filesystem, if any.
pub fn first_existing_opus_candidate() -> Option<String> {
    resolve_opus_library(None, &|p| Path::new(p).is_file())
}

/// `shutil.which`-equivalent over explicit directories (test seam).
pub fn find_executable_in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let cand = dir.join(name);
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let exec = fs::metadata(&cand)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false);
                if exec {
                    return Some(cand);
                }
            }
            #[cfg(windows)]
            {
                let ext = cand
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com") {
                    return Some(cand);
                }
                // Extensionless Unix-style binaries on PATH still count.
                return Some(cand);
            }
        }
    }
    None
}

/// First executable `name` on `PATH`, or `None`.
pub fn which_binary(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = env::split_paths(&path).collect();
    find_executable_in_dirs(name, &dirs)
}

/// Aggregate the system-tools verdict.
///
/// PARITY: opus failure fails only when discord.py is present (otherwise
/// the opus line is a skipped warn); ffmpeg missing always fails.
pub fn system_ok(discord_available: bool, opus_ok: bool, ffmpeg_found: bool) -> bool {
    (!discord_available || opus_ok) && ffmpeg_found
}

/// Split `DISCORD_ALLOWED_USERS` on commas, trimming and dropping empties.
///
/// PARITY: `[u.strip() for u in allowed.split(",") if u.strip()]`.
pub fn parse_allowed_users(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
        .collect()
}

/// Display label for one allowed user id.
///
/// PARITY: `mask(uid)`, or `{username} ({mask(uid)})` once resolved.
pub fn label_for_user_id(uid: &str, username: Option<&str>) -> String {
    match username {
        Some(name) => format!("{name} ({})", mask(uid)),
        None => mask(uid),
    }
}

/// Environment-variable verdict (upstream `check_env_vars` return flag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvReport {
    pub token_present: bool,
    pub allowed_count: usize,
    pub groq_present: bool,
    pub eleven_present: bool,
    pub ok: bool,
}

/// Evaluate the raw env values (upstream `ok` is token presence only;
///
/// missing allow-list / Groq / ElevenLabs keys are warns, not failures).
pub fn evaluate_env(token: &str, allowed_raw: &str, groq_key: &str, eleven_key: &str) -> EnvReport {
    let token_present = !token.is_empty();
    EnvReport {
        token_present,
        allowed_count: parse_allowed_users(allowed_raw).len(),
        groq_present: !groq_key.is_empty(),
        eleven_present: !eleven_key.is_empty(),
        ok: token_present,
    }
}

/// Minimal `KEY=VALUE` dotenv parse (blank lines, `#` comments,
/// `export ` prefix, one layer of single/double quotes; no expansion).
pub fn parse_dotenv_text(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.replace('\u{FEFF}', "").lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_string();
        if key.is_empty() {
            continue;
        }
        let mut value = value.trim().to_string();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = value[1..value.len() - 1].to_string();
        }
        // Inline comments outside quotes end the value.
        if let Some(hash) = value.find('#') {
            let before = value[..hash].trim_end();
            if !before.contains('"') && !before.contains('\'') {
                value = before.to_string();
            }
        }
        out.insert(key, value.trim().to_string());
    }
    out
}

/// Read a dotenv file into a map; missing/unreadable files read as empty
/// (fail-open, like the upstream `except ImportError: pass` path).
pub fn load_dotenv_file(path: &Path) -> HashMap<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => parse_dotenv_text(&text),
        Err(_) => HashMap::new(),
    }
}

/// Resolve `HERMES_HOME` from an explicit override or a home directory.
pub fn hermes_home_from_override(explicit: Option<&str>, fallback_home: &str) -> PathBuf {
    match explicit {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(fallback_home).join(".hermes"),
    }
}

/// Resolve this process's Hermes home (`HERMES_HOME` or `~/.hermes`).
pub fn hermes_home() -> PathBuf {
    if let Ok(dir) = env::var("HERMES_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".hermes")
}

/// `.env` path under a Hermes home.
pub fn env_file_path(hermes_home: &Path) -> PathBuf {
    hermes_home.join(".env")
}

/// `config.yaml` path under a Hermes home.
pub fn config_path(hermes_home: &Path) -> PathBuf {
    hermes_home.join("config.yaml")
}

/// `gateway_voice_mode.json` path under a Hermes home.
pub fn voice_mode_path(hermes_home: &Path) -> PathBuf {
    hermes_home.join("gateway_voice_mode.json")
}

/// STT/TTS provider selection read from `config.yaml` text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceConfig {
    pub stt_provider: String,
    pub tts_provider: String,
}

/// Extract `stt.provider` / `tts.provider` from YAML text.
///
/// Minimal indentation scan (top-level `stt:` / `tts:` section, then an
/// indented `provider:` key; strips quotes, `!` tags, and `#` comments).
/// Missing values fall back to `local` (STT) / `edge` (TTS), matching the
/// upstream `.get("provider", …)` defaults.
pub fn parse_voice_config(text: &str) -> VoiceConfig {
    VoiceConfig {
        stt_provider: parse_provider_from_yaml_text(text, "stt")
            .unwrap_or_else(|| DEFAULT_STT_PROVIDER.to_string()),
        tts_provider: parse_provider_from_yaml_text(text, "tts")
            .unwrap_or_else(|| DEFAULT_TTS_PROVIDER.to_string()),
    }
}

/// Extract one section's `provider` value from YAML text, if present.
pub fn parse_provider_from_yaml_text(text: &str, section: &str) -> Option<String> {
    let mut current: Option<String> = None;
    for raw in text.replace('\u{FEFF}', "").lines() {
        let trimmed_end = raw.trim_end();
        if trimmed_end.trim().is_empty()
            || trimmed_end.trim_start().starts_with('#')
            || trimmed_end.trim_start().starts_with("---")
        {
            continue;
        }
        let indent = trimmed_end.len() - trimmed_end.trim_start().len();
        let line = trimmed_end.trim();
        if indent == 0 && line.ends_with(':') {
            let name = line[..line.len() - 1].trim().to_string();
            current = Some(name);
            continue;
        }
        if current.as_deref() != Some(section) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() != "provider" {
            continue;
        }
        let mut value = value.trim();
        // Strip a trailing comment outside quotes.
        if let Some(hash) = value.find('#') {
            value = value[..hash].trim();
        }
        // Strip YAML tags like `!foo`.
        if let Some(tag_end) = value.find(char::is_whitespace) {
            if value.starts_with('!') {
                value = value[tag_end..].trim();
            }
        }
        value = value.trim_matches(|c| c == '"' || c == '\'').trim();
        if value.is_empty() || value == "~" || value.eq_ignore_ascii_case("null") {
            return None;
        }
        return Some(value.to_string());
    }
    None
}

/// Provider/key mismatch warnings for a parsed config.
///
/// PARITY: the four upstream `warn("… is missing")` lines, in order.
pub fn config_warnings(
    stt_provider: &str,
    tts_provider: &str,
    groq_present: bool,
    eleven_present: bool,
    mistral_present: bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if stt_provider == "groq" && !groq_present {
        warnings.push("STT config says groq but GROQ_API_KEY is missing".to_string());
    }
    if stt_provider == "mistral" && !mistral_present {
        warnings.push("STT config says mistral but MISTRAL_API_KEY is missing".to_string());
    }
    if tts_provider == "elevenlabs" && !eleven_present {
        warnings.push("TTS config says elevenlabs but ELEVENLABS_API_KEY is missing".to_string());
    }
    if tts_provider == "mistral" && !mistral_present {
        warnings.push("TTS config says mistral but MISTRAL_API_KEY is missing".to_string());
    }
    warnings
}

/// Voice-mode state counts (`on` / `off` / total).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VoiceModeSummary {
    pub on: usize,
    pub off: usize,
    pub total: usize,
}

/// Count `gateway_voice_mode.json` modes.
///
/// PARITY: `off` counts values `== "off"`, `on` counts values `== "all"`,
/// `total` counts every entry. Non-object JSON is a parse error (upstream
/// warns `parse error`).
pub fn summarize_voice_mode_json(text: &str) -> Result<VoiceModeSummary, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "parse error".to_string())?;
    let map = value.as_object().ok_or_else(|| "parse error".to_string())?;
    let mut summary = VoiceModeSummary {
        on: 0,
        off: 0,
        total: map.len(),
    };
    for value in map.values() {
        match value.as_str() {
            Some("off") => summary.off += 1,
            Some("all") => summary.on += 1,
            _ => {}
        }
    }
    Ok(summary)
}

/// Render the voice-mode state line detail (`{on} on, {off} off, …`).
pub fn format_voice_mode_detail(summary: &VoiceModeSummary) -> String {
    format!(
        "{} on, {} off, {} total",
        summary.on, summary.off, summary.total
    )
}

/// Bit number for a voice permission name, if known.
pub fn voice_perm_bit(name: &str) -> Option<u32> {
    VOICE_PERMS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, bit)| *bit)
}

/// True when the permission integer carries `bit`.
pub fn has_perm(perms: u64, bit: u32) -> bool {
    perms & (1u64 << bit) != 0
}

/// True when the permission integer carries Administrator (bit 3).
pub fn is_admin(perms: u64) -> bool {
    has_perm(perms, 3)
}

/// Per-guild permission verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildVerdict {
    pub name: String,
    pub admin: bool,
    /// Every known voice permission the guild grants, bit-ordered.
    pub has: Vec<String>,
    /// Required permissions the guild lacks, bit-ordered.
    pub missing: Vec<String>,
}

/// Evaluate one guild's permission integer.
///
/// PARITY: admins pass with all permissions; otherwise `has` lists every
/// granted voice permission while `missing` lists only the absent
/// `REQUIRED_PERMS`.
pub fn evaluate_guild(name: &str, perms: u64) -> GuildVerdict {
    if is_admin(perms) {
        return GuildVerdict {
            name: name.to_string(),
            admin: true,
            has: VOICE_PERMS
                .iter()
                .map(|(n, _)| (*n).to_string())
                .collect(),
            missing: Vec::new(),
        };
    }
    let mut has = Vec::new();
    for (perm_name, bit) in VOICE_PERMS {
        if has_perm(perms, *bit) {
            has.push((*perm_name).to_string());
        }
    }
    let mut missing = Vec::new();
    for (perm_name, bit) in VOICE_PERMS {
        if REQUIRED_VOICE_PERMS.contains(perm_name) && !has_perm(perms, *bit) {
            missing.push((*perm_name).to_string());
        }
    }
    GuildVerdict {
        name: name.to_string(),
        admin: false,
        has,
        missing,
    }
}

/// Render one guild line (admin / missing / granted shapes).
pub fn format_guild_line(verdict: &GuildVerdict) -> String {
    if verdict.admin {
        return format!("    {OK} {}: Administrator (all permissions)", verdict.name);
    }
    if !verdict.missing.is_empty() {
        return format!(
            "    {FAIL} {}: missing {}",
            verdict.name,
            verdict.missing.join(", ")
        );
    }
    format!("    {OK} {}: {}", verdict.name, verdict.has.join(", "))
}

/// One guild entry from the Discord guilds endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildInfo {
    pub name: String,
    pub permissions: u64,
}

/// Parse the bot-login response username.
///
/// PARITY: `GET /users/@me` → `bot["username"]`; malformed JSON is an
/// error (the caller warns `check failed` / `parse error`).
pub fn parse_bot_username(body: &str) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "parse error".to_string())?;
    value
        .get("username")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "parse error".to_string())
}

/// Parse the guild-list response.
///
/// PARITY: `GET /users/@me/guilds` → `{name, permissions}` per entry;
/// `permissions` accepts numbers or numeric strings (upstream `int(…)`).
pub fn parse_guilds(body: &str) -> Result<Vec<GuildInfo>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "parse error".to_string())?;
    let items = value.as_array().ok_or_else(|| "parse error".to_string())?;
    let mut guilds = Vec::with_capacity(items.len());
    for item in items {
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "parse error".to_string())?;
        let permissions = match item.get("permissions") {
            Some(serde_json::Value::Number(n)) => n
                .as_u64()
                .ok_or_else(|| "parse error".to_string())?,
            Some(serde_json::Value::String(s)) => {
                s.parse::<u64>().map_err(|_| "parse error".to_string())?
            }
            _ => return Err("parse error".to_string()),
        };
        guilds.push(GuildInfo {
            name: name.to_string(),
            permissions,
        });
    }
    Ok(guilds)
}

fn discord_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(DISCORD_TIMEOUT)
        .connect_timeout(DISCORD_TIMEOUT)
        .build()
        .map_err(|e| e.to_string())
}

fn map_discord_transport(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "Discord API timeout".to_string();
    }
    if error.is_connect() {
        return "cannot reach Discord API".to_string();
    }
    error.to_string()
}

/// Fetch the bot username (`GET /users/@me`).
///
/// Maps 401 to `invalid token (401)` and other non-200 codes to
/// `HTTP {code}`, matching the upstream login lines.
pub fn fetch_bot_username(token: &str) -> Result<String, String> {
    let client = discord_client()?;
    let resp = client
        .get(format!("{DISCORD_API_BASE}/users/@me"))
        .header("Authorization", format!("Bot {token}"))
        .send()
        .map_err(map_discord_transport)?;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().map_err(map_discord_transport)?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    if status == 401 {
        return Err("invalid token (401)".to_string());
    }
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    parse_bot_username(&body)
}

/// Fetch the bot guild list (`GET /users/@me/guilds`).
pub fn fetch_guilds(token: &str) -> Result<Vec<GuildInfo>, String> {
    let client = discord_client()?;
    let resp = client
        .get(format!("{DISCORD_API_BASE}/users/@me/guilds"))
        .header("Authorization", format!("Bot {token}"))
        .send()
        .map_err(map_discord_transport)?;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().map_err(map_discord_transport)?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    parse_guilds(&body)
}

/// Resolve a Discord user id to a username (`GET /users/{id}`, 3 s).
///
/// Returns `None` on any failure (upstream swallows per-user errors and
/// keeps the masked id label).
pub fn fetch_discord_username(token: &str, user_id: &str) -> Option<String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(DISCORD_USER_TIMEOUT)
        .connect_timeout(DISCORD_USER_TIMEOUT)
        .build()
        .ok()?;
    let resp = client
        .get(format!("{DISCORD_API_BASE}/users/{user_id}"))
        .header("Authorization", format!("Bot {token}"))
        .send()
        .ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    let bytes = resp.bytes().ok()?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    serde_json::from_str::<serde_json::Value>(&body)
        .ok()?
        .get("username")?
        .as_str()
        .map(|s| s.to_string())
}

/// Combine the four section verdicts exactly like `main()`.
///
/// Config warnings never fail the run (upstream only `&=`s packages,
/// system, env, and bot permissions).
pub fn overall_ok(packages_ok: bool, system_ok: bool, env_ok: bool, bot_ok: bool) -> bool {
    packages_ok && system_ok && env_ok && bot_ok
}
