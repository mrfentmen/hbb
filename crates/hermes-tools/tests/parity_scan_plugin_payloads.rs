//! Parity tests for `scripts/scan_plugin_payloads.py` @ a6d60ed.
//!
//! Oracle: upstream behavior at the pin (reasons, exit codes, member rules).
//! Compressed single-stream payloads that upstream would *allow* (a valid
//! `.json.gz` expanding to UTF-8 text) are not covered: this port fails closed
//! there (see module docs), so only cases where both agree are asserted.

use hermes_tools::scan_plugin_payloads::{
    archive_problem, file_problem, is_source_member, magic_kind, run, scan,
};
use std::io::Write;
use std::path::{Path, PathBuf};

fn tmpdir(name: &str) -> tempfile::TempDir {
    tempfile::Builder::new().prefix(name).tempdir().expect("tempdir")
}

fn write_bytes(dir: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&p, bytes).unwrap();
    p
}

/// Build a minimal USTAR tar: entries are (name, typeflag, data).
fn tar_bytes(members: &[(&str, u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, typeflag, data) in members {
        let mut hdr = [0u8; 512];
        let name_b = name.as_bytes();
        hdr[..name_b.len().min(100)].copy_from_slice(&name_b[..name_b.len().min(100)]);
        hdr[100..108].copy_from_slice(b"0000777\0");
        let size_field = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(size_field.as_bytes());
        hdr[156] = *typeflag;
        hdr[257..262].copy_from_slice(b"ustar");
        hdr[262..264].copy_from_slice(b"00");
        hdr[148..156].copy_from_slice(b"        ");
        let sum: u32 = hdr.iter().map(|b| u32::from(*b)).sum();
        let chk = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(chk.as_bytes());
        out.extend_from_slice(&hdr);
        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        out.extend_from_slice(&vec![0u8; pad]);
    }
    out.extend_from_slice(&[0u8; 1024]); // two zero blocks
    out
}

fn zip_bytes(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zf = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in members {
            zf.start_file(*name, opts).unwrap();
            zf.write_all(data).unwrap();
        }
        zf.finish().unwrap();
    }
    buf.into_inner()
}

/// Magic headers name the binary format; clean headers name nothing.
#[test]
fn magic_headers_detected() {
    assert_eq!(
        magic_kind(b"\x7fELF\x02\x01\x01\x00\x00"),
        Some("ELF executable/library")
    );
    assert_eq!(magic_kind(b"\xcf\xfa\xed\xfe rest"), Some("Mach-O binary"));
    assert_eq!(magic_kind(b"\xce\xfa\xed\xfe rest"), Some("Mach-O binary"));
    assert_eq!(magic_kind(b"\xca\xfe\xba\xbe rest"), Some("Mach-O binary"));
    assert_eq!(magic_kind(b"MZ\x90\x00 rest"), Some("PE (Windows) executable/DLL"));
    assert_eq!(magic_kind(b"\x00asm\x01\x00\x00\x00"), Some("WebAssembly module"));
    assert_eq!(magic_kind(b"#!/usr/bin/env python"), None);
    assert_eq!(magic_kind(b""), None);
    assert_eq!(magic_kind(b"M"), None);
}

/// Member-name gate: directories, basenames, source and asset suffixes pass.
#[test]
fn source_member_gate() {
    assert!(is_source_member("docs/"));
    assert!(is_source_member("LICENSE"));
    assert!(is_source_member("Makefile"));
    assert!(is_source_member("Dockerfile"));
    assert!(is_source_member(".gitignore"));
    assert!(is_source_member("a.py"));
    assert!(is_source_member("dir/sub/file.RB"));
    assert!(is_source_member("data.jsonld"));
    assert!(is_source_member("font.woff2"));
    assert!(is_source_member("icon.PNG"));
    assert!(!is_source_member("evil.exe"));
    assert!(!is_source_member("blob.bin"));
    assert!(!is_source_member("nested/archive.zip"));
}

