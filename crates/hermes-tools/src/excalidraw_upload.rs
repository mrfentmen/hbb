//! Excalidraw share-upload payload builder, ported from
//! `optional-skills/creative/excalidraw/scripts/upload.py` @ a6d60ed (133 LOC).
//!
//! Upstream encrypts the diagram client-side (AES-GCM-128) and POSTs a
//! two-layer `concat_buffers` envelope to excalidraw.com, then prints a
//! shareable URL whose fragment carries the file id and the base64url key.
//! This module ports every pure step: the v1 envelope layout, the inner and
//! outer payload assembly, the encoding-metadata document, document
//! validation, response parsing, key encoding, and share-URL building.
//!
//! SEAM (documented, not invented here): compression (`zlib.compress`) and
//! AES-GCM encryption need `flate2`/`aes-gcm`, which are absent from the
//! frozen `hermes-tools` `[dependencies]` (this crate's `Cargo.toml` cannot
//! gain deps), and the POST itself performs no I/O here. Randomness,
//! compression, and encryption arrive through [`SealBackend`]; the HTTP
//! exchange is reduced to a pure [`UploadRequest`] (URL, body, timeout) plus
//! [`parse_upload_response`]. A production backend lands with the dep freeze
//! lift; until then no fake success is possible because sealing without a
//! backend does not compile into a URL.
//!
//! DIVERGENCES (same names as upstream):
//! - `concat_buffers` overflow (`struct.pack(">I")` raising past 4 GiB)
//!   surfaces as [`UploadError::TooLarge`] instead of `struct.error`.
//! - Upstream `upload()` reads randomness from `os.urandom`; here the
//!   backend supplies key and nonce, so tests are deterministic.
//! - Upstream exits the process on CLI misuse; this library returns typed
//!   errors and leaves process exit to the caller.

use serde_json::Value;

/// No-auth public upload endpoint (upstream `UPLOAD_URL`).
pub const UPLOAD_URL: &str = "https://json.excalidraw.com/api/v2/post/";

/// Share-URL prefix (upstream `f"https://excalidraw.com/#json={file_id},{key}"`).
pub const SHARE_BASE_URL: &str = "https://excalidraw.com/#json=";

/// POST timeout in seconds (upstream `urlopen(req, timeout=30)`).
pub const UPLOAD_TIMEOUT_SECS: u64 = 30;

/// Typed upload failures. Upstream raises `RuntimeError` with the messages
/// preserved verbatim in the two response variants below.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UploadError {
    /// A single envelope buffer exceeds the 4 GiB `>I` length field.
    #[error("buffer exceeds 4 GiB concat limit")]
    TooLarge,
    /// The `.excalidraw` file content is not valid JSON.
    #[error("invalid excalidraw JSON: {0}")]
    InvalidJson(String),
    /// Non-200 status or an unparsable success body.
    #[error("{0}")]
    InvalidResponse(String),
    /// A 200 response whose JSON carries no usable `id`.
    #[error("{0}")]
    MissingFileId(String),
}

/// Build the Excalidraw v2 concat-buffers envelope: `[version=1 (4B BE)]`
/// then per buffer `[length (4B BE)] [bytes]`.
pub fn concat_buffers(buffers: &[&[u8]]) -> Result<Vec<u8>, UploadError> {
    let mut out = Vec::with_capacity(4 + buffers.iter().map(|b| 4 + b.len()).sum::<usize>());
    out.extend_from_slice(&1u32.to_be_bytes());
    for buf in buffers {
        let len = u32::try_from(buf.len()).map_err(|_| UploadError::TooLarge)?;
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(buf);
    }
    Ok(out)
}

/// Inner payload: `concat_buffers(file_metadata, data)` where `file_metadata`
/// is upstream's literal `json.dumps({})` (`"{}"`) and `data` is the raw
/// `.excalidraw` file bytes.
pub fn build_inner_payload(excalidraw_json: &str) -> Result<Vec<u8>, UploadError> {
    concat_buffers(&[b"{}", excalidraw_json.as_bytes()])
}

/// Encoding-metadata document: upstream's literal
/// `{"version": 2, "compression": "pako@1", "encryption": "AES-GCM"}`.
/// Key order matches upstream `json.dumps` insertion order.
pub fn encoding_metadata_json() -> String {
    serde_json::json!({
        "version": 2,
        "compression": "pako@1",
        "encryption": "AES-GCM",
    })
    .to_string()
}

/// Outer payload: `concat_buffers(encoding_meta, iv, encrypted)`.
pub fn build_outer_payload(
    encoding_meta: &[u8],
    iv: &[u8],
    encrypted: &[u8],
) -> Result<Vec<u8>, UploadError> {
    concat_buffers(&[encoding_meta, iv, encrypted])
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url-encode without padding (upstream `urlsafe_b64encode(...).rstrip(b"=")`).
/// Implemented on std only: `base64` is a dev-dependency of this crate, so
/// production code cannot import it while `Cargo.toml` is frozen.
pub fn encode_key_base64url_nopad(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len().div_ceil(3) * 4);
    for chunk in raw.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64URL[((n >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64URL[(n & 63) as usize] as char);
        }
    }
    out
}

