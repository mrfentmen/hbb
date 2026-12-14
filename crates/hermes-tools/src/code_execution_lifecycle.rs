//! Gateway-lifecycle guard for `execute_code` cells.
//!
//! PARITY: `tools/code_execution_lifecycle.py` @ a6d60ed (whole module, 157
//! LOC). Upstream refuses a Python cell that *may run* a gateway-lifecycle
//! command, but treats a cell that *cannot start or signal a process* as
//! inert data (a `print` argument, a runbook written with `open().write`).
//! "Cannot" is judged conservatively from the AST, never by tracing values.
//!
//! PORT SEAMS: two upstream imports are not this crate's to port.
//! `cron.lifecycle_guard` (`contains_gateway_lifecycle_command`,
//! `contains_host_interpreter_kill`, `first_gateway_lifecycle_match`) lives
//! with the cron/gateway crate (Hermes lane, PENDING) — the Rust port takes
//! it as the injected [`LifecycleCommandScan`] trait, so production never
//! selects a fixture and tests inject a fake from `tests/`. The Python `ast`
//! parse has no crate in the frozen `Cargo.toml`, so [`is_inert_python`]
//! reimplements the same conservative judgment with a std-only lexical scan
//! (strings/comments blanked, then straight-line structure, import
//! allowlist, sink-attribute and name-binding checks). Anything ambiguous —
//! unbalanced brackets, unterminated strings, f-strings (interpolation can
//! reach names the scan cannot see), `match` statements, deep nesting —
//! fails closed to "not inert", the same verdict upstream reaches via
//! `SyntaxError`/`RecursionError` or a reaching node.
//!
//! Safe-side notes: f-strings are always treated as reaching (upstream
//! would inspect their formatted values); `match`/`case` soft keywords are
//! not special-cased but still fail closed because the subject name is
//! unbound. Both are documented, never silent.

use std::collections::HashSet;

/// Upstream `_MAX_MATCH_CHARS`: rejection trigger truncated to 120 chars.
pub const MAX_MATCH_CHARS: usize = 120;

/// Upstream `HOST_INTERPRETER_KILL_REJECTION` (cron/lifecycle_guard.py):
/// Branch E entrypoint verdict, shared by every tool surface running the
/// guard so the agent is pointed at the ownership-scoped route.
pub const HOST_INTERPRETER_KILL_REJECTION: &str = "Blocked: this command kills every process whose image/name matches the Python interpreter, which is the process hosting this gateway (and this command). Stop only the process you own instead: process(action=\"kill\", session_id=\"proc_…\") for a background job Hermes started, or kill/taskkill by its explicit PID.";

/// Upstream `_INERT_IMPORTS`: modules with no way to spawn, signal or exec
/// anything. Everything else keeps the scan.
pub const INERT_IMPORTS: &[&str] = &[
    "base64",
    "collections",
    "csv",
    "dataclasses",
    "datetime",
    "decimal",
    "difflib",
    "enum",
    "fractions",
    "functools",
    "hashlib",
    "html",
    "itertools",
    "json",
    "math",
    "pathlib",
    "pprint",
    "random",
    "re",
    "statistics",
    "string",
    "textwrap",
    "time",
    "unicodedata",
];

/// Upstream `_SAFE_BUILTINS`: builtins a cell may use without binding them.
/// No exec/eval/compile/`__import__`/getattr/globals/vars/type/breakpoint.
pub const SAFE_BUILTINS: &[&str] = &[
    "abs", "all", "any", "ascii", "bin", "bool", "bytearray", "bytes", "chr", "dict", "divmod",
    "enumerate", "filter", "float", "format", "frozenset", "hash", "hex", "int", "isinstance",
    "issubclass", "iter", "len", "list", "map", "max", "min", "next", "oct", "open", "ord", "pow",
    "print", "range", "repr", "reversed", "round", "set", "slice", "sorted", "str", "sum", "tuple",
    "zip", "None", "True", "False", "Exception", "ValueError", "KeyError", "IndexError",
    "TypeError", "OSError", "StopIteration", "RuntimeError",
];

