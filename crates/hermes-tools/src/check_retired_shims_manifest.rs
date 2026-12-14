//! Retired updater shim manifest check, ported from
//! `scripts/ci/check_retired_shims_manifest.py` @ a6d60ed (78 LOC).
//!
//! PARITY: every function in `hermes_cli/`, `tools/` and `gateway/` that can
//! start the old-updater takeover (a bare `stop_for_relaunch()` or the shared
//! `stop_historical_updater(...)` gate with no keyword arguments) must be
//! listed in `tests/fixtures/retired_updater_shims.json`. The runtime test
//! parametrizes over that manifest and calls every shim for real; this scan
//! keeps a new shim from skipping those contracts.
//!
//! Exit codes: 0 = manifest matches, 1 = drift, 2 = empty scan.
//!
//! PORT SEAM: Python walks the `ast`; here the gate rule is a small
//! comment- and string-aware text scan with the same observable rule (a bare
//! `Name(...)` call, no keyword args, attribute calls excluded, `async def`
//! excluded, `_old_updater.py` skipped, missing trees treated as empty).
//! The manifest renderer matches `json.dumps(found, indent=1) + "\n"` byte
//! for byte so `--write` output is identical.
//!
//! Chosen module name: `check_retired_shims_manifest` — no collision in
//! `crates/hermes-tools/src/` (no existing `retired_shim`/`check_retired`
//! symbol).

use std::fs;
use std::path::{Path, PathBuf};

/// Manifest path relative to the repo root.
pub const MANIFEST_REL: &str = "tests/fixtures/retired_updater_shims.json";
/// Source trees scanned for shims.
pub const SCAN_TREES: &[&str] = &["hermes_cli", "tools", "gateway"];
/// Gate calls that mark a shim: bare `Name(...)`, no keywords.
pub const GATE_NAMES: &[&str] = &["stop_for_relaunch", "stop_historical_updater"];
/// Lazy frozen export with no `def` in its module (resolved via `__getattr__`).
pub const LAZY_EXPORTS: &[(&str, &str)] =
    &[("hermes_cli.main", "_write_update_incomplete_marker")];

/// Manifest matches.
pub const EXIT_MATCH: i32 = 0;
/// Manifest drift (missing or stale entries).
pub const EXIT_DRIFT: i32 = 1;
/// The scan found nothing; never passes.
pub const EXIT_EMPTY: i32 = 2;

/// Outcome of comparing a scan against the listed manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// No shims found; exit 2, and `--write` must refuse as well.
    EmptyScan,
    /// Manifest matches; exit 0.
    Match { count: usize },
    /// Manifest drift; exit 1.
    Drift {
        missing: Vec<(String, String)>,
        stale: Vec<(String, String)>,
    },
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

