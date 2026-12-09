//! Derive ACP session-provenance metadata from the existing compression
//! chain.
//!
//! PARITY: `acp_adapter/provenance.py` @ a6d60ed (whole module).
//! Additive Hermes extension under ACP `_meta.hermes` (unknown to other
//! clients, so ignored). No new persisted state: everything derives from
//! the `sessions` table (`parent_session_id` / `end_reason`), which
//! already models compression-continuation chains. The editor
//! `session_id` stays the stable public handle; when compression rotates
//! the internal Hermes head, this exposes the previous/current internal
//! ids and the lineage root without parsing status text.

use std::collections::HashSet;

/// Bound defensive walks; compression chains this deep are pathological.
///
/// PARITY: `_MAX_WALK`.
pub const MAX_WALK: usize = 100;

/// The two session rows fields provenance reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub parent_session_id: Option<String>,
    pub end_reason: Option<String>,
}

/// Session-row lookup seam (`persistence.sessions.get` upstream; a read
/// failure upstream yields no row, never an exception).
pub trait SessionRows {
    fn session_row(&self, session_id: &str) -> Option<SessionRow>;
}

fn is_compression_end(row: Option<&SessionRow>) -> bool {
    row.is_some_and(|row| row.end_reason.as_deref() == Some("compression"))
}

/// Provenance for one ACP session, or `None` when the current internal
/// session cannot be read.
///
/// PARITY: `build_session_provenance` — walk parents to the lineage root;
/// only compression-split parents (`end_reason == "compression"`) count
/// toward depth (delegate/branch children share the column but are not
/// compaction boundaries); a continuation is a session whose immediate
/// parent ended with `end_reason="compression"`; a changed previous id
/// flags the mid-turn rotation as a compression split.
pub fn build_session_provenance(
    rows: &dyn SessionRows,
    acp_session_id: &str,
    current_hermes_session_id: &str,
    previous_hermes_session_id: Option<&str>,
) -> Option<serde_json::Value> {
    let row = rows.session_row(current_hermes_session_id)?;
    let parent_id = row.parent_session_id.clone();

    let mut root_id = current_hermes_session_id.to_string();
    let mut compression_depth = 0usize;
    let mut seen: HashSet<String> = HashSet::from([current_hermes_session_id.to_string()]);
    let mut cursor_parent = parent_id.clone();
    for _ in 0..MAX_WALK {
        let Some(parent) = cursor_parent.take() else {
            break;
        };
        if !seen.insert(parent.clone()) {
            break;
        }
        let Some(prow) = rows.session_row(&parent) else {
            break;
        };
        root_id = parent;
        if is_compression_end(Some(&prow)) {
            compression_depth += 1;
        }
        cursor_parent = prow.parent_session_id.clone();
    }

    let parent_row = parent_id
        .as_deref()
        .and_then(|parent| rows.session_row(parent));
    let is_continuation = parent_id.is_some() && is_compression_end(parent_row.as_ref());

    let mut provenance = serde_json::json!({
        "acpSessionId": acp_session_id,
        "currentHermesSessionId": current_hermes_session_id,
        "rootHermesSessionId": root_id,
        "parentHermesSessionId": parent_id,
        "sessionKind": if is_continuation { "continuation" } else { "root" },
        "compressionDepth": compression_depth,
    });
    if let Some(previous) = previous_hermes_session_id.filter(|p| !p.is_empty()) {
        provenance["previousHermesSessionId"] = serde_json::json!(previous);
        if previous != current_hermes_session_id {
            // The only mechanism that rotates the internal id mid-turn is
            // compression-driven session splitting.
            provenance["reason"] = serde_json::json!("compression");
            provenance["creatorKind"] = serde_json::json!("compression");
        }
    }
    Some(provenance)
}

