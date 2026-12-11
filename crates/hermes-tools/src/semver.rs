//! Compare stable and canary versions accepted by release feeds.
//!
//! Canary identity uses SemVer build metadata (``X.Y.Z+canary.<stamp>``) and
//! compares equal to its stable. Channel records, not SemVer precedence, decide
//! which canary is newer.
//!
//! PARITY: `scripts/releases/semver.py` @ a6d60ed (whole module).
//! Module name: leaf `semver` — no existing `semver` module in this crate and
//! no `semver` crate dependency, so no collision.
//!
//! Upstream takes `object` and returns `False` for non-strings; Rust callers
//! pass `&str`, so there is no non-string case to represent.
//! `compare` returns [`std::cmp::Ordering`] instead of `-1/0/1` and reports
//! bad input as [`SemverError`] instead of raising `ValueError`; the message
//! keeps the upstream `invalid release version(s): 'a', 'b'` shape.

use once_cell::sync::Lazy;
use regex::Regex;
use std::cmp::Ordering;

/// Single authority for the stable shape: `v<major>.<minor>.<patch>`, no
/// suffix. Major is capped at three digits so historical CalVer tags
/// (`v2026.7.20`) can never pass as SemVer. Mirrors
/// `hermes_cli.update_channel.STABLE_TAG_RE`; every stable selector imports
/// that rather than re-typing the rule, and so does this module.
static STABLE_TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\Av(?:0|[1-9][0-9]{0,2})\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\z")
        .expect("stable tag re")
});

/// Loose canary gate: digits-and-dots core, `+canary.` build metadata, full
/// UTC stamp. The core is re-checked against [`STABLE_TAG_RE`], which is what
/// actually rejects leading zeros and CalVer majors.
static CANARY_VERSION_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\A[0-9.]+\+canary\.20[0-9]{6}T[0-9]{6}Z\z").expect("canary version re")
});

/// Typed failure for [`compare`]: at least one side is not a release version.
/// Carries both inputs (plain version strings, never secrets) so the error is
/// safe to log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SemverError {
    /// Upstream `ValueError(f"invalid release version(s): {a!r}, {b!r}")`.
    #[error("invalid release version(s): '{a}', '{b}'")]
    InvalidVersions { a: String, b: String },
}

/// True for the canonical build-metadata canary identity.
pub fn is_canary_version(version: &str) -> bool {
    if !CANARY_VERSION_RE.is_match(version) {
        return false;
    }
    let core = version.split('+').next().unwrap_or(version);
    STABLE_TAG_RE.is_match(&format!("v{core}"))
}

/// True for a final stable version.
pub fn is_stable_version(version: &str) -> bool {
    STABLE_TAG_RE.is_match(&format!("v{version}"))
}

/// True for a stable version or canonical canary identity.
pub fn is_valid_version(version: &str) -> bool {
    is_stable_version(version) || is_canary_version(version)
}

/// True for a stable version or canonical canary identity.
pub fn is_release_version(version: &str) -> bool {
    is_valid_version(version)
}

/// Numeric core of a validated release version: the part before `+`, split on
/// `.`. Inputs are validated before this runs, so every part is all digits.
fn core_parts(version: &str) -> impl Iterator<Item = &str> + '_ {
    version.split('+').next().unwrap_or(version).split('.')
}

/// Compare digit strings by numeric value without parsing (minor/patch have
/// no digit cap, so `u64` could overflow). Leading zeros are impossible here
/// — the stable grammar rejects them — but the trim keeps the comparison
/// exact even so.
fn cmp_numeric(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Compare release versions while ignoring build metadata.
pub fn compare(a: &str, b: &str) -> Result<Ordering, SemverError> {
    if !is_release_version(a) || !is_release_version(b) {
        return Err(SemverError::InvalidVersions {
            a: a.to_string(),
            b: b.to_string(),
        });
    }
    let mut ka = core_parts(a);
    let mut kb = core_parts(b);
    loop {
        match (ka.next(), kb.next()) {
            (Some(x), Some(y)) => {
                let ord = cmp_numeric(x, y);
                if ord != Ordering::Equal {
                    return Ok(ord);
                }
            }
            // Cores are always three parts when valid; the arms below only
            // mirror Python list comparison if that ever changes.
            (Some(_), None) => return Ok(Ordering::Greater),
            (None, Some(_)) => return Ok(Ordering::Less),
            (None, None) => return Ok(Ordering::Equal),
        }
    }
}
