//! PEP 738 wheel retagger for the Termux/Android wheelhouse.
//!
//! PARITY: `scripts/termux/retag_wheel.py` @ `a6d60ed` (287 LOC, whole module).
//!
//! Rewrites a built (e.g. linux_aarch64 / manylinux) wheel so it installs on
//! Android/bionic under Termux: the wheel filename platform field, every
//! `Tag:` line inside `<dist>.dist-info/WHEEL`, and a regenerated `RECORD`.
//! Everything is verified before anything is rewritten: filename
//! package/version must match `METADATA`, the wheel must contain at least one
//! native extension (`.so`), every `WHEEL` tag must agree with the filename
//! platform, and the target must be a PEP 738 `android_<api>_arm64_v8a` tag.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python `!r` quoting renders single quotes (`'foo'`); this port formats
//!   those sites with explicit single quotes too, so `match="..."` style
//!   assertions on the message body behave the same. `Vec` debug uses Rust
//!   `{:?}` (double quotes) for the RECORD-list site, which no oracle
//!   matches on.
//! - `re.sub(r"[-._]+", "-", n).lower()` is ASCII-lowercased here; package
//!   names are ASCII by spec, so the PEP 503 comparison is identical.
//! - `ANDROID_TAG_RE` (`^android_(\d+)_arm64_v8a$`, Python `\d` = Unicode
//!   digits) is checked as ASCII digits here; real platform tags are ASCII.
//! - `os.path.abspath` resolves symlinks via the OS; here the path is made
//!   absolute lexically (cwd join, no symlink resolution), same as the
//!   sibling `desktop_toolchain` port. Comparisons stay within one
//!   implementation, so replace/unlink identity is unaffected.
//! - `zipfile` CRC mismatches surface as `RetagError` carrying the zip
//!   message (upstream `BadZipFile`); `OSError` sites likewise become
//!   `RetagError`. Callers match on the message body either way.
//! - `record_hash` base64url-no-pad is hand-rolled (no new dependency); the
//!   bytes are identical to `base64.urlsafe_b64encode(...).rstrip(b"=")`.
//! - `csv.writer` QUOTE_MINIMAL is reimplemented for the three RECORD field
//!   shapes (name, `sha256=...`, size); quoting applies on `,`, `"`, CR, LF
//!   with `""` escapes, byte-identical to the stdlib writer.
//! - `tempfile.mkstemp` + `os.replace` becomes a `tempfile` handle in the
//!   destination directory plus `persist` (atomic replace on POSIX); the
//!   original is unlinked only when the retagged path differs, as upstream.
//! - The `__main__`/argparse entry (`--platform-tag`, `--self-check`,
//!   batch loop printing each new path) belongs to the Python caller, not
//!   this crate; [`retag_wheel`] is the batch unit and [`self_check`] is the
//!   builder smoke gate. [`DEFAULT_PLATFORM_TAG`] carries the CLI default.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Upstream `RECORD_SUFFIX` (line 31): RECORD member suffix.
pub const RECORD_SUFFIX: &str = "dist-info/RECORD";
/// Upstream `WHEEL_SUFFIX` (line 32): WHEEL member suffix.
pub const WHEEL_SUFFIX: &str = "dist-info/WHEEL";
/// Upstream `--platform-tag` default (line 213).
pub const DEFAULT_PLATFORM_TAG: &str = "android_24_arm64_v8a";
/// Upstream `ANDROID_TAG_RE` pattern text (line 29).
pub const ANDROID_TAG_PATTERN: &str = r"^android_(\d+)_arm64_v8a$";

/// Upstream `RetagError` (line 35): raised when a wheel cannot be retagged.
#[derive(Debug)]
pub struct RetagError(pub String);

impl RetagError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
    /// Python `str(exc)` body.
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RetagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for RetagError {}

/// Upstream `ANDROID_TAG_RE.match` (line 29).
pub fn is_android_tag(tag: &str) -> bool {
    let Some(rest) = tag.strip_prefix("android_") else {
        return false;
    };
    let Some(num) = rest.strip_suffix("_arm64_v8a") else {
        return false;
    };
    !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit())
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64url_nopad(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n =
            ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
        out.push(B64URL[((n >> 6) & 63) as usize] as char);
        out.push(B64URL[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(B64URL[((n >> 18) & 63) as usize] as char);
        out.push(B64URL[((n >> 12) & 63) as usize] as char);
        out.push(B64URL[((n >> 6) & 63) as usize] as char);
    }
    out
}

/// Upstream `record_hash` (lines 38-40).
pub fn record_hash(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    format!("sha256={}", base64url_nopad(&digest))
}

/// Upstream `parse_wheel_filename` result (lines 43-55).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WheelParts {
    pub distribution: String,
    pub version: String,
    pub python_tag: String,
    pub abi_tag: String,
    pub platform_tag: String,
}

