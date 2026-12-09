//! Port of `plugins/platforms/buzz/nostr_auth.py` (pinned `a6d60ed`):
//! dependency-free secp256k1 / BIP-340 signing for Buzz NIP-42 WebSocket auth.
//!
//! Branchless 256-bit arithmetic is implemented here with four `u64` limbs;
//! `sha2` is the only dependency. Point operations use Jacobian coordinates so
//! one field inversion suffices per signing operation. The canonical event
//! JSON is assembled in the upstream's exact key order and compact separator
//! form, because its SHA-256 is the event id.
//!
//! Divergence: `parse_auth_tag` accepts a JSON string only (the Python also
//! accepts an already-parsed list); Rust callers can deserialize a `Value`
//! themselves. Missing auxiliary randomness is read from `/dev/urandom`
//! instead of Python's `secrets.token_bytes`.

use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

const BECH32_CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32_GENERATORS: [u32; 5] = [0x3B6A57B2, 0x26508E6D, 0x1EA119FA, 0x3D4233DD, 0x2A1462B3];

/// A little-endian 256-bit integer. All modular operations are generic over a
/// modulus passed by the caller (the field prime or the curve order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct U256([u64; 4]);

impl U256 {
    const ZERO: Self = Self([0; 4]);
    const ONE: Self = Self([1, 0, 0, 0]);

    fn from_u64(value: u64) -> Self {
        Self([value, 0, 0, 0])
    }

    fn from_bytes_be(bytes: [u8; 32]) -> Self {
        let mut limbs = [0u64; 4];
        for (i, byte) in bytes.iter().enumerate() {
            limbs[3 - i / 8] |= (*byte as u64) << ((7 - i % 8) * 8);
        }
        Self(limbs)
    }

    fn to_bytes_be(self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = (self.0[3 - i / 8] >> ((7 - i % 8) * 8)) as u8;
        }
        out
    }

    fn is_zero(self) -> bool {
        self.0.iter().all(|limb| *limb == 0)
    }

    fn is_even(self) -> bool {
        self.0[0] & 1 == 0
    }

    fn bit(self, index: usize) -> bool {
        self.0[index / 64] & (1u64 << (index % 64)) != 0
    }

    fn shr1(self) -> Self {
        let mut out = [0u64; 4];
        for i in (0..4).rev() {
            out[i] = self.0[i] >> 1;
            if i > 0 {
                out[i] |= self.0[i - 1] << 63;
            }
        }
        Self(out)
    }

    fn wrapping_add_carry(self, other: Self) -> (Self, bool) {
        let mut out = [0u64; 4];
        let mut carry = 0u64;
        for i in 0..4 {
            let (sum, carry1) = self.0[i].overflowing_add(other.0[i]);
            let (sum, carry2) = sum.overflowing_add(carry);
            out[i] = sum;
            carry = (carry1 || carry2) as u64;
        }
        (Self(out), carry == 1)
    }

    fn wrapping_add(self, other: Self) -> Self {
        self.wrapping_add_carry(other).0
    }

    fn wrapping_sub(self, other: Self) -> Self {
        let mut out = [0u64; 4];
        let mut borrow = 0u64;
        for i in 0..4 {
            let (diff, borrow1) = self.0[i].overflowing_sub(other.0[i]);
            let (diff, borrow2) = diff.overflowing_sub(borrow);
            out[i] = diff;
            borrow = (borrow1 || borrow2) as u64;
        }
        Self(out)
    }

    fn ge(self, other: Self) -> bool {
        for i in (0..4).rev() {
            if self.0[i] != other.0[i] {
                return self.0[i] > other.0[i];
            }
        }
        true
    }

    fn neg_mod(modulus: Self) -> Self {
        let mut out = [0u64; 4];
        let mut carry = 1u64;
        for i in 0..4 {
            let (value, next) = (!modulus.0[i]).overflowing_add(carry);
            out[i] = value;
            carry = next as u64;
        }
        Self(out)
    }

    fn add_mod(self, other: Self, modulus: Self) -> Self {
        let (sum, carried) = self.wrapping_add_carry(other);
        // `wrapping_add_carry` reports the dropped 2^256 carry; `neg_mod`
        // reintroduces the subtraction by modulus when that carry (or a
        // direct comparison) means the true sum is at least the modulus.
        if carried || sum.ge(modulus) {
            sum.wrapping_add(Self::neg_mod(modulus))
        } else {
            sum
        }
    }

    fn sub_mod(self, other: Self, modulus: Self) -> Self {
        if self.ge(other) {
            self.wrapping_sub(other)
        } else {
            // `wrapping_sub` adds 2^256; subtract `2^256 - modulus` to leave
            // `self - other + modulus`, the representative inside [0, m).
            self.wrapping_sub(other)
                .wrapping_sub(Self::neg_mod(modulus))
        }
    }

    fn double_mod(self, modulus: Self) -> Self {
        self.add_mod(self, modulus)
    }

    fn mul_mod(self, other: Self, modulus: Self) -> Self {
        let mut result = Self::ZERO;
        for bit in (0..256).rev() {
            result = result.double_mod(modulus);
            if other.bit(bit) {
                result = result.add_mod(self, modulus);
            }
        }
        result
    }

    fn pow_mod(mut base: Self, mut exponent: Self, modulus: Self) -> Self {
        let mut result = Self::ONE;
        while !exponent.is_zero() {
            if exponent.bit(0) {
                result = result.mul_mod(base, modulus);
            }
            base = base.mul_mod(base, modulus);
            exponent = exponent.shr1();
        }
        result
    }
}

