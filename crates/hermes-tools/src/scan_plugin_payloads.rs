//! Scan a pinned plugin tree for unscannable executable payloads (catalog rule 17).
//!
//! PARITY: scripts/scan_plugin_payloads.py @ a6d60ed (whole module, 217 LOC).
//!
//! A reviewer and the install scanner must be able to read everything shipped
//! at the pinned commit as source. This refuses:
//!
//! * compiled binaries, by magic header (ELF, Mach-O incl. universal, PE/`MZ`,
//!   WebAssembly) — never by extension, which a rename defeats;
//! * committed Python bytecode (`.pyc`/`.pyo` and sourceless caches), which the
//!   interpreter runs in place of the `.py` a reviewer read;
//! * archives (zip/jar/whl, tar, gzip/xz/bzip2/zstd) whose members are not all
//!   themselves reviewable source — a tarball of `.py`/`.md` is fine, one hiding
//!   a binary is not.
//!
//! Exit contract (parity with `main(argv)`): `0` = clean, `1` = a payload was
//! found (lines on stdout), `2` = bad usage.
//!
//! DOCUMENTED DIVERGENCES:
//! - Compressed single-stream payloads (`.gz`/`.bz2`/`.xz`) and compressed
//!   tarballs (`.tgz`/`.tar.gz`/`.tar.bz2`/...) always read as unreviewable
//!   here. Without a decompression dependency this port cannot prove they
//!   expand to plain UTF-8 text under the upstream 64 MiB cap, so it fails
//!   closed where upstream allows reviewable data. The reason strings it
//!   returns (`compressed file is not plain data ...`,
//!   `archive could not be opened for review`) are unchanged.
//! - `shipped_files` runs `git ls-files` without the upstream 120 s timeout;
//!   `std::process` offers no timeout seam and `ls-files` is fast. The
//!   fallback directory walk is identical.
//! - Zip members are name-checked only, exactly like upstream (a compiled
//!   binary renamed to `.png` rides inside a zip here, as it does there);
//!   tar members ARE magic-checked, as upstream does.
//! - PAX extended headers (`x`/`g`) are skipped; the file member that follows
//!   is still name- and magic-checked under its (possibly truncated) name.

use std::path::{Path, PathBuf};

/// Source extensions whose archives stay reviewable. Anything else inside an
/// archive (a nested archive, a binary, an unknown blob) fails the whole archive.
pub const ARCHIVE_SOURCE_SUFFIXES: &[&str] = &[
    ".py", ".pyi", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".jsx", ".json", ".jsonc", ".jsonl",
    ".md", ".txt", ".rst", ".yaml", ".yml", ".toml", ".ini", ".cfg", ".csv", ".tsv",
    ".html", ".htm", ".css", ".scss", ".svg", ".sh", ".ps1", ".bat", ".sql", ".proto",
    ".c", ".h", ".cpp", ".hpp", ".cc", ".rs", ".go", ".java", ".kt", ".rb", ".lua",
    ".patch", ".diff", ".lock", ".gitignore", ".gitattributes", ".env", ".service",
    ".xml", ".properties", ".gradle", ".cmake", ".mk", ".conf", ".d.ts", ".map",
    ".jsonld", ".ttl", ".nt", ".nq", ".n3", ".rdf", ".owl", ".trig",
];

/// Inert, non-executable asset types that may ride along inside a source bundle:
/// fonts and images carry no code the scanner needs to read. An unknown binary
/// blob is NOT inert and still fails the archive.
pub const ARCHIVE_ASSET_SUFFIXES: &[&str] = &[
    ".ttf", ".otf", ".woff", ".woff2", ".eot",
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".bmp", ".avif",
];

/// Extensionless filenames that are conventionally plain-text source/config.
pub const SOURCE_BASENAMES: &[&str] = &[
    "dockerfile", "makefile", "license", "licence", "notice", "readme", "copying",
    "authors", "contributors", "changelog", "codeowners", "procfile", ".gitignore",
    ".gitattributes", ".dockerignore", ".npmignore", ".editorconfig",
];

