//! Parity oracles for `optional-skills/creative/excalidraw/scripts/upload.py`
//! @ a6d60ed (133 LOC, no upstream test file; oracles derive from the script).
//!
//! Deferred to CI: `cargo test` (agent execution disabled).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use hermes_tools::excalidraw_upload::{
    build_inner_payload, build_outer_payload, build_share_url, build_upload_request,
    concat_buffers, encode_key_base64url_nopad, encoding_metadata_json, parse_upload_response,
    seal_payload, validate_document, SealBackend, SealedUpload, UploadError, UPLOAD_TIMEOUT_SECS,
    UPLOAD_URL,
};

fn be_word(n: u32) -> Vec<u8> {
    n.to_be_bytes().to_vec()
}

fn split_envelope(envelope: &[u8]) -> (u32, Vec<Vec<u8>>) {
    let version = u32::from_be_bytes(envelope[0..4].try_into().unwrap());
    let mut parts = Vec::new();
    let mut i = 4;
    while i < envelope.len() {
        let len = u32::from_be_bytes(envelope[i..i + 4].try_into().unwrap()) as usize;
        i += 4;
        parts.push(envelope[i..i + len].to_vec());
        i += len;
    }
    (version, parts)
}

// ── concat_buffers ──────────────────────────────────────────────────────

#[test]
fn concat_layout_matches_struct_pack() {
    // concat_buffers(b"AB", b"C") == version ++ len ++ bytes ++ len ++ bytes.
    let got = concat_buffers(&[b"AB", b"C"]).unwrap();
    let mut want = be_word(1);
    want.extend_from_slice(&be_word(2));
    want.extend_from_slice(b"AB");
    want.extend_from_slice(&be_word(1));
    want.extend_from_slice(b"C");
    assert_eq!(got, want);
}

#[test]
fn concat_no_buffers_is_version_word_only() {
    assert_eq!(concat_buffers(&[]).unwrap(), be_word(1));
}

#[test]
fn concat_empty_buffer_keeps_zero_length_word() {
    let (version, parts) = split_envelope(&concat_buffers(&[b""]).unwrap());
    assert_eq!(version, 1);
    assert_eq!(parts, vec![Vec::<u8>::new()]);
}

// ── payloads and metadata ───────────────────────────────────────────────

#[test]
fn inner_payload_is_metadata_then_doc() {
    let doc = r#"{"elements":[],"appState":{}}"#;
    let (version, parts) = split_envelope(&build_inner_payload(doc).unwrap());
    assert_eq!(version, 1);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], b"{}");
    assert_eq!(parts[1], doc.as_bytes());
}

#[test]
fn encoding_metadata_matches_upstream_literal() {
    assert_eq!(
        encoding_metadata_json(),
        r#"{"version":2,"compression":"pako@1","encryption":"AES-GCM"}"#
    );
}

#[test]
fn outer_payload_is_meta_then_iv_then_ciphertext() {
    let meta = encoding_metadata_json().into_bytes();
    let iv = [7u8; 12];
    let enc = b"ciphertext";
    let (version, parts) = split_envelope(&build_outer_payload(&meta, &iv, enc).unwrap());
    assert_eq!(version, 1);
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0], meta);
    assert_eq!(parts[1], iv.to_vec());
    assert_eq!(parts[2], enc.to_vec());
}

// ── key encoding and share URL ──────────────────────────────────────────

#[test]
fn key_encoder_matches_base64_crate_vectors() {
    for raw in [vec![0u8; 16], vec![0xFFu8; 16], (0u8..=15).collect::<Vec<_>>()] {
        assert_eq!(encode_key_base64url_nopad(&raw), URL_SAFE_NO_PAD.encode(&raw));
    }
}

#[test]
fn zero_key_vector_is_22_chars_no_padding() {
    let got = encode_key_base64url_nopad(&[0u8; 16]);
    assert_eq!(got, "AAAAAAAAAAAAAAAAAAAAAA");
    assert!(!got.contains('='));
}

#[test]
fn share_url_format_matches_upstream_fstring() {
    let url = build_share_url("abc123", &[0u8; 16]);
    assert_eq!(
        url,
        "https://excalidraw.com/#json=abc123,AAAAAAAAAAAAAAAAAAAAAA"
    );
}

// ── response parsing ────────────────────────────────────────────────────