fn field_order() -> U256 {
    U256([
        0xFFFF_FFFE_FFFF_FC2F,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
        0xFFFF_FFFF_FFFF_FFFF,
    ])
}

fn curve_order() -> U256 {
    U256([
        0xBFD2_5E8C_D036_4141,
        0xBAAE_DCE6_AF48_A03B,
        0xFFFF_FFFF_FFFF_FFFE,
        0xFFFF_FFFF_FFFF_FFFF,
    ])
}

fn generator() -> (U256, U256) {
    (
        U256([
            0x59F2_815B_16F8_1798,
            0x029B_FCDB_2DCE_28D9,
            0x55A0_6295_CE87_0B07,
            0x79BE_667E_F9DC_BBAC,
        ]),
        U256([
            0x9C47_D08F_FB10_D4B8,
            0xFD17_B448_A685_5419,
            0x5DA4_FBFC_0E11_08A8,
            0x483A_DA77_26A3_C465,
        ]),
    )
}

fn bech32_polymod(values: &[u32]) -> u32 {
    let mut checksum = 1u32;
    for value in values {
        let top = checksum >> 25;
        checksum = ((checksum & 0x1FF_FFFF) << 5) ^ *value;
        for (index, generator) in BECH32_GENERATORS.iter().enumerate() {
            if (top >> index) & 1 == 1 {
                checksum ^= generator;
            }
        }
    }
    checksum
}

fn bech32_hrp_expand(hrp: &str) -> Vec<u32> {
    let mut out: Vec<u32> = hrp.chars().map(|c| (c as u32) >> 5).collect();
    out.push(0);
    out.extend(hrp.chars().map(|c| (c as u32) & 31));
    out
}

