//! Parity tests for `tools/binary_extensions.py` @ a6d60ed.
//!
//! Oracle: `tests/tools/test_binary_document_write_guard.py` (extension
//! helpers + write/patch guard) read as source; behavior pinned here without
//! touching the FS. Pins the `_has_extension_in` shape (case-insensitive
//! final-suffix, pure string), both extension sets, the PDF carve-out, and
//! the SQLite sidecar rules. The `has_` → `is_` rename is a pre-existing
//! port divergence (kept); both spellings are tested via the canonical
//! `is_` names.

use hermes_tools::binary_extensions::{
    is_binary_extension, is_opaque_document_extension, is_pdf_path, is_sqlite_sidecar,
};

/// Case-insensitive final-suffix matching; no-dot → false.
#[test]
fn binary_matching_shape() {
    assert!(is_binary_extension("photo.PNG"));
    assert!(is_binary_extension("archive.tar.gz"));
    assert!(!is_binary_extension("notes.txt"));
    assert!(!is_binary_extension("noextension"));
    assert!(!is_binary_extension(".pdf"));
}

/// Flash/misc tail absent from the first port: .fla/.lockb/.dat/.data.
#[test]
fn binary_flash_misc_tail() {
    for ext in [".fla", ".lockb", ".dat", ".data", ".swf"] {
        assert!(is_binary_extension(&format!("file{ext}")), "{ext}");
    }
    assert!(is_binary_extension("movie.FLA"));
}

/// Opaque container documents (live set @ a6d60ed, incl. macro/slideshow
/// variants absent from BINARY_EXTENSIONS).
#[test]
fn opaque_document_set() {
    for ext in [
        ".docm", ".xlsm", ".xlsb", ".pps", ".pot", ".pptm", ".ppsx", ".ppsm", ".rtf", ".epub",
    ] {
        assert!(is_opaque_document_extension(&format!("file{ext}")), "{ext}");
    }
    // Shared members live in both sets.
    assert!(is_opaque_document_extension("a.docx"));
    assert!(is_binary_extension("a.docx"));
    // PDF is in neither set (text-authorable; guarded separately).
    assert!(!is_opaque_document_extension("a.pdf"));
    assert!(!is_binary_extension("a.pdf"));
}

/// PDF carve-out predicate.
#[test]
fn pdf_path_predicate() {
    assert!(is_pdf_path("Doc.PDF"));
    assert!(!is_pdf_path("doc.pdfx"));
    assert!(!is_pdf_path("pdf"));
}

/// SQLite journal sidecars are never legitimate text targets, even with no
/// sidecar on disk. Only .db/.sqlite/.sqlite3 take a marker.
#[test]
fn sqlite_sidecar_predicate() {
    assert!(is_sqlite_sidecar("state.db-wal"));
    assert!(is_sqlite_sidecar("state.db-shm"));
    assert!(is_sqlite_sidecar("state.db-journal"));
    assert!(is_sqlite_sidecar("state.sqlite-wal"));
    assert!(is_sqlite_sidecar("state.sqlite3-shm"));
    assert!(is_sqlite_sidecar("STATE.DB-WAL"));
    assert!(!is_sqlite_sidecar("state.db"));
    assert!(!is_sqlite_sidecar("report.docx-wal"));
    assert!(!is_sqlite_sidecar("notes.txt"));
    assert!(!is_sqlite_sidecar("noextension"));
}

/// A sidecar counts as its database's extension for the binary guard; a
/// non-SQLite `-wal` path stays unrecognised in both sets.
#[test]
fn sqlite_sidecar_counts_as_database() {
    assert!(is_binary_extension("state.db-wal"));
    assert!(is_binary_extension("state.sqlite-wal"));
    assert!(is_binary_extension("state.sqlite3-shm"));
    assert!(is_binary_extension("state.db-journal"));
    assert!(is_binary_extension("STATE.SQLITE3-WAL"));
    assert!(!is_binary_extension("report.docx-wal"));
    assert!(!is_opaque_document_extension("report.docx-wal"));
    assert!(!is_sqlite_sidecar("report.docx-wal"));
    // Upstream invariant: every sidecar base is itself binary.
    for ext in [".db", ".sqlite", ".sqlite3"] {
        assert!(is_binary_extension(&format!("file{ext}")), "{ext}");
    }
}
