//! Generate `CONVERSION-LEDGER.md` from `tools/inventory.json`.
//! Port of the former `tools/conversion_ledger.py`; only `done` earns credit.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::root;

const FOUNDATION_ROOTS: [&str; 9] = [
    "hermes_constants",
    "hermes_logging",
    "hermes_state",
    "hermes_state_common",
    "hermes_state_portability",
    "hermes_state_schema",
    "hermes_state_search",
    "hermes_time",
    "utils",
];
const P2_ROOTS: [&str; 7] = [
    "agent",
    "batch",
    "providers",
    "run_agent",
    "tools",
    "trajectory_compressor",
    "mini_swe_runner",
];
const P3_ROOTS: [&str; 2] = ["cli", "hermes_cli"];
const P4_ROOTS: [&str; 3] = ["cron", "gateway", "plugins"];
const P5_ROOTS: [&str; 2] = ["acp_adapter", "tui_gateway"];

struct Entry {
    module: String,
    lines: u64,
    status: String,
    is_test: bool,
}

fn phase_number(phase: &str) -> usize {
    match phase {
        "P1" => 1,
        "P2" => 2,
        "P3" => 3,
        "P4" => 4,
        "P5" => 5,
        "P6" => 6,
        "oracle" => 7,
        _ => 99,
    }
}

fn phase_for(module: &str, is_test: bool) -> &'static str {
    if module.starts_with("ts:") {
        return "P6";
    }
    let mut root = module;
    if let Some(stripped) = root.strip_prefix("tests.") {
        root = stripped;
    }
    let root = root.split('.').next().unwrap_or(root);
    if FOUNDATION_ROOTS.contains(&root)
        || matches!(module, "agent.redact" | "agent.session_activity")
    {
        return "P1";
    }
    if P2_ROOTS.contains(&root) {
        return "P2";
    }
    if P3_ROOTS.contains(&root) {
        return "P3";
    }
    if P4_ROOTS.contains(&root) {
        return "P4";
    }
    if P5_ROOTS.contains(&root) {
        return "P5";
    }
    if is_test {
        "oracle"
    } else {
        "P2"
    }
}

fn status_label(status: &str) -> String {
    match status {
        "done" => "✅ done".to_string(),
        "partial" => "🟡 partial".to_string(),
        "missing" => "⬜ missing".to_string(),
        other => format!("❔ {other}"),
    }
}

fn action_for(status: &str, is_test: bool) -> &'static str {
    match status {
        "done" => "Maintain parity evidence; no remaining task in this row.",
        "partial" if is_test => "Close the documented oracle gap and promote to done.",
        "partial" => "Close every documented seam, add parity evidence, then promote to done.",
        "missing" if is_test => {
            "Read the upstream test; add the matching Rust parity coverage and evidence."
        }
        _ => {
            "Read upstream module + tests; write tests first, implement, audit, build, test, ledger, commit."
        }
    }
}

fn pct(done: u64, total: u64) -> String {
    let value = if total == 0 {
        100.0
    } else {
        100.0 * done as f64 / total as f64
    };
    format!("{value:.2}%")
}

