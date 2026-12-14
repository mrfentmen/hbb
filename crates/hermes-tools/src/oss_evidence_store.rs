//! OSS forensics evidence store, ported from
//! `optional-skills/security/oss-forensics/scripts/evidence-store.py` @ a6d60ed.
//!
//! PARITY: 313 LOC script + `tests/skills/test_evidence_store.py` @ a6d60ed.
//! JSON layout, `EV-%04d` ids, SHA-256 integrity, case-insensitive
//! `query` over content/source/actor/url, Markdown export, and summary
//! counts all match upstream. CLI arg parsing (`--store`, `add`/`list`/
//! `verify`/`query`/`export`/`summary`) is a thin wrapper around these
//! methods and is not reimplemented here.
//!
//! DIVERGENCE: upstream prints to stderr and `sys.exit(1)` on a missing or
//! corrupt store file; here [`EvidenceStore::open`] returns
//! [`EvidenceStoreError`] instead. Timestamps use chrono UTC seconds with
//! the same `+00:00Z` suffix Python's `isoformat(timespec="seconds")+"Z"`
//! produces.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Valid `--type` values (`EVIDENCE_TYPES` upstream).
pub const EVIDENCE_TYPES: [&str; 8] = [
    "git",
    "gh_api",
    "gh_archive",
    "web_archive",
    "ioc",
    "analysis",
    "manual",
    "vendor_report",
];

/// Valid `--verification` values (`VERIFICATION_STATES` upstream).
pub const VERIFICATION_STATES: [&str; 3] = ["unverified", "single_source", "multi_source_verified"];

/// Valid `--ioc-type` values (`IOC_TYPES` upstream).
pub const IOC_TYPES: [&str; 14] = [
    "COMMIT_SHA",
    "FILE_PATH",
    "API_KEY",
    "SECRET",
    "IP_ADDRESS",
    "DOMAIN",
    "PACKAGE_NAME",
    "ACTOR_USERNAME",
    "MALICIOUS_URL",
    "WORKFLOW_FILE",
    "BRANCH_NAME",
    "TAG_NAME",
    "RELEASE_NAME",
    "OTHER",
];

/// Load/save failures. Upstream exits(1); this returns typed errors.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EvidenceStoreError {
    /// Store file exists but cannot be read or parsed.
    #[error("error loading evidence store '{path}': {reason}")]
    Load { path: String, reason: String },
    /// Store file cannot be written.
    #[error("error saving evidence store '{path}': {reason}")]
    Save { path: String, reason: String },
}

/// One integrity mismatch from [`EvidenceStore::verify_integrity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityIssue {
    pub id: String,
    pub stored_sha256: String,
    pub computed_sha256: String,
}

/// Counts from [`EvidenceStore::summary`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub by_type: BTreeMap<String, usize>,
    pub by_verification: BTreeMap<String, usize>,
    pub unique_actors: Vec<String>,
}

/// SHA-256 hex of UTF-8 content (`hashlib.sha256(...).hexdigest`).
pub fn sha256_hex(content: &str) -> String {
    let mut h = Sha256::new();
    h.update(content.as_bytes());
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// UTC now as `YYYY-MM-DDTHH:MM:SS+00:00Z`, matching
/// `datetime.now(UTC).isoformat(timespec="seconds") + "Z"`.
pub fn now_iso() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S+00:00Z")
        .to_string()
}

fn str_or_empty(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or("")
}

/// JSON evidence store. `data` mirrors upstream's `self.data` dict so
/// `data["evidence"]` and `data["chain_of_custody"]` read the same way.
#[derive(Debug, Clone)]
pub struct EvidenceStore {
    /// Store file path (`--store`, default `evidence.json` upstream).
    pub filepath: PathBuf,
    /// Full store document: `metadata`, `evidence`, `chain_of_custody`.
    pub data: Value,
}

