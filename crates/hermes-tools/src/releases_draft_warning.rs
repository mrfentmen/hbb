//! Fenced draft-body warning and its strip, shared by the entrypoint and publish.
//!
//! PARITY: `scripts/releases/draft_warning.py` @ a6d60ed (59 LOC, ported 1:1).
//! Chosen Rust module name: `releases_draft_warning` (no existing
//! `releases_*` module in `crates/hermes-tools/src/`; mirrors the upstream
//! `scripts.releases.draft_warning` dotted path).
//!
//! Immutable releases take no edits after publication, so the draft carries a
//! caution against publishing it by hand at both ends of the body and the
//! publication pass strips both fenced blocks while the release is still a
//! draft. Upstream keeps these helpers in one module so the entrypoint and
//! the publish step import them without a cycle; this module is that import.

use std::fmt;

/// Opening fence line of the draft warning block.
///
/// PARITY: `WARNING_OPEN`.
pub const WARNING_OPEN: &str = "<!-- hermes-release:draft-warning -->";

/// Closing fence line of the draft warning block.
///
/// PARITY: `WARNING_CLOSE`.
pub const WARNING_CLOSE: &str = "<!-- /hermes-release:draft-warning -->";

/// Typed failure for an unbalanced fence pair.
///
/// PARITY: upstream raises `ValueError("draft warning fences are unbalanced")`.
/// Rust uses a result; the message text is mirrored exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftWarningError(String);

impl DraftWarningError {
    fn unbalanced() -> Self {
        Self("draft warning fences are unbalanced".to_string())
    }

    /// The upstream `ValueError` message text.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DraftWarningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DraftWarningError {}

fn warning_text(version: &str, attempt_ref: &str) -> String {
    format!(
        "> [!CAUTION]\n\
         > ## **DO NOT PUBLISH THIS RELEASE FROM GITHUB.**\n\
         > **This is attempt `{attempt_ref}`. Publishing it here skips the `v{version}` receipt tag, the update feeds, the Docker aliases, and the Store check. Releases are immutable, so a release published here cannot be fixed.**\n\
         >\n\
         > **Run this instead:**\n\
         > ```\n\
         > python scripts/release.py publish --version {version}\n\
         > ```\n\
         > **To drop this attempt:** `python scripts/release.py abandon --version {version}`"
    )
}

/// The draft body: fenced warning block, generated notes, fenced warning block.
///
/// PARITY: `draft_body(*, version, attempt_ref, notes)`.
pub fn draft_body(version: &str, attempt_ref: &str, notes: &str) -> String {
    let warning = warning_text(version, attempt_ref);
    let block = format!("{}\n{}\n{}", WARNING_OPEN, warning, WARNING_CLOSE);
    format!("{}\n{}\n{}", block, notes, block)
}

/// Remove each fenced warning block, fence lines included.
///
/// The fences must pair up in order; anything else means the draft body was
/// edited underneath the tool, and publish refuses rather than publishing a
/// mangled body.
///
/// PARITY: `strip_draft_warning(body)`; unbalanced input returns
/// [`DraftWarningError`] instead of raising `ValueError`.
pub fn strip_draft_warning(body: &str) -> Result<String, DraftWarningError> {
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in body.lines() {
        let stripped = line.trim();
        if inside {
            if stripped == WARNING_OPEN {
                return Err(DraftWarningError::unbalanced());
            }
            if stripped == WARNING_CLOSE {
                inside = false;
            }
            continue;
        }
        if stripped == WARNING_OPEN {
            inside = true;
            continue;
        }
        if stripped == WARNING_CLOSE {
            return Err(DraftWarningError::unbalanced());
        }
        kept.push(line);
    }
    let text = kept.join("\n");
    if inside || text.contains(WARNING_OPEN) || text.contains(WARNING_CLOSE) {
        return Err(DraftWarningError::unbalanced());
    }
    Ok(text)
}