/// Skip a Python string starting at `s[i]` (which holds the quote).
/// Returns the index just past the string (or the end on unterminated).
fn skip_string(s: &[u8], mut i: usize) -> usize {
    let quote = s[i];
    let triple = s.get(i + 1) == Some(&quote) && s.get(i + 2) == Some(&quote);
    i += if triple { 3 } else { 1 };
    while i < s.len() {
        let c = s[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c == quote {
            if triple {
                if s.get(i + 1) == Some(&quote) && s.get(i + 2) == Some(&quote) {
                    return i + 3;
                }
                i += 1;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    i
}

/// Skip to the end of a line comment. `s[i]` holds `#`.
fn skip_comment(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && s[i] != b'\n' {
        i += 1;
    }
    i
}

/// Scan call arguments starting just after `(`. Returns whether the call is
/// bare (no keyword args, no `**kwargs`) and the index past the closing `)`.
/// Unterminated input fails closed (not bare).
fn scan_call_args(s: &[u8], mut i: usize) -> (bool, usize) {
    let mut depth = 1usize;
    let mut bare = true;
    while i < s.len() {
        let c = s[i];
        if c == b'#' {
            i = skip_comment(s, i);
            continue;
        }
        if c == b'\'' || c == b'"' {
            i = skip_string(s, i);
            continue;
        }
        if c == b'(' {
            depth += 1;
            i += 1;
            continue;
        }
        if c == b')' {
            depth -= 1;
            i += 1;
            if depth == 0 {
                return (bare, i);
            }
            continue;
        }
        if depth == 1 && bare {
            // `**kwargs` lands in `call.keywords` upstream, so it is not bare.
            if c == b'*' && s.get(i + 1) == Some(&b'*') {
                bare = false;
            } else if c == b'=' {
                let prev = if i > 0 { s[i - 1] } else { b' ' };
                let next = s.get(i + 1).copied().unwrap_or(b' ');
                // Exclude `==`, `!=`, `<=`, `>=` and walrus `:=`: those are
                // comparisons, not keyword args.
                if prev != b'='
                    && prev != b'!'
                    && prev != b'<'
                    && prev != b'>'
                    && prev != b':'
                    && next != b'='
                {
                    bare = false;
                }
            }
        }
        i += 1;
    }
    (false, i)
}

/// Whether a Python function body contains a bare gate call: `Name(...)`
/// with no keyword arguments. Attribute calls (`obj.gate(...)`) do not count.
pub fn function_calls_gate(body: &str) -> bool {
    let s = body.as_bytes();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'#' {
            i = skip_comment(s, i);
            continue;
        }
        if c == b'\'' || c == b'"' {
            i = skip_string(s, i);
            continue;
        }
        if is_ident_start(c) && (i == 0 || (!is_ident_byte(s[i - 1]) && s[i - 1] != b'.')) {
            let mut j = i;
            while j < s.len() && is_ident_byte(s[j]) {
                j += 1;
            }
            if GATE_NAMES.contains(&&body[i..j]) {
                let mut k = j;
                while k < s.len() && matches!(s[k], b' ' | b'\t' | b'\n' | b'\r' | b'\x0c') {
                    k += 1;
                }
                if k < s.len() && s[k] == b'(' {
                    let (bare, end) = scan_call_args(s, k + 1);
                    if bare {
                        return true;
                    }
                    i = end;
                    continue;
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    false
}

/// Byte spans of triple-quoted strings, so `def` lines inside docstrings are
/// not mistaken for real functions (the `ast` never sees them either).
fn triple_string_spans(src: &str) -> Vec<(usize, usize)> {
    let s = src.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'#' {
            i = skip_comment(s, i);
            continue;
        }
        if c == b'\'' || c == b'"' {
            let quote = c;
            let triple = s.get(i + 1) == Some(&quote) && s.get(i + 2) == Some(&quote);
            if triple {
                let end = skip_string(s, i);
                spans.push((i, end));
                i = end;
            } else {
                i = skip_string(s, i);
            }
            continue;
        }
        i += 1;
    }
    spans
}

/// Names of the `def` functions in `source` whose body holds a bare gate
/// call. `async def` never counts (upstream checks `FunctionDef` only).
pub fn shim_functions_in_source(source: &str) -> Vec<String> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let spans = triple_string_spans(source);
    let lines: Vec<&str> = source.lines().collect();
    // Byte offset where each line starts.
    let mut starts = vec![0usize];
    for (idx, b) in source.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    // (line index, indent width, name)
    let mut defs: Vec<(usize, usize, String)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let indent = line.len() - line.trim_start().len();
        let stripped = line.trim_start();
        if let Some(rest) = stripped
            .strip_prefix("def ")
            .or_else(|| stripped.strip_prefix("def\t"))
        {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name.is_empty() {
                continue;
            }
            let def_offset = starts[idx] + indent;
            if spans.iter().any(|(a, b)| *a <= def_offset && def_offset < *b) {
                continue;
            }
            defs.push((idx, indent, name));
        }
    }
    let mut out = Vec::new();
    for (idx, indent, name) in defs {
        let mut end = lines.len();
        for (j, line) in lines.iter().enumerate().skip(idx + 1) {
            if line.trim().is_empty() {
                continue;
            }
            let w = line.len() - line.trim_start().len();
            if w <= indent {
                end = j;
                break;
            }
        }
        let body = lines[idx + 1..end].join("\n");
        if function_calls_gate(&body) {
            out.push(name);
        }
    }
    out
}

/// Dotted module for a repo-relative path: `tools/old.py` -> `tools.old`.
pub fn module_for_rel_path(rel: &str) -> String {
    rel.strip_suffix(".py").unwrap_or(rel).replace('/', ".")
}

/// `_old_updater.py` holds the takeover itself; it is never a shim.
pub fn is_skipped_path(rel: &str) -> bool {
    rel.rsplit('/').next().unwrap_or(rel) == "_old_updater.py"
}

fn is_python_file(rel: &str) -> bool {
    rel.ends_with(".py")
}

/// Collect shims from `(repo-relative path, file text)` pairs, append the
/// lazy export when the scan is non-empty, and sort. An empty scan stays
/// empty so the caller exits 2 instead of passing on nothing.
pub fn scan_sources(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for (rel, text) in files {
        if !is_python_file(rel) || is_skipped_path(rel) {
            continue;
        }
        let module = module_for_rel_path(rel);
        for name in shim_functions_in_source(text) {
            found.push((module.clone(), name));
        }
    }
    with_lazy_exports(found)
}

/// Append the lazy export and sort, unless the scan found nothing.
pub fn with_lazy_exports(mut found: Vec<(String, String)>) -> Vec<(String, String)> {
    if found.is_empty() {
        return Vec::new();
    }
    for (module, name) in LAZY_EXPORTS {
        found.push((module.to_string(), name.to_string()));
    }
    found.sort();
    found
}

/// Split scan output against the manifest: entries found but not listed
/// (missing) keep scan order; listed but not found (stale) keep file order.
pub fn diff_manifest(
    found: &[(String, String)],
    listed: &[(String, String)],
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let missing: Vec<(String, String)> = found
        .iter()
        .filter(|entry| !listed.contains(entry))
        .cloned()
        .collect();
    let stale: Vec<(String, String)> = listed
        .iter()
        .filter(|entry| !found.contains(entry))
        .cloned()
        .collect();
    (missing, stale)
}

/// Compare a scan against the manifest.
pub fn check_found_vs_listed(
    found: &[(String, String)],
    listed: &[(String, String)],
) -> CheckOutcome {
    if found.is_empty() {
        return CheckOutcome::EmptyScan;
    }
    let (missing, stale) = diff_manifest(found, listed);
    if missing.is_empty() && stale.is_empty() {
        CheckOutcome::Match { count: found.len() }
    } else {
        CheckOutcome::Drift { missing, stale }
    }
}

/// Exit code for an outcome: 0 match, 1 drift, 2 empty scan.
pub fn exit_code(outcome: &CheckOutcome) -> i32 {
    match outcome {
        CheckOutcome::EmptyScan => EXIT_EMPTY,
        CheckOutcome::Match { .. } => EXIT_MATCH,
        CheckOutcome::Drift { .. } => EXIT_DRIFT,
    }
}

/// Stdout lines for an outcome, byte-identical to the script.
pub fn report_lines(outcome: &CheckOutcome) -> Vec<String> {
    match outcome {
        CheckOutcome::EmptyScan => vec![
            "retired-shims: the scan found no shims; refusing to pass on an empty scan".to_string(),
        ],
        CheckOutcome::Match { count } => {
            vec![format!("retired-shims: {count} shims, manifest matches")]
        }
        CheckOutcome::Drift { missing, stale } => {
            let mut lines = Vec::new();
            for (module, name) in missing {
                lines.push(format!("retired-shims: {module}.{name} is not in {MANIFEST_REL}"));
            }
            for (module, name) in stale {
                lines.push(format!(
                    "retired-shims: {module}.{name} is listed but no longer a shim"
                ));
            }
            lines.push(
                "Regenerate with: python scripts/ci/check_retired_shims_manifest.py --write"
                    .to_string(),
            );
            lines
        }
    }
}

/// Stdout line for `--write`, byte-identical to the script.
pub fn write_message(count: usize) -> String {
    format!("retired-shims: wrote {count} shims to {MANIFEST_REL}")
}

/// Render the manifest exactly as `json.dumps(found, indent=1) + "\n"`.
pub fn render_manifest(found: &[(String, String)]) -> String {
    if found.is_empty() {
        return "[]\n".to_string();
    }
    let mut out = String::from("[\n");
    for (i, (module, name)) in found.iter().enumerate() {
        let module = serde_json::to_string(module).unwrap_or_default();
        let name = serde_json::to_string(name).unwrap_or_default();
        out.push_str(&format!(" [\n  {module},\n  {name}\n ]"));
        if i + 1 < found.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("]\n");
    out
}

/// Parse manifest text (`utf-8-sig`: a leading BOM is stripped).
pub fn parse_manifest_text(text: &str) -> Result<Vec<(String, String)>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text).map_err(|error| error.to_string())
}

fn collect_py_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_py_files(&path, out)?;
        } else if path.extension().map(|ext| ext == "py").unwrap_or(false) {
            out.push(path);
        }
    }
    Ok(())
}

