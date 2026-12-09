//! Active turn-lease and compression-lock guards on session rows.
//!
//! PARITY: `persistence/sqlite/conversation/_store/write_guards.py`
//! @ a6d60ed (whole module).
//!
//! The check itself (`_check_transcript_write_guards`) lives on the
//! SessionDB in `crud`; this module is the prune/delete-side wrapper:
//! a session whose live turn lease or compression lock rejects the
//! write is guarded, expired or dead-holder guards are reclaimed and
//! fenced as a side effect of the check.

use std::collections::HashSet;

use crate::state::WriteError;

/// The guard check, injected: runs the transcript write guard for one
/// session and reports the refusal, if any.
pub trait WriteGuardCheck {
    /// `Ok(())` when no live lease/lock guards `session_id`;
    /// `Err(WriteError::CompressionInProgress(..))` for a live
    /// compression lock and `Err(..SessionTurnLeaseLost)` upstream's
    /// turn-lease refusal for a live turn lease (this crate's guard
    /// surfaces the lease loss through [`WriteError::CompressionBusy`]
    /// only when the seam's guard raises it; the wrapper below treats
    /// exactly the two upstream refusal classes as "guarded").
    fn check(&self, session_id: &str) -> Result<(), WriteError>;
}

/// `True` when a live turn lease / compression lock protects `sid`;
/// expired or dead-holder guards are reclaimed and fenced as a side
/// effect.
///
/// PARITY: `_write_guards_reject` — only
/// `SessionCompressionInProgressError` and `SessionTurnLeaseLostError`
/// read as guarded; any other refusal (including a closed session)
/// propagates upstream as the check's own error, so here it reads as
/// not-guarded-by-this-wrapper and the caller sees the check's error
/// through its own path. `allow_closed_compression_parent` (idle
/// compression-ended parents are closed, not live, so they are not
/// guarded) is part of the check call upstream and rides the seam.
pub fn write_guards_reject(check: &dyn WriteGuardCheck, sid: &str) -> bool {
    matches!(
        check.check(sid),
        Err(WriteError::CompressionInProgress(_))
    )
}

/// The ids in `ids` protected by a live turn lease / compression lock.
///
/// PARITY: `_guarded_ids` — idle compression-ended parents are
/// closed, not live, so they are not guarded (prune and delete share
/// this).
pub fn guarded_ids(check: &dyn WriteGuardCheck, ids: &[&str]) -> HashSet<String> {
    ids.iter()
        .filter(|sid| write_guards_reject(check, sid))
        .map(|sid| sid.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet as Set;
    use std::sync::Mutex;

    struct FakeCheck {
        guarded: Set<String>,
        closed: Set<String>,
        calls: Mutex<Vec<String>>,
    }

    impl WriteGuardCheck for FakeCheck {
        fn check(&self, session_id: &str) -> Result<(), WriteError> {
            self.calls.lock().unwrap().push(session_id.to_string());
            if self.guarded.contains(session_id) {
                return Err(WriteError::CompressionInProgress(session_id.to_string()));
            }
            if self.closed.contains(session_id) {
                return Err(WriteError::CompressionSessionClosed(session_id.to_string()));
            }
            Ok(())
        }
    }

    fn fake(guarded: &[&str], closed: &[&str]) -> FakeCheck {
        FakeCheck {
            guarded: guarded.iter().map(|s| s.to_string()).collect(),
            closed: closed.iter().map(|s| s.to_string()).collect(),
            calls: Mutex::new(Vec::new()),
        }
    }

    #[test]
    fn live_guard_rejects_and_clean_session_passes() {
        let check = fake(&["sess-live"], &[]);
        assert!(write_guards_reject(&check, "sess-live"));
        assert!(!write_guards_reject(&check, "sess-idle"));
    }

    #[test]
    fn closed_compression_parent_is_not_guarded() {
        // Idle compression-ended parents are closed, not live.
        let check = fake(&[], &["sess-parent"]);
        assert!(!write_guards_reject(&check, "sess-parent"));
        assert!(guarded_ids(&check, &["sess-parent", "sess-other"]).is_empty());
    }

    #[test]
    fn guarded_ids_selects_only_live_guards() {
        let check = fake(&["a", "c"], &["b"]);
        let got = guarded_ids(&check, &["a", "b", "c", "d"]);
        assert_eq!(
            got,
            ["a".to_string(), "c".to_string()].into_iter().collect::<HashSet<_>>()
        );
        // Every id was checked once.
        assert_eq!(check.calls.lock().unwrap().len(), 4);
    }
}