/// Upstream `parse_wheel_filename` (lines 43-55).
pub fn parse_wheel_filename(filename: &str) -> Result<WheelParts, RetagError> {
    let Some(stem) = filename.strip_suffix(".whl") else {
        return Err(RetagError::new(format!(
            "not a wheel filename: '{filename}'"
        )));
    };
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() != 5 {
        return Err(RetagError::new(format!(
            "unexpected wheel filename shape (want 5 dash fields): '{filename}'"
        )));
    }
    let (distribution, version, python_tag, abi_tag, platform_tag) =
        (parts[0], parts[1], parts[2], parts[3], parts[4]);
    if distribution.is_empty() || version.is_empty() {
        return Err(RetagError::new(format!(
            "empty distribution/version in '{filename}'"
        )));
    }
    Ok(WheelParts {
        distribution: distribution.to_string(),
        version: version.to_string(),
        python_tag: python_tag.to_string(),
        abi_tag: abi_tag.to_string(),
        platform_tag: platform_tag.to_string(),
    })
}

/// Upstream `_norm` inside `_validate` (lines 75-76): PEP 503 comparison.
fn normalize_distribution(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c == '-' || c == '.' || c == '_' {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

type ZipReader = zip::ZipArchive<File>;

fn zip_names(archive: &ZipReader) -> Vec<String> {
    archive.file_names().map(str::to_string).collect()
}

fn read_member(archive: &mut ZipReader, name: &str) -> Result<Vec<u8>, RetagError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|e| RetagError::new(e.to_string()))?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|e| RetagError::new(e.to_string()))?;
    Ok(bytes)
}

/// Upstream `_read_metadata` (lines 58-73).
fn read_metadata(archive: &mut ZipReader) -> Result<(String, String), RetagError> {
    let names = zip_names(archive);
    let records: Vec<&String> = names.iter().filter(|n| n.ends_with(RECORD_SUFFIX)).collect();
    if records.len() != 1 {
        return Err(RetagError::new(format!(
            "expected exactly one dist-info/RECORD, found {records:?}"
        )));
    }
    let record = records[0];
    let metadata_name = format!(
        "{}METADATA",
        record.strip_suffix("RECORD").unwrap_or(record)
    );
    let bytes = match archive.by_name(&metadata_name) {
        Ok(mut entry) => {
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|e| RetagError::new(e.to_string()))?;
            buf
        }
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(RetagError::new(format!("missing {metadata_name}")));
        }
        Err(e) => return Err(RetagError::new(e.to_string())),
    };
    let text = String::from_utf8(bytes).map_err(|e| RetagError::new(e.to_string()))?;
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    for line in text.splitlines() {
        if name.is_none() {
            if let Some(rest) = line.strip_prefix("Name:") {
                name = Some(rest.trim().to_string());
            }
        }
        if version.is_none() {
            if let Some(rest) = line.strip_prefix("Version:") {
                version = Some(rest.trim().to_string());
            }
        }
        if name.is_some() && version.is_some() {
            break;
        }
    }
    match (name, version) {
        (Some(n), Some(v)) if !n.is_empty() && !v.is_empty() => Ok((n, v)),
        _ => Err(RetagError::new(format!(
            "incomplete METADATA in {metadata_name}"
        ))),
    }
}