/// Ready `_meta` payload: `{"hermes": {"sessionProvenance": ...}}`, or
/// `None` exactly when provenance itself is `None`.
///
/// PARITY: `session_provenance_meta`.
pub fn session_provenance_meta(
    rows: &dyn SessionRows,
    acp_session_id: &str,
    current_hermes_session_id: &str,
    previous_hermes_session_id: Option<&str>,
) -> Option<serde_json::Value> {
    let prov = build_session_provenance(
        rows,
        acp_session_id,
        current_hermes_session_id,
        previous_hermes_session_id,
    )?;
    Some(serde_json::json!({"hermes": {"sessionProvenance": prov}}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Table(HashMap<String, SessionRow>);

    impl SessionRows for Table {
        fn session_row(&self, session_id: &str) -> Option<SessionRow> {
            self.0.get(session_id).cloned()
        }
    }

    fn table(rows: &[(&str, Option<&str>, Option<&str>)]) -> Table {
        Table(
            rows.iter()
                .map(|(id, parent, end)| {
                    (
                        id.to_string(),
                        SessionRow {
                            parent_session_id: parent.map(str::to_string),
                            end_reason: end.map(str::to_string),
                        },
                    )
                })
                .collect(),
        )
    }

    #[test]
    fn unreadable_current_session_yields_none() {
        let t = table(&[]);
        assert!(build_session_provenance(&t, "acp1", "missing", None).is_none());
        assert!(session_provenance_meta(&t, "acp1", "missing", None).is_none());
    }

    #[test]
    fn root_session_has_self_as_root_and_depth_zero() {
        let t = table(&[("s1", None, None)]);
        let prov = build_session_provenance(&t, "acp1", "s1", None).unwrap();
        assert_eq!(prov["acpSessionId"], "acp1");
        assert_eq!(prov["currentHermesSessionId"], "s1");
        assert_eq!(prov["rootHermesSessionId"], "s1");
        assert!(prov["parentHermesSessionId"].is_null());
        assert_eq!(prov["sessionKind"], "root");
        assert_eq!(prov["compressionDepth"], 0);
    }

    #[test]
    fn compression_chain_counts_depth_and_marks_continuation() {
        // s3 --(s2 ended compression)--> s2 --(s1 ended compression)--> s1
        let t = table(&[
            ("s1", None, Some("compression")),
            ("s2", Some("s1"), Some("compression")),
            ("s3", Some("s2"), Some("finished")),
        ]);
        let prov = build_session_provenance(&t, "acp1", "s3", None).unwrap();
        assert_eq!(prov["rootHermesSessionId"], "s1");
        assert_eq!(prov["compressionDepth"], 2);
        assert_eq!(prov["sessionKind"], "continuation");
        assert_eq!(prov["parentHermesSessionId"], "s2");
    }

    #[test]
    fn delegate_child_is_not_a_continuation_and_adds_no_depth() {
        let t = table(&[
            ("parent", None, Some("finished")),
            ("child", Some("parent"), None),
        ]);
        let prov = build_session_provenance(&t, "acp1", "child", None).unwrap();
        assert_eq!(prov["rootHermesSessionId"], "parent");
        assert_eq!(prov["compressionDepth"], 0);
        assert_eq!(prov["sessionKind"], "root");
    }

    #[test]
    fn rotation_flags_compression_reason_only_when_id_changed() {
        let t = table(&[("s2", Some("s1"), Some("compression")), ("s1", None, None)]);
        let rotated = build_session_provenance(&t, "acp1", "s2", Some("s1")).unwrap();
        assert_eq!(rotated["previousHermesSessionId"], "s1");
        assert_eq!(rotated["reason"], "compression");
        assert_eq!(rotated["creatorKind"], "compression");
        let same = build_session_provenance(&t, "acp1", "s2", Some("s2")).unwrap();
        assert_eq!(same["previousHermesSessionId"], "s2");
        assert!(same.get("reason").is_none());
    }

    #[test]
    fn cycles_and_missing_parents_stop_the_walk() {
        let t = table(&[("a", Some("b"), None), ("b", Some("a"), None)]);
        let prov = build_session_provenance(&t, "acp1", "a", None).unwrap();
        assert_eq!(prov["rootHermesSessionId"], "b");
        let t2 = table(&[("a", Some("ghost"), None)]);
        let prov2 = build_session_provenance(&t2, "acp1", "a", None).unwrap();
        assert_eq!(prov2["rootHermesSessionId"], "a");
    }

    #[test]
    fn meta_wraps_provenance() {
        let t = table(&[("s1", None, None)]);
        let meta = session_provenance_meta(&t, "acp1", "s1", None).unwrap();
        assert_eq!(meta["hermes"]["sessionProvenance"]["acpSessionId"], "acp1");
    }
}
