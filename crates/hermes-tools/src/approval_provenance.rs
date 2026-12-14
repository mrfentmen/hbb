//! Approval provenance, ported from `approval/provenance.py` @ a6d60ed.
//!
//! When a flagged command runs without a prompt, a prior user decision
//! (a `command_allowlist` entry, an 'always' approval, or an earlier
//! approval in this session) already covered every finding. The guard
//! still approves silently; these helpers attach that provenance to the
//! guard result and turn it into the terminal tool's `approval` note, so
//! the run reads as explained instead of a bypass. Provenance never
//! decides anything: callers build it only after the approval check
//! passed.
//!
//! NAME: upstream leaf is `approval/provenance.py` (`provenance`). It
//! lives here as `approval_provenance` because bare `provenance` would
//! be ambiguous next to `skill_provenance` (skill write-origin, a
//! different domain) and future `approval/*` ports.
//!
//! DIVERGENCES (shape only, behavior is 1:1):
//! - Upstream returns plain dicts (`{"approved": True, "message": None,
//!   "pre_approved": [...]}`); here those are [`ApprovedResult`] and
//!   [`PreApprovedEntry`] with the same fields and values.
//! - Upstream `scope_of` is `scopes.__getitem__` (raises `KeyError` on a
//!   missing key); here the caller supplies the scope string per finding
//!   and an unknown scope string is a typed [`ProvenanceError`].
//! - Upstream `_SCOPE_PHRASES[scope]` raises `KeyError` on an unknown
//!   scope; [`preapproval_note`] and [`scope_phrase`] return
//!   [`ProvenanceError::UnknownScope`] instead (fail closed, no panic).

use std::fmt;

/// Scope label for one pre-approved finding.
pub const SCOPE_ALLOWLIST: &str = "allowlist";
/// Scope label for an 'always' approval the user saved earlier.
pub const SCOPE_PERMANENT: &str = "permanent";
/// Scope label for an approval the user gave earlier in this session.
pub const SCOPE_SESSION: &str = "session";

/// One entry of a guard result's `pre_approved` list.
///
/// PARITY: `{"description": ..., "scope": ..., ["rule": ...]}` dicts in
/// `preapproved_result` / `allowlisted_result`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreApprovedEntry {
    /// Human-readable finding text, e.g. `"world/other-writable permissions"`.
    pub description: String,
    /// `"allowlist"`, `"permanent"`, or `"session"`.
    pub scope: String,
    /// The `command_allowlist` entry; present only when `scope` is `"allowlist"`.
    pub rule: Option<String>,
}

impl PreApprovedEntry {
    fn new(description: &str, scope: &str, rule: Option<&str>) -> Self {
        Self {
            description: description.to_string(),
            scope: scope.to_string(),
            rule: rule.map(str::to_string),
        }
    }
}

/// Approved guard result carrying provenance.
///
/// PARITY: `{"approved": True, "message": None, "pre_approved": [...]}`.
/// `approved` is always `true` and `message` is always `None`; the
/// fields exist so the shape matches the bare `_approved()` result plus
/// provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedResult {
    pub approved: bool,
    pub message: Option<String>,
    pub pre_approved: Vec<PreApprovedEntry>,
}

/// Typed failure for an unknown provenance scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProvenanceError {
    /// Upstream `KeyError` from `_SCOPE_PHRASES[scope]`.
    UnknownScope(String),
}

impl fmt::Display for ProvenanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownScope(scope) => write!(f, "unknown provenance scope: {scope}"),
        }
    }
}

impl std::error::Error for ProvenanceError {}

/// Approved guard result for `findings` (`(pattern_key, description)`
/// pairs) that are all already approved; `scope_of` labels each key
/// `'permanent'` or `'session'`.
///
/// PARITY: `preapproved_result` (upstream lines 11-18). The caller must
/// have accepted every key already (gate reads each scope once before
/// the check so decision and label cannot disagree); this function only
/// attaches the labels.
pub fn preapproved_result(
    findings: &[(&str, &str)],
    scope_of: impl Fn(&str) -> String,
) -> ApprovedResult {
    ApprovedResult {
        approved: true,
        message: None,
        pre_approved: findings
            .iter()
            .map(|(key, text)| PreApprovedEntry::new(text, &scope_of(key), None))
            .collect(),
    }
}

/// Approved guard result for a flagged command waved through by a
/// `command_allowlist` entry.
///
/// PARITY: `allowlisted_result` (upstream lines 21-27). `description`
/// is the `"; "`-joined finding text the caller computed.
pub fn allowlisted_result(rule: &str, description: &str) -> ApprovedResult {
    ApprovedResult {
        approved: true,
        message: None,
        pre_approved: vec![PreApprovedEntry::new(
            description,
            SCOPE_ALLOWLIST,
            Some(rule),
        )],
    }
}

/// Render one scope's reason phrase.
///
/// PARITY: `_SCOPE_PHRASES[scope].format(rule=...)`.
pub fn scope_phrase(scope: &str, rule: &str) -> Result<String, ProvenanceError> {
    match scope {
        SCOPE_ALLOWLIST => Ok(format!(
            "the command_allowlist entry `{rule}` in config.yaml"
        )),
        SCOPE_PERMANENT => Ok("an 'always' approval the user saved earlier".to_string()),
        SCOPE_SESSION => Ok("an approval the user gave earlier in this session".to_string()),
        other => Err(ProvenanceError::UnknownScope(other.to_string())),
    }
}

/// One-sentence `approval` note for a guard result's `pre_approved` entries.
///
/// PARITY: `preapproval_note` (upstream lines 39-49): `flagged` joins
/// every description with `"; "`; with more than one entry each reason
/// is prefixed with its description; duplicate reasons collapse keeping
/// first-seen order.
pub fn preapproval_note(entries: &[PreApprovedEntry]) -> Result<String, ProvenanceError> {
    let flagged = entries
        .iter()
        .map(|entry| entry.description.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    let mut reasons: Vec<String> = Vec::new();
    for entry in entries {
        let rule = entry.rule.as_deref().unwrap_or("");
        let mut phrase = scope_phrase(&entry.scope, rule)?;
        if entries.len() > 1 {
            phrase = format!("{}: {phrase}", entry.description);
        }
        if !reasons.contains(&phrase) {
            reasons.push(phrase);
        }
    }
    Ok(format!(
        "Command was flagged ({flagged}) and auto-approved by {}.",
        reasons.join("; ")
    ))
}
