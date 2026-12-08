//! HX015: raw `sqlite3.connect` on the session store, ported from
//! `scripts/code_health/py_rules_sqlite.py` @ a6d60ed (90 LOC).
//!
//! Upstream is a heuristic AST checker: a `sqlite3.connect` call (after
//! import canonicalization) is flagged when its database argument names the
//! session store textually (`"state.db"` in a string, a name or attribute
//! containing `state_db`, a `read_only_db_uri(...)` call) or a local bound
//! from such an expression in the same or an enclosing scope. Limits are
//! inherited: paths arriving through other parameter names, dict/attribute
//! lookups, other functions' returns, URI strings built from plain paths, and
//! dynamic dispatch are missed; a `read_only_db_uri` over another database is
//! flagged and takes a waiver.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream walks a canonicalized Python AST (`canonical_tree` resolves
//!   `import sqlite3 as s` / `from sqlite3 import connect` and local
//!   shadowing per lexical scope). Here the same policy runs textually: a
//!   small indent-based scope tree, import-alias resolution with class-body
//!   invisibility, and paren-matched call targets. No Python parser runs in
//!   the Rust tree; multi-line calls spanning lines are read per start line.
//! - No SQLite access happens here (`rusqlite` is not used): like upstream,
//!   this module never opens a database. It only reports source line numbers.
//! - Rule metadata (id `HX015`, advisory/warn, path scope, grandfathering,
//!   waivers) lives in the check engine/config, not in this module.

use std::collections::{HashMap, HashSet};

/// Checker id in the upstream config table.
pub const CHECKER_ID: &str = "HX015";
/// Canonical callee this rule judges.
pub const CONNECT_CANONICAL: &str = "sqlite3.connect";
/// Session-store file fragment matched inside string text.
pub const STATE_FILE: &str = "state.db";
/// Name/attribute fragment matched case-insensitively on identifiers.
pub const STATE_NAME: &str = "state_db";
/// Helper whose call result counts as a session-store path.
pub const STATE_URI_HELPER: &str = "read_only_db_uri";

/// True when `expr` (call-target source text) names the session store:
/// contains `state.db`, calls `read_only_db_uri(...)`, holds an identifier
/// containing `state_db`, or holds an identifier in `tainted`.
pub fn names_state(expr: &str, tainted: &HashSet<String>) -> bool {
    if expr.contains(STATE_FILE) {
        return true;
    }
    if calls_helper(expr) {
        return true;
    }
    for ident in identifiers(expr) {
        if ident.to_lowercase().contains(STATE_NAME) {
            return true;
        }
        if tainted.contains(ident) {
            return true;
        }
    }
    false
}

