//! Parity tests for `scripts/bundles/glibc_floor.py` @ a6d60ed
//! (`tests/scripts/test_bundle_glibc_floor.py` @ a6d60ed).
//!
//! Upstream contracts covered: needs are read from every library in either
//! ELF class and byte order; each arch fails on a need above its own floor;
//! packed relative relocations require GLIBC 2.36; x64 GPU engines have
//! their own ceiling and nothing else does; links and private versions are
//! not requirements; a file whose needs cannot be read fails instead of
//! passing; short files with ELF magic fail the audit; the command fails
//! the build and names each requirement.
//!
//! NOT ported: `test_glibc_floor_exceptions_match_package_minimum_glibc`
//! imports `pm.install`/`pm.registry` (another lane). The exception table
//! it cross-checks is fully covered by
//! `x64_gpu_engines_have_their_own_ceiling_and_nothing_else_does`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use hermes_tools::glibc_floor::{run, scan, version_needs};

fn push_u16(out: &mut Vec<u8>, value: u16, big: bool) {
    out.extend(if big {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    });
}

fn push_u32(out: &mut Vec<u8>, value: u32, big: bool) {
    out.extend(if big {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    });
}

fn push_u64(out: &mut Vec<u8>, value: u64, big: bool) {
    out.extend(if big {
        value.to_be_bytes()
    } else {
        value.to_le_bytes()
    });
}

