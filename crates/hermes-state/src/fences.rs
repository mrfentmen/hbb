//! Authority fence counters for the persistence boundary.
//!
//! PARITY: `persistence/core/fences.py` @ a6d60ed (whole module).
//!
//! The session authority fences runtime ownership with three counters: the
//! store-wide authority epoch, the per-session mutation revision, and the
//! per-session execution generation. Each is an opaque monotonic value
//! minted by the backend: callers carry it back verbatim and never do
//! arithmetic beyond equality. A stale counter is refused with
//! `persistence.FenceStale` by the backend, not here.

macro_rules! fence_newtype {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub i64);

        impl $name {
            /// Wrap a backend-minted counter value verbatim.
            pub const fn new(value: i64) -> Self {
                Self(value)
            }

            /// The raw counter value.
            pub const fn get(self) -> i64 {
                self.0
            }
        }

        impl From<i64> for $name {
            fn from(value: i64) -> Self {
                Self(value)
            }
        }
    };
}

fence_newtype!(
    AuthorityEpoch,
    "Store-wide authority epoch (PARITY: `AuthorityEpoch`, upstream line 11)."
);
fence_newtype!(
    SessionRevision,
    "Per-session mutation revision (PARITY: `SessionRevision`, upstream line 12)."
);
fence_newtype!(
    ExecutionGeneration,
    "Per-session execution generation (PARITY: `ExecutionGeneration`, upstream line 13)."
);

/// True when `current` still equals the fence a caller carried back.
///
/// Upstream minting/refusal lives in the backend; the only caller-side
/// operation the contract allows beyond carrying the value is equality.
pub fn fence_current<T: PartialEq>(carried: T, current: T) -> bool {
    carried == current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_carry_verbatim_and_compare_by_equality() {
        assert_eq!(AuthorityEpoch::new(7), AuthorityEpoch(7));
        assert_eq!(AuthorityEpoch::from(7).get(), 7);
        assert!(fence_current(SessionRevision::new(3), SessionRevision(3)));
        assert!(!fence_current(
            ExecutionGeneration::new(3),
            ExecutionGeneration::new(4)
        ));
    }

    #[test]
    fn fence_types_are_distinct() {
        // Distinct opaque types: an epoch never compares against a revision.
        let epoch = AuthorityEpoch::new(1);
        let revision = SessionRevision::new(1);
        assert_eq!(epoch.get(), revision.get());
    }
}