/// Committed bytecode is refused with the exact upstream reason.
#[test]
fn bytecode_refused() {
    let dir = tmpdir("scanbyte");
    for name in ["mod.pyc", "sub/mod.PYO"] {
        let p = write_bytes(dir.path(), name, b"\x00\x00\x00\x00");
        let rel = name.to_lowercase();
        assert_eq!(
            file_problem(&p, &rel),
            Some(format!(
                "{rel}: committed Python bytecode (ships instead of readable source)"
            ))
        );
    }
}

/// Magic binaries are refused by header, never by extension.
#[test]
fn magic_binaries_refused() {
    let dir = tmpdir("scanmagic");
    let cases: &[(&str, &[u8], &str)] = &[
        ("a", b"\x7fELF\x02\x01\x01\x00", "ELF executable/library"),
        ("b.png", b"\xcf\xfa\xed\xfe\x00\x00\x00\x00", "Mach-O binary"),
        ("c", b"MZ\x90\x00\x03\x00\x00\x00", "PE (Windows) executable/DLL"),
        ("d.wasm", b"\x00asm\x01\x00\x00\x00", "WebAssembly module"),
    ];
    for (name, head, kind) in cases {
        let p = write_bytes(dir.path(), name, head);
        assert_eq!(
            file_problem(&p, name),
            Some(format!("{name}: compiled binary — {kind} (not reviewable source)"))
        );
    }
}

/// Plain source, dotfiles, and unknown-but-harmless suffixes pass.
#[test]
fn clean_source_passes() {
    let dir = tmpdir("scanclean");
    for name in ["ok.py", "README.md", "LICENSE", "Makefile", "notes.txt"] {
        let p = write_bytes(dir.path(), name, b"print('hello')\n");
        assert_eq!(file_problem(&p, name), None, "{name}");
    }
}

/// Zip of reviewable members is clean; bad member names fail the archive.
#[test]
fn zip_members_name_checked() {
    let good = zip_bytes(&[("a.py", b"x = 1\n"), ("docs/b.md", b"# hi\n")]);
    assert_eq!(archive_problem(Path::new("pkg-1.0.zip"), &good), None);
    let bad = zip_bytes(&[("a.py", b"x = 1\n"), ("evil.bin", b"\x00")]);
    assert_eq!(
        archive_problem(Path::new("pkg-1.0.zip"), &bad),
        Some("archive member not reviewable source: evil.bin".to_string())
    );
}

/// Zip members are name-checked only (parity quirk): no magic probe inside zips.
#[test]
fn zip_renamed_binary_name_passes() {
    let tricky = zip_bytes(&[("icon.png", b"\x7fELF\x02\x01\x01\x00")]);
    assert_eq!(archive_problem(Path::new("icons.zip"), &tricky), None);
}

/// Unparseable bytes under an archive suffix read as unreviewable.
#[test]
fn corrupt_archive_unreviewable() {
    assert_eq!(
        archive_problem(Path::new("x.zip"), b"not a zip"),
        Some("archive could not be opened for review".to_string())
    );
    assert_eq!(
        archive_problem(Path::new("x.tar"), b"not a tar at all...."),
        Some("archive could not be opened for review".to_string())
    );
    assert_eq!(
        archive_problem(Path::new("x.7z"), b"\x37\x7a\xbc\xaf\x27\x1c\x00"),
        Some("archive could not be opened for review".to_string())
    );
}

/// Tar of reviewable members is clean.
#[test]
fn tar_source_only_clean() {
    let data = tar_bytes(&[
        ("docs/", b'5', b""),
        ("a.py", b'0', b"x = 1\n"),
        ("docs/b.md", b'0', b"# hi\n"),
    ]);
    assert_eq!(archive_problem(Path::new("src.tar"), &data), None);
}

/// Tar member with an unreviewable name fails the archive.
#[test]
fn tar_bad_member_name_flagged() {
    let data = tar_bytes(&[("a.py", b'0', b"x = 1\n"), ("payload.exe", b'0', b"MZ")]);
    assert_eq!(
        archive_problem(Path::new("src.tar"), &data),
        Some("archive member not reviewable source: payload.exe".to_string())
    );
}