fn decode_nsec(value: &str) -> Result<[u8; 32], String> {
    let lower = value.to_lowercase();
    let upper = value.to_uppercase();
    if lower != value && upper != value {
        return Err("nsec cannot mix upper- and lowercase".into());
    }
    let normalized = lower;
    let separator = normalized.rfind('1').unwrap_or(0);
    if separator < 1 || separator + 7 > normalized.len() {
        return Err("invalid nsec encoding".into());
    }
    let hrp = &normalized[..separator];
    if hrp != "nsec" {
        return Err("private key must use the nsec prefix".into());
    }
    let mut data = Vec::new();
    for byte in normalized[separator + 1..].bytes() {
        let Some(index) = BECH32_CHARSET.iter().position(|c| *c == byte) else {
            return Err("invalid character in nsec".into());
        };
        data.push(index as u32);
    }
    let mut check = bech32_hrp_expand(hrp);
    check.extend_from_slice(&data);
    if bech32_polymod(&check) != 1 {
        return Err("invalid nsec checksum".into());
    }
    let mut accumulator = 0u64;
    let mut bits = 0u32;
    let mut decoded = Vec::new();
    for value5 in &data[..data.len() - 6] {
        accumulator = (accumulator << 5) | *value5 as u64;
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            decoded.push((accumulator >> bits) as u8);
        }
    }
    if bits != 0 && accumulator & ((1u64 << bits) - 1) != 0 {
        return Err("non-zero nsec padding".into());
    }
    if decoded.len() != 32 {
        return Err("nsec must encode exactly 32 bytes".into());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&decoded);
    Ok(out)
}

fn hex_decode(value: &str) -> Result<Vec<u8>, String> {
    if !value.len().is_multiple_of(2) {
        return Err("private key must be 64 hex characters or nsec".into());
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    for pair in value.as_bytes().chunks(2) {
        let text = std::str::from_utf8(pair).map_err(|_| "invalid hex")?;
        let byte = u8::from_str_radix(text, 16).map_err(|_| "invalid hex")?;
        out.push(byte);
    }
    Ok(out)
}

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0F) as usize] as char);
    }
    out
}