impl EvidenceStore {
    /// Open `filepath`, or start a fresh store when the file is absent.
    /// A present-but-unreadable or corrupt file is [`EvidenceStoreError::Load`].
    pub fn open(filepath: impl Into<PathBuf>) -> Result<Self, EvidenceStoreError> {
        let filepath = filepath.into();
        if Path::new(&filepath).exists() {
            let text =
                std::fs::read_to_string(&filepath).map_err(|e| EvidenceStoreError::Load {
                    path: filepath.display().to_string(),
                    reason: e.to_string(),
                })?;
            let data: Value =
                serde_json::from_str(&text).map_err(|e| EvidenceStoreError::Load {
                    path: filepath.display().to_string(),
                    reason: e.to_string(),
                })?;
            Ok(Self { filepath, data })
        } else {
            let now = now_iso();
            let data = json!({
                "metadata": {
                    "version": "2.0",
                    "created_at": now,
                    "last_updated": now,
                    "investigation": "",
                    "target_repo": "",
                },
                "evidence": [],
                "chain_of_custody": [],
            });
            Ok(Self { filepath, data })
        }
    }

    fn evidence_len(&self) -> usize {
        self.data
            .get("evidence")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    }

    fn next_id(&self) -> String {
        format!("EV-{:04}", self.evidence_len() + 1)
    }

