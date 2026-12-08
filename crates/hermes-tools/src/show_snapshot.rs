//! Snapshot-population dump for the darwinian-evolver optional skill.
//!
//! PARITY: `optional-skills/research/darwinian-evolver/scripts/show_snapshot.py`
//! @ a6d60ed (92 LOC).
//! Leaf name: `show_snapshot`. Chosen module name: `show_snapshot` (no
//! collision in `crates/hermes-tools/src/`; matches the leaf script name).
//!
//! The script walks each organism's `__dict__` and prints string fields,
//! ranked by evaluation score. The only upstream test is
//! `tests/skills/test_optional_skill_scripts.py::test_snapshot_requires_trust_before_unpickling`
//! (trust refusal message, `# organisms: 0` header).
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `pickle.loads` executes arbitrary code embedded in the file.
//!   Rust never unpickles: there is no Python-object import path here.
//!   The caller supplies already-decoded organisms; this module ports the
//!   trust gate messages, the warning text, ranking, field selection, and
//!   rendering verbatim. Byte-level pickle parsing belongs to no Rust
//!   module (it would be an execution gadget, not a port).
//! - `vars(org)` insertion order is carried on `Organism.fields`
//!   (`Vec`, not a map) so default-field selection matches upstream.
//! - `--top 0` (and `--top` absent) shows every organism: upstream guards
//!   with `if args.top:`, so `0` is falsy and disables truncation.
//! - A negative `--top` has no Rust spelling (`top` is `Option<usize>`);
//!   arg parsing must reject it before calling here.
//! - An empty `--field ""` is falsy upstream (`if field`) and renders the
//!   no-string-field line; `resolve_field` maps `Some("")` to `None`.
//! - Score display `nan` is lowercase like Python (`format!("{:.3}")`
//!   would emit `NaN`; handled explicitly).
//! - The no-string-field line uses Python `list` repr with single quotes
//!   (`['a', 'b']`); Rust formats that shape by hand.
//! - Ranking NaN order is a total order here (`f64::total_cmp`); Python
//!   `sorted` with NaN keys is implementation-defined and not relied on.

use std::fmt;

/// Maximum preview lines printed per organism field (upstream `[:30]`).
pub const MAX_PREVIEW_LINES: usize = 30;

/// One attribute of `vars(org)`, in insertion order.
/// `text` is `Some` for `str` values, `None` for everything else
/// (upstream `isinstance(v, str)` gate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgField {
    pub name: String,
    pub text: Option<String>,
}

impl OrgField {
    pub fn str_field(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: Some(value.into()),
        }
    }

    pub fn non_str(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: None,
        }
    }
}

/// An organism's attribute list in `vars(org)` order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Organism {
    pub fields: Vec<OrgField>,
}

impl Organism {
    pub fn new(fields: Vec<OrgField>) -> Self {
        Self { fields }
    }

    /// All attribute names in order (upstream `list(vars(org).keys())`).
    pub fn field_names(&self) -> Vec<String> {
        self.fields.iter().map(|f| f.name.clone()).collect()
    }
}

/// One `(Organism, EvaluationResult)` pair. Only `score` is observed
/// downstream (ranking key and rank header).
#[derive(Debug, Clone, PartialEq)]
pub struct RankedOrganism {
    pub organism: Organism,
    pub score: Option<f64>,
}

impl RankedOrganism {
    pub fn new(organism: Organism, score: Option<f64>) -> Self {
        Self { organism, score }
    }
}

/// Trust/existence failures, with upstream's exact message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    NotFound(String),
    Untrusted(String),
    NotASnapshot,
}

impl SnapshotError {
    pub fn message(&self) -> String {
        match self {
            Self::NotFound(path) => format!("snapshot not found: {path}"),
            Self::Untrusted(path) => refusal_message(path),
            Self::NotASnapshot => not_a_snapshot_message(),
        }
    }
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for SnapshotError {}

/// Upstream `sys.exit("snapshot not found: ...")` text.
pub fn not_found_message(path: &str) -> String {
    format!("snapshot not found: {path}")
}

/// Upstream refusal text when `--i-trust-this-file` is absent.
pub fn refusal_message(path: &str) -> String {
    format!(
        "refusing to unpickle: pickle.loads is equivalent to executing arbitrary \
code from the snapshot file. Only proceed if you created/control this \
file, then re-run with --i-trust-this-file.\n  file: {path}"
    )
}

/// Upstream stderr warning printed after trust is acknowledged.
pub fn snapshot_warning(path: &str) -> String {
    format!(
        "WARNING: unpickling {path} \u{2014} this executes code embedded in the \
file. Only safe for snapshots you produced yourself."
    )
}

/// Upstream `sys.exit("not a darwinian-evolver snapshot ...")` text.
pub fn not_a_snapshot_message() -> String {
    "not a darwinian-evolver snapshot (no population_snapshot key)".to_string()
}

/// Gate `main`'s first two exits: missing file, then missing trust flag.
pub fn validate_snapshot_preconditions(
    exists: bool,
    trusted: bool,
    path: &str,
) -> Result<(), SnapshotError> {
    if !exists {
        return Err(SnapshotError::NotFound(path.to_string()));
    }
    if !trusted {
        return Err(SnapshotError::Untrusted(path.to_string()));
    }
    Ok(())
}

/// Gate the outer-pickle shape check (`dict` with `population_snapshot`).
pub fn check_population_key(present: bool) -> Result<(), SnapshotError> {
    if present {
        Ok(())
    } else {
        Err(SnapshotError::NotASnapshot)
    }
}

/// First displayable string field: `str` value, not `_`-prefixed, not `id`.
pub fn default_field(organism: &Organism) -> Option<String> {
    organism
        .fields
        .iter()
        .find(|f| {
            f.text.is_some() && !f.name.starts_with('_') && f.name != "id"
        })
        .map(|f| f.name.clone())
}

/// Explicit `--field` wins; absent/empty falls back to [`default_field`].
pub fn resolve_field(organism: &Organism, requested: Option<&str>) -> Option<String> {
    match requested {
        Some(name) if !name.is_empty() => Some(name.to_string()),
        _ => default_field(organism),
    }
}

/// Value of `field` on the organism, or `None` when absent/non-string.
pub fn field_value<'a>(organism: &'a Organism, field: &str) -> Option<&'a str> {
    organism
        .fields
        .iter()
        .find(|f| f.name == field)
        .and_then(|f| f.text.as_deref())
}

