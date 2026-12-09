//! Compatibility surface for outside plugins that still import
//! `hermes_state_registry`; removed in v0.27.0.
//!
//! PARITY: `hermes_state_registry.py` @ a6d60ed (whole module).
//! `acquire` opens a `hermes_state.SessionDB` on the storage interface
//! and `release` closes it; nothing is shared between callers. The
//! first `acquire` in a process emits the `hermes_state` stand-in's one
//! deprecation warning, unless another stand-in name has already
//! emitted it. A process that loaded an older release's `hermes_state`
//! before an update (a long-running server importing this module
//! lazily) gets that release's `SessionDB`, without the warning.
//!
//! The `SessionDB` open/close and the shared first-warning flag belong
//! to the state lane's stand-in module; they enter as the injected
//! [`RegistryStore`] seam. The acquire/release decision and the warning
//! text are this module's.

/// The release this surface is removed in.
///
/// PARITY: `_hermes_state._REMOVAL_RELEASE`, interpolated into the
/// deprecation warning.
pub const REMOVAL_RELEASE: &str = "0.27.0";

/// The migration guide named in the deprecation warning.
///
/// PARITY: `_hermes_state._MIGRATION_GUIDE`, interpolated into the
/// warning text.
pub const MIGRATION_GUIDE: &str = "see the hermes_state migration guide";

/// The one-time deprecation warning `acquire` emits on first use.
///
/// PARITY: the `warnings.warn(..., DeprecationWarning, stacklevel=2)`
/// message in `acquire`.
pub fn deprecation_warning() -> String {
    format!(
        "hermes_state_registry.acquire is deprecated and is removed in {REMOVAL_RELEASE}; \
         use persistence_assembly.open_persistence(profile_scope()) instead ({MIGRATION_GUIDE})."
    )
}

/// The stand-in store doors `acquire`/`release` call through.
pub trait RegistryStore {
    /// The shared `_first_warning()` flag: `Some(true)` the first time
    /// any stand-in name asks (emit the warning), `Some(false)` after;
    /// `None` when this process predates the stand-in (an older
    /// release's `hermes_state` is loaded — no warning, its own class).
    fn first_warning(&self) -> Option<bool>;
    /// Open the current stand-in's `SessionDB` (`_SessionDB(db_path)`).
    fn open_current(&self, db_path: Option<&str>) -> usize;
    /// Open the loaded older release's `SessionDB` (`SessionDB(db_path)`).
    fn open_loaded(&self, db_path: Option<&str>) -> usize;
    /// Close a lent handle; `false` for `None` upstream.
    fn close(&self, handle: Option<usize>) -> bool;
}

/// Outcome of one `acquire`: the lent handle and whether the one-time
/// deprecation warning fires for this call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcquireOutcome {
    pub handle: usize,
    pub warn_deprecated: bool,
}

/// Open a `SessionDB` on the store of *db_path* (a `state.db`), or of
/// the current profile; nothing is shared between callers.
///
/// PARITY: `acquire` — when the stand-in's `_first_warning` exists, the
/// first acquire across all stand-in names warns once and every acquire
/// opens the current stand-in's class; when it does not exist (older
/// release loaded), that release's class opens with no warning.
pub fn acquire(store: &dyn RegistryStore, db_path: Option<&str>) -> AcquireOutcome {
    match store.first_warning() {
        Some(warn) => AcquireOutcome {
            handle: store.open_current(db_path),
            warn_deprecated: warn,
        },
        None => AcquireOutcome {
            handle: store.open_loaded(db_path),
            warn_deprecated: false,
        },
    }
}

/// Close *db*: `True`, as for any `SessionDB` `acquire` lent, and
/// `False` for `None`.
///
/// PARITY: `release`.
pub fn release(store: &dyn RegistryStore, handle: Option<usize>) -> bool {
    store.close(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct FakeStore {
        first: Cell<Option<bool>>,
        next: Cell<usize>,
        closed_was_none: Cell<bool>,
    }

    impl FakeStore {
        fn new(first: Option<bool>) -> Self {
            FakeStore {
                first: Cell::new(first),
                next: Cell::new(10),
                closed_was_none: Cell::new(false),
            }
        }
        fn fresh(&self) -> usize {
            let handle = self.next.get();
            self.next.set(handle + 1);
            handle
        }
    }

    impl RegistryStore for FakeStore {
        fn first_warning(&self) -> Option<bool> {
            let first = self.first.get();
            if first == Some(true) {
                self.first.set(Some(false));
            }
            first
        }
        fn open_current(&self, _db_path: Option<&str>) -> usize {
            self.fresh()
        }
        fn open_loaded(&self, _db_path: Option<&str>) -> usize {
            self.fresh()
        }
        fn close(&self, handle: Option<usize>) -> bool {
            self.closed_was_none.set(handle.is_none());
            handle.is_some()
        }
    }

    #[test]
    fn first_acquire_warns_once_then_opens_current_silently() {
        let store = FakeStore::new(Some(true));
        let first = acquire(&store, None);
        assert!(first.warn_deprecated);
        let second = acquire(&store, Some("state.db"));
        assert!(!second.warn_deprecated);
        assert_ne!(first.handle, second.handle);
    }

    #[test]
    fn older_loaded_release_opens_without_warning() {
        let store = FakeStore::new(None);
        let outcome = acquire(&store, None);
        assert!(!outcome.warn_deprecated);
    }

    #[test]
    fn release_of_none_is_false_and_of_handle_true() {
        let store = FakeStore::new(Some(false));
        assert!(!release(&store, None));
        assert!(store.closed_was_none.get());
        let handle = acquire(&store, None).handle;
        assert!(release(&store, Some(handle)));
    }

    #[test]
    fn warning_text_names_removal_release_and_replacement() {
        let text = deprecation_warning();
        assert!(text.contains(&format!("removed in {REMOVAL_RELEASE}")));
        assert!(text.contains("persistence_assembly.open_persistence(profile_scope())"));
        assert!(text.contains(MIGRATION_GUIDE));
    }
}
