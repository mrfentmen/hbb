//! Catalog quality proposal helper, ported from
//! `scripts/aa_quality_sync.py` @ a6d60ed (97 LOC).
//!
//! Authoring-time helper, never called at runtime: it proposes `quality`
//! edits for `hermes_cli/local_runtime/catalog.json` from Artificial
//! Analysis scores; the commit decides. `quality` stays our field:
//! AA-informed where covered, editorially set elsewhere. AA's Intelligence
//! Index grades the full-precision cloud model, not our Q4 build — fine for
//! ordering, never for display.
//!
//! DOCUMENTED DIVERGENCES:
//! - Transport uses the workspace `reqwest` blocking client (30s timeout,
//!   `x-api-key` header) instead of `urllib`; errors are typed and never
//!   carry the key or body.
//! - `CATALOG_PATH` joins `repo_root` with [`CATALOG_REL_PATH`]; the
//!   upstream `current_path()` MOVES lookup is the identity at this pin.
//! - `parse_aa_models` skips rows without a string `slug`; upstream
//!   `m["slug"]` would raise `KeyError`. Same visible map otherwise.
//! - Non-numeric or non-finite index values map to [`QualityProposal::LacksIndex`];
//!   upstream `float()`/`round()` would raise and abort the whole report.
//! - `round(float(index))` uses Python half-even ties (see [`python_round`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// AA models endpoint (upstream `AA_URL`).
pub const AA_URL: &str = "https://artificialanalysis.ai/api/v2/data/llms/models";

/// Env var holding the AA key (upstream `os.environ.get("AA_API_KEY")`).
pub const AA_API_KEY_ENV: &str = "AA_API_KEY";

/// Exit code when the key is missing (upstream `return 2`).
pub const MISSING_API_KEY_EXIT: i32 = 2;

/// Request timeout (upstream `urlopen(..., timeout=30)`).
pub const AA_TIMEOUT_SECS: u64 = 30;

/// Catalog path relative to the repo root (MOVES identity at this pin).
pub const CATALOG_REL_PATH: &str = "hermes_cli/local_runtime/catalog.json";

/// Exact stderr text when the key is missing.
pub const MISSING_API_KEY_MESSAGE: &str =
    "AA_API_KEY not set — create a free key at https://artificialanalysis.ai and export it.";

/// First footer line (leading blank line is the upstream `print("\n...")`).
pub const REVIEW_FOOTER: &str = "Review against the decision table before editing: a quality change that flips cells in tests/hermes_cli/test_local_recommendation.py is the actual decision being made.";

/// Attribution footer (AA terms require attribution alongside any use).
pub const ATTRIBUTION_FOOTER: &str =
    "Attribution: scores by Artificial Analysis (https://artificialanalysis.ai).";

/// Placeholder cell where upstream prints `'—'`.
pub const NO_VALUE_CELL: &str = "—";

/// Catalog entry id -> AA slug (upstream `AA_SLUG_BY_ENTRY`, hand-maintained).
/// Absent here means editorial-only and never overwritten.
pub fn aa_slug_for_entry(entry_id: &str) -> Option<&'static str> {
    match entry_id {
        "qwen3.8-27b" => Some("qwen3-8-27b"),
        "qwen3.8-flash-next" => Some("qwen3-8-flash-next"),
        "qwen3.6-35b-a3b" => Some("qwen3-6-35b-a3b"),
        "deepseek-v4-flash" => Some("deepseek-v4-flash"),
        _ => None,
    }
}

/// Trimmed key, or `None` when blank (upstream `if not api_key: return 2`).
pub fn normalize_api_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Python `round()` — half-to-even on `.5` ties.
pub fn python_round(v: f64) -> i64 {
    let floor = v.floor();
    let frac = v - floor;
    let f = floor as i64;
    if frac > 0.5 {
        f + 1
    } else if frac < 0.5 || (frac == 0.5 && f % 2 == 0) {
        f
    } else {
        f + 1
    }
}

/// `(hit.get("evaluations") or {}).get("artificial_analysis_intelligence_index")`
/// as `f64`. Numeric strings parse (upstream `float(index)`); bools map to
/// 1.0/0.0 as in Python; anything else is `None`.
pub fn intelligence_index_of(model: &serde_json::Value) -> Option<f64> {
    let evals = model.get("evaluations").filter(|v| !v.is_null())?;
    let index = evals.get("artificial_analysis_intelligence_index")?;
    if index.is_null() {
        return None;
    }
    if let Some(n) = index.as_f64() {
        return Some(n);
    }
    if let Some(s) = index.as_str() {
        return s.trim().parse::<f64>().ok();
    }
    None
}

