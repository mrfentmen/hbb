//! Conservative correction of escape drift before shared fuzzy matching.
//!
//! PARITY: tools/escape_drift_autocorrect.py @ a6d60ed (154 LOC, ported 1:1).
//!
//! Corrections require the corrected ``old_string`` to appear verbatim in the
//! file. That evidence cannot establish the intended escaping of newly added
//! code: deliberate double backslashes look the same as a serialization
//! artifact. Backslash correction therefore halves only ``old_string`` and
//! requires a backslash-free ``new_string``. An otherwise verified doubled
//! anchor with replacement backslashes raises an explicit error; callers must
//! reject it before fuzzy matching can apply the ambiguous text.
//!
//! Quote correction retains its separate consistency checks. Successful
//! corrections return a note for the tool result; already-exact anchors are
//! left unchanged.

use std::fmt;

/// The replacement's intentional backslashes cannot be distinguished from drift.
///
/// PARITY: `AmbiguousEscapeDriftError` (upstream subclasses `ValueError`;
/// here it is a typed error implementing `std::error::Error`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbiguousEscapeDriftError(pub String);

impl fmt::Display for AmbiguousEscapeDriftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AmbiguousEscapeDriftError {}

/// Replace every maximal run of backslashes with half its length.
fn halve_backslash_runs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = 0usize;
    for c in s.chars() {
        if c == '\\' {
            run += 1;
        } else {
            for _ in 0..run / 2 {
                out.push('\\');
            }
            run = 0;
            out.push(c);
        }
    }
    for _ in 0..run / 2 {
        out.push('\\');
    }
    out
}

/// True when every maximal backslash run in `s` has even length.
fn all_backslash_runs_even(s: &str) -> bool {
    let mut run = 0usize;
    for c in s.chars() {
        if c == '\\' {
            run += 1;
        } else {
            if run % 2 != 0 {
                return false;
            }
            run = 0;
        }
    }
    run % 2 == 0
}

/// Halve a verified doubled anchor only when the replacement has no backslashes.
///
/// Every old_string run must be even and its halved form must occur in the
/// file. Replacement backslashes are ambiguous regardless of run length, so
/// this raises [`AmbiguousEscapeDriftError`] rather than let fuzzy matching
/// apply them.
pub fn maybe_correct_backslash_doubling(
    old_string: &str,
    new_string: &str,
    content: &str,
) -> Result<(String, String), AmbiguousEscapeDriftError> {
    if !old_string.contains('\\') || content.contains(old_string) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    if !all_backslash_runs_even(old_string) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }

    let halved_old = halve_backslash_runs(old_string);
    if !content.contains(&halved_old) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }

    if new_string.contains('\\') {
        return Err(AmbiguousEscapeDriftError(
            "Escape-drift detected: halving old_string's backslashes matches the file, \
             but correcting new_string could remove intentional backslashes. \
             Re-read the file and resend old_string/new_string with their intended escaping."
                .to_string(),
        ));
    }
    Ok((halved_old, new_string.to_string()))
}

/// Un-escape a spurious backslash before a quote character: `\\'` -> `'`, `\\"` -> `"`.
fn strip_spurious_quote_escapes(s: &str) -> String {
    s.replace("\\'", "'").replace("\\\"", "\"")
}

/// Count backslashes immediately preceding `quote_at` (a byte index of a quote char).
fn preceding_backslashes(bytes: &[u8], quote_at: usize) -> usize {
    let mut n = 0;
    let mut i = quote_at;
    while i > 0 && bytes[i - 1] == b'\\' {
        n += 1;
        i -= 1;
    }
    n
}

/// True when every escaped quote in `strings` is attributable to the wire artifact.
///
/// The artifact escapes quotes mechanically, so a quote kind it touched is
/// escaped at EVERY occurrence across the whole call, by exactly one
/// backslash. A backslash the model meant (`"say \"hi\""` in new code) went
/// through the same extra escape and therefore arrives as two or more
/// backslashes before the quote, never one. So for each kind that appears as
/// `\q` anywhere: every `q` in every string must be preceded by exactly one
/// backslash. A bare `q` beside a `\q` (the kind was not drifted, so the
/// `\q` is real) or a longer run (an intended escape) cannot be told apart
/// from the artifact, so it refuses.
fn quote_escapes_all_spurious(strings: &[&str]) -> bool {
    for &quote in &['\'', '"'] {
        let suspect: Vec<u8> = vec![b'\\', quote as u8];
        let touched = strings.iter().any(|s| {
            s.as_bytes()
                .windows(2)
                .any(|w| w == suspect.as_slice())
        });
        if !touched {
            continue;
        }
        for s in strings {
            let bytes = s.as_bytes();
            for (at, &b) in bytes.iter().enumerate() {
                if b == quote as u8 && preceding_backslashes(bytes, at) != 1 {
                    return false;
                }
            }
        }
    }
    true
}

