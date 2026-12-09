//! Session-transcript slash commands — `/new`, `/resume`, `/branch`, `/title`,
//! `/save`, `/undo`, `/retry`, `/topic`, `/compress`, `/discard`.
//!
//! PARITY: `gateway/slash_commands_session.py` @ a6d60ed (1,459 LOC) and the
//! three pure helpers it delegates to: `gateway/slash_commands_branch_thread.py`
//! (branch destination), `hermes_cli/session_listing.py` (parse/format) and
//! `agent/conversation_compression_manual.py` / `hermes_cli/partial_compress.py`
//! (compression flags and preview).
//!
//! Upstream is an async mixin bound to a live `GatewayRunner`, `AIAgent`,
//! platform adapters and a persistence handle. Those objects belong to layers
//! this crate does not own yet, so this module ports the *decisions* the
//! handlers make — argument parsing, origin/ownership guards, admission
//! counting, reply composition and the session/listing shapes — over frozen
//! input values. The owning runner keeps the writes, hook emission, provider
//! calls and Telegram API calls; nothing here pretends those happened.
//!
//! Divergences (RULES §2), all local to this module:
//! - `SessionSource`/`SessionRow` are typed values. Python's dynamic
//!   `getattr(..., "") or ""` normalization happens at the caller's boundary;
//!   missing fields are empty strings here.
//! - Exception paths in upstream become `None`/`Err` results; callers fail
//!   closed exactly where upstream catches and falls through.
//! - Token estimation (`estimate_request_tokens_rough`) and full secret
//!   redaction (`agent.redact`) are separate ledger rows. The preview takes an
//!   already estimated token count; the compression UI boundary masks the
//!   credential shapes it can identify instead of calling the redaction engine.
//! - The ephemeral flag of `/new`'s reply is a runner concern; the reply text
//!   returned here is the exact message body.

use serde_json::Value;

/// PARITY: `Platform` values the session commands compare.
pub const TELEGRAM: &str = "telegram";
pub const DISCORD: &str = "discord";
pub const SLACK: &str = "slack";
pub const MATRIX: &str = "matrix";

/// PARITY: `_DM_CHAT_TYPES` (`gateway/slash_commands_session.py` line 38).
pub const DM_CHAT_TYPES: &[&str] = &["dm", "direct", "private"];
/// PARITY: `_BRANCH_COPIED_FIELDS` (line 40) — the columns a child row inherits.
pub const BRANCH_COPIED_FIELDS: &[&str] = &[
    "content",
    "tool_calls",
    "tool_call_id",
    "finish_reason",
    "reasoning",
    "reasoning_content",
    "reasoning_details",
    "codex_reasoning_items",
    "codex_message_items",
    "timestamp",
    "data_use",
];
/// PARITY: `BRANCH_THREAD_PLATFORMS` (`gateway/slash_commands_branch_thread.py`).
pub const BRANCH_THREAD_PLATFORMS: &[&str] = &[DISCORD, TELEGRAM, SLACK, MATRIX];
/// PARITY: `BRANCH_HERE_FLAG`.
pub const BRANCH_HERE_FLAG: &str = "--here";
/// PARITY: `_RESET_CLEANUP_TIMEOUT_S`.
pub const RESET_CLEANUP_TIMEOUT_S: f64 = 30.0;
/// PARITY: `agent.conversation_compression_manual.MIN_MESSAGES`.
pub const MIN_COMPRESS_MESSAGES: usize = 4;
/// PARITY: `agent.conversation_compression_manual.AGGRESSIVE_UNSUPPORTED`.
pub const AGGRESSIVE_UNSUPPORTED: &str = "--aggressive is not supported; use '/compress here [N]' to keep only recent exchanges, or /undo to drop turns.";
/// PARITY: `DEFAULT_KEEP_LAST` / `MAX_KEEP_LAST` in `partial_compress.py`.
pub const DEFAULT_KEEP_LAST: usize = 2;
pub const MAX_KEEP_LAST: usize = 100;
/// PARITY: `gateway/slash_commands_session.py` line 785 (undo preview length).
pub const UNDO_PREVIEW_CHARS: usize = 200;

/// PARITY: `hermes_cli/session_export.py::SAVE_USAGE`.
pub const SAVE_USAGE: &str = "/save — export the current session to a file\nUsage: /save <format> [filename] [redact]\n\nFormats:\n  json    full session snapshot (canonical export shape)\n  md      readable Markdown transcript\n  html    standalone single-file HTML page (shareable, no dependencies)\n\nOptions:\n  filename   optional output name/path (default: auto-named;\n             CLI saves under ~/.hermes/sessions/saved/)\n  redact     scrub API keys, tokens, and credentials before writing\n\nExamples:\n  /save json\n  /save html\n  /save md notes.md\n  /save html session.html redact";

/// PARITY: `t("gateway.shared.history_unreadable")`.
pub const HISTORY_UNREADABLE: &str = "⚠️ I can't read this conversation's history right now (your earlier messages exist but cannot be loaded). Run `hermes doctor --fix` on the host, or use /new to start fresh.";

/// PARITY: `t("gateway.discard.nothing")` / `t("gateway.discard.done")`.
pub const DISCARD_NOTHING: &str = "Nothing to discard: this chat has no turn lost in a restart.";
pub fn discard_done(count: usize) -> String {
    format!("🗑️ Discarded {count} lost turn(s); they were not re-run. Your saved messages will be answered now.")
}

/// PARITY: `SessionSource`, limited to the fields the origin guards read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionSource {
    pub platform: String,
    pub chat_id: String,
    pub chat_type: String,
    pub thread_id: String,
    pub user_id: String,
    pub user_id_alt: String,
    pub chat_name: String,
    /// Discord's parent channel for a message received inside a thread.
    pub parent_chat_id: String,
    /// Telegram observe-mode/source-marking flag from the routing row.
    pub shared_session: bool,
}

