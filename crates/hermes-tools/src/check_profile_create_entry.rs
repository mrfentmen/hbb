//! Fail when anything but `hermes_cli/profile_provision.py` uses `create_profile`.
//!
//! PARITY: `scripts/check_profile_create_entry.py` @ a6d60ed (76 LOC).
//!
//! Upstream flags any reference to the name (call, import, alias, attribute,
//! string constant) in non-test Python: `hermes_cli/profiles.py` may only
//! define it. An unparseable file fails. Suppress with
//! `# profile-create: ok` on the flagged line.
//!
//! DOCUMENTED DIVERGENCES:
//! - No Python AST here. The scan is lexical with string/comment awareness
//!   (single-quoted, double-quoted, and triple-quoted strings; `#` comments
//!   outside strings end the code part). A bare `create_profile` token in
//!   code, or a single-line string literal whose value is exactly
//!   `create_profile` (including `'''`/`"""` pairs closed on the same line),
//!   is a hit. Definition lines (`def`/`class create_profile`) are exempt so
//!   `hermes_cli/profiles.py` may define it, mirroring upstream.
//! - The distinct `does not parse` finding is not emitted: an unparseable
//!   file that references the name still fails here through its lexical
//!   hits, and pure syntax validation stays with the Python gate.
//! - `Name` Store versus Load is collapsed (fail-closed): any bare code
//!   token flags, including an assignment or an `as create_profile` alias.
//!   Upstream only flags `Load` and the imported name, not the alias.
//! - `ALLOWED_FILES` is a path-suffix match
//!   (`hermes_cli/profile_provision.py`, `scripts/check_profile_create_entry.py`)
//!   instead of resolved absolute paths through the `MOVES` compat table.
//! - Directory traversal (`os.walk` with `SKIP_TOP`/`SKIP_ANY`) is not
//!   ported; the caller enumerates files and uses [`should_skip_dir`] plus
//!   [`is_candidate_file`] to apply the same gates.

/// Guarded entry-point name.
pub const NAME: &str = "create_profile";

/// Per-line suppression marker (substring match, like upstream).
pub const SUPPRESS: &str = "# profile-create: ok";

/// Stderr header printed above the findings, mirroring upstream.
pub const ENTRY_HINT: &str =
    "Create profiles through hermes_cli.profile_provision.provision_profile:";

/// Top-level-only skipped directories (upstream `SKIP_TOP`).
pub const SKIP_TOP: &[&str] = &[
    "tests", "tests-js", "website", "apps", "ui-tui", "web", "native", "nix",
];

/// Skipped directories at every level (upstream `SKIP_ANY`).
pub const SKIP_ANY: &[&str] = &["tests", "node_modules", "__pycache__", "venv"];

/// Suffixes that are exempt from the scan, mirroring upstream
/// `ALLOWED_FILES` (the provision entry point and this check itself).
pub const ALLOWED_SUFFIXES: &[&str] = &[
    "hermes_cli/profile_provision.py",
    "scripts/check_profile_create_entry.py",
];

/// True when `path` (repo-relative or absolute, either separator) names an
/// exempt file.
pub fn is_allowed_file(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    ALLOWED_SUFFIXES
        .iter()
        .any(|s| normalized == *s || normalized.ends_with(&format!("/{s}")))
}

/// True when a directory entry is skipped: dot dirs always, `SKIP_ANY` at any
/// level, `SKIP_TOP` only for a direct child of the repo root.
pub fn should_skip_dir(name: &str, is_top: bool) -> bool {
    if name.starts_with('.') || SKIP_ANY.contains(&name) {
        return true;
    }
    is_top && SKIP_TOP.contains(&name)
}

/// True for scan candidates: file names ending in `.py`.
pub fn is_candidate_file(name: &str) -> bool {
    name.ends_with(".py")
}

/// One finding: `{rel}:{lineno}: uses create_profile directly`.
pub fn finding(rel: &str, lineno: usize) -> String {
    format!("{rel}:{lineno}: uses {NAME} directly")
}

/// Success line printed when no problems remain.
pub fn ok_summary(file_count: usize) -> String {
    format!("check_profile_create_entry: OK ({file_count} files)")
}

fn is_word_byte(b: u8) -> bool {
    matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
}

