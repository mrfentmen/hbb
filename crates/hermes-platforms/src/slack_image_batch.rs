//! Port of `plugins/platforms/slack/adapter_image_batch.py` (pinned `a6d60ed`):
//! collection of one Slack `files_upload_v2` batch from local paths and remote image URLs.
//!
//! The Python module injects `unquote`, `is_safe_url`, an SSRF-safe HTTP client factory and a
//! log-safe URL formatter. Here those seams are real implementations: percent decoding, an
//! SSRF preflight (re-checked on every redirect), and one blocking HTTP client per batch with
//! the upstream 30 s timeout and media byte cap. Callers log the refused pairs themselves.
//!
//! Divergence: upstream also revalidates at connect time after DNS resolution; this port has
//! no transport hook, so a hostile host that changes its DNS answer between preflight and dial
//! is not caught. Hostnames are checked through every resolved address before each request.
//! Proxy environment variables are not used: the guard validates the host it dials.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::header::{CONTENT_TYPE, LOCATION};

/// Upstream `gateway.max_inbound_media_bytes` default: 128 MiB. `0` disables the cap.
pub const DEFAULT_MAX_IMAGE_BYTES: usize = 128 * 1024 * 1024;

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 10;
const IMAGE_CT_EXTS: [(&str, &str); 4] = [
    ("jpeg", "jpg"),
    ("jpg", "jpg"),
    ("gif", "gif"),
    ("webp", "webp"),
];

/// One `files_upload_v2` entry: either a local path (`file`) or downloaded bytes (`content`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageUpload {
    LocalFile { file: PathBuf, filename: String },
    Content { content: Vec<u8>, filename: String },
}

/// The three upstream return values: uploads, alt texts for the initial comment, and
/// `(url, alt)` pairs the caller must keep as text instead of losing the image.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageBatch {
    pub file_uploads: Vec<ImageUpload>,
    pub initial_comment_parts: Vec<String>,
    pub refused: Vec<(String, String)>,
}

/// Per-batch limits supplied by the caller (this crate does not read gateway config).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageBatchLimits {
    pub max_bytes: usize,
    pub allow_private: bool,
}

impl Default for ImageBatchLimits {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_IMAGE_BYTES,
            allow_private: false,
        }
    }
}

/// Collect the `files_upload_v2` entries for one chunk of `(image_url, alt_text)` pairs.
///
/// `file://` URLs use the local path directly; other URLs must pass the SSRF check and be
/// downloaded whole under `max_bytes`. Missing local files, unsafe URLs, failed downloads and
/// oversized bodies are refused, never uploaded truncated.
pub fn collect_image_uploads(chunk: &[(String, String)], limits: ImageBatchLimits) -> ImageBatch {
    let mut batch = ImageBatch::default();
    let mut client: Option<Client> = None;

    for (image_url, alt_text) in chunk {
        if let Some(path) = image_url.strip_prefix("file://") {
            if !alt_text.is_empty() {
                batch.initial_comment_parts.push(alt_text.clone());
            }
            let local_path = unquote(path);
            if !Path::new(&local_path).exists() {
                continue;
            }
            let filename = local_path.rsplit('/').next().unwrap_or("").to_owned();
            batch.file_uploads.push(ImageUpload::LocalFile {
                file: PathBuf::from(local_path),
                filename,
            });
            continue;
        }

        if !is_safe_url(image_url, limits.allow_private) {
            batch.refused.push((image_url.clone(), alt_text.clone()));
            continue;
        }
        if client.is_none() {
            client = build_client();
        }
        let Some(http) = client.as_ref() else {
            batch.refused.push((image_url.clone(), alt_text.clone()));
            continue;
        };
        match download(http, image_url, limits) {
            Some((content, content_type)) => {
                if !alt_text.is_empty() {
                    batch.initial_comment_parts.push(alt_text.clone());
                }
                let ext = extension_for_content_type(&content_type);
                let filename = format!("image_{}.{}", batch.file_uploads.len(), ext);
                batch
                    .file_uploads
                    .push(ImageUpload::Content { content, filename });
            }
            None => batch.refused.push((image_url.clone(), alt_text.clone())),
        }
    }

    batch
}

