//! Parity oracles for `scripts/termux/python_linkage.py` @ `a6d60ed`.
//!
//! Mirrors `tests/scripts/test_termux_python_linkage.py` (link pass must add
//! the `libpython` SONAME; a second pass must not edit) and the
//! `RECORD`-regeneration contract in `tests/termux_fixtures.py`. The
//! subprocess-backed [`link_extension`] path needs `readelf`/`patchelf` plus
//! a shared `libpython`, so it is pinned through the pure text helpers here;
//! execution against a real native extension is deferred to CI on Linux.

use std::fs;
use std::io::{Read, Write};

use hermes_tools::termux_python_linkage::{
    LinkageError, PythonList, foreign_libpython, has_python_symbols, is_shared_object,
    needed_entries, record_hash, record_text, repair_wheel_with, soname_from_output,
};
use tempfile::{Builder, TempDir};

fn write_wheel(dir: &std::path::Path, so_bytes: &[u8]) -> std::path::PathBuf {
    let info = "fakedep-1.2.3.dist-info";
    let mut members: Vec<(String, Vec<u8>)> = vec![
        ("fakedep/__init__.py".to_string(), b"".to_vec()),
        (
            format!("{info}/METADATA"),
            format!("Metadata-Version: 2.1\nName: fakedep\nVersion: 1.2.3\n").into_bytes(),
        ),
        (
            format!("{info}/WHEEL"),
            b"Wheel-Version: 1.0\nRoot-Is-Purelib: false\nTag: py3-none-linux_aarch64\n".to_vec(),
        ),
        ("fakedep/_native.so".to_string(), so_bytes.to_vec()),
    ];
    let mut rows: Vec<(String, String, String)> = members
        .iter()
        .map(|(name, data)| (name.clone(), record_hash(data), data.len().to_string()))
        .collect();
    rows.push((format!("{info}/RECORD"), String::new(), String::new()));
    members.push((format!("{info}/RECORD"), record_text(&rows).into_bytes()));
    let path = dir.join("fakedep-1.2.3-py3-none-linux_aarch64.whl");
    let file = fs::File::create(&path).expect("create wheel");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in &members {
        writer.start_file(name, options).expect("zip entry");
        writer.write_all(data).expect("zip write");
    }
    writer.finish().expect("zip finish");
    path
}

fn read_member(wheel: &std::path::Path, name: &str) -> Vec<u8> {
    let file = fs::File::open(wheel).expect("open wheel");
    let mut archive = zip::ZipArchive::new(file).expect("read wheel");
    let mut member = archive.by_name(name).expect("member present");
    let mut data = Vec::new();
    member.read_to_end(&mut data).expect("read member");
    data
}

fn verify_record(wheel: &std::path::Path) {
    let file = fs::File::open(wheel).expect("open wheel");
    let mut archive = zip::ZipArchive::new(file).expect("read wheel");
    let names: Vec<String> = archive.file_names().map(str::to_string).collect();
    let records: Vec<String> = names
        .iter()
        .filter(|n| n.ends_with(".dist-info/RECORD"))
        .cloned()
        .collect();
    assert_eq!(records.len(), 1, "exactly one RECORD");
    let mut text = String::new();
    archive
        .by_name(&records[0])
        .expect("record present")
        .read_to_string(&mut text)
        .expect("record text");
    let rows: Vec<Vec<String>> = text
        .lines()
        .map(|line| line.split(',').map(str::to_string).collect())
        .collect();
    assert_eq!(rows.len(), names.len(), "RECORD covers every member");
    for row in &rows {
        assert_eq!(row.len(), 3, "RECORD row has 3 fields");
        let data = read_member(wheel, &row[0]);
        if row[0] == records[0] {
            assert_eq!((row[1].as_str(), row[2].as_str()), ("", ""));
        } else {
            assert_eq!(row[1], record_hash(&data), "stale hash for {}", row[0]);
            assert_eq!(row[2], data.len().to_string(), "stale size for {}", row[0]);
        }
    }
}

#[test]
fn undefined_python_symbols_require_linking() {
    let with_py = "0000000000000000      UND PyArg_ParseTuple\n";
    let with_private = "0000000000000000 UND _PyObject_MakeTpCall\n";
    assert!(has_python_symbols(with_py));
    assert!(has_python_symbols(with_private));
    assert!(has_python_symbols(&format!("{with_py}0000000000000000 UND libc_call\n")));
}

#[test]
fn non_python_undefined_symbols_need_no_link() {
    assert!(!has_python_symbols(""));
    assert!(!has_python_symbols("0000000000000000 UND printf\n"));
    // Defined `Py` text is not an undefined reference.
    assert!(!has_python_symbols("0000000000001234 T PyEval_EvalFrameDefault\n"));
    // `Py` must start the symbol: `spy_on` is not a CPython reference.
    assert!(!has_python_symbols("0000000000000000 UND spy_on\n"));
}

#[test]
fn foreign_libpython_detection_ignores_matching_soname() {
    let needed = needed_entries("libpython3.12.so.1.0\nlibc.so.6\n");
    assert!(foreign_libpython(&needed, "libpython3.12.so.1.0").is_empty());
    let needed = needed_entries("libpython3.11.so.1.0\nlibc.so.6\n");
    assert_eq!(
        foreign_libpython(&needed, "libpython3.12.so.1.0"),
        vec!["libpython3.11.so.1.0".to_string()]
    );
    assert_eq!(soname_from_output("libpython3.12.so.1.0\n"), "libpython3.12.so.1.0");
}

