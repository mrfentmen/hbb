//! O2Q tasks 266-267: static boundaries for the toolset crate.
//!
//! - 266: toolset source may import the shared registry, but never the
//!   local-tool implementation modules (`terminal`, `read`, `write`, ...).
//! - 267: toolset tests must not start a live network service.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const LOCAL_TOOL_INTERNALS: &[&str] = &[
    "terminal", "read", "write", "edit", "search", "todo", "guard",
];

const LIVE_SERVICE_TOKENS: &[&str] = &[
    "TcpListener",
    "TcpStream",
    "std::net",
    "reqwest",
    "hyper::",
    "ureq",
    "127.0.0.1",
    "localhost:",
];

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {dir:?}: {e}"))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension() == Some(OsStr::new("rs")))
        .collect();
    files.sort();
    files
}

#[test]
fn toolset_sources_do_not_import_local_tool_internals() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = rust_files(&src);
    assert!(!files.is_empty(), "no toolset source files found");

    for path in files {
        let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
        for (line_no, line) in source.lines().enumerate() {
            let import = line.trim_start();
            if !import.starts_with("use ") || !import.contains("hermes_tools") {
                continue;
            }
            let import = import.split("//").next().unwrap_or(import);
            let tokens: Vec<&str> = import
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .collect();
            for module in LOCAL_TOOL_INTERNALS {
                assert!(
                    !tokens.contains(module),
                    "{}:{} imports local-tool internals `{module}`: {line}",
                    path.display(),
                    line_no + 1
                );
            }
        }
    }
}

#[test]
fn toolset_tests_do_not_use_live_services() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let files = rust_files(&tests);
    assert!(!files.is_empty(), "no toolset test files found");

    for path in files {
        // The guard file itself names the forbidden tokens; it is the scanner,
        // not a test fixture.
        if path.file_name() == Some(OsStr::new("static_boundaries.rs")) {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
        for token in LIVE_SERVICE_TOKENS {
            assert!(
                !source.contains(token),
                "{} contains live-service token `{token}`",
                path.display()
            );
        }
    }
}
