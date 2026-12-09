//! Port of `plugins/platforms/a2a/card_signature.py` (pinned `a6d60ed`).
//!
//! Agent Card signature verification (A2A v1.0 §8.4). An unverified card is attacker-controlled
//! data: with trust anchors configured, a present-but-invalid signature is refused, and a forged
//! key under a legitimate `kid` cannot help the peer. Without anchors the module is inert unless
//! verification is required.
//!
//! Divergences: upstream uses `jwt.algorithms` plus `cryptography` for real JWS verification. The
//! `hermes-platforms` crate has no crypto dependency and its manifest is frozen, so the host
//! supplies the verifier for `(alg, signing_input, signature, jwk)`; this module owns base64url,
//! JCS canonicalisation, the algorithm allowlist, candidate order, JWK `alg` pinning and every
//! verdict/reason. A verifier that cannot load a key simply returns `false`, so another trusted
//! candidate is still tried. File reads and their warnings belong to the host too.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// Algorithms a card signature may use. `none` and symmetric HMAC are never accepted: the key is
/// public, so an `HS*` check would accept anyone who knows it.
pub const ALLOWED_ALGS: &[&str] = &[
    "RS256", "RS384", "RS512", "PS256", "PS384", "PS512", "ES256", "ES256K", "ES384", "ES512",
    "EdDSA",
];

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_value(byte: u8) -> Option<u8> {
    B64URL
        .iter()
        .position(|&candidate| candidate == byte)
        .map(|index| index as u8)
}