/// PARITY: one row of `query_session_listing` / `record.as_session_row()`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionRow {
    pub id: String,
    pub source: String,
    pub user_id: String,
    pub chat_id: String,
    pub chat_type: String,
    pub thread_id: String,
    pub origin_json: String,
    pub title: String,
    pub preview: String,
    pub is_current_session: bool,
}

/// PARITY: `gateway.config` isolation flags read by `is_shared_multi_user_session`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionIsolation {
    pub group_sessions_per_user: bool,
    pub thread_sessions_per_user: bool,
}

impl Default for SessionIsolation {
    fn default() -> Self {
        Self {
            group_sessions_per_user: true,
            thread_sessions_per_user: false,
        }
    }
}

/// PARITY: `gateway.slash_access.SlashAccessPolicy` as seen by `_resume_caller_is_admin`.
/// An empty `admin_user_ids` with `enabled == false` means gating is off, which
/// upstream deliberately does *not* treat as "everyone is admin" for cross-origin resume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlashPolicy {
    pub enabled: bool,
    pub admin_user_ids: Vec<String>,
}

impl SlashPolicy {
    /// PARITY: `SlashAccessPolicy.is_admin`.
    pub fn is_admin(&self, user_id: &str) -> bool {
        if !self.enabled {
            return true;
        }
        !user_id.is_empty() && self.admin_user_ids.iter().any(|id| id == user_id)
    }
}

/// PARITY: one `admissions.list` row, for `/discard` and `paused_followers`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdmissionRow {
    pub admission_id: String,
    pub status: String,
    pub principal_id: String,
    pub generation: u64,
}

/// PARITY: the read seams `_gateway_session_origin_for_id` and
/// `store.aio.sessions.get` use. `None` is upstream's "nothing resolved / exception".
pub trait ResumeStore {
    fn origin_for_session_id(&self, session_id: &str) -> Option<SessionSource>;
    fn session_row(&self, session_id: &str) -> Option<SessionRow>;
}

/// PARITY: `_telegram_private_chat_owner` (lines 50-57).
pub fn telegram_private_chat_owner(
    platform: &str,
    chat_type: &str,
    chat_id: &str,
    user_id: &str,
) -> Option<(String, String)> {
    if platform != TELEGRAM
        || !chat_type.eq_ignore_ascii_case("dm")
        || chat_id.is_empty()
        || user_id.is_empty()
    {
        return None;
    }
    Some((chat_id.to_owned(), user_id.to_owned()))
}

fn owner_of(source: &SessionSource) -> Option<(String, String)> {
    telegram_private_chat_owner(
        &source.platform,
        &source.chat_type,
        &source.chat_id,
        &source.user_id,
    )
}

/// PARITY: `_private_topic_lanes_of_one_chat` (lines 59-67, #57821).
pub fn private_topic_lanes_of_one_chat(current: &SessionSource, origin: &SessionSource) -> bool {
    match (owner_of(current), owner_of(origin)) {
        (Some(mine), Some(theirs)) => mine == theirs,
        _ => false,
    }
}

fn participant(source: &SessionSource) -> &str {
    if source.user_id_alt.is_empty() {
        &source.user_id
    } else {
        &source.user_id_alt
    }
}

/// PARITY: `_same_dm_origin` (lines 70-78). With a `chat_id` the DM key is
/// already proven; the fallback participant must be present and equal.
pub fn same_dm_origin(current: &SessionSource, origin: &SessionSource) -> bool {
    if !current.chat_id.is_empty() {
        return true;
    }
    let cur_pid = participant(current);
    let org_pid = participant(origin);
    !cur_pid.is_empty() && cur_pid == org_pid
}

/// PARITY: `gateway.session.is_shared_multi_user_session` (lines 666-676).
pub fn is_shared_session_source(source: &SessionSource, isolation: SessionIsolation) -> bool {
    if source.chat_type == "dm" {
        return false;
    }
    if source.shared_session {
        return true;
    }
    let per_user = if source.thread_id.is_empty() {
        isolation.group_sessions_per_user
    } else {
        isolation.thread_sessions_per_user
    };
    !per_user
}

/// PARITY: `_same_matrix_room` (lines 405-411).
pub fn same_matrix_room(current: &SessionSource, origin: Option<&SessionSource>) -> bool {
    match origin {
        Some(origin)
            if origin.platform == MATRIX
                && current.platform == MATRIX
                && origin.chat_id == current.chat_id
                && origin.thread_id == current.thread_id =>
        {
            true
        }
        _ => false,
    }
}

/// PARITY: `_same_non_dm_origin` (lines 435-449).
pub fn same_non_dm_origin(
    current: &SessionSource,
    origin: &SessionSource,
    isolation: SessionIsolation,
) -> bool {
    if is_shared_session_source(origin, isolation) {
        return true;
    }
    let cur_pid = participant(current);
    let org_pid = participant(origin);
    if org_pid.is_empty() && current.shared_session {
        return true;
    }
    !cur_pid.is_empty() && !org_pid.is_empty() && cur_pid == org_pid
}

/// PARITY: `_same_origin_chat` (lines 413-433). A blank `chat_type` must pass
/// both the shared/non-DM and the DM reading; a per-user key is never taken
/// over by a co-member.
pub fn same_origin_chat(
    current: &SessionSource,
    origin: &SessionSource,
    isolation: SessionIsolation,
) -> bool {
    if origin.platform != current.platform || origin.chat_id != current.chat_id {
        return false;
    }
    if private_topic_lanes_of_one_chat(current, origin) {
        return true;
    }
    if current.thread_id != origin.thread_id {
        return false;
    }
    let chat_type = current.chat_type.to_lowercase();
    if DM_CHAT_TYPES.contains(&chat_type.as_str()) {
        return same_dm_origin(current, origin);
    }
    same_non_dm_origin(current, origin, isolation)
        && (!chat_type.trim().is_empty() || same_dm_origin(current, origin))
}