#[test]
fn parse_ok_returns_file_id() {
    assert_eq!(
        parse_upload_response(200, r#"{"id":"abc123"}"#).unwrap(),
        "abc123"
    );
}

#[test]
fn parse_non_200_reports_status_verbatim() {
    let err = parse_upload_response(500, "boom").unwrap_err();
    assert_eq!(
        err,
        UploadError::InvalidResponse("Upload failed with HTTP 500".to_string())
    );
}

#[test]
fn parse_missing_empty_or_null_id_reports_response() {
    for body in [r#"{}"#, r#"{"id":""}"#, r#"{"id":null}"#, r#"{"id":42}"#] {
        let err = parse_upload_response(200, body).unwrap_err();
        assert!(
            matches!(err, UploadError::MissingFileId(_)),
            "body {body} must raise MissingFileId"
        );
        assert!(err.to_string().contains("Upload returned no file ID"));
    }
}

#[test]
fn parse_garbage_body_is_invalid_response() {
    assert!(matches!(
        parse_upload_response(200, "not json").unwrap_err(),
        UploadError::InvalidResponse(_)
    ));
}

// ── document validation ─────────────────────────────────────────────────

#[test]
fn validate_doc_with_elements_is_clean() {
    let v = validate_document(r#"{"elements":[],"appState":{}}"#).unwrap();
    assert!(!v.missing_elements);
}

#[test]
fn validate_doc_without_elements_flags_warning() {
    // Upstream warns and uploads anyway; the flag carries the warning.
    let v = validate_document(r#"{"appState":{}}"#).unwrap();
    assert!(v.missing_elements);
}

#[test]
fn validate_non_object_json_flags_warning() {
    assert!(validate_document("[1,2]").unwrap().missing_elements);
}

#[test]
fn validate_garbage_is_invalid_json() {
    assert!(matches!(
        validate_document("{oops").unwrap_err(),
        UploadError::InvalidJson(_)
    ));
}

// ── seal seam ───────────────────────────────────────────────────────────

/// Deterministic stand-in for zlib + AES-GCM + urandom. Lives in tests/
/// only; production code never sees it.
struct DeterministicSeal;

impl SealBackend for DeterministicSeal {
    fn random_key(&self) -> [u8; 16] {
        [0x42; 16]
    }
    fn random_iv(&self) -> [u8; 12] {
        [0x07; 12]
    }
    fn compress(&self, inner_payload: &[u8]) -> Vec<u8> {
        // Reversible stand-in: length word + bytes (never shipped as zlib).
        let mut out = (inner_payload.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(inner_payload);
        out
    }
    fn encrypt(&self, compressed: &[u8], key: &[u8; 16], iv: &[u8; 12]) -> Vec<u8> {
        // Reversible stand-in: xor fold (never shipped as AES-GCM).
        compressed
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ key[i % 16] ^ iv[i % 12])
            .collect()
    }
}

#[test]
fn seal_assembles_inner_then_outer_with_backend_bytes() {
    let doc = r#"{"elements":[]}"#;
    let sealed: SealedUpload = seal_payload(&DeterministicSeal, doc).unwrap();
    assert_eq!(sealed.key, [0x42; 16]);
    assert_eq!(sealed.iv, [0x07; 12]);
    // Outer envelope must embed exactly the backend's iv and ciphertext.
    let (_, parts) = split_envelope(&sealed.outer_payload);
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0], sealed.encoding_meta);
    assert_eq!(parts[0], encoding_metadata_json().into_bytes());
    assert_eq!(parts[1], vec![0x07; 12]);
    assert_eq!(parts[2], sealed.encrypted);
    // Compressed bytes cover the real inner payload; strip the stand-in
    // length word first.
    let (_, inner_parts) = split_envelope(&sealed.compressed[4..]);
    assert_eq!(inner_parts[0], b"{}");
    assert_eq!(inner_parts[1], doc.as_bytes());
}

#[test]
fn upload_request_carries_url_body_and_30s_timeout() {
    let sealed = seal_payload(&DeterministicSeal, r#"{"elements":[]}"#).unwrap();
    let req = build_upload_request(&sealed);
    assert_eq!(req.url, UPLOAD_URL);
    assert_eq!(req.url, "https://json.excalidraw.com/api/v2/post/");
    assert_eq!(req.body, sealed.outer_payload);
    assert_eq!(req.timeout_secs, UPLOAD_TIMEOUT_SECS);
    assert_eq!(req.timeout_secs, 30);
}

#[test]
fn end_to_end_share_url_from_sealed_key_and_parsed_id() {
    let sealed = seal_payload(&DeterministicSeal, r#"{"elements":[]}"#).unwrap();
    let id = parse_upload_response(200, r#"{"id":"abc123"}"#).unwrap();
    let url = build_share_url(&id, &sealed.key);
    assert_eq!(
        url,
        format!(
            "https://excalidraw.com/#json=abc123,{}",
            URL_SAFE_NO_PAD.encode(sealed.key)
        )
    );
}
