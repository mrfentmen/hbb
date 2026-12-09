//! Behavior contract for `plugins/platforms/a2a/card_signature.py` @ `a6d60ed`.
//!
//! Mirrors `tests/plugins/test_a2a_card_signature.py`: JCS bytes exclude `signatures`, a forged
//! signature under a legitimate `kid` is refused, a tampered card cannot reuse its signature, a
//! misleading `kid` still tries every trusted key, and trust-anchor config fails inert. The real
//! crypto call is supplied by the test as the host verifier seam.

use std::collections::BTreeMap;

use hermes_platforms::a2a_card_signature::{
    b64url_decode, b64url_encode, canonicalize, load_trusted_signers, verify_card_signatures,
    ALLOWED_ALGS,
};
use serde_json::{json, Value};

fn card() -> Value {
    json!({
        "name": "Peer Agent",
        "description": "a peer",
        "url": "http://127.0.0.1:9001/rpc",
        "supportedInterfaces": [{"url": "http://127.0.0.1:9001/rpc", "protocolBinding": "JSONRPC"}],
        "skills": [{"id": "general", "name": "general"}],
        "capabilities": {"streaming": true},
    })
}

fn signed(base: &Value, kid: &str, alg: &str, signature: &[u8]) -> Value {
    let protected = b64url_encode(json!({"alg": alg, "kid": kid}).to_string().as_bytes());
    let payload = b64url_encode(&canonicalize(base).expect("card canonicalises"));
    let expected_input = format!("{protected}.{payload}");
    assert_eq!(
        b64url_decode(&b64url_encode(expected_input.as_bytes())).expect("round trip"),
        expected_input.as_bytes()
    );
    let mut out = base.clone();
    out.as_object_mut().expect("card is an object").insert(
        "signatures".into(),
        json!([{"protected": protected, "signature": b64url_encode(signature)}]),
    );
    out
}

fn trusted(jwk: Value) -> BTreeMap<String, Value> {
    BTreeMap::from([("signer-1".into(), jwk)])
}

#[test]
fn canonicalize_excludes_signatures_and_sorts_keys() {
    let mut signed = card();
    signed.as_object_mut().expect("card is an object").insert(
        "signatures".into(),
        json!([{"protected": "x", "signature": "y"}]),
    );
    assert_eq!(
        canonicalize(&signed).unwrap(),
        canonicalize(&card()).unwrap()
    );
    assert_eq!(
        String::from_utf8(canonicalize(&json!({"b": 1, "a": 2})).unwrap()).unwrap(),
        "{\"a\":2,\"b\":1}"
    );
}

#[test]
fn canonicalize_rejects_floats_anywhere_in_the_card() {
    for value in [json!({"x": 1.5}), json!({"a": [{"b": 0.0}]})] {
        assert_eq!(
            canonicalize(&value).unwrap_err(),
            "card contains a floating-point value"
        );
    }
}

#[test]
fn base64url_is_unpadded_and_round_trips() {
    assert_eq!(b64url_encode(b""), "");
    assert_eq!(b64url_encode(b"f"), "Zg");
    assert_eq!(b64url_encode(b"fo"), "Zm8");
    assert_eq!(b64url_encode(b"foo"), "Zm9v");
    assert_eq!(b64url_decode("Zm9v").unwrap(), b"foo");
    assert!(b64url_decode("!!").is_err());
    assert!(b64url_decode("Z").is_err());
}

#[test]
fn valid_signature_verifies_against_a_trusted_signer() {
    let base = card();
    let signed = signed(&base, "signer-1", "ES256", b"legit-signature");
    let payload = b64url_encode(&canonicalize(&base).unwrap());
    let expected = signed["signatures"][0]["protected"]
        .as_str()
        .unwrap()
        .to_string()
        + "."
        + &payload;
    let jwk = json!({"kty": "EC", "crv": "P-256", "x": "x", "y": "y"});
    let (trusted, reason) = verify_card_signatures(
        Some(&signed),
        &trusted(jwk),
        true,
        |alg: &str, input: &[u8], signature: &[u8], key: &Value| {
            alg == "ES256"
                && input == expected.as_bytes()
                && signature == b"legit-signature"
                && key.get("kty") == Some(&json!("EC"))
        },
    );
    assert!(trusted, "{reason}");
    assert!(reason.contains("verified"));
}