/// PARITY: `_row_is_shared_session` (lines 458-472).
pub fn row_is_shared_session(
    source: &SessionSource,
    row: &SessionRow,
    isolation: SessionIsolation,
) -> bool {
    let mut caller = source.clone();
    caller.shared_session = false;
    if is_shared_session_source(&caller, isolation) {
        return true;
    }
    if let Ok(Value::Object(origin)) = serde_json::from_str::<Value>(&row.origin_json) {
        if origin.get("shared_session").and_then(Value::as_bool) == Some(true) {
            return true;
        }
    }
    row.user_id.is_empty() && source.shared_session
}

/// PARITY: `_persisted_row_proves_owner` (lines 486-529). A stored row must
/// prove the caller's chat/thread and participant; legacy rows with no source
/// fail closed and an alt-keyed caller is never proven by `user_id` alone.
pub fn persisted_row_proves_owner(
    source: &SessionSource,
    row: &SessionRow,
    isolation: SessionIsolation,
) -> bool {
    let caller_uid = &source.user_id;
    if caller_uid.is_empty() {
        return false;
    }
    let row_dm_owner =
        telegram_private_chat_owner(&row.source, &row.chat_type, &row.chat_id, &row.user_id);
    if owner_of(source).is_some() && owner_of(source) == row_dm_owner {
        return true;
    }
    if row.source.is_empty()
        || source.platform.is_empty()
        || row.source != source.platform
        || row.thread_id != source.thread_id
    {
        return false;
    }
    let caller_keys_on_alt = !source.user_id_alt.is_empty();
    let dm_proven = !(caller_keys_on_alt && (row.chat_id.is_empty() || source.chat_id.is_empty()))
        && !row.user_id.is_empty()
        && row.user_id == *caller_uid
        && row.chat_id == source.chat_id;
    let chat_type = source.chat_type.to_lowercase();
    if DM_CHAT_TYPES.contains(&chat_type.as_str()) {
        return dm_proven;
    }
    if chat_type.trim().is_empty() && !dm_proven {
        return false;
    }
    if row.chat_id.is_empty() || source.chat_id.is_empty() || row.chat_id != source.chat_id {
        return false;
    }
    if row_is_shared_session(source, row, isolation) {
        return true;
    }
    if caller_keys_on_alt {
        return false;
    }
    !row.user_id.is_empty() && row.user_id == *caller_uid
}

/// PARITY: `_resume_caller_is_admin` (lines 474-484): gating disabled is *not*
/// an admin grant here, unlike `SlashAccessPolicy.is_admin` at dispatch.
pub fn resume_caller_is_admin(source: &SessionSource, policy: &SlashPolicy) -> bool {
    policy.enabled && !source.user_id.is_empty() && policy.is_admin(&source.user_id)
}

/// PARITY: `_resume_target_allowed` (lines 531-552).
pub fn resume_target_allowed<S: ResumeStore>(
    source: &SessionSource,
    target_id: &str,
    allow_override: bool,
    policy: &SlashPolicy,
    store: &S,
    isolation: SessionIsolation,
) -> bool {
    if allow_override && resume_caller_is_admin(source, policy) {
        return true;
    }
    if let Some(origin) = store.origin_for_session_id(target_id) {
        return same_origin_chat(source, &origin, isolation);
    }
    store
        .session_row(target_id)
        .is_some_and(|row| persisted_row_proves_owner(source, &row, isolation))
}

/// PARITY: `_resume_row_visible` (lines 554-562).
pub fn resume_row_visible<S: ResumeStore>(
    source: &SessionSource,
    row: &SessionRow,
    allow_all: bool,
    policy: &SlashPolicy,
    store: &S,
    isolation: SessionIsolation,
) -> bool {
    if allow_all && resume_caller_is_admin(source, policy) {
        return true;
    }
    if source.platform == MATRIX {
        return same_matrix_room(source, store.origin_for_session_id(&row.id).as_ref());
    }
    resume_target_allowed(source, &row.id, false, policy, store, isolation)
}

/// PARITY: `discard_command_for` (lines 208-210). Slack cannot register
/// `/discard`, so the umbrella command is advertised instead.
pub fn discard_command_for(platform: &str) -> &'static str {
    if platform == SLACK {
        "/hermes discard"
    } else {
        "/discard"
    }
}

/// PARITY: `paused_followers` (lines 190-205): only chat principals queued
/// behind at least one `unknown` (lost-in-restart) turn count.
pub fn count_paused_followers(rows: &[AdmissionRow]) -> usize {
    if !rows.iter().any(|row| row.status == "unknown") {
        return 0;
    }
    rows.iter()
        .filter(|row| row.status == "queued" && row.principal_id.starts_with("messaging:"))
        .count()
}

/// PARITY: `discard_lost_turns` (lines 167-187): the admission ids the owner
/// must resolve and the reply once they are resolved. A refusal of one row
/// does not stop the others (the caller counts only the successful ones).
pub fn lost_turn_ids(rows: &[AdmissionRow]) -> Vec<String> {
    rows.iter()
        .filter(|row| row.status == "unknown")
        .map(|row| row.admission_id.clone())
        .collect()
}

/// PARITY: `ResumeArgs` from `_parse_resume_args` (lines 141-154).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeArgs {
    pub allow_all: bool,
    pub include_unnamed: bool,
    pub cross_room: bool,
    pub target: String,
    pub search_query: Option<String>,
}

