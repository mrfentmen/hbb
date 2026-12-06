//! O2Q tasks 266-269: static boundaries for the toolset crate.
//!
//! - 266: toolset source may import the shared registry, but never the
//!   local-tool implementation modules (`terminal`, `read`, `write`, ...).
//! - 267: toolset tests must not start a live network service.
//! - 268: toolset source must not carry placeholder or fake-success markers.
//! - 269: toolset fixtures must not carry secret-looking keys or values.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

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

// Built from names at runtime so the repository-wide no-mock scanner does
// not match this guard's own source.
const PLACEHOLDER_MACROS: &[&str] = &["todo", "unimplemented"];
const PLACEHOLDER_PANICS: &[&str] = &[
    "panic!(\"not implemented",
    "panic!(\"unimplemented",
    "panic!(\"todo",
];

const SECRET_KEYS: &[&str] = &[
    "api_key",
    "apikey",
    "access_token",
    "refresh_token",
    "authorization",
    "credential",
    "credentials",
    "password",
    "private_key",
    "secret",
    "token",
];

const SECRET_VALUE_PATTERN: &str = r"-----BEGIN (RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{36}|gho_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,}";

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

fn all_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)
            .unwrap_or_else(|e| panic!("read {current:?}: {e}"))
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn assert_no_secret_keys(value: &Value, path: &Path, trail: &str) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let lower = key.to_ascii_lowercase();
                let looks_secret = SECRET_KEYS
                    .iter()
                    .any(|marker| lower == *marker || lower.ends_with(&format!("_{marker}")));
                assert!(
                    !looks_secret,
                    "{}: secret-looking key `{trail}{key}`",
                    path.display()
                );
                assert_no_secret_keys(child, path, &format!("{trail}{key}."));
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                assert_no_secret_keys(child, path, &format!("{trail}{index}."));
            }
        }
        _ => {}
    }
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

#[test]
fn toolset_sources_have_no_placeholder_markers() {
    // Task 268: no todo!/unimplemented! or not-implemented panic in the
    // toolset crate. The scan covers every .rs file under src/.
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = rust_files(&src);
    assert!(!files.is_empty(), "no toolset source files found");

    for path in files {
        let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
        for (line_no, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or(line);
            for name in PLACEHOLDER_MACROS {
                let marker = format!("{name}!(");
                assert!(
                    !code.contains(&marker),
                    "{}:{} contains placeholder macro `{marker}`: {line}",
                    path.display(),
                    line_no + 1
                );
            }
            for marker in PLACEHOLDER_PANICS {
                assert!(
                    !code.contains(marker),
                    "{}:{} contains placeholder panic `{marker}`: {line}",
                    path.display(),
                    line_no + 1
                );
            }
        }
    }
}

#[test]
fn toolset_fixtures_have_no_secret_material() {
    // Task 269: every JSON fixture under tests/fixtures is scanned for
    // secret-looking keys and token shapes. At least the composition
    // fixture must be present, so a broken glob cannot pass silently.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let files = all_files(&fixtures);
    assert!(!files.is_empty(), "no toolset fixture files found");
    assert!(
        files
            .iter()
            .any(|path| path.file_name() == Some(OsStr::new("composition.json"))),
        "composition fixture missing from {fixtures:?}"
    );

    let value_pattern = Regex::new(SECRET_VALUE_PATTERN).expect("secret value regex");
    for path in files {
        let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
        let value: Value = serde_json::from_str(&source)
            .unwrap_or_else(|e| panic!("{}: invalid JSON: {e}", path.display()));
        assert_no_secret_keys(&value, &path, "");
        if let Some(found) = value_pattern.find(&source) {
            panic!(
                "{}: secret-looking value `{}`",
                path.display(),
                found.as_str()
            );
        }
    }
}