/// Decode a Nostr private key from 64 hex characters or a bech32 `nsec1` value.
pub fn decode_private_key(value: &str) -> Result<[u8; 32], String> {
    let raw = value.trim();
    let bytes = if raw.to_lowercase().starts_with("nsec1") {
        decode_nsec(raw)?
    } else {
        let decoded =
            hex_decode(raw).map_err(|_| "private key must be 64 hex characters or nsec")?;
        if decoded.len() != 32 {
            return Err("private key must be 32 bytes".into());
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&decoded);
        out
    };
    let key = U256::from_bytes_be(bytes);
    if key.is_zero() || key.ge(curve_order()) {
        return Err("private key is outside the secp256k1 range".into());
    }
    Ok(bytes)
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn tagged_hash(tag: &str, payload: &[u8]) -> [u8; 32] {
    let tag_hash = sha256(tag.as_bytes());
    let mut data = Vec::with_capacity(64 + payload.len());
    data.extend_from_slice(&tag_hash);
    data.extend_from_slice(&tag_hash);
    data.extend_from_slice(payload);
    sha256(&data)
}

#[derive(Clone, Copy)]
struct Jacobian {
    x: U256,
    y: U256,
    z: U256,
}

fn double_point(point: Jacobian, field: U256) -> Option<Jacobian> {
    if point.y.is_zero() {
        return None;
    }
    let yy = point.y.mul_mod(point.y, field);
    let s = U256::from_u64(4).mul_mod(point.x.mul_mod(yy, field), field);
    let m = U256::from_u64(3).mul_mod(point.x.mul_mod(point.x, field), field);
    let x3 = m.mul_mod(m, field).sub_mod(s.double_mod(field), field);
    let yyyy = yy.mul_mod(yy, field);
    let y3 = m
        .mul_mod(s.sub_mod(x3, field), field)
        .sub_mod(U256::from_u64(8).mul_mod(yyyy, field), field);
    let z3 = U256::from_u64(2).mul_mod(point.y.mul_mod(point.z, field), field);
    Some(Jacobian {
        x: x3,
        y: y3,
        z: z3,
    })
}

fn add_points(left: Option<Jacobian>, right: Option<Jacobian>, field: U256) -> Option<Jacobian> {
    let (Some(p), Some(q)) = (left, right) else {
        return left.or(right);
    };
    let z1z1 = p.z.mul_mod(p.z, field);
    let z2z2 = q.z.mul_mod(q.z, field);
    let u1 = p.x.mul_mod(z2z2, field);
    let u2 = q.x.mul_mod(z1z1, field);
    let s1 = p.y.mul_mod(q.z.mul_mod(z2z2, field), field);
    let s2 = q.y.mul_mod(p.z.mul_mod(z1z1, field), field);
    if u1 == u2 {
        return if s1 == s2 {
            double_point(p, field)
        } else {
            None
        };
    }
    let h = u2.sub_mod(u1, field);
    let r = s2.sub_mod(s1, field);
    let hh = h.mul_mod(h, field);
    let hhh = hh.mul_mod(h, field);
    let v = p.x.mul_mod(hh, field);
    let x3 = r
        .mul_mod(r, field)
        .sub_mod(hhh, field)
        .sub_mod(v.double_mod(field), field);
    let y3 = r
        .mul_mod(v.sub_mod(x3, field), field)
        .sub_mod(s1.mul_mod(hhh, field), field);
    let z3 = h.mul_mod(p.z.mul_mod(q.z, field), field);
    Some(Jacobian {
        x: x3,
        y: y3,
        z: z3,
    })
}

fn affine_from_jacobian(point: Jacobian, field: U256, exponent: U256) -> Option<(U256, U256)> {
    if point.z.is_zero() {
        return None;
    }
    let z_inv = U256::pow_mod(point.z, exponent, field);
    let z2_inv = z_inv.mul_mod(z_inv, field);
    let z3_inv = z2_inv.mul_mod(z_inv, field);
    Some((
        point.x.mul_mod(z2_inv, field),
        point.y.mul_mod(z3_inv, field),
    ))
}

fn scalar_multiply(scalar: U256, point: (U256, U256)) -> Option<(U256, U256)> {
    let field = field_order();
    let exponent = field.wrapping_sub(U256::from_u64(2));
    let mut result: Option<Jacobian> = None;
    let mut addend = Some(Jacobian {
        x: point.0,
        y: point.1,
        z: U256::ONE,
    });
    for bit in 0..256 {
        if scalar.bit(bit) {
            result = add_points(result, addend, field);
        }
        addend = double_point(addend?, field);
    }
    result.and_then(|point| affine_from_jacobian(point, field, exponent))
}

fn reduce_mod_order(value: U256) -> U256 {
    if value.ge(curve_order()) {
        value.wrapping_sub(curve_order())
    } else {
        value
    }
}

fn random_aux() -> Result<[u8; 32], String> {
    use std::io::Read;
    let mut file = std::fs::File::open("/dev/urandom").map_err(|_| "no system entropy")?;
    let mut out = [0u8; 32];
    file.read_exact(&mut out).map_err(|_| "no system entropy")?;
    Ok(out)
}

/// The x-only public key as lowercase hex for a Nostr private key.
pub fn public_key_hex(private_key: &str) -> Result<String, String> {
    let key = U256::from_bytes_be(decode_private_key(private_key)?);
    let (x, _) = scalar_multiply(key, generator()).ok_or("invalid private key")?;
    Ok(hex_encode(&x.to_bytes_be()))
}

/// Produce a 64-byte BIP-340 Schnorr signature over a 32-byte message.
pub fn schnorr_sign(
    message: &[u8],
    private_key: &str,
    auxiliary_randomness: Option<[u8; 32]>,
) -> Result<[u8; 64], String> {
    if message.len() != 32 {
        return Err("BIP-340 signs a 32-byte message".into());
    }
    let secret = U256::from_bytes_be(decode_private_key(private_key)?);
    let (public_x, public_y) = scalar_multiply(secret, generator()).ok_or("invalid private key")?;
    let public_x_bytes = public_x.to_bytes_be();
    let adjusted_secret = if public_y.is_even() {
        secret
    } else {
        curve_order().wrapping_sub(secret)
    };
    let aux = match auxiliary_randomness {
        Some(value) => value,
        None => random_aux()?,
    };
    let aux_hash = tagged_hash("BIP0340/aux", &aux);
    let mut masked = adjusted_secret.to_bytes_be();
    for (byte, hash_byte) in masked.iter_mut().zip(aux_hash.iter()) {
        *byte ^= hash_byte;
    }
    let mut nonce_preimage = Vec::with_capacity(96);
    nonce_preimage.extend_from_slice(&masked);
    nonce_preimage.extend_from_slice(&public_x_bytes);
    nonce_preimage.extend_from_slice(message);
    let nonce = reduce_mod_order(U256::from_bytes_be(tagged_hash(
        "BIP0340/nonce",
        &nonce_preimage,
    )));
    if nonce.is_zero() {
        return Err("BIP-340 produced a zero nonce".into());
    }
    let (nonce_x, nonce_y) = scalar_multiply(nonce, generator()).ok_or("invalid nonce point")?;
    let nonce_x_bytes = nonce_x.to_bytes_be();
    let adjusted_nonce = if nonce_y.is_even() {
        nonce
    } else {
        curve_order().wrapping_sub(nonce)
    };
    let mut challenge_preimage = Vec::with_capacity(96);
    challenge_preimage.extend_from_slice(&nonce_x_bytes);
    challenge_preimage.extend_from_slice(&public_x_bytes);
    challenge_preimage.extend_from_slice(message);
    let challenge = reduce_mod_order(U256::from_bytes_be(tagged_hash(
        "BIP0340/challenge",
        &challenge_preimage,
    )));
    let scalar = adjusted_nonce.add_mod(
        challenge.mul_mod(adjusted_secret, curve_order()),
        curve_order(),
    );
    let mut signature = [0u8; 64];
    signature[..32].copy_from_slice(&nonce_x_bytes);
    signature[32..].copy_from_slice(&scalar.to_bytes_be());
    Ok(signature)
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The canonical serialization whose SHA-256 is a Nostr event's id.
pub fn canonical_event_json(pubkey: &str, created_at: i64, tags: &[Vec<String>]) -> String {
    let mut out = format!("[0,{},{},22242,[", json_string(pubkey), created_at);
    for (index, tag) in tags.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('[');
        for (cell_index, cell) in tag.iter().enumerate() {
            if cell_index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(cell));
        }
        out.push(']');
    }
    out.push_str("],\"\"]");
    out
}