/// PARITY: a minimal `shlex.split` for the quoted titles the usage hint
/// advertises. Single quotes do not interpolate; double quotes and bare
/// backslashes escape the next character. An unterminated quote is the
/// upstream `ValueError` the handler turns into `gateway.resume.parse_error`.
fn split_shlex(raw: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            Some('"') => {
                if ch == '"' {
                    quote = None;
                } else if ch == '\\' {
                    match chars.next() {
                        Some(next) if matches!(next, '"' | '\\' | '$' | '`' | '\n') => {
                            current.push(next)
                        }
                        Some(next) => {
                            current.push('\\');
                            current.push(next);
                        }
                        None => return Err("No escaped character".to_owned()),
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                '\\' => match chars.next() {
                    Some(next) => {
                        current.push(next);
                        started = true;
                    }
                    None => return Err("No escaped character".to_owned()),
                },
                c if c.is_whitespace() => {
                    if started {
                        parts.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                c => {
                    current.push(c);
                    started = true;
                }
            },
            _ => unreachable!("quote is either None, ' or \""),
        }
    }
    if quote.is_some() {
        return Err("No closing quotation".to_owned());
    }
    if started {
        parts.push(current);
    }
    Ok(parts)
}

/// PARITY: `hermes_cli.session_listing.parse_session_listing_parts`.
pub fn parse_session_listing_parts(parts: &[String]) -> (bool, bool, String, Option<String>) {
    let mut include_all = false;
    let mut include_unnamed = false;
    let mut target_parts: Vec<String> = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let lower = part.trim().to_lowercase();
        if target_parts.is_empty() {
            if matches!(lower.as_str(), "list" | "ls" | "browse") {
                continue;
            }
            if matches!(lower.as_str(), "all" | "--all" | "full" | "--full") {
                match lower.trim_start_matches('-') {
                    "all" => include_all = true,
                    "full" => include_unnamed = true,
                    _ => {}
                }
                continue;
            }
            if matches!(lower.as_str(), "search" | "find") {
                let query = parts[index + 1..].join(" ");
                return (
                    include_all,
                    include_unnamed,
                    String::new(),
                    Some(query.trim().to_owned()),
                );
            }
        }
        target_parts.push(part.clone());
    }
    (
        include_all,
        include_unnamed,
        target_parts.join(" ").trim().to_owned(),
        None,
    )
}

/// PARITY: `_parse_resume_args` (lines 141-154).
pub fn parse_resume_args(raw: &str) -> Result<ResumeArgs, String> {
    let parts = split_shlex(raw)?;
    let filtered: Vec<String> = parts
        .iter()
        .filter(|part| part.as_str() != "--all" && part.as_str() != "--cross-room")
        .cloned()
        .collect();
    let (include_all, include_unnamed, mut target, search_query) =
        parse_session_listing_parts(&filtered);
    let chars: Vec<char> = target.chars().collect();
    if chars.len() >= 2 {
        let pair = (chars[0], chars[chars.len() - 1]);
        if matches!(pair, ('<', '>') | ('[', ']') | ('"', '"') | ('\'', '\'')) {
            target = chars[1..chars.len() - 1]
                .iter()
                .copied()
                .collect::<String>()
                .trim()
                .to_owned();
        }
    }
    Ok(ResumeArgs {
        allow_all: include_all || parts.iter().any(|part| part == "--all"),
        include_unnamed,
        cross_room: parts.iter().any(|part| part == "--cross-room"),
        target,
        search_query,
    })
}

/// PARITY: `parse_compress_args` (`agent/conversation_compression_manual.py`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressRequest {
    pub preview: bool,
    pub aggressive: bool,
    pub partial: bool,
    pub keep_last: usize,
    pub focus_topic: Option<String>,
}

impl Default for CompressRequest {
    fn default() -> Self {
        Self {
            preview: false,
            aggressive: false,
            partial: false,
            keep_last: DEFAULT_KEEP_LAST,
            focus_topic: None,
        }
    }
}

fn coerce_keep(value: &str) -> usize {
    match value.parse::<i64>() {
        Ok(number) => number.clamp(1, MAX_KEEP_LAST as i64) as usize,
        Err(_) => DEFAULT_KEEP_LAST,
    }
}

/// PARITY: `extract_compress_flags` (`hermes_cli/partial_compress.py`).
pub fn extract_compress_flags(raw: &str) -> (String, bool, bool) {
    let mut preview = false;
    let mut aggressive = false;
    let mut kept: Vec<&str> = Vec::new();
    for token in raw.split_whitespace() {
        match token.to_lowercase().as_str() {
            "--preview" | "--dry-run" | "--dryrun" => preview = true,
            "--aggressive" => aggressive = true,
            _ => kept.push(token),
        }
    }
    (kept.join(" "), preview, aggressive)
}

/// PARITY: `parse_partial_compress_args` (`hermes_cli/partial_compress.py`).
pub fn parse_partial_compress_args(raw: &str) -> (bool, usize, Option<String>) {
    let text = raw.trim().to_owned();
    if text.is_empty() {
        return (false, DEFAULT_KEEP_LAST, None);
    }
    let mut lowered = text.to_lowercase();
    let mut text = text;
    if lowered.starts_with("up to here") {
        lowered = lowered[6..].to_owned();
        text = text[6..].to_owned();
    }
    let tokens: Vec<&str> = lowered.split_whitespace().collect();
    let head = tokens.first().copied().unwrap_or("");
    if head == "here" {
        let keep = tokens
            .get(1)
            .map(|token| coerce_keep(token))
            .unwrap_or(DEFAULT_KEEP_LAST);
        return (true, keep, None);
    }
    if matches!(head, "--keep" | "-k") && tokens.len() >= 2 {
        return (true, coerce_keep(tokens[1]), None);
    }
    if let Some(value) = head.strip_prefix("--keep=") {
        return (true, coerce_keep(value), None);
    }
    (false, DEFAULT_KEEP_LAST, (!text.is_empty()).then_some(text))
}

/// PARITY: `parse_compress_args` (`agent/conversation_compression_manual.py`).
pub fn parse_compress_args(raw: &str) -> CompressRequest {
    let (rest, preview, aggressive) = extract_compress_flags(raw.trim());
    let (partial, keep_last, focus_topic) = parse_partial_compress_args(&rest);
    CompressRequest {
        preview,
        aggressive,
        partial,
        keep_last,
        focus_topic,
    }
}