/// Upstream `_validate` (lines 76-114): returns the dist-info prefix.
fn validate(
    archive: &mut ZipReader,
    filename: &str,
    new_platform: &str,
) -> Result<String, RetagError> {
    let parts = parse_wheel_filename(filename)?;

    if is_android_tag(&parts.platform_tag) {
        return Err(RetagError::new(format!(
            "{filename} is already an android-tagged wheel"
        )));
    }

    let (name, meta_version) = read_metadata(archive)?;
    if normalize_distribution(&name) != normalize_distribution(&parts.distribution) {
        return Err(RetagError::new(format!(
            "wheel filename package '{}' does not match METADATA Name '{}'",
            parts.distribution, name
        )));
    }
    if meta_version != parts.version {
        return Err(RetagError::new(format!(
            "wheel filename version '{}' does not match METADATA Version '{}'",
            parts.version, meta_version
        )));
    }

    // No archive-wide testzip(): every member read below already verifies
    // the member CRC and raises on mismatch, so the full-archive decompress
    // would be pure duplicated work.

    if !zip_names(archive).iter().any(|n| n.ends_with(".so")) {
        return Err(RetagError::new(format!(
            "{filename} contains no native extension (.so); refusing to stamp a platform tag onto a pure wheel"
        )));
    }

    let dist_info_prefix = format!("{}-{}.dist-info/", parts.distribution, parts.version);
    let wheel_member = format!("{dist_info_prefix}WHEEL");
    if !zip_names(archive).iter().any(|n| n == &wheel_member) {
        return Err(RetagError::new(format!("missing {wheel_member}")));
    }
    let wheel_bytes = read_member(archive, &wheel_member)?;
    let wheel_text =
        String::from_utf8(wheel_bytes).map_err(|e| RetagError::new(e.to_string()))?;
    let tags: Vec<String> = wheel_text
        .splitlines()
        .filter_map(|l| l.strip_prefix("Tag:"))
        .map(|t| t.trim().to_string())
        .collect();
    if tags.is_empty() {
        return Err(RetagError::new(format!("no Tag: lines in {wheel_member}")));
    }
    for tag in &tags {
        let fields: Vec<&str> = tag.split('-').collect();
        if fields.len() != 3 || fields[2] != parts.platform_tag {
            return Err(RetagError::new(format!(
                "WHEEL tag '{tag}' inconsistent with filename platform '{}'",
                parts.platform_tag
            )));
        }
    }

    if !is_android_tag(new_platform) {
        return Err(RetagError::new(format!(
            "target platform tag '{new_platform}' is not a PEP 738 android_<abi>_arm64_v8a style tag"
        )));
    }
    Ok(dist_info_prefix)
}

fn abspath(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}

