//! Stable presentation identity for a durable Responses admission.
//!
//! PARITY: `gateway/platforms/api_server_response_identity.py` @ a6d60ed
//! (whole module). The model label, creation time and compact ID/index
//! ordering survive response-body eviction; item IDs derive from response
//! identity and occurrence, so no transcript/output copy is retained.
//!
//! TRANSLATION NOTE: the upstream mutable `counters` dict becomes an explicit
//! [`ItemCounters`] map keyed by [`ItemIdentityKey`]. Unknown item kinds are
//! a `KeyError` upstream; here the fallible APIs return `None`.

use std::collections::HashMap;
use std::fmt::Write as _;

use serde_json::Value;

/// PARITY: the `counters` dict key `(kind, call_id, bool(commentary))`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ItemIdentityKey {
    pub kind: String,
    pub call_id: Option<String>,
    pub commentary: bool,
}

/// Occurrence counts passed by mutable reference through the ID helpers.
pub type ItemCounters = HashMap<ItemIdentityKey, u64>;

/// PARITY: `durable_response_id` (upstream lines 12-15). SHA-256 of the
/// UTF-8 request key, lowercase hex, 28 chars after `resp_`.
pub fn durable_response_id(request_key: &str) -> String {
    format!("resp_{}", &sha256_hex(request_key.as_bytes())[..28])
}

/// PARITY: `next_item_id` (upstream lines 18-24). The key is
/// `(kind, call_id, commentary)`; each call consumes one occurrence, and the
/// digest input is the compact JSON array `[response_id, kind, call_id,
/// commentary, occurrence]` with Python's default `ensure_ascii=True`.
/// Returns `None` for an item kind outside `_PREFIXES`.
pub fn next_item_id(
    response_id: &str,
    counters: &mut ItemCounters,
    kind: &str,
    call_id: Option<&str>,
    commentary: bool,
) -> Option<String> {
    let prefix = match kind {
        "function_call" => "fc",
        "function_call_output" => "fco",
        "reasoning" => "rs",
        "message" => "msg",
        _ => return None,
    };
    let key = ItemIdentityKey {
        kind: kind.to_owned(),
        call_id: call_id.map(str::to_owned),
        commentary,
    };
    let occurrence = counters.get(&key).copied().unwrap_or(0);
    counters.insert(key, occurrence + 1);
    let payload = format!(
        "[{},{},{},{},{}]",
        py_json_string(response_id),
        py_json_string(kind),
        call_id.map(py_json_string).unwrap_or_else(|| "null".to_owned()),
        if commentary { "true" } else { "false" },
        occurrence
    );
    Some(format!("{}_{}", prefix, &sha256_hex(payload.as_bytes())[..24]))
}

/// PARITY: `identify_output` (upstream lines 27-31). Copies each item with a
/// fresh derived `id`; the final message is distinct from live commentary.
/// Returns `None` if an item is not an object with a known `type`.
pub fn identify_output(items: &[Value], response_id: &str) -> Option<Vec<Value>> {
    let mut counters = ItemCounters::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mut item = item.as_object()?.clone();
        let kind = item.get("type")?.as_str()?;
        let call_id = item.get("call_id").and_then(Value::as_str);
        let commentary = item.get("phase").and_then(Value::as_str) == Some("commentary");
        let id = next_item_id(response_id, &mut counters, kind, call_id, commentary)?;
        item.insert("id".to_owned(), Value::String(id));
        out.push(Value::Object(item));
    }
    Some(out)
}

/// Python `json.dumps` string encoding: `ensure_ascii=True`, compact
/// separators, lowercase hex escapes, surrogate pairs for astral chars.
fn py_json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let cp = c as u32;
                if cp <= 0xffff {
                    let _ = write!(out, "\\u{cp:04x}");
                } else {
                    let v = cp - 0x10000;
                    let _ = write!(
                        out,
                        "\\u{:04x}\\u{:04x}",
                        0xd800 + (v >> 10),
                        0xdc00 + (v & 0x3ff)
                    );
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// FIPS 180-4 SHA-256, hand-rolled: the crate manifest is frozen against
/// new deps, so the hash core lives here instead of in the `sha2` crate.
fn sha256_hex(data: &[u8]) -> String {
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
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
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
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{py_json_string, sha256_hex};

    #[test]
    fn sha256_matches_fips_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn json_string_matches_python_ensure_ascii() {
        assert_eq!(py_json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert_eq!(py_json_string("é😀"), "\"\\u00e9\\ud83d\\ude00\"");
    }
}