/// PARITY: `summary_committed` (`agent/conversation_compression_manual.py`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompressSummary {
    pub headline: String,
    pub token_line: String,
    pub note: String,
    pub noop: bool,
    pub aborted: bool,
    pub refused_would_grow: bool,
}

impl CompressSummary {
    pub fn committed(&self) -> bool {
        !self.noop && !self.aborted && !self.refused_would_grow
    }
}

/// PARITY: the three private fields of a compressor that
/// `_manual_compression_reply_lines` reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompressorState {
    pub last_summary_error: Option<String>,
    pub last_aux_model_failure_model: Option<String>,
    pub last_aux_model_failure_error: Option<String>,
    pub last_compress_aborted: bool,
}

/// The UI boundary's `redact_sensitive_text(err, force=True)`. Only credential
/// shapes with an unmistakable prefix are masked; full redaction lives with
/// `agent.redact` and is not reimplemented here.
fn redact_for_ui(text: &str) -> String {
    const PREFIXES: &[&str] = &[
        "sk-", "sk-proj-", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "xoxb-", "xoxp-", "AKIA",
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let earliest = PREFIXES
            .iter()
            .filter_map(|prefix| rest.find(*prefix).map(|at| (at, *prefix)))
            .min_by_key(|(at, _)| *at);
        match earliest {
            None => {
                out.push_str(rest);
                return out;
            }
            Some((at, prefix)) => {
                out.push_str(&rest[..at]);
                out.push_str("[REDACTED]");
                let after = &rest[at + prefix.len()..];
                let consumed = after
                    .find(|c: char| c.is_whitespace() || c == ')' || c == ',' || c == '"')
                    .unwrap_or(after.len());
                rest = &after[consumed..];
            }
        }
    }
}

/// PARITY: `_manual_compression_reply_lines` (lines 81-102).
pub fn manual_compression_reply_lines(
    summary: &CompressSummary,
    compressor: &CompressorState,
    focus_topic: &str,
) -> Vec<String> {
    let mut lines = vec![format!("🗜️ {}", summary.headline)];
    if !focus_topic.is_empty() {
        lines.push(format!("Focus: \"{focus_topic}\""));
    }
    lines.push(summary.token_line.clone());
    if !summary.note.is_empty() {
        lines.push(summary.note.clone());
    }
    let summary_error = compressor.last_summary_error.as_deref().map(redact_for_ui);
    if compressor.last_compress_aborted {
        let error = summary_error.as_deref().unwrap_or("unknown error");
        lines.push(format!(
            "⚠️ Compression aborted ({error}). No messages were dropped — conversation is unchanged. Run /compress to retry, /reset for a clean session, or check your auxiliary.compression model configuration."
        ));
    } else if let Some(model) = compressor.last_aux_model_failure_model.as_deref() {
        let error = compressor
            .last_aux_model_failure_error
            .as_deref()
            .map(redact_for_ui)
            .unwrap_or_else(|| "unknown error".to_owned());
        lines.push(format!(
            "ℹ️ Configured compression model `{model}` failed ({error}). Recovered using your main model — context is intact — but you may want to check `auxiliary.compression.model` in config.yaml."
        ));
    }
    lines
}

/// PARITY: one user/assistant/tool message of the transcript as seen by `/compress`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// PARITY: `split_history_for_partial_compress` — counts only, since the
/// preview never writes the split back.
pub fn partial_split_counts(messages: &[ChatMessage], keep_last: usize) -> (usize, usize) {
    let keep_last = keep_last.max(1);
    if messages.is_empty() {
        return (0, 0);
    }
    let mut boundary = None;
    let mut seen = 0;
    for (index, message) in messages.iter().enumerate().rev() {
        if message.role == "user" {
            boundary = Some(index);
            seen += 1;
            if seen >= keep_last {
                break;
            }
        }
    }
    match boundary {
        Some(0) | None => (messages.len(), 0),
        Some(index) => (index, messages.len() - index),
    }
}

