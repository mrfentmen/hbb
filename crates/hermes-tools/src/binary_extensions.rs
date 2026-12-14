//! Binary file extensions to skip for text-based operations.
//!
//! PARITY: tools/binary_extensions.py @ a6d60ed (whole module).
//!
//! Name divergence (pre-existing, kept): upstream `has_binary_extension` /
//! `has_opaque_document_extension` read as `is_*` here; the `_has_extension_in`
//! helper shape is preserved as [`has_extension_in`]. PDF is in neither set
//! (raw PDF syntax is text-authorable); the write guard handles overwrites
//! via [`is_pdf_path`]. SQLite journal sidecars (`x.db-wal`, `x.sqlite3-shm`,
//! `x.db-journal`) count as their database's extension via
//! [`is_sqlite_sidecar`]; only `.db`/`.sqlite`/`.sqlite3` take a marker so
//! `x.docx-wal` stays unrecognised.

use once_cell::sync::Lazy;
use std::collections::HashSet;

pub static BINARY_EXTENSIONS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    HashSet::from([
        // Images
        ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".webp", ".tiff", ".tif",
        // Videos
        ".mp4", ".mov", ".avi", ".mkv", ".webm", ".wmv", ".flv", ".m4v", ".mpeg", ".mpg",
        // Audio
        ".mp3", ".wav", ".ogg", ".flac", ".aac", ".m4a", ".wma", ".aiff", ".opus",
        // Archives
        ".zip", ".tar", ".gz", ".bz2", ".7z", ".rar", ".xz", ".z", ".tgz", ".iso",
        // Executables/binaries
        ".exe", ".dll", ".so", ".dylib", ".bin", ".o", ".a", ".obj", ".lib", ".app", ".msi", ".deb",
        ".rpm", // Documents (exclude .pdf)
        ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".odt", ".ods", ".odp",
        // Fonts
        ".ttf", ".otf", ".woff", ".woff2", ".eot", // Bytecode / VM artifacts
        ".pyc", ".pyo", ".class", ".jar", ".war", ".ear", ".node", ".wasm", ".rlib",
        // Database files
        ".sqlite", ".sqlite3", ".db", ".mdb", ".idx", // Design / 3D
        ".psd", ".ai", ".eps", ".sketch", ".fig", ".xd", ".blend", ".3ds", ".max",
        // Flash / misc
        ".swf", ".fla", ".lockb", ".dat", ".data",
    ])
});

// PARITY: `_SQLITE_SIDECAR_MARKERS` / `_SQLITE_EXTENSIONS` — journal sidecars
// hang their marker off the database's own extension, so the final suffix is
// e.g. ".db-wal". Only SQLite suffixes take a marker.
static SQLITE_SIDECAR_MARKERS: &[&str] = &["-wal", "-shm", "-journal"];

static SQLITE_EXTENSIONS: Lazy<HashSet<&'static str>> =
    Lazy::new(|| HashSet::from([".db", ".sqlite", ".sqlite3"]));

// PARITY: `_lower_suffix` — lower-cased final `.suffix` ("" when no dot).
fn lower_suffix(path: &str) -> String {
    match path.rfind('.') {
        Some(i) => path[i..].to_lowercase(),
        None => String::new(),
    }
}

// PARITY: `_strip_sidecar_marker` — database suffix a lower-cased sidecar
// suffix hangs off (".db-wal" -> ".db"), or None when not a SQLite sidecar.
fn strip_sidecar_marker(suffix: &str) -> Option<&str> {
    for &marker in SQLITE_SIDECAR_MARKERS {
        if suffix.ends_with(marker) {
            let base = &suffix[..suffix.len() - marker.len()];
            if SQLITE_EXTENSIONS.contains(base) {
                return Some(base);
            }
        }
    }
    None
}

// PARITY: `_has_extension_in` — case-insensitive check on the final
// `.suffix`; pure string, no I/O. A SQLite sidecar counts as its database's
// extension (only SQLite suffixes are stripped, so `x.docx-wal` stays
// unrecognised).
pub fn has_extension_in(path: &str, extensions: &HashSet<&str>) -> bool {
    let suffix = lower_suffix(path);
    let effective = strip_sidecar_marker(&suffix).unwrap_or(suffix.as_str());
    extensions.contains(effective)
}

/// True for `x.db-wal` / `x.sqlite3-shm` / `x.db-journal` paths.
/// Pure string, no I/O — a sidecar path is never a legitimate text target
/// even when no sidecar exists on disk (a checkpointed db has none).
pub fn is_sqlite_sidecar(path: &str) -> bool {
    let suffix = lower_suffix(path);
    strip_sidecar_marker(&suffix).is_some()
}

/// True when *path*'s lowercase extension is in the binary set.
pub fn is_binary_extension(path: &str) -> bool {
    has_extension_in(path, &BINARY_EXTENSIONS)
}

// PARITY: `OPAQUE_DOCUMENT_EXTENSIONS` — container documents (OOXML/ODF/
// EPUB zips, OLE, RTF) a plain-text write can NEVER produce validly:
// read_file auto-extracts them, so writing text back destroys the document.
pub static OPAQUE_DOCUMENT_EXTENSIONS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    HashSet::from([
        ".doc", ".docx", ".docm", ".xls", ".xlsx", ".xlsm", ".xlsb", ".ppt", ".pps", ".pot",
        ".pptx", ".pptm", ".ppsx", ".ppsm", ".odt", ".ods", ".odp", ".rtf", ".epub",
    ])
});

/// True when *path* is an opaque container document (write-guard input).
pub fn is_opaque_document_extension(path: &str) -> bool {
    has_extension_in(path, &OPAQUE_DOCUMENT_EXTENSIONS)
}

/// True for `.pdf` paths (case-insensitive). PDF is text-authorable — only
/// overwrites are dangerous, handled by the write guard.
pub fn is_pdf_path(path: &str) -> bool {
    path.to_lowercase().ends_with(".pdf")
}