#[test]
fn foreign_interpreter_error_names_extension_and_library() {
    let err = LinkageError::ForeignInterpreter {
        extension: "_native.so".to_string(),
        foreign: PythonList(vec!["libpython3.11.so.1.0".to_string()]),
    };
    assert_eq!(
        err.to_string(),
        "_native.so links a different interpreter: ['libpython3.11.so.1.0']"
    );
    assert_eq!(PythonList(vec![]).to_string(), "[]");
    assert!(!is_shared_object("pure.py"));
    assert!(is_shared_object("fakedep/_native.so"));
}

#[test]
fn record_hash_is_stable_urlsafe_shasum() {
    let first = record_hash(b"\x7fELFfake");
    assert!(first.starts_with("sha256="));
    assert_eq!(first.len(), "sha256=".len() + 43);
    assert_eq!(first, record_hash(b"\x7fELFfake"));
    assert_ne!(first, record_hash(b"repaired native bytes"));
    assert!(!first.contains(['+', '/', '=']));
}

#[test]
fn wheel_repair_regenerates_record_for_changed_member() {
    let tmp = TempDir::new().expect("tmp dir");
    let wheel = write_wheel(tmp.path(), b"\x7fELFfake");
    let library = tmp.path().join("libpython.so");

    let changed = repair_wheel_with(
        &wheel,
        &library,
        |path, lib| {
            assert_eq!(lib, &library);
            assert_eq!(fs::read(path).expect("native bytes"), b"\x7fELFfake");
            fs::write(path, b"repaired native bytes").expect("repair write");
            Ok(true)
        },
    )
    .expect("repair wheel");
    assert_eq!(changed, 1);
    verify_record(&wheel);
    assert_eq!(read_member(&wheel, "fakedep/_native.so"), b"repaired native bytes");
}

#[test]
fn wheel_repair_reports_zero_when_nothing_changes() {
    let tmp = TempDir::new().expect("tmp dir");
    let wheel = write_wheel(tmp.path(), b"\x7fELFfake");
    let before = fs::read(&wheel).expect("read wheel");
    let changed =
        repair_wheel_with(&wheel, &tmp.path().join("libpython.so"), |_, _| Ok(false))
            .expect("no-op repair");
    assert_eq!(changed, 0);
    assert_eq!(fs::read(&wheel).expect("read wheel"), before);
}

#[test]
fn wheel_without_native_members_returns_zero() {
    let tmp = TempDir::new().expect("tmp dir");
    let info = "fakedep-1.2.3.dist-info";
    let members: Vec<(String, Vec<u8>)> = vec![
        ("fakedep/__init__.py".to_string(), b"".to_vec()),
        (
            format!("{info}/METADATA"),
            b"Metadata-Version: 2.1\nName: fakedep\nVersion: 1.2.3\n".to_vec(),
        ),
    ];
    let mut rows: Vec<(String, String, String)> = members
        .iter()
        .map(|(name, data)| (name.clone(), record_hash(data), data.len().to_string()))
        .collect();
    rows.push((format!("{info}/RECORD"), String::new(), String::new()));
    let mut all = members;
    all.push((format!("{info}/RECORD"), record_text(&rows).into_bytes()));
    let wheel = tmp.path().join("fakedep-1.2.3-py3-none-any.whl");
    let file = fs::File::create(&wheel).expect("create wheel");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in &all {
        writer.start_file(name, options).expect("zip entry");
        writer.write_all(data).expect("zip write");
    }
    writer.finish().expect("zip finish");

    let changed = repair_wheel_with(&wheel, &tmp.path().join("libpython.so"), |_, _| {
        panic!("repair must not run with no .so members")
    })
    .expect("pure wheel");
    assert_eq!(changed, 0);
}

#[test]
fn wheel_with_ambiguous_record_count_is_rejected() {
    let tmp = TempDir::new().expect("tmp dir");
    let wheel = write_wheel(tmp.path(), b"\x7fELFfake");
    // Duplicate the RECORD under a second dist-info prefix.
    let staged = Builder::new().suffix(".whl").tempfile().expect("staged");
    {
        let file = fs::File::open(&wheel).expect("open wheel");
        let mut archive = zip::ZipArchive::new(file).expect("read wheel");
        let out = fs::File::create(staged.path()).expect("create staged");
        let mut writer = zip::ZipWriter::new(out);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for index in 0..archive.len() {
            let mut member = archive.by_index(index).expect("member");
            if member.is_dir() {
                continue;
            }
            let name = member.name().to_string();
            let mut data = Vec::new();
            member.read_to_end(&mut data).expect("read member");
            writer.start_file(&name, options).expect("zip entry");
            writer.write_all(&data).expect("zip write");
            if name.ends_with(".dist-info/RECORD") {
                writer
                    .start_file("other-9.9.9.dist-info/RECORD", options)
                    .expect("zip entry");
                writer.write_all(&data).expect("zip write");
            }
        }
        writer.finish().expect("zip finish");
    }
    fs::copy(staged.path(), &wheel).expect("replace wheel");
    let err = repair_wheel_with(&wheel, &tmp.path().join("libpython.so"), |_, _| Ok(true))
        .expect_err("two RECORDs must fail");
    assert!(matches!(
        err,
        LinkageError::UnexpectedRecord { count: 2, .. }
    ));
    assert!(err.to_string().contains("expected one wheel RECORD"));
}