/// True when `code` (comment already stripped, strings already blanked)
/// holds `create_profile` as a standalone identifier.
fn has_identifier(code: &str) -> bool {
    let bytes = code.as_bytes();
    let needle = NAME.as_bytes();
    if needle.len() > bytes.len() {
        return false;
    }
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let before = i == 0 || !is_word_byte(bytes[i - 1]);
            let after = i + needle.len() == bytes.len() || !is_word_byte(bytes[i + needle.len()]);
            if before && after {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// True for the definition lines upstream never flags (`FunctionDef` /
/// `ClassDef` names are not `Name`/`Attribute`/`Constant`/`Import` nodes).
fn is_definition(code: &str) -> bool {
    let t = code.trim_start();
    let rest = t
        .strip_prefix("async def ")
        .or_else(|| t.strip_prefix("def "))
        .or_else(|| t.strip_prefix("class "));
    match rest {
        Some(r) => {
            r == NAME
                || (r.len() > NAME.len()
                    && r.starts_with(NAME)
                    && !is_word_byte(r.as_bytes()[NAME.len()]))
        }
        None => false,
    }
}

/// Scan one physical line given the incoming triple-quote state.
/// Returns `(hit, out_triple)` where `out_triple` is the quote (`'` or `"`)
/// of a triple string left open, if any. A single-line string literal whose
/// value is exactly `create_profile` (quote kinds `'`, `"`, `'''`, `"""`)
/// counts as a hit, mirroring upstream `Constant(value == NAME)`.
fn scan_line(line: &str, in_triple: Option<char>) -> (bool, Option<char>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let n = bytes.len();
    // Code bytes with string contents blanked to ' ' for the identifier pass.
    let mut code: Vec<u8> = Vec::with_capacity(n);
    let mut triple = in_triple;
    let mut hit = false;

    // Inside a triple string carried from a previous line: consume to close.
    if let Some(q) = triple {
        let mut j = 0;
        let mut closed = false;
        while j + 3 <= n {
            if bytes[j] == q as u8 && bytes[j + 1] == q as u8 && bytes[j + 2] == q as u8 {
                closed = true;
                j += 3;
                break;
            }
            j += 1;
        }
        if !closed {
            return (false, triple);
        }
        for _ in 0..j {
            code.push(b' ');
        }
        i = j;
        triple = None;
        let _ = q;
    }

    while i < n {
        let b = bytes[i];
        // Comment outside strings ends the code part.
        if b == b'#' {
            break;
        }
        // Triple open (possibly closed on the same line).
        if i + 3 <= n && (b == b'\'' || b == b'"') && bytes[i + 1] == b && bytes[i + 2] == b {
            let q = b;
            let mut j = i + 3;
            let mut closed = false;
            while j + 3 <= n {
                if bytes[j] == q && bytes[j + 1] == q && bytes[j + 2] == q {
                    closed = true;
                    break;
                }
                j += 1;
            }
            if closed {
                if &bytes[i + 3..j] == NAME.as_bytes() {
                    hit = true;
                }
                for _ in i..j + 3 {
                    code.push(b' ');
                }
                i = j + 3;
                continue;
            }
            // Opens a multiline string: rest of line is string content.
            for _ in i..n {
                code.push(b' ');
            }
            return (hit, Some(q as char));
        }
        // Single-line string: skip to the matching close, honour escapes.
        if b == b'\'' || b == b'"' {
            let q = b;
            let mut j = i + 1;
            let mut closed = false;
            while j < n {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == q {
                    closed = true;
                    break;
                }
                // Single-line strings never span lines; a newline ends them
                // (splitlines already removed it, so this is defensive).
                j += 1;
            }
            if closed {
                if &bytes[i + 1..j] == NAME.as_bytes() {
                    hit = true;
                }
                for _ in i..=j {
                    code.push(b' ');
                }
                i = j + 1;
                continue;
            }
            // Unterminated quote: treat the rest as string (fail-closed
            // towards no bare-token hit on this line's tail).
            for _ in i..n {
                code.push(b' ');
            }
            break;
        }
        code.push(b);
        i += 1;
    }

    if hit {
        return (true, triple);
    }
    let text = String::from_utf8_lossy(&code);
    if is_definition(&text) {
        return (false, triple);
    }
    (has_identifier(&text), triple)
}

/// Scan one file's text, returning findings in `rel:line` order.
/// Lines carrying [`SUPPRESS`] are skipped. Files without [`NAME`] are
/// clean without further work, mirroring upstream's fast path.
pub fn scan_text(rel: &str, src: &str) -> Vec<String> {
    let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    if !src.contains(NAME) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut triple: Option<char> = None;
    for (idx, line) in src.split('\n').enumerate() {
        let lineno = idx + 1;
        // Suppression matches the raw line, like upstream (`lines[n-1]`).
        if line.contains(SUPPRESS) {
            // A suppression inside a multiline string still ends it for the
            // state machine; rescan only for state, never a hit.
            let (_, next) = scan_line(line, triple);
            triple = next;
            continue;
        }
        let (hit, next) = scan_line(line, triple);
        triple = next;
        if hit {
            out.push(finding(rel, lineno));
        }
    }
    out
}

/// Scan many `(rel, src)` files, skipping [`is_allowed_file`] entries and
/// returning every finding in input order. Mirrors upstream `main`'s loop
/// over the collected `.py` files; enumeration stays with the caller.
pub fn check_many<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut problems = Vec::new();
    for (rel, src) in files {
        if is_allowed_file(rel) {
            continue;
        }
        problems.extend(scan_text(rel, src));
    }
    problems
}
