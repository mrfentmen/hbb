//! Editor prompt content -> `prompt.submit` text and staged image attachments.
//!
//! PARITY: `acp_adapter/gateway_media.py` @ a6d60ed (whole module).
//! Upstream fetches remote images and caches staged bytes through
//! `gateway.platforms.base` (`cache_image_from_url` /
//! `cache_image_from_bytes`, the SSRF-guarded fetcher and profile image
//! cache). Those live in the gateway lane, so they enter here as injected
//! seams ([`ImageStager`], `fetch_remote_image`); all staging decisions —
//! ordering, limits, sniffing, degradation to text — are this module's.

use base64::Engine;
use sha2::{Digest, Sha256};

/// `gateway.session_ingress_media._ATTACHMENT_LIMIT` (upstream line 135).
pub const ATTACHMENT_LIMIT: usize = 10;

/// Sniffed mime -> staged extension.
///
/// PARITY: `_IMAGE_EXT` (upstream line 136). The sniffed bytes are
/// authoritative; a client-declared type never reaches this far.
pub fn image_ext(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some(".png"),
        "image/jpeg" => Some(".jpg"),
        "image/gif" => Some(".gif"),
        "image/webp" => Some(".webp"),
        _ => None,
    }
}

/// The admission image type the bytes really are (png/jpeg/gif/webp), else None.
///
/// PARITY: `sniff_image_mime` (`gateway/session_ingress_media.py`
/// lines 139-149).
pub fn sniff_image_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// `GatewayClientError('acp_content_invalid')` equivalent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentInvalid;

impl std::fmt::Display for ContentInvalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("acp_content_invalid")
    }
}

impl std::error::Error for ContentInvalid {}

/// One staged attachment: sniffed-type file in the profile image cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub path: String,
    pub mime: String,
}

/// Converter output part (`acp_adapter.content` shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StagePart {
    Text(String),
    /// `{"type": "image_url", "image_url": {"url": ...}}` — `data:` URL,
    /// remote http(s) URL, or any other URL string.
    ImageUrl(String),
}

/// `stage_user_content` input: a plain string stays a plain string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageContent {
    Text(String),
    Parts(Vec<StagePart>),
}

/// Bytes staging seam (`cache_image_from_bytes` upstream).
///
/// Returns the staged path, or the refusal message upstream raises as
/// `ValueError` (rendered into the `[Image omitted: ...]` note).
pub trait ImageStager {
    fn cache_image_from_bytes(&self, raw: &[u8], ext: &str) -> Result<String, String>;
}

