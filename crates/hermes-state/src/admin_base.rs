//! The file one admin handle is bound to, and the holders its
//! operations run on.
//!
//! PARITY: `persistence/sqlite/admin/_base.py` @ a6d60ed (whole module)
//! and the `store.py` composition.
//!
//! `AdminFile` is one `state.db` path, opened for reading only unless
//! `read_only` is false. Operations that run on the store's own
//! connection take the registry's single writer for the file and
//! release it on return, so they share the write lock with every
//! other writer in the process; a read-only handle reads through an
//! owned `mode=ro` holder instead, which never creates, migrates or
//! repairs the file.
//!
//! The registry acquires/releases and the `StoreHolder` open/close
//! belong to the sqlite store lane; they enter as the injected
//! [`AdminHolders`] seam. The writable check and the writer/reader
//! choice are this module's. `SQLiteStoreAdmin` (upstream `store.py`)
//! composes the doctor/maintenance/backup admins, each of which opens
//! that same seam through `AdminFile`; those three mixins are ported
//! as separate rows by their own owners and are not reimplemented here.

use std::path::{Path, PathBuf};

/// The store-holder doors an admin handle calls through.
pub trait AdminHolders {
    /// The holder reached through the registry: the registry's single
    /// writer for *path*, released by [`AdminHolders::release_or_close`]
    /// (`_registry.acquire`).
    fn acquire_writer(&self, path: &Path) -> usize;
    /// Release the registry writer for *path* (`release_or_close`).
    fn release_or_close(&self, path: &Path, holder: usize);
    /// An owned `mode=ro` holder for *path*, closed by [`AdminHolders::close`]
    /// (`StoreHolder(path, read_only=True)`).
    fn open_read_only(&self, path: &Path) -> usize;
    /// Close an owned read-only holder.
    fn close(&self, holder: usize);
}

/// `PermanentStoreError` equivalent: the operation needs a writable
/// admin for the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminRequiresWritable {
    pub operation: String,
    pub db_path: PathBuf,
}

impl std::fmt::Display for AdminRequiresWritable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} needs a writable store admin for {}",
            self.operation,
            self.db_path.display()
        )
    }
}

impl std::error::Error for AdminRequiresWritable {}

/// One `state.db` path, opened for reading only unless `read_only` is
/// false.
///
/// PARITY: `AdminFile`.
pub struct AdminFile {
    pub db_path: PathBuf,
    pub read_only: bool,
}

impl AdminFile {
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        AdminFile {
            db_path: db_path.into(),
            read_only: true,
        }
    }

    pub fn with_read_only(db_path: impl Into<PathBuf>, read_only: bool) -> Self {
        AdminFile {
            db_path: db_path.into(),
            read_only,
        }
    }

    /// Refuse read-only handles: upstream raises
    /// `PermanentStoreError(f"{operation} needs a writable store admin
    /// for {self.db_path}")`.
    pub fn require_writable(&self, operation: &str) -> Result<(), AdminRequiresWritable> {
        if self.read_only {
            return Err(AdminRequiresWritable {
                operation: operation.to_string(),
                db_path: self.db_path.clone(),
            });
        }
        Ok(())
    }

    /// The registry's writer for the file.
    ///
    /// PARITY: `_writer` — the writable check first, then acquire,
    /// release on exit. Store failures raised inside upstream's
    /// `translated()` wrapper surface as the registry's own errors;
    /// that translation belongs to the holder seam.
    pub fn writer(&self, holders: &dyn AdminHolders, operation: &str) -> Result<usize, AdminRequiresWritable> {
        self.require_writable(operation)?;
        Ok(holders.acquire_writer(&self.db_path))
    }

    /// Release a holder from [`AdminFile::writer`].
    pub fn release_writer(&self, holders: &dyn AdminHolders, holder: usize) {
        holders.release_or_close(&self.db_path, holder);
    }

    /// The writer on a writable handle, else an owned `mode=ro` holder
    /// closed on exit.
    ///
    /// PARITY: `_reader` — a non-read-only handle takes `_writer("read")`;
    /// a read-only handle opens its own read-only holder.
    ///
    /// Returns the holder and whether the caller owns it as a registry
    /// writer (release via [`AdminFile::release_writer`]) or as an
    /// owned read-only holder (close via `holders.close`).
    pub fn reader(&self, holders: &dyn AdminHolders) -> (usize, bool) {
        if !self.read_only {
            (holders.acquire_writer(&self.db_path), true)
        } else {
            (holders.open_read_only(&self.db_path), false)
        }
    }
}

