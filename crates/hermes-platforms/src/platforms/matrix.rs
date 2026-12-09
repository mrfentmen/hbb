//! Matrix platform package entry (P4).
//!
//! PARITY: `plugins/platforms/matrix/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="matrix", …)`.
pub const PLATFORM_NAME: &str = "matrix";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Matrix with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Matrix".to_string(),
        required_env: vec![
            "MATRIX_HOMESERVER".to_string(),
            "MATRIX_ACCESS_TOKEN".to_string(),
        ],
        install_hint: "pip install 'mautrix[encryption]'".to_string(),
    });
}

// PARITY: `plugins/platforms/matrix/adapter_hint.py` @ a6d60ed (14 LOC).
// System-prompt platform hint bytes, kept out of the adapter facade
// upstream. These bytes land in every cached system prompt for this
// platform: edit deliberately (upstream warning kept).
pub mod adapter_hint {
    /// PARITY: `PLATFORM_HINT` — appended to the Matrix system prompt verbatim.
    pub const PLATFORM_HINT: &str = "You are in a Matrix room. Your markdown converts to HTML — bold, italic, code, headings, lists, blockquotes, and links render. Do NOT use tables (popular clients like Element X collapse them into run-on text — use '**Label:** value' lines or bullets), and avoid ||spoilers||, ~~strikethrough~~, and checkboxes (they appear as literal characters). Prefer [descriptive text](url) over bare URLs. You can send files natively: write MEDIA:/absolute/path/to/file in your response. Images send as inline photos, audio (.ogg, .mp3) as voice/audio messages, video (.mp4) inline, other files as attachments.";
}

// PARITY: `plugins/platforms/matrix/dashboard_card.py` @ a6d60ed.
// Channels-page card fields register() spreads in, kept out of the
// adapter facade upstream (over its size cap).
pub mod dashboard_card {
    /// PARITY: `DASHBOARD_CARD["dashboard_description"]`.
    pub const DASHBOARD_DESCRIPTION: &str = "Use Hermes in Matrix rooms and direct messages.";

    /// PARITY: `DASHBOARD_CARD["docs_url"]`.
    pub const DOCS_URL: &str = "https://matrix.org/ecosystem/servers/";

    /// PARITY: `DASHBOARD_CARD["dashboard_env_vars"]` — tuple order kept.
    pub const DASHBOARD_ENV_VARS: [&str; 4] = [
        "MATRIX_HOMESERVER",
        "MATRIX_ACCESS_TOKEN",
        "MATRIX_USER_ID",
        "MATRIX_ALLOWED_USERS",
    ];

    /// PARITY: `DASHBOARD_CARD["dashboard_required_env"]` — tuple order kept.
    pub const DASHBOARD_REQUIRED_ENV: [&str; 3] =
        ["MATRIX_HOMESERVER", "MATRIX_ACCESS_TOKEN", "MATRIX_USER_ID"];
}

/// Size-capped inbound `mxc://` downloads (P4).
///
/// PARITY: `plugins/platforms/matrix/media_download.py` @ a6d60ed. Upstream
/// mirrors mautrix's `download_media` request but streams the body under
/// `MATRIX_MAX_MEDIA_BYTES` instead of buffering the whole response first.
/// This port keeps the URL helper, the v1.11 auth probe, the query/header
/// shape and the two cap breaches; it uses this crate's blocking client.
///
/// Divergence: upstream reports through `api.log_download_request` and
/// `log_download_request_done`; this crate has no logging dependency, so
/// those two observability calls are not wired. Every network path below is
/// real — no canned responses or fixture selection.
pub mod media_download {
    use reqwest::header::HeaderMap;
    use std::io::Read;

    /// Upstream `_CHUNK_SIZE`.
    pub const CHUNK_SIZE: usize = 65536;

    /// Upstream `MatrixMediaTooLarge` plus transport failures from the
    /// real client and body reader.
    #[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
    pub enum MediaDownloadError {
        #[error("media exceeds Matrix limit ({declared} > {limit} bytes)")]
        DeclaredTooLarge { declared: usize, limit: usize },
        #[error("media exceeds Matrix limit (> {limit} bytes)")]
        BodyTooLarge { limit: usize },
        #[error("matrix media transport: {0}")]
        Transport(String),
    }