/// Shared-converter output -> `(text, attachments)` for `prompt.submit`.
///
/// PARITY: `stage_user_content` (upstream lines 35-94), minus the
/// `HERMES_HOME` override dance (callers stage under the owner's home;
/// admission never accepts another profile's cache) and the async
/// remote fetch (injected closure; `None` degrades to the URL as text,
/// exactly like an unfetchable remote image upstream).
///
/// Text-only prompts stay a plain string. A part admission cannot carry
/// (bmp/svg, over the media cap) degrades to a text note so the user's
/// text still runs.
pub fn stage_user_content(
    content: StageContent,
    stager: &dyn ImageStager,
    fetch_remote_image: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<(String, Vec<Attachment>), ContentInvalid> {
    let parts = match content {
        StageContent::Text(text) => return Ok((text, Vec::new())),
        StageContent::Parts(parts) => parts,
    };
    let mut texts: Vec<String> = Vec::new();
    let mut attachments: Vec<Attachment> = Vec::new();
    for part in parts {
        let url = match part {
            StagePart::Text(text) => {
                texts.push(text);
                continue;
            }
            StagePart::ImageUrl(url) => url,
        };
        if attachments.len() >= ATTACHMENT_LIMIT {
            return Err(ContentInvalid);
        }
        let raw: Vec<u8> = if let Some(payload) = url.strip_prefix("data:") {
            // `url.partition(',')[2]` upstream: payload after the first comma.
            let payload = payload.split_once(',').map(|(_, rest)| rest).unwrap_or("");
            base64::engine::general_purpose::STANDARD
                .decode(payload)
                .map_err(|_| ContentInvalid)?
        } else if url.starts_with("http://") || url.starts_with("https://") {
            match fetch_remote_image(&url) {
                Some(bytes) => bytes,
                None => {
                    texts.push(format!("[Image attached: {url}]"));
                    continue;
                }
            }
        } else {
            texts.push(format!("[Image attached: {url}]"));
            continue;
        };
        let Some(mime) = sniff_image_mime(&raw) else {
            texts.push("[Image omitted: unsupported image format]".to_string());
            continue;
        };
        // mime comes from sniff_image_mime, so the extension always exists.
        let ext = image_ext(mime).expect("sniffed mime has an extension");
        match stager.cache_image_from_bytes(&raw, ext) {
            Ok(path) => attachments.push(Attachment {
                path,
                mime: mime.to_string(),
            }),
            Err(exc) => texts.push(format!("[Image omitted: {exc}]")),
        }
    }
    Ok((texts.join("\n"), attachments))
}

/// Identity of one logical prompt as the editor sent it.
///
/// PARITY: `submit_fingerprint` (upstream lines 97-111), taken before
/// staging: a retry of the same prompt matches without re-fetching a
/// remote image. Each part contributes `kind || len(value) u64be ||
/// value bytes`; upstream `len(value)` counts str code points.
pub fn submit_fingerprint(session_id: &str, content: &StageContent) -> (String, String) {
    let mut digest = Sha256::new();
    let parts: Vec<(&str, &str)> = match content {
        StageContent::Text(text) => vec![("text", text.as_str())],
        StageContent::Parts(parts) => parts
            .iter()
            .map(|part| match part {
                StagePart::Text(text) => ("text", text.as_str()),
                StagePart::ImageUrl(url) => ("image", url.as_str()),
            })
            .collect(),
    };
    for (kind, value) in parts {
        digest.update(kind.as_bytes());
        digest.update((value.chars().count() as u64).to_be_bytes());
        digest.update(value.as_bytes());
    }
    (session_id.to_string(), hex(&digest.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct RecordingStager {
        calls: RefCell<Vec<(Vec<u8>, String)>>,
        fail_with: Option<String>,
    }

    impl RecordingStager {
        fn ok() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                fail_with: None,
            }
        }
    }

    impl ImageStager for RecordingStager {
        fn cache_image_from_bytes(&self, raw: &[u8], ext: &str) -> Result<String, String> {
            self.calls.borrow_mut().push((raw.to_vec(), ext.to_string()));
            match &self.fail_with {
                Some(msg) => Err(msg.clone()),
                None => Ok(format!("/cache/images/staged{ext}")),
            }
        }
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n01234567890123456789012345678901";

    fn data_url(bytes: &[u8]) -> String {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    }

    #[test]
    fn plain_string_stays_plain() {
        let (text, attachments) = stage_user_content(
            StageContent::Text("hello".into()),
            &RecordingStager::ok(),
            &|_| None,
        )
        .unwrap();
        assert_eq!(text, "hello");
        assert!(attachments.is_empty());
    }

    #[test]
    fn sniffed_bytes_choose_extension_not_declared_type() {
        // PARITY: test_acp_image_staging_boundary.py — PNG bytes declared
        // as anything stage as .png / image/png.
        let stager = RecordingStager::ok();
        let content = StageContent::Parts(vec![
            StagePart::Text("look".into()),
            StagePart::ImageUrl(data_url(PNG)),
        ]);
        let (text, attachments) = stage_user_content(content, &stager, &|_| None).unwrap();
        assert_eq!(text, "look");
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].mime, "image/png");
        assert!(attachments[0].path.ends_with(".png"));
        assert_eq!(stager.calls.borrow()[0].1, ".png");
    }

    #[test]
    fn unsupported_format_degrades_to_text_note() {
        let bmp = b"BM....";
        let (text, attachments) = stage_user_content(
            StageContent::Parts(vec![StagePart::ImageUrl(data_url(bmp))]),
            &RecordingStager::ok(),
            &|_| None,
        )
        .unwrap();
        assert_eq!(text, "[Image omitted: unsupported image format]");
        assert!(attachments.is_empty());
    }

    #[test]
    fn invalid_base64_is_content_invalid() {
        let err = stage_user_content(
            StageContent::Parts(vec![StagePart::ImageUrl(
                "data:image/png;base64,not*base64".into(),
            )]),
            &RecordingStager::ok(),
            &|_| None,
        )
        .unwrap_err();
        assert_eq!(err, ContentInvalid);
        assert_eq!(err.to_string(), "acp_content_invalid");
    }

    #[test]
    fn over_limit_is_content_invalid() {
        let parts: Vec<StagePart> = (0..=ATTACHMENT_LIMIT)
            .map(|_| StagePart::ImageUrl(data_url(PNG)))
            .collect();
        let err = stage_user_content(
            StageContent::Parts(parts),
            &RecordingStager::ok(),
            &|_| None,
        )
        .unwrap_err();
        assert_eq!(err, ContentInvalid);
    }

    #[test]
    fn unfetchable_remote_and_non_http_urls_degrade_to_text() {
        let content = StageContent::Parts(vec![
            StagePart::ImageUrl("https://example.invalid/x.png".into()),
            StagePart::ImageUrl("file:///tmp/x.png".into()),
        ]);
        let (text, attachments) =
            stage_user_content(content, &RecordingStager::ok(), &|_| None).unwrap();
        assert_eq!(
            text,
            "[Image attached: https://example.invalid/x.png]\n[Image attached: file:///tmp/x.png]"
        );
        assert!(attachments.is_empty());
    }

    #[test]
    fn fetched_remote_image_stages_by_sniffed_type() {
        let content = StageContent::Parts(vec![StagePart::ImageUrl(
            "https://example.invalid/x".into(),
        )]);
        let (text, attachments) =
            stage_user_content(content, &RecordingStager::ok(), &|_| Some(PNG.to_vec())).unwrap();
        assert_eq!(text, "");
        assert_eq!(attachments[0].mime, "image/png");
    }

    #[test]
    fn stager_refusal_degrades_to_text_note() {
        let stager = RecordingStager {
            calls: RefCell::new(Vec::new()),
            fail_with: Some("image over the media cap".into()),
        };
        let (text, attachments) = stage_user_content(
            StageContent::Parts(vec![StagePart::ImageUrl(data_url(PNG))]),
            &stager,
            &|_| None,
        )
        .unwrap();
        assert_eq!(text, "[Image omitted: image over the media cap]");
        assert!(attachments.is_empty());
    }

    #[test]
    fn fingerprint_matches_string_and_parts_and_separates_sessions() {
        let as_string = submit_fingerprint("s1", &StageContent::Text("héllo".into()));
        let as_parts = submit_fingerprint(
            "s1",
            &StageContent::Parts(vec![StagePart::Text("héllo".into())]),
        );
        assert_eq!(as_string, as_parts);
        let other = submit_fingerprint(
            "s2",
            &StageContent::Parts(vec![StagePart::Text("héllo".into())]),
        );
        assert_eq!(other.0, "s2");
        assert_eq!(other.1, as_string.1);
        let image = submit_fingerprint(
            "s1",
            &StageContent::Parts(vec![StagePart::ImageUrl("data:,x".into())]),
        );
        assert_ne!(image.1, as_string.1);
    }

    #[test]
    fn sniff_covers_all_admitted_types() {
        assert_eq!(sniff_image_mime(PNG), Some("image/png"));
        assert_eq!(sniff_image_mime(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(sniff_image_mime(b"GIF87a.."), Some("image/gif"));
        assert_eq!(sniff_image_mime(b"GIF89a.."), Some("image/gif"));
        assert_eq!(sniff_image_mime(b"RIFFxxxxWEBP"), Some("image/webp"));
        assert_eq!(sniff_image_mime(b"RIFFxxxxAVI "), None);
        assert_eq!(sniff_image_mime(b""), None);
    }
}