/// Decode unpadded or padded base64url; invalid characters or a 1-character tail are rejected.
pub fn b64url_decode(data: &str) -> Result<Vec<u8>, String> {
    let mut digits = Vec::new();
    for byte in data.bytes() {
        if byte == b'=' {
            continue;
        }
        let Some(value) = b64_value(byte) else {
            return Err("invalid base64url data".into());
        };
        digits.push(value);
    }
    if digits.len() % 4 == 1 {
        return Err("invalid base64url length".into());
    }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3);
    for chunk in digits.chunks(4) {
        let mut bits = 0u32;
        for &digit in chunk {
            bits = (bits << 6) | u32::from(digit);
        }
        bits <<= (4 - chunk.len()) * 6;
        out.push((bits >> 16) as u8);
        if chunk.len() > 2 {
            out.push((bits >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(bits as u8);
        }
    }
    Ok(out)
}

/// Encode bytes as unpadded base64url.
pub fn b64url_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let mut bits = 0u32;
        for &byte in chunk {
            bits = (bits << 8) | u32::from(byte);
        }
        bits <<= (3 - chunk.len()) * 8;
        out.push(B64URL[(bits >> 18) as usize & 63] as char);
        out.push(B64URL[(bits >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(B64URL[(bits >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(B64URL[bits as usize & 63] as char);
        }
    }
    out
}

/// RFC 8785 JCS bytes of the card without its `signatures` member: sorted keys, compact
/// separators, literal UTF-8, integers only. Floats are malformed cards, never silently encoded.
pub fn canonicalize(card: &Value) -> Result<Vec<u8>, String> {
    let Some(fields) = card.as_object() else {
        return Err("card must be an object".into());
    };
    let mut sorted = BTreeMap::new();
    for (key, value) in fields {
        if key != "signatures" {
            sorted.insert(key.clone(), canonical_value(value)?);
        }
    }
    let mut object = Map::new();
    for (key, value) in sorted {
        object.insert(key, value);
    }
    serde_json::to_vec(&Value::Object(object)).map_err(|error| error.to_string())
}

fn canonical_value(value: &Value) -> Result<Value, String> {
    match value {
        Value::Number(number) if number.is_f64() => {
            Err("card contains a floating-point value".into())
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Ok(value.clone()),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(canonical_value(item)?);
            }
            Ok(Value::Array(out))
        }
        Value::Object(fields) => {
            let mut sorted = BTreeMap::new();
            for (key, item) in fields {
                sorted.insert(key.clone(), canonical_value(item)?);
            }
            let mut object = Map::new();
            for (key, item) in sorted {
                object.insert(key, item);
            }
            Ok(Value::Object(object))
        }
    }
}

/// `(trusted, reason)`. `trusted` says whether the card's endpoints and skills may be used.
/// `verify` performs the real JWS check for one trusted JWK and returns `false` on any load error.
pub fn verify_card_signatures<V>(
    card: Option<&Value>,
    trusted_signers: &BTreeMap<String, Value>,
    require: bool,
    verify: V,
) -> (bool, String)
where
    V: FnMut(&str, &[u8], &[u8], &Value) -> bool,
{
    let Some(card) = card.filter(|value| value.is_object()) else {
        return (
            !require,
            "the Agent Card could not be fetched, so no signature can be verified".into(),
        );
    };
    let signatures = card.get("signatures").and_then(Value::as_array);
    let has_signatures = signatures.is_some_and(|entries| !entries.is_empty());

    if trusted_signers.is_empty() {
        if require {
            return (
                false,
                "A2A_REQUIRE_CARD_SIGNATURE is set but no A2A_TRUSTED_SIGNERS are configured"
                    .into(),
            );
        }
        if has_signatures {
            return (true, "unverified: no trusted signers configured".into());
        }
        return (true, "no signature to verify".into());
    }
    if !has_signatures {
        if require {
            return (
                false,
                "card has no signatures and A2A_TRUSTED_SIGNERS is configured".into(),
            );
        }
        return (
            true,
            "unsigned card accepted (A2A_REQUIRE_CARD_SIGNATURE is off)".into(),
        );
    }

    let payload = match canonicalize(card) {
        Ok(payload) => b64url_encode(&payload),
        Err(error) => return (false, format!("card could not be canonicalised: {error}")),
    };
    let mut verify = verify;
    for entry in signatures.expect("has_signatures proves the array is present") {
        if verify_one(entry, &payload, trusted_signers, &mut verify) {
            return (true, "signature verified against a trusted signer".into());
        }
    }
    (
        false,
        "no signature verified against a trusted signer (forged card or unknown key)".into(),
    )
}

fn verify_one<V>(
    entry: &Value,
    payload_b64: &str,
    trusted: &BTreeMap<String, Value>,
    verify: &mut V,
) -> bool
where
    V: FnMut(&str, &[u8], &[u8], &Value) -> bool,
{
    let Some(fields) = entry.as_object() else {
        return false;
    };
    let Some(protected) = fields.get("protected").and_then(Value::as_str) else {
        return false;
    };
    let Some(signature_b64) = fields.get("signature").and_then(Value::as_str) else {
        return false;
    };
    let Ok(header_bytes) = b64url_decode(protected) else {
        return false;
    };
    let Ok(header) = serde_json::from_slice::<Value>(&header_bytes) else {
        return false;
    };
    let Some(header_fields) = header.as_object() else {
        return false;
    };
    let Some(alg) = header_fields.get("alg").and_then(Value::as_str) else {
        return false;
    };
    if !ALLOWED_ALGS.contains(&alg) {
        return false;
    }
    let Ok(signature) = b64url_decode(signature_b64) else {
        return false;
    };
    let signing_input = format!("{protected}.{payload_b64}");
    let kid = header_fields.get("kid").and_then(Value::as_str);
    let mut candidates: Vec<&Value> = Vec::new();
    if let Some(kid) = kid {
        if let Some(jwk) = trusted.get(kid) {
            candidates.push(jwk);
        }
    }
    for (key, jwk) in trusted {
        if Some(key.as_str()) != kid {
            candidates.push(jwk);
        }
    }
    for jwk in candidates {
        let Some(jwk_fields) = jwk.as_object() else {
            continue;
        };
        if let Some(pinned) = jwk_fields.get("alg").and_then(Value::as_str) {
            if pinned != alg {
                continue;
            }
        }
        if verify(alg, signing_input.as_bytes(), &signature, jwk) {
            return true;
        }
    }
    false
}

/// Parse `A2A_TRUSTED_SIGNERS` into `{kid: jwk}`: inline JWKS JSON or a path read by the host.
/// Keys without a usable `kid` are kept under a synthetic handle and still tried. Anything
/// unparseable returns an empty map so a misconfiguration fails inert.
pub fn load_trusted_signers<F>(raw: &str, read_file: F) -> BTreeMap<String, Value>
where
    F: FnOnce(&str) -> Result<String, String>,
{
    let raw = raw.trim();
    if raw.is_empty() {
        return BTreeMap::new();
    }
    let text = if raw.starts_with('{') {
        raw.to_string()
    } else {
        let Ok(text) = read_file(raw) else {
            return BTreeMap::new();
        };
        text
    };
    let Ok(data) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    let Some(keys) = data.get("keys").and_then(Value::as_array) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (index, jwk) in keys.iter().enumerate() {
        if jwk.is_object() {
            out.insert(trusted_handle(jwk, index), jwk.clone());
        }
    }
    out
}

fn trusted_handle(jwk: &Value, index: usize) -> String {
    match jwk.get("kid") {
        Some(Value::String(kid)) if !kid.is_empty() => kid.clone(),
        Some(Value::Number(number)) if number.as_f64().is_some_and(|value| value != 0.0) => {
            number.to_string()
        }
        Some(Value::Bool(true)) => "True".into(),
        _ => format!("__nokid_{index}"),
    }
}