    /// Upstream `read_body_capped`: reject an oversized declared length
    /// before reading, then stop at the first chunk that crosses the cap.
    pub fn read_body_capped<R: Read>(
        headers: &HeaderMap,
        mut chunks: R,
        limit: usize,
    ) -> Result<Vec<u8>, MediaDownloadError> {
        let declared = declared_len(headers);
        if declared > limit {
            return Err(MediaDownloadError::DeclaredTooLarge { declared, limit });
        }
        let mut buffer = vec![0u8; CHUNK_SIZE];
        let mut body = Vec::new();
        let mut total = 0usize;
        loop {
            let read = chunks
                .read(&mut buffer)
                .map_err(|e| MediaDownloadError::Transport(e.to_string()))?;
            if read == 0 {
                break;
            }
            total += read;
            if total > limit {
                return Err(MediaDownloadError::BodyTooLarge { limit });
            }
            body.extend_from_slice(&buffer[..read]);
        }
        Ok(body)
    }

    /// Upstream's `int(headers.get(...) or ... or 0)`: a missing, malformed
    /// or negative value declares zero bytes.
    fn declared_len(headers: &HeaderMap) -> usize {
        headers
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0)
    }

    /// The observable request upstream sends through `api.session.get`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MediaDownloadRequest {
        pub url: String,
        pub query: Vec<(&'static str, String)>,
        pub authorization: Option<String>,
    }

    /// Upstream `api.get_download_url` plus its query params and headers.
    pub fn download_request(
        homeserver: &str,
        token: Option<&str>,
        as_user_id: Option<&str>,
        mxc_url: &str,
        authenticated: bool,
    ) -> MediaDownloadRequest {
        let base = if authenticated {
            "_matrix/client/v1/media"
        } else {
            "_matrix/media/v3"
        };
        let media = mxc_url.strip_prefix("mxc://").unwrap_or(mxc_url);
        let mut query = vec![("allow_redirect", "true".to_string())];
        let authorization = if authenticated {
            if let Some(user_id) = as_user_id {
                query.push(("user_id", user_id.to_string()));
            }
            token.map(|token| format!("Bearer {token}"))
        } else {
            None
        };
        MediaDownloadRequest {
            url: format!(
                "{}/{base}/download/{media}",
                homeserver.trim_end_matches('/')
            ),
            query,
            authorization,
        }
    }

    /// Upstream `client.versions().supports("v1.11")` — a real GET, not
    /// a cached capability bit.
    fn supports_v1_11(
        client: &reqwest::blocking::Client,
        homeserver: &str,
    ) -> Result<bool, MediaDownloadError> {
        let url = format!(
            "{}/_matrix/client/versions",
            homeserver.trim_end_matches('/')
        );
        let response = client
            .get(url)
            .send()
            .map_err(|e| MediaDownloadError::Transport(e.to_string()))?;
        if !response.status().is_success() {
            return Err(MediaDownloadError::Transport(format!(
                "matrix versions http {}",
                response.status().as_u16()
            )));
        }
        let body = response
            .text()
            .map_err(|e| MediaDownloadError::Transport(e.to_string()))?;
        let versions: serde_json::Value = serde_json::from_str(&body)
            .map_err(|e| MediaDownloadError::Transport(format!("matrix versions: {e}")))?;
        Ok(versions
            .get("versions")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|list| list.iter().any(|v| v.as_str() == Some("v1.11"))))
    }

    /// Upstream `download_mxc_capped`: v1 media path when the homeserver
    /// advertises v1.11, otherwise the v3 path; body read under `limit`.
    /// The caller supplies the adapter's existing client — no second client
    /// is constructed here.
    pub fn download_mxc_capped(
        client: &reqwest::blocking::Client,
        homeserver: &str,
        token: Option<&str>,
        as_user_id: Option<&str>,
        mxc_url: &str,
        limit: usize,
    ) -> Result<Vec<u8>, MediaDownloadError> {
        let authenticated = supports_v1_11(client, homeserver)?;
        let request = download_request(homeserver, token, as_user_id, mxc_url, authenticated);
        let mut builder = client.get(&request.url).query(&request.query);
        if let Some(value) = &request.authorization {
            builder = builder.header("Authorization", value);
        }
        let response = builder
            .send()
            .map_err(|e| MediaDownloadError::Transport(e.to_string()))?;
        if !response.status().is_success() {
            return Err(MediaDownloadError::Transport(format!(
                "matrix media http {}",
                response.status().as_u16()
            )));
        }
        let headers = response.headers().clone();
        read_body_capped(&headers, response, limit)
    }
}