/// Shareable URL: `https://excalidraw.com/#json={file_id},{key_b64}`.
pub fn build_share_url(file_id: &str, raw_key: &[u8; 16]) -> String {
    format!(
        "{SHARE_BASE_URL}{file_id},{}",
        encode_key_base64url_nopad(raw_key)
    )
}

/// Outcome of [`validate_document`]: upstream warns (not errors) when the
/// `elements` key is absent and uploads anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentValidation {
    /// True when the document has no top-level `elements` key.
    pub missing_elements: bool,
}

/// Parse the file content as JSON (upstream `json.loads` plus the
/// `elements`-key warning flag). Non-object JSON can hold no `elements` key,
/// so it reports `missing_elements` exactly like upstream's `not in` check.
pub fn validate_document(content: &str) -> Result<DocumentValidation, UploadError> {
    let doc: Value =
        serde_json::from_str(content).map_err(|e| UploadError::InvalidJson(e.to_string()))?;
    Ok(DocumentValidation {
        missing_elements: doc.get("elements").is_none(),
    })
}

/// Parse the POST result: non-200 raises (upstream `Upload failed with HTTP`),
/// and a 200 without a usable `id` raises (upstream `Upload returned no file
/// ID`). Returns the file id on success.
pub fn parse_upload_response(status: u16, body: &str) -> Result<String, UploadError> {
    if status != 200 {
        return Err(UploadError::InvalidResponse(format!("Upload failed with HTTP {status}")));
    }
    let result: Value = serde_json::from_str(body).map_err(|e| {
        UploadError::InvalidResponse(format!("Upload response is not valid JSON: {e}"))
    })?;
    match result.get("id").and_then(Value::as_str) {
        Some(id) if !id.is_empty() => Ok(id.to_string()),
        _ => Err(UploadError::MissingFileId(format!(
            "Upload returned no file ID. Response: {result}"
        ))),
    }
}

/// Randomness, compression, and encryption behind the seal step. Upstream uses
/// `os.urandom`, `zlib.compress`, and `cryptography.AESGCM`; none is callable
/// from this crate while its dependencies are frozen, so the production
/// implementation arrives with the dep lift and tests implement this trait.
pub trait SealBackend {
    /// 128-bit content key (upstream `os.urandom(16)`).
    fn random_key(&self) -> [u8; 16];
    /// 12-byte nonce (upstream `os.urandom(12)`).
    fn random_iv(&self) -> [u8; 12];
    /// `zlib.compress` of the inner payload.
    fn compress(&self, inner_payload: &[u8]) -> Vec<u8>;
    /// AES-GCM-128 seal of the compressed payload (no associated data).
    fn encrypt(&self, compressed: &[u8], key: &[u8; 16], iv: &[u8; 12]) -> Vec<u8>;
}

/// Sealed envelope plus the secrets needed to finish the share URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedUpload {
    /// `zlib.compress` output over the inner payload.
    pub compressed: Vec<u8>,
    /// Raw 128-bit content key (base64url-encoded into the share URL).
    pub key: [u8; 16],
    /// 12-byte nonce, embedded in the outer payload.
    pub iv: [u8; 12],
    /// AES-GCM ciphertext (tag appended, as `cryptography` returns it).
    pub encrypted: Vec<u8>,
    /// `concat_buffers(encoding_meta, iv, encrypted)` POST body.
    pub outer_payload: Vec<u8>,
    /// UTF-8 encoding-metadata document.
    pub encoding_meta: Vec<u8>,
}

/// Run the pure half of upstream `upload()`: inner payload, compress, key and
/// nonce, encrypt, outer payload. Transport and URL assembly stay with the
/// caller via [`build_upload_request`] and [`build_share_url`].
pub fn seal_payload(
    backend: &dyn SealBackend,
    excalidraw_json: &str,
) -> Result<SealedUpload, UploadError> {
    let inner = build_inner_payload(excalidraw_json)?;
    let compressed = backend.compress(&inner);
    let key = backend.random_key();
    let iv = backend.random_iv();
    let encrypted = backend.encrypt(&compressed, &key, &iv);
    let encoding_meta = encoding_metadata_json().into_bytes();
    let outer_payload = build_outer_payload(&encoding_meta, &iv, &encrypted)?;
    Ok(SealedUpload {
        compressed,
        key,
        iv,
        encrypted,
        outer_payload,
        encoding_meta,
    })
}

/// Pure POST description: URL, body, and the 30 s upstream timeout.
/// The caller performs the blocking POST (e.g. `reqwest`) and feeds the
/// status and body into [`parse_upload_response`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadRequest {
    pub url: String,
    pub body: Vec<u8>,
    pub timeout_secs: u64,
}

/// Build the POST description for a sealed envelope.
pub fn build_upload_request(sealed: &SealedUpload) -> UploadRequest {
    UploadRequest {
        url: UPLOAD_URL.to_string(),
        body: sealed.outer_payload.clone(),
        timeout_secs: UPLOAD_TIMEOUT_SECS,
    }
}