// shortcut: bypasses HTTP(S)_PROXY; upgrade when proxy egress has an equivalent SSRF guard.
fn build_client() -> Option<Client> {
    Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .ok()
}

fn download(http: &Client, url: &str, limits: ImageBatchLimits) -> Option<(Vec<u8>, String)> {
    let mut current = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        if !is_safe_url(&current, limits.allow_private) {
            return None;
        }
        let response = http.get(current.as_str()).send().ok()?;
        if response.status().is_redirection() {
            let location = response.headers().get(LOCATION)?.to_str().ok()?;
            current = resolve_location(&current, location);
            continue;
        }
        let response = response.error_for_status().ok()?;
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_owned();
        if limits.max_bytes > 0 {
            if let Some(declared) = response.content_length() {
                if declared > limits.max_bytes as u64 {
                    return None;
                }
            }
        }
        let read_limit = if limits.max_bytes == 0 {
            u64::MAX
        } else {
            limits.max_bytes as u64 + 1
        };
        let mut body = Vec::new();
        response.take(read_limit).read_to_end(&mut body).ok()?;
        if limits.max_bytes > 0 && body.len() > limits.max_bytes {
            return None;
        }
        return Some((body, content_type));
    }
    None
}

fn resolve_location(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return location.to_owned();
    };
    if let Some(authority) = location.strip_prefix("//") {
        return format!("{scheme}:{authority}");
    }
    let authority = rest.split('/').next().unwrap_or("");
    if location.starts_with('/') {
        return format!("{scheme}://{authority}{location}");
    }
    let path = rest.split_once('/').map(|(_, path)| path).unwrap_or("");
    let dir = path.rfind('/').map(|i| &path[..i + 1]).unwrap_or("");
    format!("{scheme}://{authority}{dir}{location}")
}

fn extension_for_content_type(content_type: &str) -> &'static str {
    IMAGE_CT_EXTS
        .iter()
        .find(|(needle, _)| content_type.contains(needle))
        .map(|(_, ext)| *ext)
        .unwrap_or("png")
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                decoded.push(high * 16 + low);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn is_safe_url(url: &str, allow_private: bool) -> bool {
    if url.chars().any(|c| c.is_control()) {
        return false;
    }
    let (scheme, rest) = match url.strip_prefix("http://") {
        Some(rest) => ("http", rest),
        None => match url.strip_prefix("https://") {
            Some(rest) => ("https", rest),
            None => return false,
        },
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('\\')
        || authority.contains('@')
        || authority.contains('%')
        || authority.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Some((host, explicit_port)) = split_authority(authority) else {
        return false;
    };
    if host.is_empty() {
        return false;
    }
    let hostname = host.to_ascii_lowercase();
    if hostname == "metadata.google.internal" || hostname == "metadata.goog" {
        return false;
    }
    let port = explicit_port.unwrap_or(if scheme == "https" { 443 } else { 80 });
    let addresses: Vec<IpAddr> = if let Ok(ip) = host.parse() {
        vec![ip]
    } else {
        match (host, port).to_socket_addrs() {
            Ok(addrs) => addrs.map(|addr| addr.ip()).collect(),
            Err(_) => return false,
        }
    };
    !addresses.is_empty()
        && addresses
            .into_iter()
            .all(|ip| !always_blocked(ip) && (allow_private || !blocked(ip)))
}

fn split_authority(authority: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        let tail = &rest[end + 1..];
        let port = if tail.is_empty() {
            None
        } else {
            Some(tail.strip_prefix(':')?.parse().ok()?)
        };
        return Some((host, port));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Some((host, Some(port.parse().ok()?))),
        None => Some((authority, None)),
    }
}

fn always_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => always_blocked_v4(v4),
        IpAddr::V6(v6) => {
            v6.to_ipv4_mapped().is_some_and(always_blocked_v4)
                || v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
        }
    }
}

fn always_blocked_v4(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    (octets[0] == 169 && octets[1] == 254) || v4 == Ipv4Addr::new(100, 100, 100, 200)
}

fn blocked(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                // 240/4: std's Ipv4Addr::is_reserved is still unstable.
                || octets[0] >= 240
                || v4.is_multicast()
                || v4.is_unspecified()
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        IpAddr::V6(v6) => {
            v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}
