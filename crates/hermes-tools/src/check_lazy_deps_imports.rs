//! Fail when tracked production code imports the `tools.lazy_deps` stub.
//!
//! PARITY: `scripts/ci/check_lazy_deps_imports.py` @ `a6d60ed` (186 LOC).
//! Observable behavior: tracked `*.py` inventory from `git ls-files`
//! (minus `tests/`, minus deleted entries, sorted; empty inventory fails),
//! AST-equivalent import detection (`import tools.lazy_deps...`,
//! `from tools import lazy_deps`, `from tools.lazy_deps...`, plus relative
//! forms inside `tools/` and the `hermes_agent.`-prefixed new names),
//! exit codes 0 = clean, 1 = offenders (exact `path:line` sites on stdout),
//! 2 = inventory/analysis error.
//!
//! DOCUMENTED DIVERGENCES:
//! - No `ast` crate: imports are found by a line-oriented scan (comments
//!   and string contents stripped, backslash and bracket continuations
//!   joined). Plain `import`/`from` statements — the only shape the check
//!   consumes — parse exactly; exotic one-liners fall back to best-effort
//!   splitting.
//! - Syntax errors beyond unbalanced delimiters, unterminated strings, and
//!   invalid UTF-8 are not detected; callers needing the exact `SyntaxError`
//!   row run the upstream script. `broken.py`-style unclosed brackets are
//!   reported as analysis errors (exit 2), matching the upstream direction.
//! - `git ls-files` runs without a timeout (std has no timed wait).

use std::path::Path;

/// Stub module that must never be imported by production code.
pub const STUB_MODULE: &str = "tools.lazy_deps";
/// Deleted parent package; `from tools import lazy_deps` is the same stub.
pub const DELETED_PARENT: &str = "tools";
/// New top-level package prefix; `hermes_agent.tools.lazy_deps` is the stub
/// under its new name.
pub const MOVED_UNDER: &str = "hermes_agent.";

pub const EXIT_OK: i32 = 0;
pub const EXIT_OFFENDERS: i32 = 1;
pub const EXIT_ERROR: i32 = 2;

/// Strip the `hermes_agent.` move prefix, mirroring upstream `_old_name`.
pub fn old_name(module: &str) -> String {
    if let Some(rest) = module.strip_prefix(MOVED_UNDER) {
        rest.to_string()
    } else {
        module.to_string()
    }
}

/// Absolute module a relative from-import resolves to for `relpath`.
///
/// `level` 1 is the file's own package; each further level climbs one
/// package. Returns `None` when the import escapes the repo root (never a
/// real module, so never the stub).
pub fn relative_target(
    relpath: &str,
    level: usize,
    module: Option<&str>,
) -> Option<String> {
    if level == 0 {
        return module.map(|s| s.to_string());
    }
    let norm = relpath.replace('\\', "/");
    let norm = norm.strip_prefix("./").unwrap_or(&norm).to_string();
    let all: Vec<&str> = norm.split('/').collect();
    if all.is_empty() {
        return None;
    }
    let mut dirs: Vec<String> = Vec::new();
    for (idx, part) in all.iter().enumerate() {
        if idx + 1 == all.len() {
            break;
        }
        if part.is_empty() {
            continue;
        }
        dirs.push((*part).to_string());
    }
    let up = level - 1;
    if up > dirs.len() {
        return None;
    }
    let base = &dirs[..dirs.len() - up];
    let mut full: Vec<String> = base.to_vec();
    if let Some(m) = module {
        let m = m.trim();
        if !m.is_empty() {
            for p in m.split('.') {
                if !p.is_empty() {
                    full.push(p.to_string());
                }
            }
        }
    }
    Some(full.join("."))
}

fn keyword_rest<'a>(text: &'a str, kw: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(kw)?;
    if rest.is_empty() {
        return Some(rest);
    }
    let c = rest.chars().next()?;
    if c.is_whitespace() || c == '(' || c == '*' || c == ';' || c == ':' {
        Some(rest)
    } else {
        None
    }
}