fn calls_helper(expr: &str) -> bool {
    let bytes = expr.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_start(bytes[i]) {
            let mut j = i + 1;
            while j < bytes.len() && is_ident_continue(bytes[j]) {
                j += 1;
            }
            if &expr[i..j] == STATE_URI_HELPER {
                let mut k = j;
                while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'(' {
                    return true;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn identifiers(expr: &str) -> Vec<&str> {
    let bytes = expr.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_start(bytes[i]) {
            let mut j = i + 1;
            while j < bytes.len() && is_ident_continue(bytes[j]) {
                j += 1;
            }
            out.push(&expr[i..j]);
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    Module,
    Class,
    Function,
}

#[derive(Debug, Clone, Default)]
struct Scope {
    kind: ScopeKind,
    parent: Option<usize>,
    indent: isize,
    imports: HashMap<String, String>,
    others: HashSet<String>,
    assignments: Vec<(String, String)>,
}

impl Default for ScopeKind {
    fn default() -> Self {
        Self::Module
    }
}

fn indent_of(line: &str) -> isize {
    let mut n: isize = 0;
    for ch in line.chars() {
        match ch {
            ' ' => n += 1,
            '\t' => n += 8,
            _ => break,
        }
    }
    n
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_single = false;
            }
            i += 1;
        } else if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
            i += 1;
        } else if b == b'\'' {
            in_single = true;
            i += 1;
        } else if b == b'"' {
            in_double = true;
            i += 1;
        } else if b == b'#' {
            return &line[..i];
        } else {
            i += 1;
        }
    }
    line
}

fn parse_def_name_params(trimmed: &str) -> Option<(String, Vec<String>)> {
    let rest = if let Some(r) = trimmed.strip_prefix("async def ") {
        r
    } else if let Some(r) = trimmed.strip_prefix("def ") {
        r
    } else {
        return None;
    };
    let open = rest.find('(')?;
    let name = rest[..open].trim().to_string();
    if name.is_empty() {
        return None;
    }
    let after = &rest[open + 1..];
    let mut depth = 1usize;
    let mut end = None;
    let mut in_s = false;
    let mut in_d = false;
    for (i, b) in after.bytes().enumerate() {
        if in_s {
            if b == b'\'' {
                in_s = false;
            }
            continue;
        }
        if in_d {
            if b == b'"' {
                in_d = false;
            }
            continue;
        }
        match b {
            b'\'' => in_s = true,
            b'"' => in_d = true,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let params_raw = &after[..end?];
    let mut params = Vec::new();
    for part in split_top_level(params_raw) {
        let p = part.trim().trim_start_matches('*');
        let p = p.split(':').next().unwrap_or("").trim();
        let p = p.split('=').next().unwrap_or("").trim();
        if !p.is_empty() {
            params.push(p.to_string());
        }
    }
    Some((name, params))
}

fn parse_class_name(trimmed: &str) -> Option<String> {
    let rest = trimmed.strip_prefix("class ")?;
    let end = rest
        .find(|c| c == '(' || c == ':' || c == ' ')
        .unwrap_or(rest.len());
    let name = rest[..end].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn split_top_level(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let bytes = s.as_bytes();
    let mut depth_paren = 0usize;
    let mut depth_brack = 0usize;
    let mut depth_brace = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'"' => in_double = true,
            b'(' => depth_paren += 1,
            b')' => depth_paren = depth_paren.saturating_sub(1),
            b'[' => depth_brack += 1,
            b']' => depth_brack = depth_brack.saturating_sub(1),
            b'{' => depth_brace += 1,
            b'}' => depth_brace = depth_brace.saturating_sub(1),
            b',' if depth_paren == 0 && depth_brack == 0 && depth_brace == 0 => {
                parts.push(s[start..i].to_string());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(s[start..].to_string());
    parts
}

fn find_assignment(code: &str) -> Option<(String, String)> {
    let bytes = code.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => {
                in_single = true;
                i += 1;
            }
            b'"' => {
                in_double = true;
                i += 1;
            }
            b':' if i + 1 < bytes.len() && bytes[i + 1] == b'=' => {
                let left = code[..i].trim();
                let right = code[i + 2..].trim();
                return single_target(left, right);
            }
            b'=' => {
                let prev = if i > 0 { bytes[i - 1] } else { b' ' };
                let next = if i + 1 < bytes.len() {
                    bytes[i + 1]
                } else {
                    b' '
                };
                if prev == b'=' || prev == b'!' || prev == b'<' || prev == b'>' || next == b'=' {
                    i += 1;
                    continue;
                }
                let left = code[..i].trim();
                let right = code[i + 1..].trim();
                return single_target(left, right);
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

fn single_target(left: &str, right: &str) -> Option<(String, String)> {
    if left.is_empty() || right.is_empty() {
        return None;
    }
    if left.contains('(') || left.contains('[') || left.contains('{') {
        return None;
    }
    let name = left
        .rsplit(':')
        .next()
        .unwrap_or("")
        .trim()
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '_')
        .to_string();
    if name.is_empty() || !is_ident_start(name.as_bytes()[0]) {
        return None;
    }
    if name == "return" || name == "import" || name == "from" {
        return None;
    }
    Some((name, right.to_string()))
}

fn parse_imports(trimmed: &str, scope: &mut Scope) {
    if let Some(rest) = trimmed.strip_prefix("import ") {
        let mods = rest.split(',').map(str::trim).filter(|s| !s.is_empty());
        for m in mods {
            let mut parts = m.split_whitespace();
            let module = parts.next().unwrap_or("");
            let mut alias: Option<&str> = None;
            let mut last = "";
            for p in parts {
                if p == "as" {
                    continue;
                }
                last = p;
            }
            if m.contains(" as ") {
                alias = Some(last);
            }
            let top = module.split('.').next().unwrap_or(module);
            if module == "sqlite3" || top == "sqlite3" {
                let local = alias.unwrap_or(top).trim_matches(',').to_string();
                if !local.is_empty() {
                    insert_import(scope, local, "sqlite3".to_string());
                }
            } else if !module.is_empty() {
                let local = alias.unwrap_or(top).to_string();
                if !local.is_empty() {
                    scope.others.insert(local);
                }
            }
        }
    } else if let Some(rest) = trimmed.strip_prefix("from ") {
        let Some(idx) = rest.find(" import ") else {
            return;
        };
        let module = rest[..idx].trim();
        let names = rest[idx + " import ".len()..].trim();
        let names = names.trim_matches(|c| c == '(' || c == ')');
        for n in names.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if n == "*" {
                continue;
            }
            let mut parts = n.split_whitespace();
            let orig = parts.next().unwrap_or("");
            let mut alias = orig;
            let collected: Vec<&str> = n.split_whitespace().collect();
            if collected.len() >= 3 && collected[1] == "as" {
                alias = collected[2];
            }
            if module == "sqlite3" {
                insert_import(
                    scope,
                    alias.to_string(),
                    format!("sqlite3.{orig}"),
                );
            } else {
                scope.others.insert(alias.to_string());
            }
        }
    }
}

fn insert_import(scope: &mut Scope, local: String, target: String) {
    if let Some(existing) = scope.imports.get(&local) {
        if *existing != target {
            scope.others.insert(local.clone());
        }
    }
    scope.imports.insert(local, target);
}

struct Model {
    scopes: Vec<Scope>,
    line_scope: Vec<usize>,
}

fn build_model(src: &str) -> Model {
    let lines: Vec<&str> = src.lines().collect();
    let mut scopes = vec![Scope {
        kind: ScopeKind::Module,
        parent: None,
        indent: -1,
        ..Default::default()
    }];
    let mut stack: Vec<usize> = vec![0];
    let mut line_scope = vec![0usize; lines.len()];

    for (idx, raw) in lines.iter().enumerate() {
        let code = strip_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            line_scope[idx] = *stack.last().unwrap_or(&0);
            continue;
        }
        let indent = indent_of(raw);
        while stack.len() > 1 && scopes[*stack.last().unwrap()].indent >= indent {
            stack.pop();
        }
        let current = *stack.last().unwrap_or(&0);
        if let Some((name, params)) = parse_def_name_params(trimmed) {
            scopes[current].others.insert(name);
            let child = scopes.len();
            let mut scope = Scope {
                kind: ScopeKind::Function,
                parent: Some(current),
                indent,
                ..Default::default()
            };
            for p in params {
                scope.others.insert(p);
            }
            scopes.push(scope);
            line_scope[idx] = current;
            stack.push(child);
            continue;
        }
        if let Some(name) = parse_class_name(trimmed) {
            scopes[current].others.insert(name);
            let child = scopes.len();
            scopes.push(Scope {
                kind: ScopeKind::Class,
                parent: Some(current),
                indent,
                ..Default::default()
            });
            line_scope[idx] = current;
            stack.push(child);
            continue;
        }
        line_scope[idx] = current;
        if trimmed.starts_with("import ") || trimmed.starts_with("from ") {
            let mut tmp = std::mem::take(&mut scopes[current]);
            parse_imports(trimmed, &mut tmp);
            scopes[current] = tmp;
            continue;
        }
        if trimmed.starts_with("for ")
            || trimmed.starts_with("with ")
            || trimmed.starts_with("except ")
        {
            for ident in identifiers(trimmed) {
                if ident != "for" && ident != "with" && ident != "as" && ident != "except" {
                    scopes[current].others.insert(ident.to_string());
                }
            }
            continue;
        }
        if let Some((name, expr)) = find_assignment(trimmed) {
            scopes[current].others.insert(name.clone());
            scopes[current].assignments.push((name, expr));
        }
    }
    Model { scopes, line_scope }
}

fn resolve_import(name: &str, scope_idx: usize, scopes: &[Scope]) -> Option<String> {
    let mut current = Some(scope_idx);
    let mut first = true;
    while let Some(idx) = current {
        let scope = &scopes[idx];
        if first || scope.kind != ScopeKind::Class {
            if scope.others.contains(name) && !scope.imports.contains_key(name) {
                return None;
            }
            if let Some(target) = scope.imports.get(name) {
                if scope.others.contains(name) {
                    return None;
                }
                return Some(target.clone());
            }
            if scope.others.contains(name) {
                return None;
            }
        }
        first = false;
        current = scope.parent;
    }
    None
}

fn tainted_for(scope_idx: usize, scopes: &[Scope], memo: &mut HashMap<usize, HashSet<String>>) -> HashSet<String> {
    if let Some(hit) = memo.get(&scope_idx) {
        return hit.clone();
    }
    let mut chain = Vec::new();
    let mut cursor = Some(scope_idx);
    while let Some(idx) = cursor {
        if memo.contains_key(&idx) {
            break;
        }
        chain.push(idx);
        cursor = scopes[idx].parent;
    }
    let mut inherited = cursor
        .and_then(|idx| memo.get(&idx).cloned())
        .unwrap_or_default();
    chain.reverse();
    for idx in chain {
        let mut tainted = inherited.clone();
        loop {
            let mut grown = Vec::new();
            for (name, expr) in &scopes[idx].assignments {
                if !tainted.contains(name) && names_state(expr, &tainted) {
                    grown.push(name.clone());
                }
            }
            if grown.is_empty() {
                break;
            }
            for g in grown {
                tainted.insert(g);
            }
        }
        memo.insert(idx, tainted.clone());
        inherited = tainted;
    }
    memo.get(&scope_idx).cloned().unwrap_or_default()
}

fn find_call_at(code: &str, start: usize) -> Option<(String, usize)> {
    let bytes = code.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if is_ident_start(bytes[i]) {
            let mut j = i + 1;
            while j < bytes.len() && is_ident_continue(bytes[j]) {
                j += 1;
            }
            if code[i..j] == *"connect" {
                let mut k = j;
                while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'(' {
                    // Dotted callee directly before `connect`, spaces around dots allowed.
                    let mut b = i;
                    while b > 0 && (bytes[b - 1] == b' ' || bytes[b - 1] == b'\t') {
                        b -= 1;
                    }
                    let callee = if b > 0 && bytes[b - 1] == b'.' {
                        b -= 1;
                        while b > 0 && (bytes[b - 1] == b' ' || bytes[b - 1] == b'\t') {
                            b -= 1;
                        }
                        let mut s = b;
                        while s > 0 && is_ident_continue(bytes[s - 1]) {
                            s -= 1;
                        }
                        format!("{}.connect", &code[s..b])
                    } else {
                        "connect".to_string()
                    };
                    return Some((callee, k));
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    None
}

fn normalize_callee(raw: &str) -> String {
    raw.replace([' ', '\t'], "")
}

fn is_shadowed(name: &str, scope_idx: usize, scopes: &[Scope]) -> bool {
    let mut current = Some(scope_idx);
    let mut first = true;
    while let Some(idx) = current {
        let scope = &scopes[idx];
        if first || scope.kind != ScopeKind::Class {
            if scope.others.contains(name) && !scope.imports.contains_key(name) {
                return true;
            }
            if scope.imports.contains_key(name) {
                return false;
            }
        }
        first = false;
        current = scope.parent;
    }
    false
}

fn canonical_connect(callee: &str, scope_idx: usize, scopes: &[Scope]) -> bool {
    let callee = normalize_callee(callee);
    if callee.is_empty() {
        return false;
    }
    if let Some(dot) = callee.rfind('.') {
        let (head, leaf) = (&callee[..dot], &callee[dot + 1..]);
        if leaf != "connect" {
            return false;
        }
        if head.contains('.') {
            return head == "sqlite3";
        }
        if head == "sqlite3" {
            return !is_shadowed("sqlite3", scope_idx, scopes);
        }
        return resolve_import(head, scope_idx, scopes).as_deref() == Some("sqlite3");
    }
    if callee != "connect" {
        return false;
    }
    resolve_import("connect", scope_idx, scopes).as_deref() == Some("sqlite3.connect")
}

fn match_paren_end(code: &str, open: usize) -> Option<usize> {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut i = open;
    while i < bytes.len() {
        let b = bytes[i];
        if in_single {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'"' => in_double = true,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn call_target(inner: &str) -> String {
    let parts = split_top_level(inner);
    if parts.is_empty() {
        return String::new();
    }
    let first = parts[0].trim();
    if let Some(eq) = first.find('=') {
        let key = first[..eq].trim();
        let looks_like_kw = !key.is_empty()
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !first[..eq].contains('(');
        if looks_like_kw {
            for part in &parts {
                let p = part.trim();
                if let Some(eq) = p.find('=') {
                    if p[..eq].trim() == "database" {
                        return p[eq + 1..].trim().to_string();
                    }
                }
            }
            return String::new();
        }
    }
    first.to_string()
}

/// Flagged 1-based line numbers for raw `sqlite3.connect` calls on the
/// session store in `src`. Sorted, deduplicated.
pub fn untracked_state_connects(src: &str) -> Vec<usize> {
    let model = build_model(src);
    let lines: Vec<&str> = src.lines().collect();
    let mut memo: HashMap<usize, HashSet<String>> = HashMap::new();
    let mut out = Vec::new();
    for (idx, raw) in lines.iter().enumerate() {
        let code = strip_comment(raw);
        let scope_idx = model.line_scope[idx];
        let mut from = 0usize;
        while from < code.len() {
            let Some((callee, open)) = find_call_at(code, from) else {
                break;
            };
            let leaf_ok = normalize_callee(&callee)
                .rsplit('.')
                .next()
                .map_or(false, |leaf| leaf == "connect");
            from = open + 1;
            if !leaf_ok {
                continue;
            }
            if !canonical_connect(&callee, scope_idx, &model.scopes) {
                continue;
            }
            let Some(end) = match_paren_end(code, open) else {
                continue;
            };
            let inner = &code[open + 1..end];
            let target = call_target(inner);
            if target.is_empty() {
                continue;
            }
            let tainted = tainted_for(scope_idx, &model.scopes, &mut memo);
            if names_state(&target, &tainted) {
                out.push(idx + 1);
                break;
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Iterator form mirroring the upstream checker signature.
pub fn untracked_state_connect(src: &str) -> impl Iterator<Item = usize> {
    untracked_state_connects(src).into_iter()
}
