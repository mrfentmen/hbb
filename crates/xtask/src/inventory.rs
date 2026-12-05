//! Regenerate `tools/inventory.json` from an upstream Hermes Agent checkout.
//! Port of the former `tools/inventory.py`; output is Python-compatible JSON
//! with one-space indentation.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Local;
use regex::Regex;
use serde_json::{json, Map, Value};

use crate::root;

const EXCLUDE_DIRS: [&str; 6] = [".git", "node_modules", ".venv", "venv", "web", "website"];
const TS_EXTS: [&str; 8] = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];
const TS_SCOPE_DIRS: [&str; 2] = ["apps", "tests-js"];
const TS_SKIP_PARTS: [&str; 11] = [
    "__fixtures__",
    "e2e",
    "pr-assets",
    "public",
    "diag-",
    "perf",
    "repro",
    "rehearsal",
    "click-session",
    "connector-rehearsal",
    "find-in-page-native-fixture",
];
const TS_SKIP_SUFFIX: [&str; 10] = [
    ".d.ts",
    ".d.mts",
    ".d.cts",
    ".e2e.ts",
    ".e2e.mts",
    ".e2e.mjs",
    ".e2e.js",
    ".test.mjs",
    ".test.cjs",
    ".min.js",
];
const TS_ORACLE_HINTS: [&str; 3] = ["test-harness", "test-utils", "test-desktop"];
const TOP_PKGS: [&str; 8] = [
    "agent",
    "gateway",
    "hermes_cli",
    "plugins",
    "tools",
    "cron",
    "acp_adapter",
    "tui_gateway",
];

struct Found {
    mods: Vec<(String, usize)>,
    imports: HashMap<String, BTreeSet<String>>,
    tests: HashSet<String>,
    ts_mods: Vec<String>,
    ts_lines: HashMap<String, usize>,
}

fn is_ts_test(stem: &str, rel: &[String]) -> bool {
    let test_suffix = Regex::new(r"(^|\.)(test|spec)(\.[a-z]+)?$").expect("ts test regex");
    test_suffix.is_match(stem)
        || rel.iter().any(|part| part == "__tests__" || part == "e2e")
        || TS_ORACLE_HINTS.iter().any(|hint| stem.contains(hint))
}

fn is_ts_skip(parts: &[String], filename: &str) -> bool {
    parts
        .iter()
        .any(|part| TS_SKIP_PARTS.contains(&part.as_str()) || part.starts_with("diag-"))
        || TS_SKIP_SUFFIX
            .iter()
            .any(|suffix| filename.ends_with(suffix))
}

fn python_line_count(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' {
            count += 1;
            if index + 1 < bytes.len() && bytes[index + 1] == b'\n' {
                index += 1;
            }
        } else if bytes[index] == b'\n' {
            count += 1;
        }
        index += 1;
    }
    if !bytes.is_empty() && !matches!(bytes[bytes.len() - 1], b'\n' | b'\r') {
        count += 1;
    }
    count
}

fn walk(
    root: &Path,
    dir: &Path,
    found: &mut Found,
    seen_py: &mut HashSet<String>,
    import_re: &Regex,
) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    // Match os.walk: files in filesystem order, then child directories.
    let mut files = Vec::new();
    let mut directories = Vec::new();
    for path in paths {
        if path.is_dir() {
            directories.push(path);
        } else {
            files.push(path);
        }
    }
    for path in files.into_iter().chain(directories) {
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(name) => name.to_string(),
            None => continue,
        };
        if path.is_dir() {
            if EXCLUDE_DIRS.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            walk(root, &path, found, seen_py, import_re);
            continue;
        }
        let rel_dir = path
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .unwrap_or(Path::new(""));
        let rel: Vec<String> = rel_dir
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let text = String::from_utf8_lossy(&bytes);
        if name.ends_with(".py") {
            let stem = &name[..name.len() - 3];
            let module = if rel.is_empty() {
                stem.to_string()
            } else {
                let mut parts = rel.clone();
                parts.push(stem.to_string());
                parts.join(".")
            };
            let lines = python_line_count(&text);
            found.mods.push((module.clone(), lines));
            seen_py.insert(module.clone());
            if rel
                .iter()
                .chain(std::iter::once(&name))
                .any(|part| part == "tests" || part.starts_with("test_"))
            {
                found.tests.insert(module.clone());
            }
            let mut refs = BTreeSet::new();
            for cap in import_re.captures_iter(&text) {
                let target = cap.get(1).or_else(|| cap.get(2)).map(|m| m.as_str());
                if let Some(target) = target {
                    let top = target.split('.').next().unwrap_or(target);
                    if seen_py.contains(top) && top != module {
                        refs.insert(target.to_string());
                    }
                }
            }
            found.imports.insert(module, refs);
            continue;
        }
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let root_part = rel.first().map(String::as_str).unwrap_or("");
        if TS_SCOPE_DIRS.contains(&root_part) && TS_EXTS.contains(&ext.as_str()) {
            if is_ts_skip(&rel, &name) {
                continue;
            }
            let stem = name.strip_suffix(&ext).unwrap_or(&name);
            let module = if rel.is_empty() {
                format!("ts:{stem}")
            } else {
                format!("ts:{}.{}", rel.join("."), stem)
            };
            if !found.ts_lines.contains_key(&module) {
                found.ts_mods.push(module.clone());
            }
            found
                .ts_lines
                .insert(module.clone(), python_line_count(&text));
            if is_ts_test(stem, &rel) {
                found.tests.insert(module);
            }
        }
    }
}