/// Upstream `_SINK_ATTRS`: attribute names reaching a process, a module
/// with one, or dynamic code — even through an inert module (`pathlib.os`).
pub const SINK_ATTRS: &[&str] = &[
    "os",
    "sys",
    "subprocess",
    "system",
    "popen",
    "spawn",
    "exec",
    "eval",
    "kill",
    "killpg",
    "run",
    "call",
    "check_call",
    "check_output",
    "Popen",
    "import_module",
    "builtins",
];

/// Upstream `_SINK_ATTR_PREFIXES`: dunder/private, dynamic-code and
/// process-spawn families.
pub const SINK_ATTR_PREFIXES: &[&str] =
    &["_", "exec", "spawn", "posix_spawn", "popen", "kill", "fork", "startfile"];

/// Upstream `_INTROSPECTION_ATTRS`: frame/generator tracing reaching
/// globals and builtins by name.
pub const INTROSPECTION_ATTRS: &[&str] = &["get_type_hints"];

/// Upstream `_INTROSPECTION_PREFIXES`.
pub const INTROSPECTION_PREFIXES: &[&str] = &["gi_", "f_", "tb_", "cr_", "ag_"];

/// Reserved words that can never appear in straight-line inert code. All are
/// hard keywords (never valid variable names), so a whole-identifier match
/// outside strings/comments is a keyword use. Soft keywords (`match`,
/// `case`) are deliberately absent: they fail closed through the unbound
/// subject name instead.
const FORBIDDEN_KEYWORDS: &[&str] = &[
    "def", "class", "lambda", "async", "await", "yield", "global", "nonlocal", "if", "elif",
    "else", "for", "while", "try", "except", "finally", "raise", "return", "del", "assert",
];

/// Structural words that are not name loads: boolean/null operators and the
/// straight-line statement keywords themselves.
const SKIP_WORDS: &[&str] = &[
    "import", "from", "as", "with", "pass", "and", "or", "not", "in", "is",
];

/// DoS bounds for the lexical scan. Upstream dies with `SyntaxError` /
/// `RecursionError` on hostile inputs; the scan fails closed the same way.
const MAX_CODE_BYTES: usize = 1_000_000;
const MAX_BRACKET_DEPTH: usize = 500;

/// The cron/gateway lifecycle scan (`cron/lifecycle_guard.py`). Wired by the
/// gateway/cron crate once it ports; tests inject a fake from `tests/`.
/// Production passes the real scanner — never a fixture default.
pub trait LifecycleCommandScan {
    fn contains_gateway_lifecycle_command(&self, text: &str) -> bool;
    fn contains_host_interpreter_kill(&self, text: &str) -> bool;
    fn first_gateway_lifecycle_match(&self, text: &str) -> Option<String>;
}

/// Whether the top-level module of an import is inert (`_INERT_IMPORTS`).
pub fn is_inert_import(top_module: &str) -> bool {
    INERT_IMPORTS.contains(&top_module)
}

/// Whether a bare name is usable without binding (`_SAFE_BUILTINS`).
pub fn is_safe_builtin(name: &str) -> bool {
    SAFE_BUILTINS.contains(&name)
}

/// Whether an attribute name reaches a process or dynamic code
/// (`_SINK_ATTRS`, `_SINK_ATTR_PREFIXES`, introspection families).
pub fn is_sink_attribute(attr: &str) -> bool {
    SINK_ATTRS.contains(&attr)
        || INTROSPECTION_ATTRS.contains(&attr)
        || SINK_ATTR_PREFIXES.iter().any(|p| attr.starts_with(p))
        || INTROSPECTION_PREFIXES.iter().any(|p| attr.starts_with(p))
}