/// Validate a NIP-OA owner-attestation tag (JSON text) to `["auth", a, b, c]`.
pub fn parse_auth_tag(raw: &str) -> Result<Vec<String>, String> {
    let values: Vec<serde_json::Value> =
        serde_json::from_str(raw).map_err(|_| "BUZZ_AUTH_TAG is not valid JSON")?;
    if values.len() != 4
        || values[0] != serde_json::Value::String("auth".into())
        || !values.iter().all(serde_json::Value::is_string)
    {
        return Err("BUZZ_AUTH_TAG must be a four-string auth tag".into());
    }
    Ok(values
        .into_iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect())
}

/// A signed NIP-42 `kind: 22242` authentication event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthEvent {
    pub id: String,
    pub pubkey: String,
    pub created_at: i64,
    pub kind: u32,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    pub sig: String,
}

/// Build and sign a Buzz WebSocket AUTH event.
pub fn build_auth_event(
    private_key: &str,
    challenge: &str,
    relay_url: &str,
    auth_tag_json: &str,
    created_at: Option<i64>,
    auxiliary_randomness: Option<[u8; 32]>,
) -> Result<AuthEvent, String> {
    let mut tags = vec![
        vec!["relay".to_string(), relay_url.to_string()],
        vec!["challenge".to_string(), challenge.to_string()],
    ];
    if !auth_tag_json.trim().is_empty() {
        tags.push(parse_auth_tag(auth_tag_json)?);
    }
    let pubkey = public_key_hex(private_key)?;
    let timestamp = match created_at {
        Some(value) => value,
        None => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "system clock is before the epoch")?
            .as_secs() as i64,
    };
    let serialized = canonical_event_json(&pubkey, timestamp, &tags);
    let event_id = sha256(serialized.as_bytes());
    let signature = schnorr_sign(&event_id, private_key, auxiliary_randomness)?;
    Ok(AuthEvent {
        id: hex_encode(&event_id),
        pubkey,
        created_at: timestamp,
        kind: 22242,
        tags,
        content: String::new(),
        sig: hex_encode(&signature),
    })
}