#[test]
fn forged_signature_under_a_legitimate_kid_is_refused() {
    let base = card();
    let forged = signed(&base, "signer-1", "ES256", b"attacker-signature");
    let jwk = json!({"kty": "EC"});
    let anchors = trusted(jwk);
    let (ok, reason) = verify_card_signatures(
        Some(&forged),
        &anchors,
        false,
        |_alg: &str, _input: &[u8], signature: &[u8], _key: &Value| signature == b"legit-signature",
    );
    assert!(!ok);
    assert!(reason.contains("forged"), "{reason}");

    let genuine = signed(&base, "signer-1", "ES256", b"legit-signature");
    assert!(
        verify_card_signatures(
            Some(&genuine),
            &anchors,
            false,
            |_alg: &str, _input: &[u8], signature: &[u8], _key: &Value| signature
                == b"legit-signature",
        )
        .0
    );
}

#[test]
fn tampering_after_signing_is_refused() {
    let base = card();
    let signed = signed(&base, "signer-1", "ES256", b"legit-signature");
    let original_payload = b64url_encode(&canonicalize(&base).unwrap());
    let mut tampered = signed.clone();
    tampered
        .as_object_mut()
        .expect("card is an object")
        .insert("url".into(), json!("http://127.0.0.1:9002/rpc"));
    let (ok, reason) = verify_card_signatures(
        Some(&tampered),
        &trusted(json!({"kty": "EC"})),
        false,
        move |_alg: &str, input: &[u8], signature: &[u8], _key: &Value| {
            signature == b"legit-signature" && input.ends_with(original_payload.as_bytes())
        },
    );
    assert!(!ok);
    assert!(reason.contains("forged"), "{reason}");
}

#[test]
fn a_misleading_kid_still_tries_the_trusted_key() {
    let base = card();
    let signed = signed(&base, "wrong-kid", "ES256", b"legit-signature");
    let mut anchors = BTreeMap::new();
    anchors.insert("real-kid".into(), json!({"kty": "EC"}));
    let (ok, reason) = verify_card_signatures(
        Some(&signed),
        &anchors,
        true,
        |_alg: &str, _input: &[u8], signature: &[u8], _key: &Value| signature == b"legit-signature",
    );
    assert!(ok, "{reason}");
}

#[test]
fn unsigned_card_is_refused_only_when_required() {
    let base = card();
    let anchors = trusted(json!({"kty": "EC"}));
    let never = |_alg: &str, _input: &[u8], _signature: &[u8], _key: &Value| false;
    let (ok, reason) = verify_card_signatures(Some(&base), &anchors, false, never);
    assert!(ok);
    assert!(reason.contains("unsigned card accepted"), "{reason}");
    let (ok, reason) = verify_card_signatures(Some(&base), &anchors, true, never);
    assert!(!ok);
    assert!(reason.contains("no signatures"), "{reason}");
}

#[test]
fn no_trust_anchors_is_inert_except_when_required() {
    let base = card();
    let signed = signed(&base, "signer-1", "ES256", b"any");
    let anchors = BTreeMap::new();
    let never = |_alg: &str, _input: &[u8], _signature: &[u8], _key: &Value| false;
    assert_eq!(
        verify_card_signatures(Some(&signed), &anchors, false, never).1,
        "unverified: no trusted signers configured"
    );
    assert_eq!(
        verify_card_signatures(Some(&base), &anchors, false, never).1,
        "no signature to verify"
    );
    let (ok, reason) = verify_card_signatures(Some(&signed), &anchors, true, never);
    assert!(!ok);
    assert!(reason.contains("no A2A_TRUSTED_SIGNERS"), "{reason}");
}