/// Suffixes treated as archives and opened for member review.
pub const ARCHIVE_SUFFIXES: &[&str] = &[
    ".zip", ".jar", ".whl", ".egg", ".apk", ".war",
    ".tar", ".tgz", ".gz", ".bz2", ".xz", ".zst", ".7z", ".rar",
];

/// Committed bytecode suffixes: shipped instead of readable source.
pub const BYTECODE_SUFFIXES: &[&str] = &[".pyc", ".pyo"];

/// Compressed single-data files upstream decompresses (`.gz`/`.bz2`/`.xz`).
/// Kept for the inner-suffix gate; decompression itself fails closed here.
pub const SINGLE_STREAM_SUFFIXES: &[&str] = &[".gz", ".bz2", ".xz"];

/// Only plain data may ship compressed. Code compressed out of sight would skip
/// every text gate, so it must be committed as-is.
pub const COMPRESSED_DATA_SUFFIXES: &[&str] =
    &[".txt", ".tsv", ".csv", ".json", ".jsonl", ".ndjson"];

/// Upstream cap on decompressed single-stream text (64 MiB). Subsumed here by
/// the fail-closed rule above; kept so the bound stays visible.
pub const COMPRESSED_TEXT_CAP: u64 = 64 * 1024 * 1024;

/// Name the compiled-binary format a byte header indicates, else `None`.
pub fn magic_kind(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x7fELF") {
        return Some("ELF executable/library");
    }
    const MACHO: &[&[u8]] = &[
        b"\xcf\xfa\xed\xfe",
        b"\xce\xfa\xed\xfe",
        b"\xca\xfe\xba\xbe",
        b"\xbe\xba\xfe\xca",
        b"\xfe\xed\xfa\xce",
        b"\xfe\xed\xfa\xcf",
    ];
    if MACHO.iter().any(|m| head.starts_with(m)) {
        return Some("Mach-O binary");
    }
    if head.starts_with(b"MZ") {
        return Some("PE (Windows) executable/DLL");
    }
    if head.starts_with(b"\x00asm") {
        return Some("WebAssembly module");
    }
    None
}

/// True when an archive member name is reviewable source, an inert asset, or
/// a directory entry. Mirrors `_is_source_member` (case-insensitive).
pub fn is_source_member(name: &str) -> bool {
    let low = name.to_lowercase();
    let trimmed = low.trim_end_matches('/');
    if trimmed.is_empty() {
        return true; // a directory entry
    }
    let base = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if SOURCE_BASENAMES.contains(&base) {
        return true;
    }
    let (_, suffix) = split_suffix(base);
    let suffix = suffix.to_lowercase();
    ARCHIVE_SOURCE_SUFFIXES.contains(&suffix.as_str())
        || ARCHIVE_ASSET_SUFFIXES.contains(&suffix.as_str())
}

/// Split a file name into stem and final suffix (`".gz"` for `a.tar.gz`, `""`
/// for dotfiles like `.gitignore`). Mirrors `pathlib` suffix semantics.
fn split_suffix(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        None | Some(0) => (name, ""),
        Some(i) => (&name[..i], &name[i..]),
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Lowercase final suffix of a path's file name (`".pyc"`, `".gz"`, or `""`).
fn lower_suffix(path: &Path) -> String {
    let name = file_name_of(path);
    split_suffix(&name).1.to_lowercase()
}

fn is_zip_magic(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
        || data.starts_with(b"PK\x05\x06")
        || data.starts_with(b"PK\x07\x08")
}

fn is_compressed_magic(data: &[u8]) -> bool {
    data.starts_with(b"\x1f\x8b") // gzip
        || data.starts_with(b"BZh") // bzip2
        || data.starts_with(b"\xfd7zXZ\x00") // xz
}

/// Return a reason the archive is unreviewable, or `None` if every member is source.
pub fn archive_problem(path: &Path, data: &[u8]) -> Option<String> {
    if is_zip_magic(data) {
        return zip_member_problem(data);
    }
    if is_compressed_magic(data) {
        // No decompressor available: the single-stream gate names the reason.
        return single_stream_problem(path, data);
    }
    match parse_tar(data) {
        Some(members) => tar_members_problem(&members, data),
        None => single_stream_problem(path, data),
    }
}

fn zip_member_problem(data: &[u8]) -> Option<String> {
    let archive = match zip::ZipArchive::new(std::io::Cursor::new(data)) {
        Ok(a) => a,
        Err(_) => return Some("archive could not be opened for review".to_string()),
    };
    for name in archive.file_names() {
        if !is_source_member(name) {
            return Some(format!("archive member not reviewable source: {name}"));
        }
    }
    None
}

struct TarMember {
    name: String,
    typeflag: u8,
    start: usize,
    len: usize,
}

fn header_str(field: &[u8]) -> String {
    let n = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..n]).into_owned()
}