/// `round(float(index))`, or `None` when missing/unparseable/non-finite.
pub fn proposed_quality(index: Option<f64>) -> Option<i64> {
    let v = index?;
    if !v.is_finite() {
        return None;
    }
    Some(python_round(v))
}

/// `{m["slug"]: m for m in doc.get("data", [])}` skipping rows without a
/// string slug (upstream would raise `KeyError` on those rows).
pub fn parse_aa_models(doc: &serde_json::Value) -> HashMap<String, serde_json::Value> {
    let mut out = HashMap::new();
    let items = doc
        .get("data")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for item in items {
        if let Some(slug) = item.get("slug").and_then(|s| s.as_str()) {
            out.insert(slug.to_string(), item);
        }
    }
    out
}

/// One row of the proposal report (upstream `main` loop branches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QualityProposal {
    /// No AA mapping: editorial-only, never overwritten.
    EditorialOnly,
    /// Mapped slug absent from the AA payload.
    NotInAa { slug: &'static str },
    /// AA row present but the index missing/unusable.
    LacksIndex,
    /// AA index present; `proposed` is `round(index)`.
    Scored { proposed: i64 },
}

impl QualityProposal {
    /// True when the row asks for a catalog edit.
    pub fn proposes_change(&self, current: i64) -> bool {
        match self {
            Self::Scored { proposed } => *proposed != current,
            _ => false,
        }
    }
}

/// Classify one catalog entry (upstream loop body; missing `quality`
/// arrives here as `0`).
pub fn propose(
    entry_id: &str,
    current: i64,
    aa: &HashMap<String, serde_json::Value>,
) -> QualityProposal {
    let slug = match aa_slug_for_entry(entry_id) {
        Some(s) => s,
        None => return QualityProposal::EditorialOnly,
    };
    let hit = match aa.get(slug) {
        Some(h) => h,
        None => return QualityProposal::NotInAa { slug },
    };
    match proposed_quality(intelligence_index_of(hit)) {
        Some(proposed) => QualityProposal::Scored { proposed },
        None => QualityProposal::LacksIndex,
    }
}

/// Upstream header: `f"{'entry':24s} {'catalog q':>9s} {'AA index':>9s}  note"`.
pub fn header_row() -> String {
    format!("{:24} {:>9} {:>9}  note", "entry", "catalog q", "AA index")
}

/// Upstream `print("-" * 70)`.
pub fn separator() -> String {
    "-".repeat(70)
}

/// One formatted row (exact upstream text per branch).
pub fn format_row(entry_id: &str, current: i64, proposal: &QualityProposal) -> String {
    match proposal {
        QualityProposal::EditorialOnly => format!(
            "{:24} {:>9} {:>9}  editorial only (no AA mapping)",
            entry_id, current, NO_VALUE_CELL
        ),
        QualityProposal::NotInAa { slug } => format!(
            "{:24} {:>9} {:>9}  not in AA data (slug '{}')",
            entry_id, current, NO_VALUE_CELL, slug
        ),
        QualityProposal::LacksIndex => format!(
            "{:24} {:>9} {:>9}  AA row lacks the index",
            entry_id, current, NO_VALUE_CELL
        ),
        QualityProposal::Scored { proposed } => {
            let marker = if *proposed == current {
                ""
            } else {
                "  <-- proposes change"
            };
            format!("{:24} {:>9} {:>9}{}", entry_id, current, proposed, marker)
        }
    }
}

/// Upstream `CATALOG_PATH` for a given repo root.
pub fn catalog_path(repo_root: &Path) -> PathBuf {
    repo_root.join(CATALOG_REL_PATH)
}

/// Typed fetch failures; never carry the key, URL secrets, or body text.
#[derive(Debug, thiserror::Error)]
pub enum AaFetchError {
    /// Transport/timeout failure.
    #[error("aa transport failed")]
    Transport(String),
    /// Non-2xx status; carries only the code.
    #[error("aa unexpected status: {0}")]
    Status(u16),
    /// Body was not the expected JSON document.
    #[error("aa parse failed")]
    Parse(String),
}

/// Real AA fetch: GET [`AA_URL`] with `x-api-key`, 30s timeout, then
/// [`parse_aa_models`]. No key or body text enters the error.
pub fn fetch_aa_models(
    api_key: &str,
) -> Result<HashMap<String, serde_json::Value>, AaFetchError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(AA_TIMEOUT_SECS))
        .build()
        .map_err(|e| AaFetchError::Transport(e.to_string()))?;
    let response = client
        .get(AA_URL)
        .header("x-api-key", api_key)
        .send()
        .map_err(|e| AaFetchError::Transport(e.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(AaFetchError::Status(status.as_u16()));
    }
    let doc: serde_json::Value = response
        .json()
        .map_err(|e| AaFetchError::Parse(e.to_string()))?;
    Ok(parse_aa_models(&doc))
}