/// Tar member named like an asset but holding a binary fails on magic.
#[test]
fn tar_renamed_binary_flagged() {
    let data = tar_bytes(&[("icon.png", b'0', b"\x7fELF\x02\x01\x01\x00")]);
    assert_eq!(
        archive_problem(Path::new("src.tar"), &data),
        Some("archive member is a compiled binary: icon.png".to_string())
    );
}

/// Non-regular tar members (symlinks) fail the archive.
#[test]
fn tar_nonregular_member_flagged() {
    let data = tar_bytes(&[("a.py", b'0', b"x = 1\n"), ("link", b'2', b"")]);
    assert_eq!(
        archive_problem(Path::new("src.tar"), &data),
        Some("archive has a non-regular member: link".to_string())
    );
}

/// Compressed files whose inner name is not plain data are refused by name.
#[test]
fn compressed_non_data_inner_flagged() {
    assert_eq!(
        archive_problem(Path::new("evil.py.gz"), b"\x1f\x8b\x08\x00"),
        Some(
            "compressed file is not plain data (commit code uncompressed): evil.py"
                .to_string()
        )
    );
    assert_eq!(
        archive_problem(Path::new("code.tar.bz2"), b"BZh91AY&SY"),
        Some(
            "compressed file is not plain data (commit code uncompressed): code.tar"
                .to_string()
        )
    );
}

/// Unknown archive suffixes that parse as nothing read as unreviewable.
#[test]
fn unknown_suffix_unparseable_flagged() {
    assert_eq!(
        archive_problem(Path::new("a.zst"), b"\x28\xb5\x2f\xfd\x00"),
        Some("archive could not be opened for review".to_string())
    );
}

/// End to end: bytecode + binary flagged; source, `.git`, and symlinks skipped.
#[test]
fn scan_flags_only_shipped_payloads() {
    let dir = tmpdir("scane2e");
    write_bytes(dir.path(), "clean.py", b"print('hi')\n");
    write_bytes(dir.path(), "bad.pyc", b"\x00\x00\x00\x00");
    write_bytes(dir.path(), "sub/evil", b"\x7fELF\x02\x01\x01\x00");
    write_bytes(dir.path(), ".git/config", b"\x7fELF\x02\x01\x01\x00");
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("clean.py"), dir.path().join("link.py"))
        .unwrap();
    let mut findings = scan(dir.path());
    findings.sort();
    assert_eq!(findings.len(), 2);
    assert!(findings[0].contains("bad.pyc"));
    assert!(findings[0].contains("committed Python bytecode"));
    assert!(findings[1].ends_with("sub/evil: compiled binary — ELF executable/library (not reviewable source)"));
    assert!(findings.iter().all(|f| !f.contains(".git")));
}

/// Usage errors exit 2; clean exits 0; dirty exits 1.
#[test]
fn run_exit_codes() {
    assert_eq!(run(&["scan_plugin_payloads.py".to_string()]), 2);
    assert_eq!(
        run(&["scan_plugin_payloads.py".to_string(), "a".to_string(), "b".to_string()]),
        2
    );
    assert_eq!(
        run(&[
            "scan_plugin_payloads.py".to_string(),
            dir_missing_path()
        ]),
        2
    );
    let dir = tmpdir("scanrun");
    write_bytes(dir.path(), "ok.py", b"x = 1\n");
    let root = dir.path().to_string_lossy().into_owned();
    assert_eq!(run(&["scan_plugin_payloads.py".to_string(), root.clone()]), 0);
    write_bytes(dir.path(), "bad.pyc", b"\x00");
    assert_eq!(run(&["scan_plugin_payloads.py".to_string(), root]), 1);
}

fn dir_missing_path() -> String {
    let mut p = std::env::temp_dir();
    p.push("scan-missing-dir-9d3f2a1c");
    p.to_string_lossy().into_owned()
}