/// Rejection text when `code` may run a gateway-lifecycle command, else
/// `None`. PARITY: `lifecycle_guard_rejection` — no lifecycle match or an
/// inert cell is `None`; a host-interpreter kill returns
/// [`HOST_INTERPRETER_KILL_REJECTION`]; otherwise the gateway-stop text
/// with the first match (truncated to [`MAX_MATCH_CHARS`] chars).
pub fn lifecycle_guard_rejection(
    code: &str,
    scan: &dyn LifecycleCommandScan,
) -> Option<String> {
    if !scan.contains_gateway_lifecycle_command(code) || is_inert_python(code) {
        return None;
    }
    if scan.contains_host_interpreter_kill(code) {
        return Some(HOST_INTERPRETER_KILL_REJECTION.to_string());
    }
    let matched = scan.first_gateway_lifecycle_match(code);
    Some(build_gateway_rejection(matched.as_deref()))
}

/// The gateway-stop rejection with an optional `Matched ...` trigger.
pub fn build_gateway_rejection(first_match: Option<&str>) -> String {
    let trigger = match first_match {
        Some(m) => {
            let short: String = m.chars().take(MAX_MATCH_CHARS).collect();
            format!(" Matched `{short}` in the script.")
        }
        None => String::new(),
    };
    format!(
        "Blocked: cannot restart or stop the gateway from inside the gateway process. \
The gateway would kill this script before it could complete (SIGTERM propagates to child processes).\
{trigger} Run the lifecycle command from a shell outside the gateway. \
If the script only prints or writes that text as documentation, write it as straight-line \
top-level code (no def, lambda, class, loop, if, try or comprehension) that imports only pure \
stdlib modules (json, pathlib, re, textwrap, ...) and calls no process/shell/dynamic-code API \
(os, subprocess, exec, terminal, helpers from earlier cells); it is then treated as inert data."
    )
}

/// Whether a cell cannot start or signal a process (upstream
/// `_is_inert_python`): it parses, is straight-line top-level code, imports
/// only allowlisted modules, touches no sink/private/introspection
/// attribute, and loads no name it has not bound earlier apart from plain
/// builtins. Anything else — including unparsable input — is `false`.
pub fn is_inert_python(code: &str) -> bool {
    if code.len() > MAX_CODE_BYTES {
        return false;
    }
    let Some(masked) = mask_code(code) else {
        return false;
    };
    let statements = split_statements(&masked);
    if statements.is_empty() {
        return true;
    }
    let mut bound: HashSet<String> = HashSet::new();
    for stmt in &statements {
        if !check_statement(stmt, &mut bound) {
            return false;
        }
    }
    true
}