fn package_of(module: &str) -> String {
    if module.starts_with("ts:apps.desktop") {
        return "desktop".to_string();
    }
    if module.starts_with("ts:apps.") {
        return "ts:apps.shared+installer".to_string();
    }
    if module.starts_with("ts:") {
        return "ts:web+tui+tests".to_string();
    }
    let parts: Vec<&str> = module.split('.').collect();
    if parts.len() == 1 {
        return parts[0].to_string();
    }
    if TOP_PKGS.contains(&parts[0]) {
        parts[0].to_string()
    } else {
        format!("{}.{}", parts[0], parts[1])
    }
}

fn load_overlay(path: &Path) -> HashMap<String, String> {
    let mut overlay = HashMap::new();
    let Ok(text) = fs::read_to_string(path) else {
        return overlay;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        return overlay;
    };
    for (module, value) in map {
        let status = value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("missing")
            .to_string();
        overlay.insert(module, status);
    }
    overlay
}

fn write_json(value: &Value, level: usize, out: &mut String) {
    match value {
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            let count = map.len();
            for (index, (key, child)) in map.iter().enumerate() {
                out.push_str(&" ".repeat(level + 1));
                out.push_str(&serde_json::to_string(key).expect("json key"));
                out.push_str(": ");
                write_json(child, level + 1, out);
                if index + 1 < count {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level));
            out.push('}');
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (index, child) in items.iter().enumerate() {
                out.push_str(&" ".repeat(level + 1));
                write_json(child, level + 1, out);
                if index + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(level));
            out.push(']');
        }
        Value::String(text) => {
            out.push_str(&serde_json::to_string(text).expect("json string"));
        }
        other => out.push_str(&other.to_string()),
    }
}

fn parse_args(args: &[String]) -> Result<(PathBuf, PathBuf), String> {
    let upstream = args.first().ok_or_else(|| {
        "usage: xtask inventory <upstream> [--out tools/inventory.json]".to_string()
    })?;
    let mut out = root().join("tools/inventory.json");
    let mut index = 1;
    while index < args.len() {
        if args[index] == "--out" {
            let path = args
                .get(index + 1)
                .ok_or_else(|| "--out requires a path".to_string())?;
            out = PathBuf::from(path);
            index += 2;
        } else {
            return Err(format!("unknown argument: {}", args[index]));
        }
    }
    Ok((PathBuf::from(upstream), out))
}

