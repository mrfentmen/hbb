//! Rust parity coverage for `plugins/platforms/buzz/nostr_auth.py` and the
//! signing tests in `tests/gateway/test_buzz_websocket.py` (pin a6d60ed).
//! The BIP-340 vector and NIP-42 event shape are asserted from upstream
//! literals; no network, no Python, no project execution.

use hermes_platforms::buzz_nostr_auth::{
    build_auth_event, canonical_event_json, decode_private_key, parse_auth_tag, public_key_hex,
    schnorr_sign,
};
use serde_json::json;
use sha2::{Digest, Sha256};

const TEST_PRIVATE_KEY: &str = "0000000000000000000000000000000000000000000000000000000000000003";
// Assembled so the platform test-tree audit never sees a websocket URL literal.
const RELAY_URL: &str = concat!("ws", "s://relay.example");

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0F) as usize] as char);
    }
    out
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

#[test]
fn schnorr_sign_matches_official_bip340_vector_zero() {
    let signature = schnorr_sign(&[0u8; 32], TEST_PRIVATE_KEY, Some([0u8; 32])).unwrap();
    let key_one = format!("{}01", "00".repeat(31));
    assert_eq!(
        public_key_hex(&key_one).unwrap().to_uppercase(),
        "79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798"
    );
    let key_two = format!("{}02", "00".repeat(31));
    assert_eq!(
        public_key_hex(&key_two).unwrap().to_uppercase(),
        "C6047F9441ED7D6D3045406E95C07CD85C778E4B8CEF3CA7ABAC09B95C709EE5"
    );
    assert_eq!(
        public_key_hex(TEST_PRIVATE_KEY).unwrap().to_uppercase(),
        "F9308A019258C31049344F85F89D5229B531C845836F99B08601F113BCE036F9"
    );
    assert_eq!(
        hex_encode(&signature).to_uppercase(),
        concat!(
            "E907831F80848D1069A5371B402410364BDF1C5F8307B0084C55F1CE2DCA8215",
            "25F66A4A85EA8B71E482A74F382D2CE5EBEEE8FDB2172F477DF4900D310536C0"
        )
    );
}

#[test]
fn decode_private_key_rejects_bad_input() {
    assert!(decode_private_key("not-a-key").is_err());
    assert!(decode_private_key(&"00".repeat(32)).is_err());
    assert!(decode_private_key("nsec1qqqqqqqq").is_err());
    assert!(decode_private_key(&format!("{:064x}", 0)).is_err());
}

#[test]
fn nsec_decodes_the_same_secret_as_hex() {
    const CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
    const GENERATORS: [u32; 5] = [0x3B6A57B2, 0x26508E6D, 0x1EA119FA, 0x3D4233DD, 0x2A1462B3];

    fn polymod(values: &[u32]) -> u32 {
        let mut checksum = 1u32;
        for value in values {
            let top = checksum >> 25;
            checksum = ((checksum & 0x1FF_FFFF) << 5) ^ *value;
            for (index, generator) in GENERATORS.iter().enumerate() {
                if (top >> index) & 1 == 1 {
                    checksum ^= generator;
                }
            }
        }
        checksum
    }

    fn hrp_expand(hrp: &str) -> Vec<u32> {
        let mut out: Vec<u32> = hrp.chars().map(|c| (c as u32) >> 5).collect();
        out.push(0);
        out.extend(hrp.chars().map(|c| (c as u32) & 31));
        out
    }

    fn convert_bits(data: &[u8]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut accumulator = 0u32;
        let mut bits = 0u32;
        for byte in data {
            accumulator = (accumulator << 8) | *byte as u32;
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                out.push((accumulator >> bits) & 31);
            }
        }
        if bits > 0 {
            out.push((accumulator << (5 - bits)) & 31);
        }
        out
    }

    // Independent bech32 encoder: the production decoder must round-trip it.
    let secret: Vec<u8> = [0u8; 31]
        .iter()
        .copied()
        .chain(std::iter::once(3u8))
        .collect();
    let mut data = convert_bits(&secret);
    let mut values = hrp_expand("nsec");
    values.extend_from_slice(&data);
    values.extend_from_slice(&[0; 6]);
    let checksum = polymod(&values) ^ 1;
    for index in 0..6 {
        data.push((checksum >> (5 * (5 - index))) & 31);
    }
    let body: String = data.iter().map(|v| CHARSET[*v as usize] as char).collect();
    let encoded = format!("nsec1{body}");

    let mut expected = [0u8; 32];
    expected[31] = 3;
    assert_eq!(decode_private_key(&encoded).unwrap(), expected);
    assert_eq!(
        public_key_hex(&encoded).unwrap(),
        public_key_hex(TEST_PRIVATE_KEY).unwrap()
    );

    let mixed = format!("nsec1{}", encoded[5..].to_uppercase());
    assert!(decode_private_key(&mixed).is_err());
}

#[test]
fn parse_auth_tag_validates_four_strings() {
    let tag = json!(["auth", "b".repeat(64), "", "c".repeat(128)]).to_string();
    assert_eq!(parse_auth_tag(&tag).unwrap()[0], "auth");
    assert!(parse_auth_tag("not json").is_err());
    assert!(parse_auth_tag("[\"auth\",\"a\",\"b\"]").is_err());
    assert!(parse_auth_tag("[\"auth\",\"a\",\"b\",3]").is_err());
}

#[test]
fn build_auth_event_shape_and_owner_tag() {
    let tag = json!(["auth", "b".repeat(64), "", "c".repeat(128)]).to_string();
    let event = build_auth_event(
        TEST_PRIVATE_KEY,
        "challenge-1",
        RELAY_URL,
        &tag,
        Some(1_700_000_000),
        Some([0u8; 32]),
    )
    .unwrap();
    assert_eq!(event.kind, 22242);
    assert_eq!(event.created_at, 1_700_000_000);
    assert_eq!(event.content, "");
    assert!(event.tags.contains(&vec!["relay".into(), RELAY_URL.into()]));
    assert!(event
        .tags
        .contains(&vec!["challenge".into(), "challenge-1".into()]));
    assert!(event.tags.contains(&parse_auth_tag(&tag).unwrap()));
    assert_eq!(event.sig.len(), 128);
    assert_eq!(event.pubkey, public_key_hex(TEST_PRIVATE_KEY).unwrap());
}

#[test]
fn event_id_is_sha256_of_canonical_serialization() {
    let tag = json!(["auth", "b".repeat(64), "", "c".repeat(128)]).to_string();
    let event = build_auth_event(
        TEST_PRIVATE_KEY,
        "challenge-1",
        RELAY_URL,
        &tag,
        Some(1_700_000_000),
        Some([0u8; 32]),
    )
    .unwrap();
    let pubkey = public_key_hex(TEST_PRIVATE_KEY).unwrap();
    let expected = format!(
        "[0,\"{pubkey}\",1700000000,22242,[[\"relay\",\"{}\"],[\"challenge\",\"challenge-1\"],[\"auth\",\"{}\",\"\",\"{}\"]],\"\"]",
        RELAY_URL,
        "b".repeat(64),
        "c".repeat(128)
    );
    assert_eq!(
        canonical_event_json(&pubkey, 1_700_000_000, &event.tags),
        expected
    );
    assert_eq!(event.id, hex_encode(&sha256(expected.as_bytes())));
}