/// A minimal ELF whose `.gnu.version_r` names `needs`: `{library: [version]}`.
fn write_elf(path: &Path, needs: &[(&str, &[&str])], wide: bool, big: bool) -> PathBuf {
    let mut ordered: Vec<&str> = Vec::new();
    for &(library, versions) in needs {
        if !ordered.contains(&library) {
            ordered.push(library);
        }
        for &version in versions {
            if !ordered.contains(&version) {
                ordered.push(version);
            }
        }
    }
    let mut offsets = std::collections::BTreeMap::new();
    let mut strings = vec![0u8];
    for name in ordered {
        offsets.insert(name, strings.len());
        strings.extend(name.as_bytes());
        strings.push(0);
    }
    let mut table = Vec::new();
    for (index, &(library, versions)) in needs.iter().enumerate() {
        let last = index + 1 == needs.len();
        push_u16(&mut table, 1, big);
        push_u16(&mut table, versions.len() as u16, big);
        push_u32(&mut table, offsets[library] as u32, big);
        push_u32(&mut table, 16, big);
        push_u32(
            &mut table,
            if last { 0 } else { (16 + 16 * versions.len()) as u32 },
            big,
        );
        for (slot, &version) in versions.iter().enumerate() {
            let vlast = slot + 1 == versions.len();
            push_u32(&mut table, 0, big);
            push_u16(&mut table, 0, big);
            push_u16(&mut table, (slot + 2) as u16, big);
            push_u32(&mut table, offsets[version] as u32, big);
            push_u32(&mut table, if vlast { 0 } else { 16 }, big);
        }
    }
    let header_size: usize = if wide { 64 } else { 52 };
    let strings_at = header_size;
    let table_at = strings_at + strings.len();
    let sections_at = table_at + table.len();
    let mut sections = Vec::new();
    if wide {
        let mut null = Vec::new();
        push_u32(&mut null, 0, big);
        push_u32(&mut null, 0, big);
        push_u64(&mut null, 0, big);
        push_u64(&mut null, 0, big);
        push_u64(&mut null, 0, big);
        push_u64(&mut null, 0, big);
        push_u32(&mut null, 0, big);
        push_u32(&mut null, 0, big);
        push_u64(&mut null, 0, big);
        push_u64(&mut null, 0, big);
        sections.extend(null);
        let mut strtab = Vec::new();
        push_u32(&mut strtab, 0, big);
        push_u32(&mut strtab, 3, big);
        push_u64(&mut strtab, 0, big);
        push_u64(&mut strtab, 0, big);
        push_u64(&mut strtab, strings_at as u64, big);
        push_u64(&mut strtab, strings.len() as u64, big);
        push_u32(&mut strtab, 0, big);
        push_u32(&mut strtab, 0, big);
        push_u64(&mut strtab, 1, big);
        push_u64(&mut strtab, 0, big);
        sections.extend(strtab);
        let mut verneed = Vec::new();
        push_u32(&mut verneed, 0, big);
        push_u32(&mut verneed, 0x6FFF_FFFE, big);
        push_u64(&mut verneed, 0, big);
        push_u64(&mut verneed, 0, big);
        push_u64(&mut verneed, table_at as u64, big);
        push_u64(&mut verneed, table.len() as u64, big);
        push_u32(&mut verneed, 1, big);
        push_u32(&mut verneed, needs.len() as u32, big);
        push_u64(&mut verneed, 4, big);
        push_u64(&mut verneed, 0, big);
        sections.extend(verneed);
    } else {
        sections.extend(vec![0u8; 40]);
        let mut strtab = Vec::new();
        for value in [
            0u32,
            3,
            0,
            0,
            strings_at as u32,
            strings.len() as u32,
            0,
            0,
            1,
            0,
        ] {
            push_u32(&mut strtab, value, big);
        }
        sections.extend(strtab);
        let mut verneed = Vec::new();
        for value in [
            0u32,
            0x6FFF_FFFE,
            0,
            0,
            table_at as u32,
            table.len() as u32,
            1,
            needs.len() as u32,
            4,
            0,
        ] {
            push_u32(&mut verneed, value, big);
        }
        sections.extend(verneed);
    }
    let mut ident = b"\x7fELF".to_vec();
    ident.push(if wide { 2 } else { 1 });
    ident.push(if big { 2 } else { 1 });
    ident.push(1);
    ident.extend(vec![0u8; 9]);
    let mut header = ident;
    if wide {
        push_u16(&mut header, 3, big);
        push_u16(&mut header, 0xB7, big);
        push_u32(&mut header, 1, big);
        push_u64(&mut header, 0, big);
        push_u64(&mut header, 0, big);
        push_u64(&mut header, sections_at as u64, big);
        push_u32(&mut header, 0, big);
        push_u16(&mut header, 64, big);
        push_u16(&mut header, 56, big);
        push_u16(&mut header, 0, big);
        push_u16(&mut header, 64, big);
        push_u16(&mut header, 3, big);
        push_u16(&mut header, 0, big);
    } else {
        push_u16(&mut header, 3, big);
        push_u16(&mut header, 0x28, big);
        push_u32(&mut header, 1, big);
        push_u32(&mut header, 0, big);
        push_u32(&mut header, 0, big);
        push_u32(&mut header, sections_at as u32, big);
        push_u32(&mut header, 0, big);
        push_u16(&mut header, 52, big);
        push_u16(&mut header, 32, big);
        push_u16(&mut header, 0, big);
        push_u16(&mut header, 40, big);
        push_u16(&mut header, 3, big);
        push_u16(&mut header, 0, big);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut bytes = header;
    bytes.extend(strings);
    bytes.extend(table);
    bytes.extend(sections);
    fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

fn cli_args(arch: &str, app: &Path) -> Vec<String> {
    vec![
        "--arch".to_string(),
        arch.to_string(),
        app.to_string_lossy().into_owned(),
    ]
}

fn violations(app: &Path, arch: &str) -> BTreeSet<(String, String)> {
    scan(app, arch)
        .1
        .into_iter()
        .map(|row| (row.path, row.need))
        .collect()
}

#[test]
fn needs_are_read_from_every_library_in_either_elf_class_and_byte_order() {
    let dir = tempfile::tempdir().unwrap();
    let needs: &[(&str, &[&str])] = &[
        ("libc.so.6", &["GLIBC_2.17", "GLIBC_2.34"]),
        ("libstdc++.so.6", &["GLIBCXX_3.4.9", "CXXABI_1.3"]),
    ];
    let expected: BTreeSet<String> = [
        "GLIBC_2.17",
        "GLIBC_2.34",
        "GLIBCXX_3.4.9",
        "CXXABI_1.3",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (wide, big) in [(true, false), (true, true), (false, false), (false, true)] {
        let elf = write_elf(&dir.path().join("library.so"), needs, wide, big);
        assert_eq!(version_needs(&elf).unwrap(), Some(expected.clone()));
    }
    fs::write(dir.path().join("notes.txt"), b"\x7fEL").unwrap();
    assert_eq!(version_needs(&dir.path().join("notes.txt")).unwrap(), None);
}

#[test]
fn each_arch_fails_on_a_need_above_its_own_floor() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("linux-unpacked");
    write_elf(
        &app.join("hermes"),
        &[
            ("libc.so.6", &["GLIBC_2.25"]),
            ("libstdc++.so.6", &["GLIBCXX_3.4.9"]),
        ],
        true,
        false,
    );
    let payload = app.join("resources/agent-payload/venv/lib/python3.11/site-packages");
    write_elf(
        &payload.join("olm.abi3.so"),
        &[
            ("libc.so.6", &["GLIBC_2.38"]),
            ("libstdc++.so.6", &["GLIBCXX_3.4.32"]),
        ],
        true,
        false,
    );

    assert_eq!(violations(&app, "arm64"), BTreeSet::new());
    assert_eq!(
        violations(&app, "x64"),
        BTreeSet::from([
            (
                "resources/agent-payload/venv/lib/python3.11/site-packages/olm.abi3.so".to_string(),
                "GLIBC_2.38".to_string(),
            ),
            (
                "resources/agent-payload/venv/lib/python3.11/site-packages/olm.abi3.so".to_string(),
                "GLIBCXX_3.4.32".to_string(),
            ),
        ])
    );
    write_elf(
        &payload.join("newer.so"),
        &[
            ("libc.so.6", &["GLIBC_2.40"]),
            ("libstdc++.so.6", &["GLIBCXX_3.4.34"]),
        ],
        true,
        false,
    );
    assert_eq!(
        violations(&app, "arm64"),
        BTreeSet::from([
            (
                "resources/agent-payload/venv/lib/python3.11/site-packages/newer.so".to_string(),
                "GLIBC_2.40".to_string(),
            ),
            (
                "resources/agent-payload/venv/lib/python3.11/site-packages/newer.so".to_string(),
                "GLIBCXX_3.4.34".to_string(),
            ),
        ])
    );
}

#[test]
fn packed_relative_relocations_require_glibc_2_36() {
    let dir = tempfile::tempdir().unwrap();
    write_elf(
        &dir.path().join("packed.so"),
        &[("libc.so.6", &["GLIBC_2.17", "GLIBC_ABI_DT_RELR"])],
        true,
        false,
    );
    assert_eq!(
        violations(dir.path(), "x64"),
        BTreeSet::from([("packed.so".to_string(), "GLIBC_ABI_DT_RELR".to_string())])
    );
    assert_eq!(violations(dir.path(), "arm64"), BTreeSet::new());
}

#[test]
fn x64_gpu_engines_have_their_own_ceiling_and_nothing_else_does() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("linux-unpacked");
    let tools = app.join("resources/agent-payload/tools");
    let upstream: &[(&str, &[&str])] = &[
        ("libc.so.6", &["GLIBC_2.38"]),
        ("libstdc++.so.6", &["GLIBCXX_3.4.32"]),
    ];
    for engine in [
        "llamacpp-cuda-12144-linux-x64",
        "llamacpp-hip-12144-linux-x64",
    ] {
        write_elf(&tools.join(engine).join("libllama.so"), upstream, true, false);
    }
    assert_eq!(violations(&app, "x64"), BTreeSet::new());

    write_elf(
        &tools.join("llamacpp-cpu-12144-linux-x64/libllama.so"),
        upstream,
        true,
        false,
    );
    write_elf(
        &tools.join("llamacpp-cuda-12144-linux-x64/llama-server"),
        &[("libc.so.6", &["GLIBC_2.39"])],
        true,
        false,
    );
    write_elf(
        &app.join("resources/agent-payload/hermes-agent/llamacpp-cuda-1-linux-x64/x.so"),
        upstream,
        true,
        false,
    );
    assert_eq!(
        violations(&app, "x64"),
        BTreeSet::from([
            (
                "resources/agent-payload/tools/llamacpp-cpu-12144-linux-x64/libllama.so".to_string(),
                "GLIBC_2.38".to_string(),
            ),
            (
                "resources/agent-payload/tools/llamacpp-cpu-12144-linux-x64/libllama.so".to_string(),
                "GLIBCXX_3.4.32".to_string(),
            ),
            (
                "resources/agent-payload/tools/llamacpp-cuda-12144-linux-x64/llama-server".to_string(),
                "GLIBC_2.39".to_string(),
            ),
            (
                "resources/agent-payload/hermes-agent/llamacpp-cuda-1-linux-x64/x.so".to_string(),
                "GLIBC_2.38".to_string(),
            ),
            (
                "resources/agent-payload/hermes-agent/llamacpp-cuda-1-linux-x64/x.so".to_string(),
                "GLIBCXX_3.4.32".to_string(),
            ),
        ])
    );
}

#[test]
fn links_and_private_versions_are_not_requirements() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("linux-arm64-unpacked");
    let target = write_elf(
        &dir.path().join("outside.so"),
        &[("libc.so.6", &["GLIBC_2.99"])],
        true,
        false,
    );
    fs::create_dir_all(app.join("lib")).unwrap();
    std::os::unix::fs::symlink(&target, app.join("lib/linked.so")).unwrap();
    write_elf(
        &app.join("lib/private.so"),
        &[("libc.so.6", &["GLIBC_PRIVATE", "GLIBC_2.17"])],
        true,
        false,
    );

    assert_eq!(scan(&app, "arm64"), (1, Vec::new()));
}