/// Code with strings replaced by spaces (newlines kept) and comments cut.
/// `None` when the input cannot be lexed: unterminated string, unbalanced
/// brackets, excessive nesting, or an f-string (interpolation can reach
/// names the scan cannot see — fails closed).
fn mask_code(code: &str) -> Option<String> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len());
    let mut i = 0;
    let mut depth = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        if c == '\'' || c == '"' {
            let triple = i + 2 < chars.len() && chars[i + 1] == c && chars[i + 2] == c;
            // f-string prefix: identifier chars immediately before the quote
            // containing f/F (e.g. f"...", rf"...") — interpolation reaches
            // names, so fail closed.
            let end = out.len();
            let bytes = out.as_bytes();
            let mut k = end;
            while k > 0 && (bytes[k - 1].is_ascii_alphanumeric() || bytes[k - 1] == b'_') {
                k -= 1;
            }
            if bytes[k..end].iter().any(|b| *b == b'f' || *b == b'F') {
                return None;
            }
            if triple {
                out.push_str("   ");
                i += 3;
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '\\' {
                        out.push(' ');
                        i += 1;
                        if i < chars.len() {
                            if chars[i] == '\n' {
                                out.push('\n');
                            } else {
                                out.push(' ');
                            }
                            i += 1;
                        }
                        continue;
                    }
                    if chars[i] == c
                        && i + 2 < chars.len()
                        && chars[i + 1] == c
                        && chars[i + 2] == c
                    {
                        out.push_str("   ");
                        i += 3;
                        closed = true;
                        break;
                    }
                    if chars[i] == '\n' {
                        out.push('\n');
                    } else {
                        out.push(' ');
                    }
                    i += 1;
                }
                if !closed {
                    return None;
                }
            } else {
                out.push(' ');
                i += 1;
                let mut closed = false;
                while i < chars.len() {
                    let d = chars[i];
                    if d == '\\' {
                        out.push(' ');
                        i += 1;
                        if i < chars.len() {
                            if chars[i] == '\n' {
                                out.push('\n');
                            } else {
                                out.push(' ');
                            }
                            i += 1;
                        }
                        continue;
                    }
                    if d == '\n' {
                        break;
                    }
                    if d == c {
                        out.push(' ');
                        i += 1;
                        closed = true;
                        break;
                    }
                    out.push(' ');
                    i += 1;
                }
                if !closed {
                    return None;
                }
            }
            continue;
        }
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                if depth > MAX_BRACKET_DEPTH {
                    return None;
                }
                out.push(c);
                i += 1;
            }
            ')' | ']' | '}' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
                out.push(c);
                i += 1;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    if depth != 0 {
        return None;
    }
    Some(out)
}

/// Split masked code into top-level statements. `with ...:` headers absorb
/// their indented bodies as one statement (bodies are checked in order like
/// the top level); `;` at depth 0 separates statements.
fn split_statements(masked: &str) -> Vec<String> {
    let mut statements: Vec<String> = Vec::new();
    let lines: Vec<&str> = masked.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim_start();
        if indent == 0 && trimmed.starts_with("with ") && trimmed.trim_end().ends_with(':') {
            let mut block = String::from(line);
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if next.trim().is_empty() {
                    block.push('\n');
                    block.push_str(next);
                    i += 1;
                    continue;
                }
                let next_indent = next.len() - next.trim_start().len();
                if next_indent == 0 {
                    break;
                }
                block.push('\n');
                block.push_str(next);
                i += 1;
            }
            statements.push(block);
        } else if indent == 0 {
            for part in split_semicolons(line) {
                if !part.trim().is_empty() {
                    statements.push(part);
                }
            }
            i += 1;
        } else {
            // Indented line without a `with` header: dedented-continuation or
            // a nested block (def/if/for body) — the forbidden-keyword scan
            // below still applies; keep it as its own statement.
            for part in split_semicolons(line) {
                if !part.trim().is_empty() {
                    statements.push(part);
                }
            }
            i += 1;
        }
    }
    statements
}

/// Split one line on `;` at bracket depth 0.
fn split_semicolons(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut current = String::new();
    for c in line.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                current.push(c);
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            ';' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    parts.push(current);
    parts
}

/// Check one top-level statement against `bound`, extending it with the
/// names the statement binds. `false` means "may reach a process".
fn check_statement(stmt: &str, bound: &mut HashSet<String>) -> bool {
    let first_line = stmt.lines().next().unwrap_or("").trim_start();
    if first_line.starts_with("with ") {
        return check_with(stmt, bound);
    }
    if first_line.starts_with("import ") {
        return check_import(stmt, bound);
    }
    if first_line.starts_with("from ") {
        return check_import_from(stmt, bound);
    }
    // Walrus binds inside an expression: never counts as inert.
    if contains_walrus(stmt) {
        return false;
    }
    if let Some((lhs, rhs)) = split_assignment(stmt) {
        // Annotation/subscript loads on the left see the old bound; the
        // bound targets themselves are stores.
        let targets = lhs_target_names(lhs);
        if names_reach(lhs, bound, &targets) {
            return false;
        }
        let empty: HashSet<String> = HashSet::new();
        if names_reach(rhs, bound, &empty) {
            return false;
        }
        if fragment_reaches(rhs, bound) {
            return false;
        }
        bound.extend(targets);
        return true;
    }
    let targets: HashSet<String> = HashSet::new();
    if names_reach(stmt, bound, &targets) {
        return false;
    }
    if fragment_reaches(stmt, bound) {
        return false;
    }
    true
}

