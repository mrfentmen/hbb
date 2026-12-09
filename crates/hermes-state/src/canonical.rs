//! Canonical JSON: the one encoding admission digests, receipts and stored
//! payloads use.
//!
//! PARITY: `persistence/core/canonical.py` @ a6d60ed (whole module).
//! Sorted keys, compact separators, non-ASCII kept, NaN/infinities refused.
//! Python `json.dumps(..., allow_nan=False)` raises `ValueError` on
//! non-finite floats anywhere in the value; `serde_json` only refuses them
//! with arbitrary-precision features off at `Number::from_f64` time, so the
//! walk below refuses non-finite numbers explicitly.

use serde_json::Value;

/// `AuthorityRefusal("invalid_params")` equivalent (upstream
/// `persistence/core/errors.py` taxonomy; refusal itself is ported with
/// the errors module — this leaf carries only the code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidParams;

impl std::fmt::Display for InvalidParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid_params")
    }
}

impl std::error::Error for InvalidParams {}

fn contains_non_finite(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_f64().is_some_and(|f| !f.is_finite()),
        Value::Array(items) => items.iter().any(contains_non_finite),
        Value::Object(map) => map.values().any(contains_non_finite),
        _ => false,
    }
}

/// `canonical_dumps`: canonical encoding of any value.
///
/// PARITY: `canonical_dumps` (upstream lines 16-18).
/// `serde_json` object keys sort only with `preserve_order` off (the
/// workspace default `Map` is BTreeMap-backed); non-ASCII is emitted raw.
pub fn canonical_dumps(value: &Value) -> Result<String, InvalidParams> {
    if contains_non_finite(value) {
        return Err(InvalidParams);
    }
    serde_json::to_string(value).map_err(|_| InvalidParams)
}

/// `canonical_json`: canonical encoding of a dict only.
///
/// PARITY: `canonical_json` (upstream lines 21-27). Non-objects and
/// unencodable values are `AuthorityRefusal("invalid_params")`.
pub fn canonical_json(value: &Value) -> Result<String, InvalidParams> {
    if !value.is_object() {
        return Err(InvalidParams);
    }
    canonical_dumps(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sorted_compact_non_ascii_kept() {
        let v = json!({"b": 1, "a": "héllo", "nested": {"z": true, "y": [3, 2]}});
        assert_eq!(
            canonical_json(&v).unwrap(),
            "{\"a\":\"héllo\",\"b\":1,\"nested\":{\"y\":[3,2],\"z\":true}}"
        );
    }

    #[test]
    fn non_object_refused() {
        assert_eq!(canonical_json(&json!([1, 2])), Err(InvalidParams));
        assert_eq!(canonical_json(&json!("x")), Err(InvalidParams));
        assert_eq!(canonical_json(&Value::Null), Err(InvalidParams));
        // canonical_dumps has no dict check.
        assert_eq!(canonical_dumps(&json!([1, 2])).unwrap(), "[1,2]");
    }
}