/// Return a corrected `(old_string, new_string)` if a spurious
/// backslash-before-quote wire artifact is detected AND verified against the
/// file's actual content; otherwise unchanged.
///
/// Mirrors `_detect_escape_drift`'s quote-suspect check: `\\'` or `\\"` present
/// in BOTH old_string and new_string is the signature of an apostrophe/quote
/// that picked up a spurious backslash in transit, not a literal escape the
/// model intended. The stripped old_string must appear verbatim in content,
/// which verifies old_string (and rules out a file that really contains
/// `\\'`/`\\"`). new_string's added code is not in the file, so it is only
/// stripped when [`quote_escapes_all_spurious`] holds for the whole call;
/// otherwise the call is left unchanged for the existing reject-and-ask guard.
/// Raises [`AmbiguousEscapeDriftError`] when new_string escapes a quote kind
/// that old_string does not.
pub fn maybe_correct_quote_escaping(
    old_string: &str,
    new_string: &str,
    content: &str,
) -> Result<(String, String), AmbiguousEscapeDriftError> {
    let has_quote_suspect = (old_string.contains("\\'") && new_string.contains("\\'"))
        || (old_string.contains("\\\"") && new_string.contains("\\\""));
    if !has_quote_suspect || content.contains(old_string) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    if !quote_escapes_all_spurious(&[old_string, new_string]) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }

    let stripped_old = strip_spurious_quote_escapes(old_string);
    if !content.contains(&stripped_old) {
        return Ok((old_string.to_string(), new_string.to_string()));
    }
    // Only old_string is checked against the file, so only the quote kinds it
    // escapes are proven drift. A kind escaped only in new_string may be an
    // escape the model meant.
    let unproven: Vec<char> = ['\'', '"']
        .into_iter()
        .filter(|&q| {
            let mut probe = String::from("\\");
            probe.push(q);
            new_string.contains(&probe) && !old_string.contains(&probe)
        })
        .collect();
    if !unproven.is_empty() {
        let shown = unproven
            .iter()
            .map(|q| format!("\\{q}"))
            .collect::<Vec<_>>()
            .join(" and ");
        return Err(AmbiguousEscapeDriftError(format!(
            "Escape-drift detected: removing the spurious quote escapes in old_string matches \
             the file, but new_string also contains {shown}, which old_string gives no evidence \
             for. Re-read the file and resend old_string/new_string with their intended escaping."
        )));
    }

    Ok((
        stripped_old,
        strip_spurious_quote_escapes(new_string),
    ))
}

/// Apply whichever escape-drift auto-correction (if any) is verified against
/// the file's actual content and report which one fired.
///
/// Tries quote escaping, then backslash correction of the anchor only. Raises
/// [`AmbiguousEscapeDriftError`] for a verified doubled anchor whose
/// replacement contains backslashes, or a verified quote correction whose
/// replacement escapes a quote kind the anchor does not; the caller must
/// return an error without matching.
///
/// Returns `(corrected_old, corrected_new, note)`: `note` is a human-readable
/// description of the correction that was applied, or `None` if neither
/// fired. The caller attaches `note` to the successful result (e.g.
/// `PatchResult.note`) so a corrected call stays distinguishable from one
/// whose arguments never needed correction.
pub fn maybe_correct_escape_drift(
    old_string: &str,
    new_string: &str,
    content: &str,
) -> Result<(String, String, Option<String>), AmbiguousEscapeDriftError> {
    let (corrected_old, corrected_new) =
        maybe_correct_quote_escaping(old_string, new_string, content)?;
    if corrected_old != old_string {
        return Ok((
            corrected_old,
            corrected_new,
            Some(
                "escape-drift auto-corrected: stripped a spurious backslash before a quote/apostrophe \
                 in old_string/new_string (a JSON-double-escaping wire artifact) before matching."
                    .to_string(),
            ),
        ));
    }

    let (corrected_old, corrected_new) =
        maybe_correct_backslash_doubling(old_string, new_string, content)?;
    if corrected_old != old_string {
        return Ok((
            corrected_old,
            corrected_new,
            Some(
                "escape-drift auto-corrected: halved doubled backslash runs in old_string \
                 before matching; new_string has no backslashes and was left unchanged."
                    .to_string(),
            ),
        ));
    }

    Ok((
        old_string.to_string(),
        new_string.to_string(),
        None,
    ))
}