fn parse_octal(field: &[u8]) -> Option<usize> {
    let s = std::str::from_utf8(field).ok()?;
    let s = s.trim_matches(|c| c == '\0' || c == ' ');
    if s.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(s, 8).ok()
}

/// Minimal USTAR reader (stdlib only). `None` = not a parseable tar, so the
/// caller falls through to the single-stream gate like upstream's `ReadError`.
fn parse_tar(data: &[u8]) -> Option<Vec<TarMember>> {
    if data.is_empty() {
        return None;
    }
    let mut members = Vec::new();
    let mut offset = 0usize;
    let mut longname: Option<String> = None;
    loop {
        if offset >= data.len() {
            break;
        }
        if data.len() - offset < 512 {
            return None; // truncated header
        }
        let hdr = &data[offset..offset + 512];
        if hdr.iter().all(|b| *b == 0) {
            break; // end-of-archive zero block
        }
        let stored = parse_octal(&hdr[148..156])?;
        let mut sum: u32 = 0;
        for (i, b) in hdr.iter().enumerate() {
            sum += if (148..156).contains(&i) { 32 } else { u32::from(*b) };
        }
        if sum != stored as u32 {
            return None; // not a tar header
        }
        if hdr[124] == 0x80 {
            return None; // base-256 size: unsupported, fail closed
        }
        let size = parse_octal(&hdr[124..136])?;
        let typeflag = hdr[156];
        let raw_name = header_str(&hdr[0..100]);
        let prefix = header_str(&hdr[345..500]);
        let mut name = if prefix.is_empty() {
            raw_name
        } else {
            format!("{prefix}/{raw_name}")
        };
        if let Some(long) = longname.take() {
            name = long;
        }
        let blocks = size.div_ceil(512);
        let start = offset.checked_add(512)?;
        let end = start.checked_add(blocks.checked_mul(512)?)?;
        if end > data.len() {
            return None; // truncated member
        }
        if typeflag == b'L' || typeflag == b'K' {
            let bytes = &data[start..start + size];
            longname = Some(
                String::from_utf8_lossy(bytes)
                    .trim_matches('\0')
                    .to_string(),
            );
        } else {
            members.push(TarMember {
                name,
                typeflag,
                start,
                len: size,
            });
        }
        offset = end;
    }
    Some(members)
}

fn tar_members_problem(members: &[TarMember], data: &[u8]) -> Option<String> {
    for m in members {
        if m.typeflag == b'5' {
            continue; // directory entry
        }
        if m.typeflag == b'0' || m.typeflag == 0 {
            if !is_source_member(&m.name) {
                return Some(format!(
                    "archive member not reviewable source: {}",
                    m.name
                ));
            }
            // A member named like source/asset must not actually be a compiled
            // binary (an `.exe` renamed `.png` rides in otherwise).
            let end = (m.start + m.len.min(8)).min(data.len());
            if magic_kind(&data[m.start..end]).is_some() {
                return Some(format!(
                    "archive member is a compiled binary: {}",
                    m.name
                ));
            }
        } else if m.typeflag == b'x' || m.typeflag == b'g' {
            continue; // PAX extended header: the file member follows
        } else {
            return Some(format!("archive has a non-regular member: {}", m.name));
        }
    }
    None
}