/// `with EXPR [as VAR], ...:` plus indented body lines checked in order.
fn check_with(stmt: &str, bound: &mut HashSet<String>) -> bool {
    let mut lines = stmt.lines();
    let Some(header) = lines.next() else {
        return false;
    };
    let header = header.trim_start();
    let header = header.trim_end();
    let Some(body) = header.strip_prefix("with ") else {
        return false;
    };
    let Some(items) = body.strip_suffix(':') else {
        return false;
    };
    let mut inner = bound.clone();
    for item in split_top_level_commas(items) {
        let (expr, var) = split_as(item.trim());
        if contains_walrus(expr) {
            return false;
        }
        let empty: HashSet<String> = HashSet::new();
        if names_reach(expr, &inner, &empty) || fragment_reaches(expr, &inner) {
            return false;
        }
        if let Some(v) = var {
            let v = v.trim();
            if !is_identifier(v) {
                return false;
            }
            inner.insert(v.to_string());
        }
    }
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        // Body lines: same statement rules, evolving inner bound. A nested
        // `with` recurses through check_statement.
        let nested = line.trim_start().to_string();
        if nested.starts_with("with ") {
            if !check_statement(&nested, &mut inner) {
                return false;
            }
            continue;
        }
        if contains_walrus(&nested) {
            return false;
        }
        if let Some((lhs, rhs)) = split_assignment(&nested) {
            let targets = lhs_target_names(lhs);
            let empty: HashSet<String> = HashSet::new();
            if names_reach(lhs, &inner, &targets)
                || names_reach(rhs, &inner, &empty)
                || fragment_reaches(rhs, &inner)
            {
                return false;
            }
            inner.extend(targets);
            continue;
        }
        let empty: HashSet<String> = HashSet::new();
        if names_reach(&nested, &inner, &empty) || fragment_reaches(&nested, &inner) {
            return false;
        }
    }
    for name in inner {
        bound.insert(name);
    }
    true
}

/// `import a [, b as c]`: every top module allowlisted; aliases bound.
fn check_import(stmt: &str, bound: &mut HashSet<String>) -> bool {
    let rest = stmt.trim_start().strip_prefix("import ").unwrap_or("").trim();
    if rest.is_empty() {
        return false;
    }
    let mut new_names = Vec::new();
    for part in split_top_level_commas(rest) {
        let (module, alias) = split_as(part.trim());
        let module = module.trim();
        if module.is_empty() || !is_dotted_name(module) {
            return false;
        }
        let top = module.split('.').next().unwrap_or("");
        if !is_inert_import(top) {
            return false;
        }
        let bound_name = alias
            .map(|a| a.trim().to_string())
            .unwrap_or_else(|| top.to_string());
        if !is_identifier(&bound_name) {
            return false;
        }
        new_names.push(bound_name);
    }
    bound.extend(new_names);
    true
}