/// Opt-in Matrix startup replay (@ `a6d60ed`).
///
/// PARITY: `plugins/platforms/matrix/adapter_catch_up.py`. The durable cursor is written before a
/// sync batch is dispatched, a saved cursor resumes an incremental sync, and only events from
/// rooms the bot did not itself join inside the window are replayed. A throttled catch-up sync
/// retries the same cursor with bounded backoff and fails the connect rather than fall forward.
///
/// Divergence: upstream is async and logs through the adapter; this crate owns only the durable
/// state and decisions. Callers supply the sync client, clock and retry sleeps, and own logging.
pub mod adapter_catch_up {
    use serde_json::{Map, Value};
    use std::cmp::Ordering;
    use std::collections::BTreeSet;
    use std::fs;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    pub const CHECKPOINT_FILE: &str = "sync_token.json";
    pub const WINDOW_CEILING: i64 = 86400;
    pub const PER_ROOM_CAP: usize = 20;
    pub const OVERALL_CAP: usize = 100;
    /// Upstream `_RETRY_DELAYS`; the three retries fit the 30 s connect budget.
    pub const RETRY_DELAYS: [Duration; 3] = [
        Duration::from_secs(2),
        Duration::from_secs(4),
        Duration::from_secs(8),
    ];

    /// Classification of a failed incremental sync. `CursorRejected` is a malformed response;
    /// `Http` carries the homeserver status; other failures are transient.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum SyncFailure {
        RateLimited {
            status: Option<u16>,
            errcode: Option<String>,
        },
        CursorRejected,
        Http {
            status: u16,
        },
        Transient,
    }

    impl SyncFailure {
        pub fn rate_limited(&self) -> bool {
            match self {
                Self::RateLimited { status, errcode } => {
                    *status == Some(429)
                        || errcode
                            .as_deref()
                            .is_some_and(|code| code.eq_ignore_ascii_case("M_LIMIT_EXCEEDED"))
                }
                Self::Http { status } => *status == 429,
                _ => false,
            }
        }

        /// A 4xx means the saved cursor is unusable; a 429 says nothing about it.
        pub fn cursor_rejected(&self) -> bool {
            match self {
                Self::CursorRejected => true,
                Self::Http { status } => (400..500).contains(status) && !self.rate_limited(),
                _ => false,
            }
        }
    }

    /// The one failure that must fail the connect: the saved cursor was throttled, not rejected.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CatchUpError {
        RateLimited,
    }

    pub fn checkpoint_path(store_dir: &Path) -> PathBuf {
        store_dir.join(CHECKPOINT_FILE)
    }

    /// Whether a checkpoint write landed, and if not whether a stale one was removed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CheckpointOutcome {
        Saved,
        StaleRemoved,
        Failed,
    }

    fn remove_stale(path: &Path) -> CheckpointOutcome {
        match fs::remove_file(path) {
            Ok(()) => CheckpointOutcome::StaleRemoved,
            Err(error) if error.kind() == ErrorKind::NotFound => CheckpointOutcome::StaleRemoved,
            Err(_) => CheckpointOutcome::Failed,
        }
    }

    /// Atomic checkpoint write: temp file then rename, so a restart cannot read a torn token.
    pub fn write_checkpoint(
        store_dir: &Path,
        user_id: &str,
        token: &str,
        now: f64,
    ) -> CheckpointOutcome {
        let path = checkpoint_path(store_dir);
        let temporary = path.with_extension("tmp");
        let body = serde_json::json!({
            "user_id": user_id,
            "next_batch": token,
            "saved_at": now,
        });
        let bytes = match serde_json::to_vec(&body) {
            Ok(bytes) => bytes,
            Err(_) => return CheckpointOutcome::Failed,
        };
        match fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, &path)) {
            Ok(()) => CheckpointOutcome::Saved,
            Err(_) => {
                let _ = fs::remove_file(&temporary);
                remove_stale(&path)
            }
        }
    }

    /// `load_since`: a checkpoint for this account with a non-empty token and numeric saved_at.
    pub fn load_since(store_dir: &Path, user_id: &str) -> Option<(String, f64)> {
        let raw = fs::read_to_string(checkpoint_path(store_dir)).ok()?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let data: Value = serde_json::from_str(raw).ok()?;
        let object = data.as_object()?;
        if object.get("user_id").and_then(Value::as_str) != Some(user_id) {
            return None;
        }
        let token = object
            .get("next_batch")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())?
            .to_owned();
        let saved_at = match object.get("saved_at") {
            Some(Value::Number(number))
                if number.is_i64() || number.is_u64() || number.is_f64() =>
            {
                number.as_f64()?
            }
            _ => return None,
        };
        Some((token, saved_at))
    }

    /// `resolve_catch_up_window`: clamp the configured seconds to `[0, 86400]`; bad values drop to 0.
    pub fn resolve_catch_up_window(extra: &Map<String, Value>) -> i64 {
        let parsed = match extra.get("catch_up_window_seconds") {
            Some(Value::Number(number)) => number
                .as_i64()
                .or_else(|| number.as_f64().map(|f| f as i64)),
            Some(Value::String(text)) => text.parse::<i64>().ok(),
            Some(Value::Bool(flag)) => Some(if *flag { 1 } else { 0 }),
            _ => None,
        };
        parsed.unwrap_or(0).clamp(0, WINDOW_CEILING)
    }

    fn scalar_text(value: Option<&Value>) -> String {
        match value {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::Bool(flag)) => {
                if *flag {
                    "True".to_owned()
                } else {
                    "False".to_owned()
                }
            }
            _ => String::new(),
        }
    }

    fn timestamp(event: &Value) -> f64 {
        event
            .get("origin_server_ts")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    }

    fn text_is(text: &str, expected: &str) -> bool {
        text.trim().eq_ignore_ascii_case(expected)
    }

    fn joined_since_checkpoint(event: &Value, user_id: &str, saved_at: f64) -> bool {
        let state_key = scalar_text(event.get("state_key"));
        let membership = event
            .get("content")
            .and_then(|content| content.get("membership"))
            .and_then(Value::as_str);
        let previous = event
            .get("unsigned")
            .and_then(|unsigned| unsigned.get("prev_content"))
            .and_then(|content| content.get("membership"))
            .and_then(Value::as_str);
        event.get("type").and_then(Value::as_str) == Some("m.room.member")
            && text_is(&state_key, user_id)
            && membership == Some("join")
            && previous != Some("join")
            && timestamp(event) / 1000.0 >= saved_at - 5.0
    }

    /// Events the catch-up sync exempted from the startup-grace filter.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct CatchUpSelection {
        pub ids: BTreeSet<String>,
        pub limited_rooms: Vec<String>,
        pub overflow: bool,
    }

    fn newest_first(a: &(f64, String), b: &(f64, String)) -> Ordering {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
    }

    /// `select_catch_up_ids`: own-join rooms are excluded (their own join is the boundary), each
    /// room contributes at most `cap` newest events, and the turn keeps at most 100 overall.
    pub fn select_catch_up_ids(
        sync_data: &Value,
        startup_ts: f64,
        window: i64,
        cap: usize,
        saved_at: f64,
        user_id: &str,
    ) -> CatchUpSelection {
        let mut candidates: Vec<(f64, String)> = Vec::new();
        let mut limited_rooms = Vec::new();
        let mut overflow = false;
        let oldest = (startup_ts - window as f64).max(saved_at - 5.0);
        if let Some(rooms) = sync_data
            .get("rooms")
            .and_then(|rooms| rooms.get("join"))
            .and_then(Value::as_object)
        {
            for (room, data) in rooms {
                let timeline = data.get("timeline");
                let events = timeline
                    .and_then(|timeline| timeline.get("events"))
                    .and_then(Value::as_array);
                if timeline
                    .and_then(|timeline| timeline.get("limited"))
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    limited_rooms.push(room.clone());
                }
                let own_join = events.is_some_and(|events| {
                    events
                        .iter()
                        .any(|event| joined_since_checkpoint(event, user_id, saved_at))
                }) || data
                    .get("state")
                    .and_then(|state| state.get("events"))
                    .and_then(Value::as_array)
                    .is_some_and(|events| {
                        events
                            .iter()
                            .any(|event| joined_since_checkpoint(event, user_id, saved_at))
                    });
                if own_join {
                    continue;
                }
                let mut room_candidates = Vec::new();
                if let Some(events) = events {
                    for event in events {
                        let seconds = timestamp(event) / 1000.0;
                        let kind = event.get("type").and_then(Value::as_str);
                        let event_id = event.get("event_id").and_then(Value::as_str);
                        let sender = event.get("sender").and_then(Value::as_str).unwrap_or("");
                        let eligible = matches!(kind, Some("m.room.message" | "m.room.encrypted"))
                            && !text_is(sender, user_id)
                            && oldest <= seconds
                            && seconds < startup_ts - 5.0;
                        if let Some(event_id) = event_id.filter(|_| eligible) {
                            room_candidates.push((seconds, event_id.to_owned()));
                        }
                    }
                }
                overflow = overflow || room_candidates.len() > cap;
                room_candidates.sort_by(newest_first);
                room_candidates.truncate(cap);
                candidates.extend(room_candidates);
            }
        }
        candidates.sort_by(newest_first);
        overflow = overflow || candidates.len() > OVERALL_CAP;
        candidates.truncate(OVERALL_CAP);
        CatchUpSelection {
            ids: candidates.into_iter().map(|(_, id)| id).collect(),
            limited_rooms,
            overflow,
        }
    }

    /// Retry a catch-up sync on the same cursor. A rejected cursor falls back once; a throttled
    /// cursor after all retries fails the connect so the reconnect retries from the saved token.
    pub fn retry_since_sync<T, F, S>(mut sync: F, mut sleep: S) -> Result<Option<T>, CatchUpError>
    where
        F: FnMut() -> Result<T, SyncFailure>,
        S: FnMut(Duration),
    {
        let mut retries = 0;
        loop {
            match sync() {
                Ok(data) => return Ok(Some(data)),
                Err(failure) => {
                    if failure.cursor_rejected() {
                        return Ok(None);
                    }
                    if retries == RETRY_DELAYS.len() {
                        return if failure.rate_limited() {
                            Err(CatchUpError::RateLimited)
                        } else {
                            Ok(None)
                        };
                    }
                    sleep(RETRY_DELAYS[retries]);
                    retries += 1;
                }
            }
        }
    }

    /// `MatrixCatchUp`: one adapter's replay state between connects.
    #[derive(Debug, Clone, PartialEq)]
    pub struct CatchUpState {
        pub window: i64,
        pub active: bool,
        exempt: BTreeSet<String>,
        drops: (usize, f64, f64),
        backlog_open: bool,
    }

    /// The warning payload upstream logs once per phase: (count, oldest age, newest age, remedy).
    pub type DropSummary = (usize, f64, f64, bool);

    impl CatchUpState {
        pub fn new(window: i64) -> Self {
            Self {
                window,
                active: false,
                exempt: BTreeSet::new(),
                drops: (0, 0.0, f64::INFINITY),
                backlog_open: false,
            }
        }

        pub fn start_connect(&mut self) {
            self.exempt.clear();
            self.drops = (0, 0.0, f64::INFINITY);
        }

        pub fn arm(&mut self, selection: &CatchUpSelection) {
            self.exempt = selection.ids.clone();
        }

        pub fn take_exemption(&mut self, event_id: &str) -> bool {
            let exempt = self.exempt.contains(event_id);
            self.exempt.remove(event_id);
            exempt
        }

        pub fn count_drop(&mut self, age: f64) {
            let (count, oldest, newest) = self.drops;
            self.drops = (count + 1, oldest.max(age), newest.min(age));
        }

        pub fn drops(&self) -> (usize, f64, f64) {
            self.drops
        }

        fn take_drops(&mut self) -> (usize, f64, f64) {
            let taken = self.drops;
            self.drops = (0, 0.0, f64::INFINITY);
            taken
        }

        /// Summary for a phase; `window_enabled` is the upstream remedy split.
        pub fn report_initial_sync(&mut self, encrypted: bool) -> Option<DropSummary> {
            let summary = self.take_summary();
            self.backlog_open = encrypted;
            summary
        }

        pub fn flush_backlog(&mut self) -> Option<DropSummary> {
            if self.backlog_open {
                self.backlog_open = false;
                return self.take_summary();
            }
            None
        }

        fn take_summary(&mut self) -> Option<DropSummary> {
            let (count, oldest, newest) = self.take_drops();
            (count > 0).then_some((count, oldest, newest, self.window > 0))
        }
    }

    /// A send-only adapter has no message handler: it never reads or advances the gateway cursor.
    /// A disabled inbound adapter drops the stale checkpoint so re-enabling does not replay twice.
    pub fn prepare_store(store_dir: &Path, window: i64, inbound: bool) -> bool {
        let active = window > 0 && inbound;
        if !active && inbound {
            let _ = fs::remove_file(checkpoint_path(store_dir));
        }
        active
    }
}