#[test]
fn a_file_whose_needs_cannot_be_read_fails_instead_of_passing() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("linux-unpacked");
    // The loader reads needs through the dynamic segment, so an executable
    // runs without a section table.
    let stripped = write_elf(
        &app.join("sstripped"),
        &[("libc.so.6", &["GLIBC_2.99"])],
        true,
        false,
    );
    let mut data = fs::read(&stripped).unwrap();
    data[0x28..0x30].copy_from_slice(&[0u8; 8]);
    fs::write(&stripped, data).unwrap();
    let truncated = write_elf(
        &app.join("lib/truncated.so"),
        &[("libc.so.6", &["GLIBC_2.17"])],
        true,
        false,
    );
    let mut bytes = fs::read(&truncated).unwrap();
    bytes.truncate(bytes.len() - 8);
    fs::write(&truncated, bytes).unwrap();
    write_elf(
        &app.join("lib/ok.so"),
        &[("libc.so.6", &["GLIBC_2.17"])],
        true,
        false,
    );

    let (code, out, _stderr) = run(&cli_args("arm64", &app));
    assert_eq!(code, 1);
    assert!(
        out.contains("::error::sstripped: can't read its version needs (no ELF section headers)"),
        "out: {out}"
    );
    assert!(
        out.contains("::error::lib/truncated.so: can't read its version needs (truncated ELF file)"),
        "out: {out}"
    );
    assert!(!out.contains("lib/ok.so"), "out: {out}");
    assert!(out.contains("3 ELF files"), "out: {out}");
}

#[test]
fn short_file_with_elf_magic_fails_the_audit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("notes.txt"), b"\x7fEL").unwrap();
    fs::write(dir.path().join("short.so"), b"\x7fELF\x02\x01\x01").unwrap();

    let (code, out, _stderr) = run(&cli_args("x64", dir.path()));
    assert_eq!(code, 1);
    assert!(out.contains("1 ELF files"), "out: {out}");
    assert!(
        out.contains("::error::short.so: can't read its version needs (truncated ELF file)"),
        "out: {out}"
    );
}

#[test]
fn the_command_fails_the_build_and_names_each_requirement() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("linux-unpacked");
    write_elf(
        &app.join("chrome-sandbox"),
        &[("libc.so.6", &["GLIBC_2.36"])],
        true,
        false,
    );

    let (arm_code, _, _) = run(&cli_args("arm64", &app));
    assert_eq!(arm_code, 0);
    let (x64_code, out, _) = run(&cli_args("x64", &app));
    assert_eq!(x64_code, 1);
    assert!(
        out.contains("::error::chrome-sandbox needs GLIBC_2.36 (above GLIBC_2.35)"),
        "out: {out}"
    );
    assert!(out.contains("1 ELF files"), "out: {out}");
}