fn csv_field(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r')
    {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn csv_row(fields: &[&str]) -> String {
    fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",")
}

/// Upstream `retag_wheel` (lines 117-174): retag; returns the new wheel path.
pub fn retag_wheel(wheel_path: &Path, new_platform: &str) -> Result<PathBuf, RetagError> {
    let wheel_abs = abspath(wheel_path);
    let wheel_name = wheel_abs
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| RetagError::new(format!("not a wheel filename: '{}'", wheel_abs.display())))?
        .to_string();
    let parts = parse_wheel_filename(&wheel_name)?;
    let new_wheel_name = format!(
        "{}-{}-{}-{}-{}.whl",
        parts.distribution, parts.version, parts.python_tag, parts.abi_tag, new_platform
    );

    let file = File::open(&wheel_abs).map_err(|e| RetagError::new(e.to_string()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| RetagError::new(e.to_string()))?;
    let dist_info_prefix = validate(&mut archive, &wheel_name, new_platform)?;

    let wheel_member = format!("{dist_info_prefix}WHEEL");
    let record_member = format!("{dist_info_prefix}RECORD");
    let old_wheel_bytes = read_member(&mut archive, &wheel_member)?;
    let old_wheel_text =
        String::from_utf8(old_wheel_bytes).map_err(|e| RetagError::new(e.to_string()))?;

    let mut new_wheel_lines = Vec::new();
    for line in old_wheel_text.splitlines() {
        if let Some(rest) = line.strip_prefix("Tag:") {
            let tag = rest.trim();
            let fields: Vec<&str> = tag.split('-').collect();
            if fields.len() == 3 {
                new_wheel_lines.push(format!("Tag: {}-{}-{}", fields[0], fields[1], new_platform));
            } else {
                new_wheel_lines.push(line.to_string());
            }
        } else {
            new_wheel_lines.push(line.to_string());
        }
    }
    let new_wheel_text = new_wheel_lines.join("\n") + "\n";

    let mut members: Vec<(String, Vec<u8>)> = Vec::new();
    let count = archive.len();
    for i in 0..count {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| RetagError::new(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| RetagError::new(e.to_string()))?;
        members.push((name, buf));
    }

    let mut new_members: Vec<(String, Vec<u8>)> = Vec::new();
    let mut record_rows: Vec<String> = Vec::new();
    for (name, data) in members {
        if name == wheel_member {
            let bytes = new_wheel_text.as_bytes().to_vec();
            record_rows.push(csv_row(&[&name, &record_hash(&bytes), &bytes.len().to_string()]));
            new_members.push((name, bytes));
        } else if name == record_member {
            continue; // regenerated below
        } else {
            record_rows.push(csv_row(&[&name, &record_hash(&data), &data.len().to_string()]));
            new_members.push((name, data));
        }
    }
    record_rows.push(csv_row(&[&record_member, "", ""]));
    let record_text = record_rows.join("\n") + "\n";
    new_members.push((record_member, record_text.into_bytes()));

    let out_dir = wheel_abs
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut tmp = tempfile::Builder::new()
        .prefix(".retag-")
        .suffix(".whl")
        .tempfile_in(&out_dir)
        .map_err(|e| RetagError::new(e.to_string()))?;
    {
        let mut writer = zip::ZipWriter::new(tmp.as_file_mut());
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &new_members {
            writer
                .start_file(name, opts)
                .map_err(|e| RetagError::new(e.to_string()))?;
            writer
                .write_all(data)
                .map_err(|e| RetagError::new(e.to_string()))?;
        }
        writer
            .finish()
            .map_err(|e| RetagError::new(e.to_string()))?;
    }
    let new_wheel_path = out_dir.join(&new_wheel_name);
    tmp.persist(&new_wheel_path)
        .map_err(|e| RetagError::new(e.to_string()))?;

    if new_wheel_path != wheel_abs {
        std::fs::remove_file(&wheel_abs).map_err(|e| RetagError::new(e.to_string()))?;
    }
    Ok(new_wheel_path)
}

/// Upstream `self_check` (lines 177-202): built-in round-trip smoke gate.
pub fn self_check() -> Result<(), RetagError> {
    let tmp = tempfile::tempdir().map_err(|e| RetagError::new(e.to_string()))?;
    let good = tmp
        .path()
        .join("demo_pkg-1.0-cp312-cp312-linux_aarch64.whl");
    {
        let file = File::create(&good).map_err(|e| RetagError::new(e.to_string()))?;
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let metadata = "Metadata-Version: 2.1\nName: demo_pkg\nVersion: 1.0\n";
        let wheel = "Wheel-Version: 1.0\nTag: cp312-cp312-linux_aarch64\n";
        for (name, data) in [
            ("demo_pkg/__init__.py", b"x = 1\n".as_slice()),
            ("demo_pkg/_native.so", b"\x7fELFfake".as_slice()),
            ("demo_pkg-1.0.dist-info/METADATA", metadata.as_bytes()),
            ("demo_pkg-1.0.dist-info/WHEEL", wheel.as_bytes()),
            ("demo_pkg-1.0.dist-info/RECORD", b""),
        ] {
            writer
                .start_file(name, opts)
                .map_err(|e| RetagError::new(e.to_string()))?;
            writer
                .write_all(data)
                .map_err(|e| RetagError::new(e.to_string()))?;
        }
        writer
            .finish()
            .map_err(|e| RetagError::new(e.to_string()))?;
    }
    retag_wheel(&good, "android_24_arm64_v8a")?;
    let retagged = tmp
        .path()
        .join("demo_pkg-1.0-cp312-cp312-android_24_arm64_v8a.whl");
    if !retagged.exists() {
        return Err(RetagError::new("self_check: retagged wheel missing"));
    }
    let file = File::open(&retagged).map_err(|e| RetagError::new(e.to_string()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| RetagError::new(e.to_string()))?;
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| RetagError::new(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        names.push(entry.name().to_string());
    }
    let wheel_txt = {
        let bytes = read_member(&mut archive, "demo_pkg-1.0.dist-info/WHEEL")?;
        String::from_utf8(bytes).map_err(|e| RetagError::new(e.to_string()))?
    };
    let record_txt = {
        let bytes = read_member(&mut archive, "demo_pkg-1.0.dist-info/RECORD")?;
        String::from_utf8(bytes).map_err(|e| RetagError::new(e.to_string()))?
    };
    if !wheel_txt.contains("Tag: cp312-cp312-android_24_arm64_v8a") {
        return Err(RetagError::new(
            "self_check: retagged WHEEL missing android tag",
        ));
    }
    if !names.iter().any(|n| n.ends_with("_native.so")) {
        return Err(RetagError::new("self_check: retagged wheel missing .so"));
    }
    if !record_txt.contains("demo_pkg-1.0.dist-info/RECORD,,") {
        return Err(RetagError::new("self_check: RECORD missing empty self-row"));
    }
    Ok(())
}