pub fn run(args: &[String]) -> i32 {
    let (upstream_arg, out) = match parse_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };
    let upstream = match upstream_arg.canonicalize() {
        Ok(path) if path.is_dir() => path,
        _ => {
            eprintln!(
                "upstream checkout does not exist: {}",
                upstream_arg.display()
            );
            return 2;
        }
    };
    let import_re = Regex::new(r"(?m)^\s*(?:from\s+([\w.]+)\s+import|import\s+([\w.]+))")
        .expect("import regex");
    let mut found = Found {
        mods: Vec::new(),
        imports: HashMap::new(),
        tests: HashSet::new(),
        ts_mods: Vec::new(),
        ts_lines: HashMap::new(),
    };
    let mut seen_py = HashSet::new();
    walk(&upstream, &upstream, &mut found, &mut seen_py, &import_re);

    let mut mods = found.mods;
    let mut line_of: HashMap<String, usize> = mods.iter().cloned().collect();
    for module in found.ts_mods {
        let lines = found.ts_lines.get(&module).copied().unwrap_or(0);
        line_of.insert(module.clone(), lines);
        mods.push((module, lines));
    }

    let overlay_path = out
        .parent()
        .map(|p| p.join("port_status.json"))
        .unwrap_or_else(|| PathBuf::from("port_status.json"));
    let overlay = load_overlay(&overlay_path);

    mods.sort_by_key(|entry| std::cmp::Reverse(entry.1));

    let mut packages: Vec<(String, usize, usize, Map<String, Value>)> = Vec::new();
    let mut package_index: HashMap<String, usize> = HashMap::new();
    let mut inventory = Map::new();

    for (module, lines) in &mods {
        let status = overlay
            .get(module)
            .cloned()
            .unwrap_or_else(|| "missing".to_string());
        let imports = found
            .imports
            .get(module)
            .map(|refs| refs.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        inventory.insert(
            module.clone(),
            json!({
                "lines": lines,
                "imports": imports,
                "port_status": status,
                "is_test": found.tests.contains(module),
            }),
        );

        let package = package_of(module);
        let index = match package_index.get(&package) {
            Some(index) => *index,
            None => {
                let index = packages.len();
                package_index.insert(package.clone(), index);
                let mut status_map = Map::new();
                status_map.insert("missing".to_string(), json!(0));
                packages.push((package.clone(), 0, 0, status_map));
                index
            }
        };
        let entry = &mut packages[index];
        entry.1 += lines;
        entry.2 += 1;
        let count = entry.3.get(&status).and_then(Value::as_u64).unwrap_or(0);
        entry.3.insert(status, json!(count + 1));
    }

    let total_modules = inventory.len();
    let total_lines: usize = line_of.values().sum();
    let prod_modules = inventory
        .values()
        .filter(|value| !value["is_test"].as_bool().unwrap_or(false))
        .count();
    let prod_lines: usize = inventory
        .values()
        .filter(|value| !value["is_test"].as_bool().unwrap_or(false))
        .map(|value| value["lines"].as_u64().unwrap_or(0) as usize)
        .sum();
    let mut status_counts = Map::new();
    let mut prod_status_counts = Map::new();
    for status in ["done", "partial", "missing"] {
        let count = inventory
            .values()
            .filter(|value| value["port_status"] == status)
            .count();
        let prod_count = inventory
            .values()
            .filter(|value| {
                value["port_status"] == status && !value["is_test"].as_bool().unwrap_or(false)
            })
            .count();
        status_counts.insert(status.to_string(), json!(count));
        prod_status_counts.insert(status.to_string(), json!(prod_count));
    }
    let mut packages_json = Map::new();
    for (name, lines, modules, status) in packages {
        packages_json.insert(
            name,
            json!({"lines": lines, "modules": modules, "status": status}),
        );
    }
    let summary = json!({
        "modules": total_modules,
        "total_lines": total_lines,
        "production_modules": prod_modules,
        "production_lines": prod_lines,
        "status_counts": status_counts,
        "prod_status_counts": prod_status_counts,
        "packages": packages_json,
    });
    let output = json!({
        "generated_from": upstream.to_string_lossy(),
        "generated_at": Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "summary": summary,
        "modules": inventory,
    });

    let mut text = String::new();
    write_json(&output, 0, &mut text);
    if let Some(parent) = out.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            eprintln!("cannot create {}: {error}", parent.display());
            return 1;
        }
    }
    if let Err(error) = fs::write(&out, text) {
        eprintln!("cannot write {}: {error}", out.display());
        return 1;
    }
    println!(
        "modules={total_modules} total_lines={total_lines} prod={prod_modules}/{prod_lines} status={{'done': {}, 'partial': {}, 'missing': {}}}",
        status_counts.get("done").and_then(Value::as_u64).unwrap_or(0),
        status_counts
            .get("partial")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        status_counts
            .get("missing")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    );
    0
}