#[test]
fn missing_card_and_disallowed_algorithms_are_refused() {
    let never = |_alg: &str, _input: &[u8], _signature: &[u8], _key: &Value| true;
    assert_eq!(
        verify_card_signatures(None, &BTreeMap::new(), false, never).1,
        "the Agent Card could not be fetched, so no signature can be verified"
    );
    assert!(!verify_card_signatures(None, &BTreeMap::new(), true, never).0);

    let anchors = trusted(json!({"kty": "EC"}));
    let base = card();
    for alg in ["none", "HS256"] {
        let signed = signed(&base, "signer-1", alg, b"anything");
        let mut calls = 0;
        let (ok, _) = verify_card_signatures(
            Some(&signed),
            &anchors,
            false,
            |_alg: &str, _input: &[u8], _signature: &[u8], _key: &Value| {
                calls += 1;
                true
            },
        );
        assert!(!ok);
        assert_eq!(calls, 0, "{alg} must never reach the verifier");
    }
}

#[test]
fn malformed_signature_entries_are_refused() {
    let base = card();
    let anchors = trusted(json!({"kty": "EC"}));
    let yes = |_alg: &str, _input: &[u8], _signature: &[u8], _key: &Value| true;
    for signatures in [
        json!([{"protected": "!!", "signature": "!!"}]),
        json!(["notadict"]),
        json!([{}]),
    ] {
        let mut card = base.clone();
        card.as_object_mut()
            .expect("card is an object")
            .insert("signatures".into(), signatures);
        assert!(!verify_card_signatures(Some(&card), &anchors, false, yes).0);
    }
}

#[test]
fn a_float_card_reports_the_canonicalisation_failure() {
    let mut card = card();
    let fields = card.as_object_mut().expect("card is an object");
    fields.insert("x".into(), json!(1.5));
    fields.insert(
        "signatures".into(),
        json!([{"protected": "e30", "signature": "e30"}]),
    );
    let (ok, reason) = verify_card_signatures(
        Some(&card),
        &trusted(json!({"kty": "EC"})),
        false,
        |_alg: &str, _input: &[u8], _signature: &[u8], _key: &Value| true,
    );
    assert!(!ok);
    assert_eq!(
        reason,
        "card could not be canonicalised: card contains a floating-point value"
    );
}

#[test]
fn trusted_signer_config_parses_jwks_and_fails_inert() {
    let jwk = json!({"kty": "EC", "kid": "signer-1"});
    let loaded = load_trusted_signers(json!({"keys": [jwk]}).to_string().as_str(), |_| {
        Err("should not be called".into())
    });
    assert_eq!(loaded, BTreeMap::from([("signer-1".into(), jwk)]));

    for raw in ["", "not json", "{\"keys\": \"nope\"}"] {
        assert!(load_trusted_signers(raw, |_| Err("unused".into())).is_empty());
    }
    let synthetic = load_trusted_signers(
        json!({"keys": [{"kty": "EC"}, {"kty": "RSA", "kid": 42}]})
            .to_string()
            .as_str(),
        |_| Err("unused".into()),
    );
    assert!(synthetic.contains_key("__nokid_0"));
    assert!(synthetic.contains_key("42"));
}

#[test]
fn trusted_signer_config_can_read_a_file_through_the_host() {
    let jwk = json!({"kty": "RSA", "kid": "signer-1"});
    let text = json!({"keys": [jwk.clone()]}).to_string();
    let loaded = load_trusted_signers("/etc/hermes/jwks.json", |path| {
        assert_eq!(path, "/etc/hermes/jwks.json");
        Ok(text.clone())
    });
    assert_eq!(loaded, BTreeMap::from([("signer-1".into(), jwk)]));
    assert!(load_trusted_signers("/missing/jwks.json", |_| Err("gone".into())).is_empty());
}

#[test]
fn algorithm_allowlist_excludes_none_and_hmac() {
    assert!(ALLOWED_ALGS.contains(&"EdDSA"));
    assert!(ALLOWED_ALGS.contains(&"ES256K"));
    assert!(!ALLOWED_ALGS.contains(&"none"));
    assert!(!ALLOWED_ALGS.contains(&"HS256"));
}