/// A compressed single data file (`words.tsv.gz`) is reviewable when it
/// decompresses to plain UTF-8 text under a data suffix. This port has no
/// decompressor, so anything needing one reads as unreviewable (fail closed).
fn single_stream_problem(path: &Path, _data: &[u8]) -> Option<String> {
    let suffix = lower_suffix(path);
    if !SINGLE_STREAM_SUFFIXES.contains(&suffix.as_str()) {
        return Some("archive could not be opened for review".to_string());
    }
    let name = file_name_of(path);
    let (inner, _) = split_suffix(&name);
    let (_, inner_suffix) = split_suffix(inner);
    if !COMPRESSED_DATA_SUFFIXES.contains(&inner_suffix.to_lowercase().as_str()) {
        return Some(format!(
            "compressed file is not plain data (commit code uncompressed): {inner}"
        ));
    }
    Some("archive could not be opened for review".to_string())
}

/// Return a rule-17 reason this single file is unreviewable, or `None`.
pub fn file_problem(path: &Path, rel: &str) -> Option<String> {
    let suffix = lower_suffix(path);
    if BYTECODE_SUFFIXES.contains(&suffix.as_str()) {
        return Some(format!(
            "{rel}: committed Python bytecode (ships instead of readable source)"
        ));
    }
    let bytes = std::fs::read(path).unwrap_or_default();
    let head_len = bytes.len().min(8);
    if let Some(kind) = magic_kind(&bytes[..head_len]) {
        return Some(format!("{rel}: compiled binary — {kind} (not reviewable source)"));
    }
    if ARCHIVE_SUFFIXES.contains(&suffix.as_str()) {
        let reason = match std::fs::read(path) {
            Ok(data) => archive_problem(path, &data),
            Err(_) => Some("archive could not be read".to_string()),
        };
        if let Some(reason) = reason {
            return Some(format!("{rel}: {reason}"));
        }
    }
    None
}

fn walk_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        let is_dir = p
            .symlink_metadata()
            .map(|m| m.file_type().is_dir())
            .unwrap_or(false);
        out.push(p.clone());
        if is_dir {
            walk_dir(&p, out);
        }
    }
}

/// Files the pinned commit ships. In a git checkout that is the tracked set: the
/// catalog gate runs `hermes plugins validate` (which imports the plugin) before
/// this scan, so untracked `__pycache__/*.pyc` it wrote must not read as
/// committed bytecode. Not a checkout, or a tree nothing tracks: the full walk.
pub fn shipped_files(plugin_dir: &Path) -> Vec<PathBuf> {
    if let Ok(out) = std::process::Command::new("git")
        .arg("-C")
        .arg(plugin_dir)
        .arg("ls-files")
        .arg("-z")
        .output()
    {
        if out.status.success() {
            let mut tracked: Vec<PathBuf> = out
                .stdout
                .split(|b: &u8| *b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| plugin_dir.join(String::from_utf8_lossy(p).into_owned()))
                .collect();
            if !tracked.is_empty() {
                tracked.sort();
                return tracked;
            }
        }
    }
    let mut all = Vec::new();
    walk_dir(plugin_dir, &mut all);
    all.sort();
    all
}

/// Scan a plugin directory, returning one finding line per unreviewable file.
pub fn scan(plugin_dir: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    for path in shipped_files(plugin_dir) {
        let is_link = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if is_link || !path.is_file() {
            continue;
        }
        let posix = format!("/{}", path.to_string_lossy().replace('\\', "/"));
        if posix.contains("/.git/") {
            continue;
        }
        let rel = path
            .strip_prefix(plugin_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"));
        if let Some(problem) = file_problem(&path, &rel) {
            findings.push(problem);
        }
    }
    findings
}

/// CLI entry (parity with upstream `main(argv)`): `0` = clean, `1` = payload
/// found (lines on stdout), `2` = bad usage.
pub fn run(argv: &[String]) -> i32 {
    if argv.len() != 2 {
        eprintln!("usage: scan_plugin_payloads.py <plugin-dir>");
        return 2;
    }
    let root = Path::new(&argv[1]);
    if !root.is_dir() {
        eprintln!("not a directory: {}", argv[1]);
        return 2;
    }
    let findings = scan(root);
    for f in &findings {
        println!("{f}");
    }
    if findings.is_empty() {
        0
    } else {
        1
    }
}