/// Ranking key: `getattr(res, "score", 0) or 0` — missing/`None` score 0.0.
pub fn rank_key(score: Option<f64>) -> f64 {
    score.unwrap_or(0.0)
}

/// Stable descending rank order over slice indices.
pub fn rank_order(entries: &[RankedOrganism]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&a, &b| {
        rank_key(entries[b].score)
            .total_cmp(&rank_key(entries[a].score))
    });
    order
}

/// Apply `--top`: `None`/`Some(0)` keeps everything (upstream falsy guard).
pub fn apply_top_len(total: usize, top: Option<usize>) -> usize {
    match top {
        None | Some(0) => total,
        Some(n) => n.min(total),
    }
}

/// Upstream `f"{score:.3f}"` with lowercase `nan` like Python.
pub fn format_score(score: Option<f64>) -> String {
    match score {
        None => "nan".to_string(),
        Some(v) if v.is_nan() => "nan".to_string(),
        Some(v) => format!("{v:.3}"),
    }
}

/// Upstream `=== rank {i} score={score:.3f} ===`.
pub fn format_rank_header(rank: usize, score: Option<f64>) -> String {
    format!("=== rank {rank} score={} ===", format_score(score))
}

/// Python `list` repr of field names (`['a', 'b']`, single quotes).
pub fn format_org_field_names(names: &[String]) -> String {
    let inner: Vec<String> = names.iter().map(|n| format!("'{n}'")).collect();
    format!("[{}]", inner.join(", "))
}

/// Upstream `(no string field; ...)` line.
pub fn format_no_string_field(names: &[String]) -> String {
    format!("  (no string field; org fields: {})", format_org_field_names(names))
}

/// Upstream field body: `  {field} ({len} chars):` plus up to 30 lines
/// indented four spaces. `len` counts chars like Python `len(str)`.
pub fn format_field_body(field: &str, value: &str) -> String {
    let mut out = format!("  {field} ({} chars):", value.chars().count());
    for line in value.split('\n').take(MAX_PREVIEW_LINES) {
        // Python `splitlines` also splits \r\n, \r, \x0b, \x0c, \u2028...;
        // snapshot prompts are \n-joined text, so \n split is the port.
        // Strip one trailing \r to tolerate CRLF snapshots.
        let line = line.strip_suffix('\r').unwrap_or(line);
        out.push('\n');
        out.push_str("    ");
        out.push_str(line);
    }
    out
}

/// Render one ranked organism block, without the trailing blank line.
pub fn render_organism(rank: usize, entry: &RankedOrganism, field: Option<&str>) -> String {
    let mut out = format_rank_header(rank, entry.score);
    out.push('\n');
    let resolved = resolve_field(&entry.organism, field);
    match resolved {
        Some(name) => match field_value(&entry.organism, &name) {
            Some(value) => out.push_str(&format_field_body(&name, value)),
            None => out.push_str(&format_no_string_field(&entry.organism.field_names())),
        },
        None => out.push_str(&format_no_string_field(&entry.organism.field_names())),
    }
    out
}

/// Render the full stdout body: `# organisms: N`, blank line, one blank-line
/// separated block per organism in rank order (upstream `print` shapes).
pub fn render_snapshot(
    entries: &[RankedOrganism],
    field: Option<&str>,
    top: Option<usize>,
) -> String {
    let mut out = format!("# organisms: {}\n\n", entries.len());
    let order = rank_order(entries);
    let shown = apply_top_len(order.len(), top);
    for (rank, &idx) in order.iter().take(shown).enumerate() {
        out.push_str(&render_organism(rank, &entries[idx], field));
        out.push('\n');
    }
    out
}