/// `from MOD import a [, b as c]`: relative imports refused; MOD
/// allowlisted; imported names bound.
fn check_import_from(stmt: &str, bound: &mut HashSet<String>) -> bool {
    let rest = stmt.trim_start().strip_prefix("from ").unwrap_or("");
    let Some((module, names)) = rest.split_once("import ") else {
        return false;
    };
    let module = module.trim();
    if module.is_empty() || module.starts_with('.') {
        return false;
    }
    if !is_dotted_name(module) {
        return false;
    }
    let top = module.split('.').next().unwrap_or("");
    if !is_inert_import(top) {
        return false;
    }
    let names = names.trim().trim_matches(|c| c == '(' || c == ')').trim();
    if names.is_empty() || names == "*" {
        return false;
    }
    let mut new_names = Vec::new();
    for part in split_top_level_commas(names) {
        let (name, alias) = split_as(part.trim());
        let name = name.trim();
        if name.is_empty() || !is_identifier(name.split('.').next().unwrap_or("")) {
            return false;
        }
        let bound_name = alias
            .map(|a| a.trim().to_string())
            .unwrap_or_else(|| name.split('.').next().unwrap_or("").to_string());
        if !is_identifier(&bound_name) {
            return false;
        }
        new_names.push(bound_name);
    }
    bound.extend(new_names);
    true
}

/// Attribute scan over a fragment: any sink/private/introspection
/// attribute reaches a process.
fn fragment_reaches(fragment: &str, bound: &HashSet<String>) -> bool {
    if has_forbidden_keyword(fragment) {
        return true;
    }
    for attr in iter_attributes(fragment) {
        if is_sink_attribute(&attr) {
            return true;
        }
    }
    let _ = bound;
    false
}