/// Python's `f"{n:,}"` grouping; Rust format strings have no comma flag.
fn grouped_number(value: usize) -> String {
    let digits = value.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (len - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// PARITY: `hermes_cli.partial_compress.summarize_compress_preview`.
pub fn summarize_compress_preview(
    messages: &[ChatMessage],
    request: &CompressRequest,
    approx_tokens: usize,
) -> (usize, usize, usize, bool, Vec<String>) {
    let total = messages.len();
    let (head_count, tail_count) = if request.partial {
        partial_split_counts(messages, request.keep_last)
    } else {
        (total, 0)
    };
    let effective_partial = request.partial && tail_count > 0;
    let tokens = grouped_number(approx_tokens);
    let mut lines = vec![
        "Preview — no changes made.".to_owned(),
        format!(
            "Would compress {head_count} of {total} message(s) (~{tokens} tokens currently in context)."
        ),
    ];
    if effective_partial {
        lines.push(format!(
            "Boundary: keeping the last {} exchange(s) ({tail_count} message(s)) verbatim.",
            request.keep_last
        ));
    } else if request.partial {
        lines.push(
            "Boundary: 'here' split would keep everything — falling back to full compression."
                .to_owned(),
        );
    }
    if let Some(topic) = request
        .focus_topic
        .as_deref()
        .filter(|topic| !topic.is_empty())
    {
        lines.push(format!("Focus topic: \"{topic}\""));
    }
    lines.push("Run the command again without --preview to apply.".to_owned());
    (head_count, tail_count, total, effective_partial, lines)
}

/// PARITY: `_compress_preview_reply` (lines 105-117). `agg_note` is the
/// already-rendered `--aggressive` note; no agent or write happens on this path.
pub fn compress_preview_reply(
    history: &[ChatMessage],
    request: &CompressRequest,
    agg_note: &str,
    approx_tokens: usize,
) -> String {
    let visible: Vec<ChatMessage> = history
        .iter()
        .filter(|message| {
            matches!(message.role.as_str(), "user" | "assistant") && !message.content.is_empty()
        })
        .cloned()
        .collect();
    let (_, _, _, _, report) = summarize_compress_preview(&visible, request, approx_tokens);
    let mut lines: Vec<String> = report
        .into_iter()
        .map(|line| format!("🗜️ {line}"))
        .collect();
    if !agg_note.is_empty() {
        lines.push(agg_note.to_owned());
    }
    lines.join("\n")
}

/// PARITY: `parse_branch_args` (`gateway/slash_commands_branch_thread.py`).
pub fn parse_branch_args(raw: &str) -> (bool, String) {
    let text = raw.trim();
    let (head, rest) = match text.find(' ') {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => (text, ""),
    };
    if head.eq_ignore_ascii_case(BRANCH_HERE_FLAG) {
        (true, rest.trim().to_owned())
    } else {
        (false, text.to_owned())
    }
}

/// PARITY: `branch_thread_parent` (`gateway/slash_commands_branch_thread.py`).
pub fn branch_thread_parent(source: &SessionSource) -> Option<String> {
    if !BRANCH_THREAD_PLATFORMS.contains(&source.platform.as_str()) {
        return None;
    }
    if source.platform == DISCORD {
        if source.chat_type == "dm" {
            return None;
        }
        if !source.thread_id.is_empty() || source.chat_type == "thread" {
            return (!source.parent_chat_id.is_empty()).then(|| source.parent_chat_id.clone());
        }
    }
    (!source.chat_id.is_empty()).then(|| source.chat_id.clone())
}

/// PARITY: `branch_dest_source` (`gateway/slash_commands_branch_thread.py`).
pub fn branch_dest_source(
    source: &SessionSource,
    parent_id: &str,
    thread_id: &str,
    title: &str,
) -> SessionSource {
    let mut dest = source.clone();
    dest.thread_id = thread_id.to_owned();
    if source.platform == DISCORD {
        dest.chat_id = thread_id.to_owned();
        dest.chat_name = if title.is_empty() {
            source.chat_name.clone()
        } else {
            title.to_owned()
        };
        dest.chat_type = "thread".to_owned();
        dest.parent_chat_id = parent_id.to_owned();
    } else {
        dest.chat_id = parent_id.to_owned();
        dest.chat_type = if source.chat_type == "thread" {
            "group".to_owned()
        } else {
            source.chat_type.clone()
        };
    }
    dest
}

/// PARITY: `format_thread_ref` (`gateway/slash_commands_branch_thread.py`).
pub fn format_thread_ref(platform: &str, thread_id: &str) -> String {
    if platform == DISCORD {
        format!("<#{thread_id}>")
    } else {
        format!("`{thread_id}`")
    }
}

/// PARITY: `new_session_id` in `_handle_branch_command` (line 1362): the
/// timestamp is supplied by the caller so this function stays deterministic.
pub fn branch_session_id(timestamp: &str, uuid_hex_prefix: &str) -> String {
    format!("{timestamp}_{uuid_hex_prefix}")
}

/// PARITY: the fields `_handle_branch_command` feeds its reply (lines 1429-1438).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchReply {
    pub title: String,
    pub msg_count: usize,
    pub parent: String,
    pub new: String,
    pub in_place: bool,
    pub thread_fallback: bool,
    pub thread_ref: String,
}

/// PARITY: `gateway.branch.branched_*` / `thread_fallback` reply composition.
pub fn branch_reply(input: &BranchReply) -> String {
    let one = input.msg_count == 1;
    let plural = if one { "" } else { "s" };
    if input.in_place {
        let mut reply = format!(
            "⑂ Branched to **{}** ({} message{plural} copied)\nOriginal: `{}`\nBranch: `{}`\nUse `/resume` to switch back to the original.",
            input.title, input.msg_count, input.parent, input.new
        );
        if input.thread_fallback {
            reply.push_str(
                "\nNo thread could be created here, so the branch replaced this chat's session.",
            );
        }
        reply
    } else {
        format!(
            "⑂ Branched to **{}** in a new thread ({} message{plural} copied)\nThread: {}\nOriginal: `{}` — this chat stays on it\nBranch: `{}`\nUse `/branch --here` to branch in this chat instead.",
            input.title, input.msg_count, input.thread_ref, input.parent, input.new
        )
    }
}

/// PARITY: `_handle_undo_command` count parsing (lines 766-771).
pub fn undo_count(raw_args: &str) -> Result<usize, String> {
    let args = raw_args.trim();
    if args.is_empty() {
        return Ok(1);
    }
    let token = args.split_whitespace().next().unwrap_or("");
    match token.parse::<i64>() {
        Ok(number) => Ok(number.max(1) as usize),
        Err(_) => Err(token.to_owned()),
    }
}

/// PARITY: `_handle_undo_command` preview (line 785), char-counted like Python.
pub fn undo_preview(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > UNDO_PREVIEW_CHARS {
        format!(
            "{}...",
            chars[..UNDO_PREVIEW_CHARS]
                .iter()
                .copied()
                .collect::<String>()
        )
    } else {
        text.to_owned()
    }
}

/// PARITY: `normalize_save_format` (`hermes_cli/session_export.py`).
pub fn normalize_save_format(fmt: &str) -> Result<String, String> {
    let token = fmt.trim().to_lowercase();
    match token.as_str() {
        "json" | "snapshot" => Ok("json".to_owned()),
        "md" | "markdown" => Ok("md".to_owned()),
        "html" => Ok("html".to_owned()),
        _ => Err(format!(
            "Unknown format '{token}' — expected one of: json, md, html"
        )),
    }
}

/// PARITY: `default_save_filename` (`hermes_cli/session_export.py`).
pub fn default_save_filename(session_id: &str, fmt: &str) -> String {
    let safe: String = session_id
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let safe = if safe.is_empty() { "session" } else { &safe };
    format!("hermes_session_{safe}.{fmt}")
}

/// PARITY: the trailing `redact` flag and format token of `/save` (lines 1048-1057).
pub fn parse_save_args(raw: &str) -> Result<(String, bool), String> {
    let mut parts: Vec<String> = raw.split_whitespace().map(str::to_owned).collect();
    let redact = parts
        .last()
        .is_some_and(|last| matches!(last.to_lowercase().as_str(), "redact" | "--redact"));
    if redact {
        parts.pop();
    }
    if parts.is_empty() {
        return Err(SAVE_USAGE.to_owned());
    }
    let fmt = normalize_save_format(&parts[0])?;
    Ok((fmt, redact))
}

/// PARITY: the filename rule in `_handle_save_command` (lines 1066-1067).
/// Both separators are stripped: chat input must never name a path on either
/// host, not just the one `os.path.basename` runs on.
pub fn save_filename(filename: &str, session_id: &str, fmt: &str) -> String {
    let base = filename
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(filename);
    if base.is_empty() {
        default_save_filename(session_id, fmt)
    } else {
        base.to_owned()
    }
}

/// PARITY: `hermes_cli.session_listing.format_gateway_session_listing`.
pub fn format_gateway_session_listing(
    rows: &[SessionRow],
    include_source: bool,
    title: &str,
    notice: Option<&str>,
    resume_command: Option<&str>,
) -> String {
    if rows.is_empty() {
        let mut parts = vec![
            "No sessions found.\nUse `/title My Session` to name this chat, or `/resume full` to include unnamed sessions.".to_owned(),
        ];
        if let Some(notice) = notice {
            parts.push(notice.to_owned());
        }
        return parts.join("\n");
    }
    let mut lines = vec![format!("📋 **{title}**"), String::new()];
    let mut numbered = 0usize;
    for row in rows {
        if !row.is_current_session {
            numbered += 1;
        }
        let marker = if row.is_current_session {
            "•".to_owned()
        } else {
            format!("{numbered}.")
        };
        let current_part = if row.is_current_session {
            " (current)"
        } else {
            ""
        };
        let source_part = if include_source && !row.source.is_empty() {
            format!(" `{}`", row.source)
        } else {
            String::new()
        };
        let preview: String = row.preview.chars().take(40).collect();
        let preview_part = if preview.is_empty() {
            String::new()
        } else {
            format!(" — _{preview}_")
        };
        let row_title = if row.title.is_empty() {
            "—"
        } else {
            &row.title
        };
        lines.push(format!(
            "{marker} **{row_title}**{current_part}{source_part} — `{}`{preview_part}",
            row.id
        ));
    }
    lines.push(String::new());
    if let Some(notice) = notice {
        lines.push(notice.to_owned());
    }
    match resume_command {
        Some(command) => lines.push(format!(
            "Resume: `{command} 1` (a number above), `/resume <title>` or `/resume <session id>`."
        )),
        None => lines.push("Resume: `/resume <title>` or `/resume <session id>`.".to_owned()),
    }
    lines.push("More: `/resume all`, `/resume full`, `/resume search <query>`.".to_owned());
    lines.join("\n")
}

/// PARITY: `_resume_listing_reply` title/command selection (lines 1327-1334).
pub fn resume_listing_title(include_unnamed: bool, search_query: Option<&str>) -> String {
    match search_query {
        Some(query) => format!("Sessions matching “{query}”"),
        None if include_unnamed => "Sessions".to_owned(),
        None => "Named Sessions".to_owned(),
    }
}

/// PARITY: the numbered row filter of `_resolve_resume_target` (lines 1183-1194).
pub fn resume_pick<'a>(rows: &'a [SessionRow], index: usize) -> Option<&'a SessionRow> {
    if index == 0 {
        return None;
    }
    let picks: Vec<&SessionRow> = rows.iter().filter(|row| !row.is_current_session).collect();
    picks.get(index - 1).copied()
}