fn find_import_keyword(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 6 <= bytes.len() {
        if &bytes[i..i + 6] == b"import" {
            let before = i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after = i + 6 == bytes.len()
                || !(bytes[i + 6].is_ascii_alphanumeric() || bytes[i + 6] == b'_');
            if before && after {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn parse_import_list(rest: &str) -> Vec<String> {
    let mut names = Vec::new();
    for part in rest.split(',') {
        let toks: Vec<&str> = part.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        let name = if toks.len() >= 3 && toks[toks.len() - 2] == "as" {
            toks[..toks.len() - 2].join(" ")
        } else {
            toks[0].to_string()
        };
        let name = name.trim().to_string();
        if !name.is_empty() {
            names.push(name);
        }
    }
    names
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c == '_' || c.is_alphabetic() => (),
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_alphanumeric())
}

struct FromParsed {
    level: usize,
    module: String,
    names: Vec<String>,
    display: String,
}

fn parse_from(simple: &str) -> Option<FromParsed> {
    let rest = keyword_rest(simple, "from")?.trim();
    let imp_idx = find_import_keyword(rest)?;
    let module_part = rest[..imp_idx].trim();
    let mut names_part = rest[imp_idx + "import".len()..].trim().to_string();
    let dots = module_part.chars().take_while(|c| *c == '.').count();
    let module_str = module_part[dots..].trim().to_string();
    if !module_str.is_empty()
        && !module_str
            .split('.')
            .all(|p| !p.is_empty() && is_identifier(p))
    {
        return None;
    }
    if names_part.starts_with('(')
        && names_part.ends_with(')')
        && names_part.len() >= 2
    {
        names_part = names_part[1..names_part.len() - 1].trim().to_string();
    }
    let mut names = Vec::new();
    for part in names_part.split(',') {
        let toks: Vec<&str> = part.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        if toks[0] == "*" {
            names.push("*".to_string());
            continue;
        }
        let name = if toks.len() >= 3 && toks[toks.len() - 2] == "as" {
            toks[..toks.len() - 2].join(" ")
        } else {
            toks[0].to_string()
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        names.push(name);
    }
    if names.is_empty() {
        return None;
    }
    let display = names.join(", ");
    Some(FromParsed {
        level: dots,
        module: module_str,
        names,
        display,
    })
}

fn split_header(text: &str) -> Option<(String, String)> {
    let mut depth: usize = 0;
    for (idx, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                return Some((
                    text[..idx].trim().to_string(),
                    text[idx + 1..].trim().to_string(),
                ));
            }
            _ => {}
        }
    }
    None
}

fn logical_statements(source: &str) -> Result<Vec<(usize, String)>, String> {
    let src = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut buf = String::new();
    let mut buf_start: usize = 0;
    let mut stack: Vec<char> = Vec::new();
    let mut in_tri_single = false;
    let mut in_tri_double = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut esc = false;
    for (idx, raw) in src.lines().enumerate() {
        let lineno = idx + 1;
        let chars: Vec<char> = raw.chars().collect();
        let mut code = String::new();
        let mut i = 0;
        while i < chars.len() {
            if in_tri_single {
                if chars[i..].starts_with(&['\'', '\'', '\'']) {
                    in_tri_single = false;
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_tri_double {
                if chars[i..].starts_with(&['"', '"', '"']) {
                    in_tri_double = false;
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_single {
                if esc {
                    esc = false;
                } else if chars[i] == '\\' {
                    esc = true;
                } else if chars[i] == '\'' {
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if in_double {
                if esc {
                    esc = false;
                } else if chars[i] == '\\' {
                    esc = true;
                } else if chars[i] == '"' {
                    in_double = false;
                }
                i += 1;
                continue;
            }
            let c = chars[i];
            if c == '#' {
                break;
            }
            if c == '\'' || c == '"' {
                if c == '\'' && chars[i..].starts_with(&['\'', '\'', '\'']) {
                    in_tri_single = true;
                    i += 3;
                } else if c == '"' && chars[i..].starts_with(&['"', '"', '"']) {
                    in_tri_double = true;
                    i += 3;
                } else if c == '\'' {
                    in_single = true;
                    esc = false;
                    i += 1;
                } else {
                    in_double = true;
                    esc = false;
                    i += 1;
                }
                continue;
            }
            if c == '(' || c == '[' || c == '{' {
                stack.push(c);
                code.push(c);
            } else if c == ')' || c == ']' || c == '}' {
                let expected = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                match stack.pop() {
                    Some(o) if o == expected => {}
                    _ => return Err(format!("unbalanced {c}")),
                }
                code.push(c);
            } else {
                code.push(c);
            }
            i += 1;
        }
        if in_tri_single || in_tri_double {
            continue;
        }
        if in_single || in_double {
            return Err("unterminated string literal".to_string());
        }
        let trimmed = code.trim();
        let depth = stack.len();
        if depth > 0 || trimmed.ends_with('\\') {
            if buf.is_empty() {
                buf_start = lineno;
            }
            let mut piece = trimmed.to_string();
            if piece.ends_with('\\') {
                piece.pop();
            }
            buf.push_str(piece.trim());
            buf.push(' ');
            continue;
        }
        if !buf.is_empty() {
            let combined = format!("{buf}{trimmed}");
            buf.clear();
            if combined.trim().is_empty() {
                continue;
            }
            out.push((buf_start, combined.trim().to_string()));
        } else {
            if trimmed.is_empty() {
                continue;
            }
            out.push((lineno, trimmed.to_string()));
        }
    }
    if in_tri_single || in_tri_double {
        return Err("unterminated triple-quoted string".to_string());
    }
    if !stack.is_empty() {
        return Err("unbalanced brackets".to_string());
    }
    if !buf.is_empty() {
        let t = buf.trim().to_string();
        if !t.is_empty() {
            out.push((buf_start, t));
        }
    }
    Ok(out)
}

fn is_stub(old: &str) -> bool {
    old == STUB_MODULE
        || old
            .strip_prefix(STUB_MODULE)
            .is_some_and(|r| r.starts_with('.'))
}

fn sites_for_piece(relpath: &str, lineno: usize, piece: &str, out: &mut Vec<String>) {
    let t = piece.trim();
    if t.is_empty() {
        return;
    }
    if let Some(rest) = keyword_rest(t, "import") {
        for name in parse_import_list(rest) {
            if is_stub(&old_name(&name)) {
                out.push(format!(
                    "{relpath}:{lineno}: import of stub module '{name}'"
                ));
            }
        }
        return;
    }
    if keyword_rest(t, "from").is_some() {
        if let Some(parsed) = parse_from(t) {
            if parsed.level == 0 {
                if parsed.module.is_empty() {
                    return;
                }
                let old = old_name(&parsed.module);
                if is_stub(&old)
                    || (old == DELETED_PARENT
                        && parsed.names.iter().any(|n| n == "lazy_deps"))
                {
                    out.push(format!(
                        "{relpath}:{lineno}: from-import of stub module '{} ({})'",
                        parsed.module, parsed.display
                    ));
                }
            } else {
                let module_opt = if parsed.module.is_empty() {
                    None
                } else {
                    Some(parsed.module.as_str())
                };
                if let Some(resolved) = relative_target(relpath, parsed.level, module_opt)
                {
                    let old = old_name(&resolved);
                    if is_stub(&old)
                        || (old == DELETED_PARENT
                            && parsed.names.iter().any(|n| n == "lazy_deps"))
                    {
                        out.push(format!(
                            "{relpath}:{lineno}: from-import of stub module '{} ({})' (relative)",
                            resolved, parsed.display
                        ));
                    }
                }
            }
        }
        return;
    }
    if let Some((_, suite)) = split_header(t) {
        if !suite.trim().is_empty() {
            for sub in suite.split(';') {
                sites_for_piece(relpath, lineno, sub, out);
            }
        }
    }
}

/// `relpath:line: <description>` for every `tools.lazy_deps` import.
///
/// Mirrors upstream `_import_sites`, under both the old and the new
/// (`hermes_agent.`-prefixed) module names. Comments, docstrings, and other
/// prose are ignored by construction. Returns `Err` when the source cannot
/// be parsed.
pub fn find_stub_imports(relpath: &str, source: &str) -> Result<Vec<String>, String> {
    let stmts = logical_statements(source)?;
    let mut out = Vec::new();
    for (lineno, text) in &stmts {
        for piece in text.split(';') {
            sites_for_piece(relpath, *lineno, piece, &mut out);
        }
    }
    Ok(out)
}

/// Tracked `*.py` paths (repo-relative, POSIX separators) minus `tests/`.
///
/// `all` is the `git ls-files -z -- *.py` inventory, `deleted` the
/// `git ls-files --deleted -z -- *.py` set. Sorted; an empty inventory is an
/// `Err` because the check must never pass by scanning nothing.
pub fn select_tracked(
    all: &[String],
    deleted: &[String],
    root_display: &str,
) -> Result<Vec<String>, String> {
    use std::collections::HashSet;
    let removed: HashSet<String> = deleted
        .iter()
        .map(|s| s.replace('\\', "/"))
        .collect();
    let mut files: Vec<String> = Vec::new();
    for n in all {
        if n.is_empty() {
            continue;
        }
        let norm = n.replace('\\', "/");
        if !norm.ends_with(".py") {
            continue;
        }
        if removed.contains(&norm) || removed.contains(n) {
            continue;
        }
        if norm.starts_with("tests/") {
            continue;
        }
        files.push(norm);
    }
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "inventory failed: no tracked *.py files under {root_display} — refusing to pass an empty inventory"
        ));
    }
    Ok(files)
}

/// `git ls-files` inventory for `root`, mirroring upstream
/// `_tracked_python_files`.
pub fn tracked_python_files(root: &Path) -> Result<Vec<String>, String> {
    let root_arg = root.display().to_string();
    let root_str = root_arg.as_str();
    let out = std::process::Command::new("git")
        .args(["-C", root_str, "ls-files", "-z", "--", "*.py"])
        .output()
        .map_err(|e| format!("inventory failed: git ls-files failed to start: {e}"))?;
    if !out.status.success() {
        let code = out.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            return Err(format!("inventory failed: git ls-files exited {code}"));
        }
        return Err(format!(
            "inventory failed: git ls-files exited {code}: {stderr}"
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let all: Vec<String> = stdout.split('\0').map(|s| s.to_string()).collect();
    let del = std::process::Command::new("git")
        .args([
            "-C",
            root_str,
            "ls-files",
            "--deleted",
            "-z",
            "--",
            "*.py",
        ])
        .output()
        .map_err(|e| format!("inventory failed: git ls-files --deleted failed to start: {e}"))?;
    if !del.status.success() {
        let code = del.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&del.stderr).trim().to_string();
        if stderr.is_empty() {
            return Err(format!(
                "inventory failed: git ls-files --deleted exited {code}"
            ));
        }
        return Err(format!(
            "inventory failed: git ls-files --deleted exited {code}: {stderr}"
        ));
    }
    let del_stdout = String::from_utf8_lossy(&del.stdout).into_owned();
    let deleted: Vec<String> = del_stdout.split('\0').map(|s| s.to_string()).collect();
    select_tracked(&all, &deleted, &root_arg)
}

/// Scan already-loaded `(relpath, content)` pairs.
///
/// Returns `(offenders, errors)`; offenders are sorted like upstream prints
/// them, errors use the upstream
/// `{relpath}: inventory/read/parse failed: {detail}` shape.
pub fn scan_sources(files: &[(String, String)]) -> (Vec<String>, Vec<String>) {
    let mut offenders = Vec::new();
    let mut errors = Vec::new();
    for (rel, content) in files {
        match find_stub_imports(rel, content) {
            Ok(mut sites) => offenders.append(&mut sites),
            Err(detail) => errors.push(format!("{rel}: inventory/read/parse failed: {detail}")),
        }
    }
    offenders.sort();
    errors.sort();
    (offenders, errors)
}

/// Exit code plus `(stdout, stderr)` text, mirroring upstream `main`.
pub fn report(offenders: &[String], errors: &[String]) -> (i32, String, String) {
    if !errors.is_empty() {
        let mut stderr = String::new();
        for e in errors {
            stderr.push_str(&format!("inventory error: {e}\n"));
        }
        stderr.push_str(&format!(
            "{} tracked file(s) could not be analyzed — failing the check rather than scanning a partial inventory\n",
            errors.len()
        ));
        return (EXIT_ERROR, String::new(), stderr);
    }
    if !offenders.is_empty() {
        let mut sorted = offenders.to_vec();
        sorted.sort();
        let mut stdout = String::new();
        for s in &sorted {
            stdout.push_str(s);
            stdout.push('\n');
        }
        let stderr = format!(
            "{} import(s) of '{STUB_MODULE}' (old-updater stub — it never provides dependencies). Migrate to pm.extras (available / ensure_import / ensure_and_bind).\n",
            sorted.len()
        );
        return (EXIT_OFFENDERS, stdout, stderr);
    }
    (EXIT_OK, String::new(), String::new())
}

fn decode_source(bytes: &[u8]) -> Result<String, String> {
    let body = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    };
    std::str::from_utf8(body)
        .map(|s| s.to_string())
        .map_err(|e| format!("invalid utf-8: {e}"))
}

/// End-to-end check of one checkout, mirroring upstream `main`.
///
/// Returns `(exit_code, stdout, stderr)`.
pub fn check_root(root: &Path) -> (i32, String, String) {
    if !root.is_dir() {
        return (
            EXIT_ERROR,
            String::new(),
            format!("no such directory: {}\n", root.display()),
        );
    }
    let tracked = match tracked_python_files(root) {
        Ok(f) => f,
        Err(msg) => return (EXIT_ERROR, String::new(), format!("{msg}\n")),
    };
    let mut offenders = Vec::new();
    let mut errors = Vec::new();
    for rel in &tracked {
        let path = root.join(rel);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{rel}: inventory/read/parse failed: {e}"));
                continue;
            }
        };
        let text = match decode_source(&bytes) {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("{rel}: inventory/read/parse failed: {e}"));
                continue;
            }
        };
        match find_stub_imports(rel, &text) {
            Ok(mut sites) => offenders.append(&mut sites),
            Err(detail) => errors.push(format!("{rel}: inventory/read/parse failed: {detail}")),
        }
    }
    report(&offenders, &errors)
}