/// Name scan: every identifier that is a load (not an attribute, keyword,
/// skip-word, kwarg name, or binding target) must be safe or already bound.
fn names_reach(fragment: &str, bound: &HashSet<String>, targets: &HashSet<String>) -> bool {
    if has_forbidden_keyword(fragment) {
        return true;
    }
    for (name, kind) in iter_names(fragment) {
        match kind {
            NameKind::Attribute | NameKind::Keyword | NameKind::Skip | NameKind::Kwarg => continue,
            NameKind::Store => continue,
            NameKind::Load => {
                if targets.contains(&name) {
                    continue;
                }
                if is_safe_builtin(&name) || bound.contains(&name) {
                    continue;
                }
                // Structural words that survived as loads are harmless.
                if SKIP_WORDS.contains(&name.as_str()) {
                    continue;
                }
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameKind {
    Load,
    Store,
    Attribute,
    Keyword,
    Skip,
    Kwarg,
}

/// Iterate identifiers with their role. An identifier after `.` is an
/// attribute; `name=` inside brackets is a kwarg name; the left of a
/// top-level `=` is a store (handled by the caller via `targets`, but also
/// marked here for expression fragments).
fn iter_names(fragment: &str) -> Vec<(String, NameKind)> {
    let chars: Vec<char> = fragment.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    // Bracket depth for kwarg detection (kwargs only inside calls).
    let mut depth: usize = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '(' || c == '[' || c == '{' {
            depth += 1;
            i += 1;
            continue;
        }
        if c == ')' || c == ']' || c == '}' {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            // Preceded by `.` (allowing space)? Attribute.
            let mut j = start;
            while j > 0 && (chars[j - 1] == ' ' || chars[j - 1] == '\t') {
                j -= 1;
            }
            if j > 0 && chars[j - 1] == '.' {
                out.push((name, NameKind::Attribute));
                continue;
            }
            if FORBIDDEN_KEYWORDS.contains(&name.as_str()) {
                out.push((name, NameKind::Keyword));
                continue;
            }
            if SKIP_WORDS.contains(&name.as_str()) {
                out.push((name, NameKind::Skip));
                continue;
            }
            // Followed by `=` (single)? Kwarg inside brackets, else store.
            let mut k = i;
            while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
                k += 1;
            }
            if k < chars.len() && chars[k] == '=' {
                let double = k + 1 < chars.len() && chars[k + 1] == '=';
                if !double {
                    if depth > 0 {
                        out.push((name, NameKind::Kwarg));
                    } else {
                        out.push((name, NameKind::Store));
                    }
                    continue;
                }
            }
            out.push((name, NameKind::Load));
            continue;
        }
        i += 1;
    }
    out
}

/// Attribute names: identifiers immediately after `.` (space allowed).
fn iter_attributes(fragment: &str) -> Vec<String> {
    let chars: Vec<char> = fragment.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '.' {
            i += 1;
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            let start = i;
            if i < chars.len() && (chars[i].is_alphabetic() || chars[i] == '_') {
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                out.push(chars[start..i].iter().collect());
                continue;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn has_forbidden_keyword(fragment: &str) -> bool {
    iter_names(fragment)
        .iter()
        .any(|(_, kind)| *kind == NameKind::Keyword)
}

/// `:=` outside strings/comments (input is already masked).
fn contains_walrus(fragment: &str) -> bool {
    fragment.contains(":=")
}

/// Split `STMT` at the first top-level single `=` (not `==`, `!=`, `<=`,
/// `>=`, `:=`). Returns `(lhs, rhs)`.
fn split_assignment(stmt: &str) -> Option<(&str, &str)> {
    let bytes: Vec<char> = stmt.chars().collect();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { ' ' };
                let next = bytes.get(i + 1).copied().unwrap_or(' ');
                if prev == '=' || prev == '!' || prev == '<' || prev == '>' || prev == ':' {
                    i += 1;
                    continue;
                }
                if next == '=' {
                    i += 1;
                    continue;
                }
                let lhs: String = bytes[..i].iter().collect();
                let rhs: String = bytes[i + 1..].iter().collect();
                // A bare `==`-less `=` at depth 0 inside `import`/`with`
                // headers is not an assignment; those are handled earlier.
                if lhs.trim().is_empty() || rhs.trim().is_empty() {
                    return None;
                }
                // Safety: find byte offsets for the split.
                let lhs_len = lhs.len();
                return Some((stmt[..lhs_len].trim(), stmt[lhs_len + 1..].trim()));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Binding targets on an assignment left side: identifiers not after a dot
/// (so `a.b = ...` binds `a`, mirroring `ast.walk` collecting the base
/// `Name`), minus structural words.
fn lhs_target_names(lhs: &str) -> HashSet<String> {
    let mut targets = HashSet::new();
    for (name, kind) in iter_names(lhs) {
        match kind {
            NameKind::Attribute | NameKind::Keyword | NameKind::Skip | NameKind::Kwarg => continue,
            NameKind::Store | NameKind::Load => {
                if name == "*" {
                    continue;
                }
                targets.insert(name);
            }
        }
    }
    targets
}

/// Split `a, b` at top-level commas.
fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let chars: Vec<char> = s.chars().collect();
    // char-index to byte-index map
    let mut byte_of = vec![0usize; chars.len() + 1];
    let mut b = 0usize;
    for (ci, ch) in chars.iter().enumerate() {
        byte_of[ci] = b;
        b += ch.len_utf8();
    }
    byte_of[chars.len()] = b;
    for (ci, ch) in chars.iter().enumerate() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..byte_of[ci]]);
                start = byte_of[ci + 1];
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Split `EXPR [as VAR]` on the last top-level `as`.
fn split_as(s: &str) -> (&str, Option<&str>) {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut pos: Option<usize> = None;
    let mut bi = 0usize;
    while bi + 4 <= bytes.len() {
        match bytes[bi] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0
            && bytes[bi..].starts_with(b" as ")
            && (bi == 0 || (!bytes[bi - 1].is_ascii_alphanumeric() && bytes[bi - 1] != b'_'))
        {
            pos = Some(bi);
        }
        bi += 1;
    }
    match pos {
        Some(p) => (s[..p].trim(), Some(s[p + 4..].trim())),
        None => (s, None),
    }
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

fn is_dotted_name(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|part| {
            !part.is_empty()
                && {
                    let mut c = part.chars();
                    let f = c.next().unwrap();
                    (f.is_alphabetic() || f == '_') && c.all(|x| x.is_alphanumeric() || x == '_')
                }
        })
}