/// Every `StoreAdmin` operation on the one file the handle was opened
/// for (upstream `store.py`).
///
/// PARITY: `SQLiteStoreAdmin(DoctorAdmin, MaintenanceAdmin,
/// BackupAdmin)` — all three mixins subclass `AdminFile` and share this
/// binding. The marker records the composition here; the mixins'
/// operations are separate rows.
pub struct SqliteStoreAdmin {
    pub file: AdminFile,
}

impl SqliteStoreAdmin {
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        SqliteStoreAdmin {
            file: AdminFile::new(db_path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct FakeHolders {
        next: Cell<usize>,
        released: RefCell<Vec<usize>>,
        closed: RefCell<Vec<usize>>,
    }

    impl FakeHolders {
        fn new() -> Self {
            FakeHolders {
                next: Cell::new(1),
                released: RefCell::new(Vec::new()),
                closed: RefCell::new(Vec::new()),
            }
        }
        fn fresh(&self) -> usize {
            let holder = self.next.get();
            self.next.set(holder + 1);
            holder
        }
    }

    impl AdminHolders for FakeHolders {
        fn acquire_writer(&self, _path: &Path) -> usize {
            self.fresh()
        }
        fn release_or_close(&self, _path: &Path, holder: usize) {
            self.released.borrow_mut().push(holder);
        }
        fn open_read_only(&self, _path: &Path) -> usize {
            self.fresh()
        }
        fn close(&self, holder: usize) {
            self.closed.borrow_mut().push(holder);
        }
    }

    #[test]
    fn new_handle_is_read_only_by_default() {
        let file = AdminFile::new("state.db");
        assert!(file.read_only);
        assert_eq!(file.db_path, PathBuf::from("state.db"));
    }

    #[test]
    fn require_writable_refuses_read_only_with_operation_and_path() {
        let file = AdminFile::new("/tmp/state.db");
        let err = file.require_writable("VACUUM").unwrap_err();
        assert_eq!(
            err.to_string(),
            "VACUUM needs a writable store admin for /tmp/state.db"
        );
        assert_eq!(err.operation, "VACUUM");
        let writable = AdminFile::with_read_only("/tmp/state.db", false);
        assert!(writable.require_writable("VACUUM").is_ok());
    }

    #[test]
    fn writer_acquires_only_on_writable_handle() {
        let holders = FakeHolders::new();
        let ro = AdminFile::new("state.db");
        assert!(ro.writer(&holders, "repair").is_err());
        let rw = AdminFile::with_read_only("state.db", false);
        let holder = rw.writer(&holders, "repair").unwrap();
        rw.release_writer(&holders, holder);
        assert_eq!(*holders.released.borrow(), vec![holder]);
        assert!(holders.closed.borrow().is_empty());
    }

    #[test]
    fn reader_uses_writer_when_writable_and_owned_holder_when_read_only() {
        let holders = FakeHolders::new();
        let ro = AdminFile::new("state.db");
        let (holder, is_registry) = ro.reader(&holders);
        assert!(!is_registry);
        holders.close(holder);
        assert_eq!(*holders.closed.borrow(), vec![holder]);

        let rw = AdminFile::with_read_only("state.db", false);
        let (holder, is_registry) = rw.reader(&holders);
        assert!(is_registry);
        rw.release_writer(&holders, holder);
        assert_eq!(*holders.released.borrow(), vec![holder]);
    }
}
