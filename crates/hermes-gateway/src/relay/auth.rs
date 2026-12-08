//! Gateway-side relay authentication primitives.
//!
//! PARITY: `gateway/relay/auth.py` @ a6d60ed (whole module, 40 LOC).
//!
//! WS upgrade auth (gateway -> connector): `Authorization: Bearer <token>` on
//! the `/relay` upgrade, `token = make_upgrade_token(gateway_id, secret, ttl)`.
//! Wire bytes match the connector's `relayAuthToken.ts` `makeToken`:
//! `base64url(f"{payload}:{exp}:{sig}")` with
//! `sig = HMAC_SHA256(f"{payload}:{exp}", secret).hexdigest()`.
//!
//! Divergence: SHA-256 and HMAC are implemented locally (RFC 2104 / FIPS
//! 180-4) instead of pulling in a crate, because this crate owns no
//! `hmac` or `sha2` dependency. Wire behavior is unchanged.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

/// Connector `makeUpgradeToken` default TTL, in seconds.
pub const DEFAULT_UPGRADE_TTL_SECONDS: i64 = 300;

/// SHA-256 compression constants (FIPS 180-4, §4.2.1).
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (word, bytes) in w[..16].iter_mut().zip(chunk.chunks_exact(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..64 {
            let x = w[i - 15];
            let y = w[i - 2];
            let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        let (mut e, mut f, mut g, mut hh) = (h[4], h[5], h[6], h[7]);
        for (word, k) in w.iter().zip(K.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k)
                .wrapping_add(*word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = (*slot).wrapping_add(value);
        }
    }

    let mut out = [0u8; 32];
    for (bytes, word) in out.chunks_exact_mut(4).zip(h.iter()) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hex_digest(digest: [u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        write!(&mut out, "{byte:02x}").expect("writing hex into a String cannot fail");
    }
    out
}

fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&sha256(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for ((ipad_byte, opad_byte), key_byte) in
        ipad.iter_mut().zip(opad.iter_mut()).zip(block.iter())
    {
        *ipad_byte ^= *key_byte;
        *opad_byte ^= *key_byte;
    }

    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let inner_digest = sha256(&inner);

    let mut outer = Vec::with_capacity(96);
    outer.extend_from_slice(&opad);
    outer.extend_from_slice(&inner_digest);
    hex_digest(sha256(&outer))
}

fn unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// HMAC-SHA256 hex digest (UTF-8) — the connector's `sign`.
///
/// PARITY: `sign` (upstream lines 20-22).
pub fn sign(payload: &str, secret: &str) -> String {
    hmac_sha256_hex(secret.as_bytes(), payload.as_bytes())
}

/// `base64url(f"{payload}:{exp}:{sig}")`; `exp` unix seconds, 0 when the TTL
/// is not positive. Unpadded, to match Node's `Buffer.toString("base64url")`.
///
/// PARITY: `make_token` (upstream lines 25-33).
pub fn make_token(payload: &str, secret: &str, ttl_seconds: i64) -> String {
    let exp = if ttl_seconds > 0 {
        unix_secs() + ttl_seconds
    } else {
        0
    };
    let signed = format!("{payload}:{exp}");
    let raw = format!("{signed}:{}", sign(&signed, secret));
    URL_SAFE_NO_PAD.encode(raw.as_bytes())
}

/// WS-upgrade bearer: `payload = gateway_id` (the connector peeks it to index
/// its verify list). Pass `DEFAULT_UPGRADE_TTL_SECONDS` for the upstream
/// default.
///
/// PARITY: `make_upgrade_token` (upstream lines 36-40).
pub fn make_upgrade_token(gateway_id: &str, secret: &str, ttl_seconds: i64) -> String {
    make_token(gateway_id, secret, ttl_seconds)
}
