//! Parity tests for `scripts/termux/retag_wheel.py` @ a6d60ed (287 LOC).
//! Upstream oracle: `tests/scripts/test_termux_retag_wheel.py` (5 tests) plus
//! the `tests/termux_fixtures.py` wheel builder / RECORD verifier, ported
//! entry-for-entry. No executable check is run by the agent: `cargo test`
//! is deferred to CI.

use hermes_tools::termux_retag_wheel::{
    is_android_tag, parse_wheel_filename, record_hash, retag_wheel, self_check,
    DEFAULT_PLATFORM_TAG,
};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const ANDROID_TAG: &str = "android_24_arm64_v8a";

fn csv_field(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r')
    {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn csv_row(fields: &[&str]) -> String {
    fields
        .iter()
        .map(|f| csv_field(f))
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

/// Upstream `tests/termux_fixtures.record_hash`: independent recomputation
/// (sha256 + base64url-no-pad), not the module under test.
fn fixture_record_hash(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(data);
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    format!("sha256={}", URL_SAFE_NO_PAD.encode(digest))
}

/// Upstream `tests/termux_fixtures.write_wheel`.
fn write_wheel(
    directory: &Path,
    distribution: &str,
    version: &str,
    platform_tag: &str,
    metadata_version: Option<&str>,
    include_so: bool,
) -> PathBuf {
    let info = format!("{distribution}-{version}.dist-info");
    let mut members: Vec<(String, Vec<u8>)> = vec![
        (
            format!("{distribution}/__init__.py"),
            b"".to_vec(),
        ),
        (
            format!("{info}/METADATA"),
            format!(
                "Metadata-Version: 2.1\nName: {distribution}\nVersion: {}\n",
                metadata_version.unwrap_or(version)
            )
            .into_bytes(),
        ),
        (
            format!("{info}/WHEEL"),
            format!("Wheel-Version: 1.0\nRoot-Is-Purelib: false\nTag: py3-none-{platform_tag}\n")
                .into_bytes(),
        ),
    ];
    if include_so {
        members.push((format!("{distribution}/_native.so"), b"\x7fELFfake".to_vec()));
    }
    let mut rows: Vec<String> = members
        .iter()
        .map(|(n, d)| csv_row(&[n, &fixture_record_hash(d), &d.len().to_string()]))
        .collect();
    rows.push(csv_row(&[&format!("{info}/RECORD"), "", ""]));
    let record_text = rows.join("\n") + "\n";
    members.push((format!("{info}/RECORD"), record_text.into_bytes()));

    let path = directory.join(format!("{distribution}-{version}-py3-none-{platform_tag}.whl"));
    let file = File::create(&path).expect("create fixture wheel");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in &members {
        zf.start_file(name, opts).expect("start fixture entry");
        zf.write_all(data).expect("write fixture entry");
    }
    zf.finish().expect("finish fixture wheel");
    path
}

/// Upstream `tests/termux_fixtures.verify_record`.
fn verify_record(path: &Path) {
    let file = File::open(path).expect("open wheel for verify");
    let mut zf = zip::ZipArchive::new(file).expect("open zip for verify");
    let mut names: Vec<String> = Vec::new();
    for i in 0..zf.len() {
        let entry = zf.by_index(i).expect("index entry");
        if entry.is_dir() {
            continue;
        }
        names.push(entry.name().to_string());
    }
    let records: Vec<String> = names
        .iter()
        .filter(|n| n.ends_with(".dist-info/RECORD"))
        .cloned()
        .collect();
    assert_eq!(records.len(), 1, "exactly one RECORD expected: {names:?}");
    let record = &records[0];
    let mut buf = Vec::new();
    zf.by_name(record)
        .expect("read RECORD")
        .read_to_end(&mut buf)
        .expect("read RECORD bytes");
    let text = String::from_utf8(buf).expect("RECORD utf-8");
    let rows: Vec<Vec<String>> = text.lines().map(parse_csv_line).collect();
    assert_eq!(
        rows.len(),
        names.len(),
        "RECORD row count must equal member count"
    );
    let row_names: std::collections::HashSet<&str> =
        rows.iter().map(|r| r[0].as_str()).collect();
    let name_set: std::collections::HashSet<&str> =
        names.iter().map(|s| s.as_str()).collect();
    assert_eq!(row_names, name_set, "RECORD names must match members");
    for row in &rows {
        assert_eq!(row.len(), 3, "RECORD row shape: {row:?}");
        let mut data = Vec::new();
        zf.by_name(&row[0])
            .expect("read member")
            .read_to_end(&mut data)
            .expect("read member bytes");
        if row[0] == *record {
            assert_eq!((row[1].as_str(), row[2].as_str()), ("", ""), "RECORD self-row");
        } else {
            assert_eq!(row[1], fixture_record_hash(&data), "hash for {}", row[0]);
            assert_eq!(row[2], data.len().to_string(), "size for {}", row[0]);
        }
    }
}

fn tmpdir(name: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("retag_{name}_"))
        .tempdir()
        .expect("tempdir")
}

// --- Upstream test 1 -------------------------------------------------------

#[test]
fn filename_and_wheel_tags_rewritten_consistently() {
    let tmp = tmpdir("consistent");
    let wheel = write_wheel(tmp.path(), "fakedep", "1.2.3", "linux_aarch64", None, true);
    let new_path = retag_wheel(&wheel, ANDROID_TAG).expect("retag");
    assert_eq!(
        new_path.file_name().unwrap().to_str().unwrap(),
        format!("fakedep-1.2.3-py3-none-{ANDROID_TAG}.whl")
    );
    verify_record(&new_path);
    assert!(!wheel.exists(), "the original wheel must be replaced");

    let file = File::open(&new_path).expect("open retagged");
    let mut zf = zip::ZipArchive::new(file).expect("open retagged zip");
    let mut buf = Vec::new();
    zf.by_name("fakedep-1.2.3.dist-info/WHEEL")
        .expect("WHEEL present")
        .read_to_end(&mut buf)
        .expect("read WHEEL");
    let wheel_txt = String::from_utf8(buf).expect("WHEEL utf-8");
    let tag_lines: Vec<String> = wheel_txt
        .lines()
        .filter(|l| l.starts_with("Tag:"))
        .map(str::to_string)
        .collect();
    assert_eq!(tag_lines, [format!("Tag: py3-none-{ANDROID_TAG}")]);
}

// --- Upstream test 2 -------------------------------------------------------

#[test]
fn native_extension_presence_required() {
    let tmp = tmpdir("pure");
    let pure = write_wheel(tmp.path(), "puredist", "0.1.0", "linux_aarch64", None, false);
    let err = retag_wheel(&pure, ANDROID_TAG).expect_err("pure wheel must be refused");
    assert!(
        err.message().contains("native"),
        "expected native-extension refusal, got: {}",
        err.message()
    );
}

// --- Upstream test 3 -------------------------------------------------------

#[test]
fn refuses_version_mismatch_between_filename_and_metadata() {
    let tmp = tmpdir("lying");
    let lying = write_wheel(
        tmp.path(),
        "fakedep",
        "1.2.3",
        "linux_aarch64",
        Some("9.9.9"),
        true,
    );
    let err = retag_wheel(&lying, ANDROID_TAG).expect_err("version lie must be refused");
    assert!(
        err.message().contains("9.9.9") && err.message().contains("1.2.3"),
        "expected version-mismatch refusal, got: {}",
        err.message()
    );
}

// --- Upstream test 4 -------------------------------------------------------

#[test]
fn refuses_invalid_target_platform_tag() {
    let tmp = tmpdir("badtag");
    let wheel = write_wheel(tmp.path(), "fakedep", "1.2.3", "linux_aarch64", None, true);
    retag_wheel(&wheel, "not_a_platform").expect_err("bad platform tag must be refused");
}

// --- Upstream test 5 -------------------------------------------------------

#[test]
fn self_check_passes() {
    self_check().expect("built-in round-trip self-check");
    assert_eq!(DEFAULT_PLATFORM_TAG, "android_24_arm64_v8a");
}

// --- Unit locks on the shared helpers --------------------------------------

#[test]
fn android_tag_shapes() {
    assert!(is_android_tag("android_24_arm64_v8a"));
    assert!(is_android_tag("android_21_arm64_v8a"));
    assert!(!is_android_tag("linux_aarch64"));
    assert!(!is_android_tag("android_arm64_v8a"));
    assert!(!is_android_tag("android__arm64_v8a"));
    assert!(!is_android_tag("not_a_platform"));
    assert!(!is_android_tag(""));
}

#[test]
fn wheel_filename_shapes() {
    let parts = parse_wheel_filename("fakedep-1.2.3-py3-none-linux_aarch64.whl").expect("parse");
    assert_eq!(parts.distribution, "fakedep");
    assert_eq!(parts.version, "1.2.3");
    assert_eq!(parts.python_tag, "py3");
    assert_eq!(parts.abi_tag, "none");
    assert_eq!(parts.platform_tag, "linux_aarch64");
    parse_wheel_filename("fakedep-1.2.3-py3-none.whl").expect_err("4 fields");
    parse_wheel_filename("fakedep-1.2.3.tar.gz").expect_err("not a wheel");
    parse_wheel_filename("-1.2.3-py3-none-linux_aarch64.whl").expect_err("empty dist");
}

#[test]
fn record_hash_shape_matches_pep376() {
    let h = record_hash(b"hello");
    assert!(h.starts_with("sha256="), "got {h:?}");
    let digest_part = &h["sha256=".len()..];
    assert!(!digest_part.contains('='), "unpadded base64url: {h:?}");
    assert!(
        !digest_part.contains('+') && !digest_part.contains('/'),
        "url-safe: {h:?}"
    );
    assert_ne!(record_hash(b"a"), record_hash(b"b"));
}

#[test]
fn already_android_tagged_wheel_refused() {
    let tmp = tmpdir("already");
    let wheel = write_wheel(tmp.path(), "fakedep", "1.2.3", ANDROID_TAG, None, true);
    let err = retag_wheel(&wheel, ANDROID_TAG).expect_err("already android");
    assert!(
        err.message().contains("already an android-tagged wheel"),
        "got: {}",
        err.message()
    );
}

#[test]
fn name_mismatch_between_filename_and_metadata_refused() {
    let tmp = tmpdir("namemismatch");
    let dir = tmp.path();
    // Filename says "othername" while METADATA says "fakedep".
    let info = "othername-1.2.3.dist-info";
    let mut members: Vec<(String, Vec<u8>)> = vec![
        ("othername/__init__.py".to_string(), b"".to_vec()),
        (
            format!("{info}/METADATA"),
            b"Metadata-Version: 2.1\nName: fakedep\nVersion: 1.2.3\n".to_vec(),
        ),
        (
            format!("{info}/WHEEL"),
            b"Wheel-Version: 1.0\nTag: py3-none-linux_aarch64\n".to_vec(),
        ),
        ("othername/_native.so".to_string(), b"\x7fELFfake".to_vec()),
    ];
    let mut rows: Vec<String> = members
        .iter()
        .map(|(n, d)| csv_row(&[n, &fixture_record_hash(d), &d.len().to_string()]))
        .collect();
    rows.push(csv_row(&[&format!("{info}/RECORD"), "", ""]));
    members.push((format!("{info}/RECORD"), (rows.join("\n") + "\n").into_bytes()));
    let path = dir.join("othername-1.2.3-py3-none-linux_aarch64.whl");
    let file = File::create(&path).expect("create");
    let mut zf = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in &members {
        zf.start_file(name, opts).expect("start");
        zf.write_all(data).expect("write");
    }
    zf.finish().expect("finish");
    let err = retag_wheel(&path, ANDROID_TAG).expect_err("name mismatch");
    assert!(err.message().contains("does not match"), "got: {}", err.message());
}