    fn save(&mut self) -> Result<(), EvidenceStoreError> {
        if let Some(meta) = self.data.get_mut("metadata") {
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("last_updated".to_string(), Value::String(now_iso()));
            }
        }
        let text =
            serde_json::to_string_pretty(&self.data).map_err(|e| EvidenceStoreError::Save {
                path: self.filepath.display().to_string(),
                reason: e.to_string(),
            })?;
        std::fs::write(&self.filepath, text).map_err(|e| EvidenceStoreError::Save {
            path: self.filepath.display().to_string(),
            reason: e.to_string(),
        })
    }

    /// Add one evidence entry, append chain of custody, persist, return id.
    /// Mirrors `EvidenceStore.add` (no type/verification validation there;
    /// the CLI `choices=` lists live in the `EVIDENCE_TYPES`,
    /// `VERIFICATION_STATES`, and `IOC_TYPES` constants).
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        source: &str,
        content: &str,
        evidence_type: &str,
        actor: Option<&str>,
        url: Option<&str>,
        timestamp: Option<&str>,
        ioc_type: Option<&str>,
        verification: &str,
        notes: Option<&str>,
    ) -> Result<String, EvidenceStoreError> {
        let evidence_id = self.next_id();
        let entry = json!({
            "id": evidence_id,
            "type": evidence_type,
            "source": source,
            "content": content,
            "content_sha256": sha256_hex(content),
            "actor": actor,
            "url": url,
            "event_timestamp": timestamp,
            "collected_at": now_iso(),
            "ioc_type": ioc_type,
            "verification": verification,
            "notes": notes,
        });
        if let Some(arr) = self.data.get_mut("evidence").and_then(Value::as_array_mut) {
            arr.push(entry);
        }
        let custody = json!({
            "action": "add",
            "evidence_id": evidence_id,
            "timestamp": now_iso(),
            "source": source,
        });
        if let Some(arr) = self
            .data
            .get_mut("chain_of_custody")
            .and_then(Value::as_array_mut)
        {
            arr.push(custody);
        }
        self.save()?;
        Ok(evidence_id)
    }

    /// List entries, optionally filtered by type and/or actor.
    pub fn list_evidence(
        &self,
        filter_type: Option<&str>,
        filter_actor: Option<&str>,
    ) -> Vec<&Value> {
        self.data
            .get("evidence")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |arr| {
                arr.iter()
                    .filter(|e| {
                        filter_type.is_none_or(|t| e.get("type").and_then(Value::as_str) == Some(t))
                    })
                    .filter(|e| {
                        filter_actor
                            .is_none_or(|a| e.get("actor").and_then(Value::as_str) == Some(a))
                    })
                    .collect()
            })
    }

    /// Re-compute SHA-256 for every entry; report mismatches.
    pub fn verify_integrity(&self) -> Vec<IntegrityIssue> {
        let mut issues = Vec::new();
        if let Some(arr) = self.data.get("evidence").and_then(Value::as_array) {
            for entry in arr {
                let content = str_or_empty(entry.get("content"));
                let expected = sha256_hex(content);
                let stored = str_or_empty(entry.get("content_sha256")).to_string();
                if expected != stored {
                    issues.push(IntegrityIssue {
                        id: str_or_empty(entry.get("id")).to_string(),
                        stored_sha256: stored,
                        computed_sha256: expected,
                    });
                }
            }
        }
        issues
    }

    /// Case-insensitive keyword search over content, source, actor, url.
    pub fn query(&self, keyword: &str) -> Vec<&Value> {
        let needle = keyword.to_lowercase();
        self.data
            .get("evidence")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |arr| {
                arr.iter()
                    .filter(|e| {
                        str_or_empty(e.get("content"))
                            .to_lowercase()
                            .contains(&needle)
                            || str_or_empty(e.get("source"))
                                .to_lowercase()
                                .contains(&needle)
                            || str_or_empty(e.get("actor"))
                                .to_lowercase()
                                .contains(&needle)
                            || str_or_empty(e.get("url")).to_lowercase().contains(&needle)
                    })
                    .collect()
            })
    }

    /// Render the registry and chain of custody as Markdown.
    pub fn export_markdown(&self) -> String {
        let empty = Vec::new();
        let evidence = self
            .data
            .get("evidence")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        let chain = self
            .data
            .get("chain_of_custody")
            .and_then(Value::as_array)
            .unwrap_or(&empty);
        let last_updated = self
            .data
            .get("metadata")
            .and_then(|m| m.get("last_updated"))
            .and_then(Value::as_str)
            .unwrap_or("N/A");
        let mut lines = vec![
            "# Evidence Registry".to_string(),
            String::new(),
            format!("**Store**: `{}`", self.filepath.display()),
            format!("**Last Updated**: {last_updated}"),
            format!("**Total Evidence Items**: {}", evidence.len()),
            String::new(),
            "| ID | Type | Source | Actor | Verification | Event Timestamp | URL |".to_string(),
            "|----|------|--------|-------|--------------|-----------------|-----|".to_string(),
        ];
        for e in evidence {
            let url = str_or_empty(e.get("url"));
            let url_display = if url.is_empty() {
                String::new()
            } else {
                format!("[link]({url})")
            };
            lines.push(format!(
                "| {} | {} | {} | {} | {} | {} | {} |",
                str_or_empty(e.get("id")),
                str_or_empty(e.get("type")),
                str_or_empty(e.get("source")),
                e.get("actor").and_then(Value::as_str).unwrap_or(""),
                str_or_empty(e.get("verification")),
                e.get("event_timestamp")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                url_display,
            ));
        }
        lines.push(String::new());
        lines.push("## Chain of Custody".to_string());
        lines.push(String::new());
        lines.push("| Evidence ID | Action | Timestamp | Source |".to_string());
        lines.push("|-------------|--------|-----------|--------|".to_string());
        for c in chain {
            lines.push(format!(
                "| {} | {} | {} | {} |",
                str_or_empty(c.get("evidence_id")),
                str_or_empty(c.get("action")),
                str_or_empty(c.get("timestamp")),
                str_or_empty(c.get("source")),
            ));
        }
        lines.join("\n")
    }

    /// Totals by type, by verification, and sorted unique actors.
    pub fn summary(&self) -> Summary {
        let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_verification: BTreeMap<String, usize> = BTreeMap::new();
        let mut actors: BTreeMap<String, ()> = BTreeMap::new();
        let mut total = 0;
        if let Some(arr) = self.data.get("evidence").and_then(Value::as_array) {
            total = arr.len();
            for e in arr {
                let t = e
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                *by_type.entry(t).or_insert(0) += 1;
                let v = e
                    .get("verification")
                    .and_then(Value::as_str)
                    .unwrap_or("unverified")
                    .to_string();
                *by_verification.entry(v).or_insert(0) += 1;
                if let Some(actor) = e.get("actor").and_then(Value::as_str) {
                    actors.insert(actor.to_string(), ());
                }
            }
        }
        // Upstream counts explicit null/missing verification as "unverified"
        // only via `.get("verification", "unverified")`; null values stay
        // null-keyed upstream, but our entries always carry a string.
        Summary {
            total,
            by_type,
            by_verification,
            unique_actors: actors.into_keys().collect(),
        }
    }
}