/// Scan the three source trees under `root`, mirroring `scan(root)`.
/// Missing trees read as empty (the script's `rglob` yields nothing there).
pub fn scan_tree(root: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut owned: Vec<(String, String)> = Vec::new();
    for tree in SCAN_TREES {
        let dir = root.join(tree);
        if !dir.is_dir() {
            continue;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        collect_py_files(&dir, &mut files)?;
        for path in files {
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let text = fs::read_to_string(&path)?;
            owned.push((rel, text));
        }
    }
    let refs: Vec<(&str, &str)> = owned
        .iter()
        .map(|(rel, text)| (rel.as_str(), text.as_str()))
        .collect();
    Ok(scan_sources(&refs))
}

/// Read the listed manifest; a missing file reads as empty (same as the
/// script's `listed = ... if manifest.is_file() else []`).
pub fn read_listed_manifest(root: &Path) -> Result<Vec<(String, String)>, String> {
    match fs::read_to_string(root.join(MANIFEST_REL)) {
        Ok(text) => parse_manifest_text(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
}

/// Write the manifest and return the stdout line. Refuses an empty scan with
/// the exit-2 line instead of writing (the script returns 2 before `--write`).
pub fn write_manifest(root: &Path, found: &[(String, String)]) -> Result<String, String> {
    if found.is_empty() {
        return Err(report_lines(&CheckOutcome::EmptyScan).pop().unwrap_or_default());
    }
    let path = root.join(MANIFEST_REL);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(&path, render_manifest(found)).map_err(|error| error.to_string())?;
    Ok(write_message(found.len()))
}

/// Scan `root` and compare against its manifest: the full check with no
/// `--write`. Returns the outcome plus its stdout lines.
pub fn check_repository(root: &Path) -> Result<(CheckOutcome, Vec<String>), String> {
    let found = scan_tree(root).map_err(|error| error.to_string())?;
    let listed = read_listed_manifest(root)?;
    let outcome = check_found_vs_listed(&found, &listed);
    let lines = report_lines(&outcome);
    Ok((outcome, lines))
}
