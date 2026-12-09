//! The root of a legacy local lineage.
//!
//! PARITY: `persistence/sqlite/conversation/_store/local_migration.py`
//! @ a6d60ed (whole module).
//!
//! A receipt carrying `legacy_session_id` names a migrated local
//! lineage: its root (the `legacy_session_id` of the receipt's
//! session — the session's own id when the receipt is its own) must
//! match the `LEGACY_PREFIX`-keyed `state_meta` row, exactly. Any
//! mismatch, a missing row, or a state-meta row that cannot be read
//! back is `AuthorityRefusal('storage_unavailable')`.

use serde_json::Value;

/// The `state_meta` key prefix for a legacy lineage root.
///
/// PARITY: `LEGACY_PREFIX`.
pub const LEGACY_PREFIX: &str = "gateway.local_legacy.v1:";

/// `AuthorityRefusal('storage_unavailable')` equivalent (upstream
/// `persistence/core/errors.py` taxonomy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageUnavailable;

impl std::fmt::Display for StorageUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("storage_unavailable")
    }
}

impl std::error::Error for StorageUnavailable {}

/// The `state_meta` lookup `legacy_lineage_root` runs, injected.
pub trait StateMetaLookup {
    /// The stored value for `key`, or `None` when no row carries it.
    fn state_meta_value(&self, key: &str) -> Option<String>;
}

/// The root of a legacy local lineage for *receipt*.
///
/// PARITY: `legacy_lineage_root` — `root` is
/// `receipt.get('legacy_session_id', receipt['session_id'])`; with a
/// `legacy_session_id` present, the root must equal the receipt's own
/// session id and the `state_meta` row at `LEGACY_PREFIX + root` must
/// decode to exactly the receipt's four identity fields, else
/// `AuthorityRefusal('storage_unavailable')`. Without one, the root
/// is the receipt's session id, unchecked.
pub fn legacy_lineage_root(
    meta: &dyn StateMetaLookup,
    receipt: &Value,
) -> Result<String, StorageUnavailable> {
    let session_id = receipt
        .get("session_id")
        .and_then(Value::as_str)
        .ok_or(StorageUnavailable)?;
    let root = match receipt.get("legacy_session_id") {
        Some(Value::String(legacy)) => {
            if legacy != session_id {
                return Err(StorageUnavailable);
            }
            // The stored row must match the receipt's four fields exactly.
            let expected_keys = ["session_id", "profile_id", "principal_id", "legacy_session_id"];
            let mut expected = serde_json::Map::new();
            for key in expected_keys {
                match receipt.get(key) {
                    Some(value) => {
                        expected.insert(key.to_string(), value.clone());
                    }
                    None => return Err(StorageUnavailable),
                }
            }
            let stored = meta
                .state_meta_value(&format!("{LEGACY_PREFIX}{legacy}"))
                .ok_or(StorageUnavailable)?;
            let decoded: Value = serde_json::from_str(&stored).map_err(|_| StorageUnavailable)?;
            if decoded != Value::Object(expected) {
                return Err(StorageUnavailable);
            }
            legacy.clone()
        }
        Some(_) => return Err(StorageUnavailable),
        None => session_id.to_string(),
    };
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap;

    struct FakeMeta {
        rows: BTreeMap<String, String>,
    }

    impl StateMetaLookup for FakeMeta {
        fn state_meta_value(&self, key: &str) -> Option<String> {
            self.rows.get(key).cloned()
        }
    }

    fn receipt() -> Value {
        json!({
            "session_id": "sess-1",
            "profile_id": "p1",
            "principal_id": "u1",
            "legacy_session_id": "sess-1",
        })
    }

    #[test]
    fn receipt_without_legacy_id_roots_at_own_session_unchecked() {
        let meta = FakeMeta { rows: BTreeMap::new() };
        let r = json!({"session_id": "sess-9"});
        assert_eq!(legacy_lineage_root(&meta, &r).unwrap(), "sess-9");
    }

    #[test]
    fn legacy_root_checked_against_state_meta_row() {
        let stored = serde_json::to_string(&receipt()).unwrap();
        let mut rows = BTreeMap::new();
        rows.insert("gateway.local_legacy.v1:sess-1".to_string(), stored);
        let meta = FakeMeta { rows };
        assert_eq!(legacy_lineage_root(&meta, &receipt()).unwrap(), "sess-1");
    }

    #[test]
    fn mismatched_legacy_and_session_refused() {
        let meta = FakeMeta { rows: BTreeMap::new() };
        let r = json!({
            "session_id": "sess-1",
            "profile_id": "p1",
            "principal_id": "u1",
            "legacy_session_id": "sess-other",
        });
        assert_eq!(legacy_lineage_root(&meta, &r), Err(StorageUnavailable));
    }

    #[test]
    fn missing_state_meta_row_refused() {
        let meta = FakeMeta { rows: BTreeMap::new() };
        assert_eq!(legacy_lineage_root(&meta, &receipt()), Err(StorageUnavailable));
    }

    #[test]
    fn stored_row_not_matching_receipt_refused() {
        let mut rows = BTreeMap::new();
        rows.insert(
            "gateway.local_legacy.v1:sess-1".to_string(),
            r#"{"session_id":"sess-1","profile_id":"p1","principal_id":"u1","legacy_session_id":"sess-9"}"#
                .to_string(),
        );
        let meta = FakeMeta { rows };
        assert_eq!(legacy_lineage_root(&meta, &receipt()), Err(StorageUnavailable));
    }

    #[test]
    fn malformed_stored_row_refused() {
        let mut rows = BTreeMap::new();
        rows.insert("gateway.local_legacy.v1:sess-1".to_string(), "not json".to_string());
        let meta = FakeMeta { rows };
        assert_eq!(legacy_lineage_root(&meta, &receipt()), Err(StorageUnavailable));
    }
}