fn commas(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn load(path: &Path) -> Result<(Vec<Entry>, String, String), String> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let data: Value =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    let generated_at = data
        .get("generated_at")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let generated_from = data
        .get("generated_from")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let modules = data
        .get("modules")
        .and_then(Value::as_object)
        .ok_or_else(|| "inventory is missing modules".to_string())?;
    let mut entries = Vec::with_capacity(modules.len());
    for (module, value) in modules {
        entries.push(Entry {
            module: module.clone(),
            lines: value.get("lines").and_then(Value::as_u64).unwrap_or(0),
            status: value
                .get("port_status")
                .and_then(Value::as_str)
                .unwrap_or("missing")
                .to_string(),
            is_test: value
                .get("is_test")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    entries.sort_by(|a, b| a.module.cmp(&b.module));
    Ok((entries, generated_at, generated_from))
}

fn render(entries: &[Entry], generated_at: &str, generated_from: &str) -> String {
    let all_done = entries.iter().filter(|e| e.status == "done").count() as u64;
    let all_partial = entries.iter().filter(|e| e.status == "partial").count() as u64;
    let all_missing = entries.iter().filter(|e| e.status == "missing").count() as u64;
    let prod: Vec<&Entry> = entries.iter().filter(|e| !e.is_test).collect();
    let prod_done = prod.iter().filter(|e| e.status == "done").count() as u64;
    let prod_partial = prod.iter().filter(|e| e.status == "partial").count() as u64;
    let prod_missing = prod.iter().filter(|e| e.status == "missing").count() as u64;
    let all_lines: u64 = entries.iter().map(|e| e.lines).sum();
    let prod_lines: u64 = prod.iter().map(|e| e.lines).sum();
    let done_lines: u64 = entries
        .iter()
        .filter(|e| e.status == "done")
        .map(|e| e.lines)
        .sum();
    let done_prod_lines: u64 = prod
        .iter()
        .filter(|e| e.status == "done")
        .map(|e| e.lines)
        .sum();

    let partials: Vec<&Entry> = prod
        .iter()
        .copied()
        .filter(|e| e.status == "partial")
        .collect();
    let mut missing_prod: Vec<&Entry> = prod
        .iter()
        .copied()
        .filter(|e| e.status == "missing")
        .collect();
    missing_prod.sort_by(|a, b| {
        phase_number(phase_for(&a.module, false))
            .cmp(&phase_number(phase_for(&b.module, false)))
            .then_with(|| b.lines.cmp(&a.lines))
            .then_with(|| a.module.cmp(&b.module))
    });

    let mut lines: Vec<String> = Vec::new();
    lines.push("# Hermes Agent → Hermes Agent Rust Conversion Ledger".to_string());
    lines.push(String::new());
    lines.push(format!(
        "**Current strict completion: {} of all tracked upstream modules ({}/{}).**",
        pct(all_done, entries.len() as u64),
        all_done,
        entries.len()
    ));
    lines.push(format!(
        "Production-only strict completion: **{}** ({}/{} production modules).",
        pct(prod_done, prod.len() as u64),
        prod_done,
        prod.len()
    ));
    lines.push(String::new());
    lines.push(
        "> This file is generated from `tools/inventory.json`; update the source ledger in \
`tools/port_status.json`, regenerate the inventory, then run `cargo run -q -p xtask -- ledger`. \
Only `done` counts toward the percentage. `partial` is intentionally zero credit until its stated \
parity seams are closed. AGENTS: generated-only — query JSON summaries per AGENTS.md §2; never \
read this file whole."
            .to_string(),
    );
    lines.push(String::new());
    lines.push("## Current state".to_string());
    lines.push(String::new());
    lines.push("| Scope | Done | Partial | Missing | Strict completion | Lines |".to_string());
    lines.push("|---|---:|---:|---:|---:|---:|".to_string());
    lines.push(format!(
        "| All tracked modules | {} | {} | {} | {} | {}/{} done LOC |",
        all_done,
        all_partial,
        all_missing,
        pct(all_done, entries.len() as u64),
        commas(done_lines),
        commas(all_lines)
    ));
    lines.push(format!(
        "| Production modules | {} | {} | {} | {} | {}/{} done LOC |",
        prod_done,
        prod_partial,
        prod_missing,
        pct(prod_done, prod.len() as u64),
        commas(done_prod_lines),
        commas(prod_lines)
    ));
    lines.push(String::new());
    lines.push(format!(
        "Inventory source: `{generated_from}` at `{generated_at}`."
    ));
    lines.push(String::new());
    lines.push("## Definition of 100.00%".to_string());
    lines.push(String::new());
    lines.push("The conversion is complete only when all of these are true:".to_string());
    lines.push(String::new());
    lines.push(
        "1. Every row below is `✅ done`; no production or oracle module remains `partial` or `missing`."
            .to_string(),
    );
    lines.push(
        "2. Each production module has Rust behavior, upstream-derived parity tests, and a line-by-line review of errors, fail-open paths, precedence, caching, and lifecycle semantics."
            .to_string(),
    );
    lines.push(
        "3. Each upstream test/oracle row has equivalent Rust coverage or an explicit, resolved reason why the behavior is covered elsewhere; no ignored test hides a parity gap."
            .to_string(),
    );
    lines.push(
        "4. `cargo build --workspace` and `cargo test --workspace` are green, with the exact commands and evidence tier recorded in `PLAN.md`."
            .to_string(),
    );
    lines.push(
        "5. All intentional divergences have been removed or explicitly signed off; config/provider/gateway/platform seams are wired, not merely injectable placeholders."
            .to_string(),
    );
    lines.push(
        "6. `PLAN.md`, `tools/port_status.json`, `tools/inventory.json`, and this ledger agree, and every logical unit is committed and pushed."
            .to_string(),
    );
    lines.push(String::new());
    lines.push("## Active partial modules".to_string());
    lines.push(String::new());
    if partials.is_empty() {
        lines.push("None.".to_string());
    } else {
        lines.push("| Module | Phase | Upstream LOC | Required closure |".to_string());
        lines.push("|---|---|---:|---|".to_string());
        for entry in partials {
            lines.push(format!(
                "| `{}` | {} | {} | Close the module-specific seam documented in `PLAN.md` and its Rust module doc. |",
                entry.module,
                phase_for(&entry.module, entry.is_test),
                commas(entry.lines)
            ));
        }
    }
    lines.push(String::new());
    lines.push("## Recommended next production units".to_string());
    lines.push(String::new());
    lines.push(
        "Work bottom-up by phase. The list is regenerated from missing production rows, with the current phase and largest modules first; completing a different unit is valid when its dependency boundary is better prepared."
            .to_string(),
    );
    lines.push(String::new());
    lines.push("| Order | Module | Phase | Upstream LOC | Task |".to_string());
    lines.push("|---:|---|---|---:|---|".to_string());
    for (order, entry) in missing_prod.iter().take(20).enumerate() {
        lines.push(format!(
            "| {} | `{}` | {} | {} | TDD against upstream module/tests, implement, review, build/test, update ledger, commit. |",
            order + 1,
            entry.module,
            phase_for(&entry.module, entry.is_test),
            commas(entry.lines)
        ));
    }
    lines.push(String::new());
    lines.push("## Operating protocol".to_string());
    lines.push(String::new());
    lines.push(
        "1. Load this file, `PLAN.md` §5, `tools/inventory.json`, and the session log; take the next dependency-safe row."
            .to_string(),
    );
    lines.push(
        "2. Read the pinned upstream module and its tests. Write Rust parity tests first and label each `unit`, `mock`, or `live`."
            .to_string(),
    );
    lines.push(
        "3. Implement exact behavior. Keep `// PARITY:` references and document every intentional divergence in code and `PLAN.md`."
            .to_string(),
    );
    lines.push(
        "4. Run `cargo build --workspace` and `cargo test --workspace`; never record a red commit."
            .to_string(),
    );
    lines.push(
        "5. Set the module status in `tools/port_status.json`, run `cargo run -q -p xtask -- inventory .upstream-pin/a6d60ed --out tools/inventory.json`, then run `cargo run -q -p xtask -- ledger`."
            .to_string(),
    );
    lines.push(
        "6. Commit one logical module at most per commit and push it; append the exact evidence and next unit to `PLAN.md` §7."
            .to_string(),
    );
    lines.push(String::new());
    lines.push("## Complete upstream module task ledger".to_string());
    lines.push(String::new());
    lines.push(
        "Every upstream Python module in the inventory has one row. Production rows are conversion tasks; test rows are parity-oracle tasks. A test row is not silently treated as complete merely because a production port exists."
            .to_string(),
    );
    lines.push(String::new());
    lines.push(
        "| Module task | Kind | Phase | Upstream LOC | Status | Remaining action |".to_string(),
    );
    lines.push("|---|---|---|---:|---|---|".to_string());
    for entry in entries {
        let kind = if entry.is_test {
            "oracle/test"
        } else {
            "production"
        };
        lines.push(format!(
            "| `{}` | {} | {} | {} | {} | {} |",
            entry.module,
            kind,
            phase_for(&entry.module, entry.is_test),
            commas(entry.lines),
            status_label(&entry.status),
            action_for(&entry.status, entry.is_test)
        ));
    }
    lines.push(String::new());
    lines.push("---".to_string());
    lines.push(String::new());
    lines.push(
        "Generated by `cargo run -q -p xtask -- ledger`; do not hand-edit the generated rows."
            .to_string(),
    );
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

fn parse_args(args: &[String]) -> Result<(PathBuf, PathBuf, bool), String> {
    let mut inventory = root().join("tools/inventory.json");
    let mut output = root().join("CONVERSION-LEDGER.md");
    let mut refresh = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--refresh" => {
                refresh = true;
                index += 1;
            }
            "--inventory" => {
                inventory = PathBuf::from(
                    args.get(index + 1)
                        .ok_or_else(|| "--inventory requires a path".to_string())?,
                );
                index += 2;
            }
            "--output" => {
                output = PathBuf::from(
                    args.get(index + 1)
                        .ok_or_else(|| "--output requires a path".to_string())?,
                );
                index += 2;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok((inventory, output, refresh))
}

pub fn run(args: &[String]) -> i32 {
    let (inventory, output, refresh) = match parse_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };
    if refresh {
        let pin = root().join(".upstream-pin/a6d60ed");
        if !pin.is_dir() {
            eprintln!(
                "ledger refresh: pinned tree missing at {} (create the a6d60ed pin first)",
                pin.display()
            );
            return 1;
        }
        let status = crate::inventory::run(&[
            pin.to_string_lossy().into_owned(),
            "--out".to_string(),
            inventory.to_string_lossy().into_owned(),
        ]);
        if status != 0 {
            eprintln!("ledger refresh: inventory regeneration failed ({status})");
            return status;
        }
    }
    let (entries, generated_at, generated_from) = match load(&inventory) {
        Ok(loaded) => loaded,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    let text = render(&entries, &generated_at, &generated_from);
    if let Err(error) = fs::write(&output, text) {
        eprintln!("cannot write {}: {error}", output.display());
        return 1;
    }
    let done = entries.iter().filter(|e| e.status == "done").count() as u64;
    println!(
        "wrote {} ({} module rows; {} strict completion)",
        output.display(),
        entries.len(),
        pct(done, entries.len() as u64)
    );
    0
}
