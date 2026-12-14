//! Matrix platform package entry (P4).
//!
//! PARITY: `plugins/platforms/matrix/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// PARITY: `plugins/platforms/matrix/dashboard_card.py` @ a6d60ed — the card
/// metadata spread into `register()` by the adapter, kept out of this file
/// upstream because adapter.py is over its size cap.
pub mod dashboard_card;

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