/// PARITY: `msg_count` replies of `_handle_resume_command` (lines 1308-1312).
pub fn resume_reply(title: &str, msg_count: usize) -> String {
    if msg_count == 0 {
        format!("↻ Resumed session **{title}**. Conversation restored.")
    } else if msg_count == 1 {
        format!("↻ Resumed session **{title}** (1 message). Conversation restored.")
    } else {
        format!("↻ Resumed session **{title}** ({msg_count} messages). Conversation restored.")
    }
}

/// PARITY: the `/resume` paused-queue notice (lines 1294-1296).
pub fn paused_left_notice(count: usize, session_id: &str, platform: &str) -> String {
    format!(
        "\n⚠️ {count} message(s) you sent while the previous conversation was paused are still saved on the previous conversation, not answered. To run them: /resume {session_id}, then {}.",
        discard_command_for(platform)
    )
}

/// PARITY: `_handle_reset_command` reply composition (lines 364-369).
pub fn reset_reply(
    header: &str,
    session_info: &str,
    tip: &str,
    paused_count: usize,
    old_sid: &str,
    platform: &str,
) -> String {
    let mut body = if session_info.is_empty() {
        header.to_owned()
    } else {
        format!("{header}\n\n{session_info}")
    };
    if paused_count > 0 {
        body.push_str(&paused_left_notice(paused_count, old_sid, platform));
    }
    format!("{body}{tip}")
}

/// PARITY: `_reset_titled_header` (lines 371-390). The caller supplies the
/// `sanitize_title` outcome because that function owns a different ledger row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetTitlePlan {
    pub header: String,
    pub note: String,
    pub set_title: Option<String>,
}

pub fn reset_title_plan(header: &str, sanitized: Result<Option<String>, String>) -> ResetTitlePlan {
    match sanitized {
        Err(error) => ResetTitlePlan {
            header: header.to_owned(),
            note: format!("\n⚠️ Title rejected: {error}"),
            set_title: None,
        },
        Ok(Some(title)) => ResetTitlePlan {
            header: format!("✨ New session started: {title}"),
            note: String::new(),
            set_title: Some(title),
        },
        Ok(None) => ResetTitlePlan {
            header: header.to_owned(),
            note: "\n⚠️ Title is empty after cleanup — session started untitled.".to_owned(),
            set_title: None,
        },
    }
}

/// PARITY: the `/title` replies (lines 1124-1145) and `t("gateway.shared.warn_passthrough")`.
pub fn title_current_reply(session_id: &str, title: Option<&str>) -> String {
    match title {
        Some(title) if !title.is_empty() => {
            format!("📌 Session: `{session_id}`\nTitle: **{title}**")
        }
        _ => format!("📌 Session: `{session_id}`\nNo title set. Usage: `/title My Session Name`"),
    }
}

pub fn title_set_reply(title: &str) -> String {
    format!("✏️ Session title set: **{title}**")
}

pub fn title_error_reply(error: &str) -> String {
    format!("⚠️ {error}")
}

pub const TITLE_EMPTY_AFTER_CLEAN: &str =
    "⚠️ Title is empty after cleanup. Please use printable characters.";
pub const TITLE_NOT_FOUND: &str = "Session not found in database.";

/// PARITY: the `/topic` dispatch order (lines 989-998).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopicAction {
    Help,
    Disable,
    Restore(String),
    Enable,
}

pub fn topic_action(args: &str) -> TopicAction {
    let args = args.trim();
    let lower = args.to_lowercase();
    if matches!(lower.as_str(), "help" | "?" | "-h" | "--help") {
        TopicAction::Help
    } else if matches!(lower.as_str(), "off" | "disable" | "stop") {
        TopicAction::Disable
    } else if !args.is_empty() {
        TopicAction::Restore(args.to_owned())
    } else {
        TopicAction::Enable
    }
}

/// PARITY: the capability check in `_handle_topic_command` (lines 999-1009).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TopicCapabilities {
    pub checked: bool,
    pub has_topics_enabled: Option<bool>,
    pub allows_users_to_create_topics: Option<bool>,
}

pub const TOPIC_NOT_TELEGRAM_DM: &str =
    "The /topic command is only available in Telegram private chats.";
pub const TOPIC_UNAUTHORIZED: &str = "You are not authorized to use /topic on this bot.";
pub const TOPIC_RESTORE_NEEDS_TOPIC: &str = "To restore a session, first create or open a Telegram topic, then send /topic <session-id> inside that topic. To create a new topic, open All Messages and send any message there.";
pub const TOPIC_TOPICS_DISABLED: &str = "Telegram topics are not enabled for this bot yet.\n\nHow to enable them:\n1. Open @BotFather.\n2. Choose your bot.\n3. Open Bot Settings → Threads Settings.\n4. Turn on Threaded Mode and make sure users are allowed to create new threads.\n\nThen send /topic again.";
pub const TOPIC_USER_DISALLOWED: &str = "Telegram topics are enabled, but users are not allowed to create topics.\n\nOpen @BotFather → choose your bot → Bot Settings → Threads Settings, then turn off 'Disallow users to create new threads'.\n\nThen send /topic again.";
pub const TOPIC_THREAD_READY: &str = "Telegram multi-session topics are enabled.\n\nThis topic will be used as an independent Hermes session. Use /new to replace this topic's current session. For parallel work, open All Messages and send a message there to create another topic.";
pub const TOPIC_UNTITLED: &str = "Untitled session";

/// PARITY: `gateway.topic.bound_status` (line 1037).
pub fn topic_bound_status(title: &str, session_id: &str) -> String {
    format!(
        "This topic is linked to:\nSession: {}\nID: {session_id}\n\nUse /new to replace this topic with a fresh session.\nFor parallel work, open All Messages and send a message there to create another topic.",
        if title.is_empty() { TOPIC_UNTITLED } else { title }
    )
}

/// PARITY: `gateway.topic.topics_disabled` / `topics_user_disallowed` precedence.
pub fn topic_capability_block(capabilities: &TopicCapabilities) -> Option<&'static str> {
    if !capabilities.checked {
        return None;
    }
    if capabilities.has_topics_enabled == Some(false) {
        return Some(TOPIC_TOPICS_DISABLED);
    }
    if capabilities.allows_users_to_create_topics == Some(false) {
        return Some(TOPIC_USER_DISALLOWED);
    }
    None
}

/// PARITY: the `/retry` / `/undo` replies that are decided before any store write.
pub const RETRY_NO_PREVIOUS: &str = "No previous message to retry.";
pub const RETRY_FAILED_UNCHANGED: &str = "Retry failed; transcript was not changed.";
pub const UNDO_NOTHING: &str = "Nothing to undo.";

pub fn retry_unsafe(error: &str) -> String {
    format!("Cannot retry that message safely: {error}")
}

pub fn undo_invalid_count(arg: &str) -> String {
    format!("Invalid count \"{arg}\" — use /undo or /undo N.")
}

pub fn undo_removed(turns: usize, count: usize, preview: &str) -> String {
    format!(
        "↩️ Undid {turns} turn(s) ({count} message(s)).\nBacked up to: \"{preview}\"\nCopy/edit the text above and send it to re-prompt from here."
    )
}

/// PARITY: the `/compress` replies decided before a provider call (lines 842-854).
pub const COMPRESS_NOT_ENOUGH: &str =
    "Not enough conversation to compress (need at least 4 messages).";
pub const COMPRESS_NO_PROVIDER: &str = "No provider configured -- cannot compress.";
pub const COMPRESS_NOTHING_TO_DO: &str =
    "Nothing to compress yet (the transcript is still all protected context).";

pub fn compress_failed(error: &str) -> String {
    format!("Compression failed: {error}")
}

/// PARITY: the user-visible message count of a session transcript.
pub fn user_message_count(history: &[ChatMessage]) -> usize {
    history
        .iter()
        .filter(|message| message.role == "user")
        .count()
}
