//! Log setup-pm's cache restore results and save policy without traversing cache trees.
//!
//! PARITY: `scripts/ci/pm_cache_log.py` @ a6d60ed (31 LOC, ported 1:1).
//!
//! Upstream reads the action's `inputs` and `steps` JSON objects plus the scope
//! (GITHUB_REF) and prints one `[setup-pm cache]` line per family
//! (`tools`, `uv`/`python`, `<node-pm>`/`node`). For each family it picks the
//! first registered cache step (`{name}-cache`, then `{name}-cache-restore`)
//! whose `outcome` is neither missing nor `"skipped"`, reports that outcome,
//! the step's `cache-hit` output, the save policy derived from
//! `save-{name}-cache`, and the producer step's cache path.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream indexes `inputs["node-package-manager"]` and the per-PM output
//!   key directly, so a missing/unknown package manager raises `KeyError`.
//!   Here a missing manager defaults to `""` and an unknown one (`node_pm`
//!   outside `npm`/`pnpm`) logs the node family with an empty path instead
//!   of raising.
//! - Outcomes, hits, and paths are strings in the GitHub steps context.
//!   Non-string JSON scalars get a Python-style repr (`True`/`False`/number);
//!   containers are stringified, not Python-repr'd (unreachable in practice).
//! - Printing is split out: [`log_lines`] is the pure oracle-tested core and
//!   [`log_caches`] prints the lines to stdout with a flush, mirroring
//!   upstream's `print(..., flush=True)`.

use serde_json::Value;

/// Producer output key holding the cache path for a Node package manager.
pub fn node_cache_output(node_package_manager: &str) -> Option<&'static str> {
    match node_package_manager {
        "npm" => Some("npm-cache-path"),
        "pnpm" => Some("pnpm-store-path"),
        _ => None,
    }
}

/// A step counts as a restore receipt when its `outcome` is present and not
/// `"skipped"` (mirrors `step.get("outcome") not in (None, "skipped")`).
fn is_usable_outcome(step: &Value) -> bool {
    match step.get("outcome") {
        None | Some(Value::Null) => false,
        Some(Value::String(outcome)) => outcome != "skipped",
        Some(_) => true,
    }
}

/// First registered cache step for `name`: `{name}-cache`, then
/// `{name}-cache-restore`. `None` means "not-registered" upstream.
pub fn select_step<'a>(steps: &'a Value, name: &str) -> Option<&'a Value> {
    for key in [format!("{name}-cache"), format!("{name}-cache-restore")] {
        if let Some(step) = steps.get(key.as_str()) {
            if is_usable_outcome(step) {
                return Some(step);
            }
        }
    }
    None
}

/// Save policy for a family: `"not-registered"` when no cache step exists,
/// `"disabled"` when `save-{name}-cache == "false"`, else `"on-success"`.
pub fn save_policy(inputs: &Value, name: &str, registered: bool) -> &'static str {
    if !registered {
        return "not-registered";
    }
    let key = format!("save-{name}-cache");
    if inputs.get(key.as_str()).and_then(Value::as_str) == Some("false") {
        "disabled"
    } else {
        "on-success"
    }
}

/// Restore outcome of the selected step, defaulting to `"skipped"`.
fn outcome_of(selected: Option<&Value>) -> &str {
    selected
        .and_then(|step| step.get("outcome"))
        .and_then(Value::as_str)
        .unwrap_or("skipped")
}

/// Python `repr()` for a short display string: single quotes with `\`,
/// `'`, newline, carriage-return, tab, and other ASCII-control escapes.
pub fn python_repr(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        match ch {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Python-style `repr` of an optional JSON scalar: missing/null renders as
/// `''` (mirrors upstream's `.get(..., "")` default), strings are
/// single-quoted, booleans use `True`/`False`, numbers print as-is.
pub fn value_repr(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "''".to_string(),
        Some(Value::String(text)) => python_repr(text),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(other) => python_repr(&other.to_string()),
    }
}

/// Render one `[setup-pm cache]` line. `hit_repr` and `path_repr` are already
/// `repr`'d (see [`value_repr`]); every other field prints verbatim.
pub fn format_cache_line(
    family: &str,
    outcome: &str,
    hit_repr: &str,
    policy: &str,
    path_repr: &str,
    scope: &str,
) -> String {
    format!(
        "[setup-pm cache] {family}: restore={outcome}, \
         cache-hit={hit_repr}, save={policy}, path={path_repr}, scope={scope}"
    )
}

/// Output of one cache family: the `steps` id holding the restore receipt,
/// the `steps` id producing the cache path, and that producer's output key.
fn output_of<'a>(steps: &'a Value, producer: &str, output: &str) -> Option<&'a Value> {
    steps.get(producer)?.get("outputs")?.get(output)
}

/// The three log lines for `inputs`/`steps` in `scope`, in upstream order:
/// `tools`, `uv`, then the configured Node package manager.
pub fn log_lines(inputs: &Value, steps: &Value, scope: &str) -> Vec<String> {
    let node = inputs
        .get("node-package-manager")
        .and_then(Value::as_str)
        .unwrap_or("");
    let node_output = node_cache_output(node).unwrap_or("");
    let families = [
        ("tools", "tools", "prepare", "store"),
        ("uv", "python", "install", "uv-cache-path"),
        (node, "node", "install", node_output),
    ];
    families
        .iter()
        .map(|(family, name, producer, output)| {
            let selected = select_step(steps, name);
            let outcome = outcome_of(selected);
            let hit = value_repr(
                selected
                    .and_then(|step| step.get("outputs"))
                    .and_then(|outputs| outputs.get("cache-hit")),
            );
            let policy = save_policy(inputs, name, selected.is_some());
            let path = value_repr(output_of(steps, producer, output));
            format_cache_line(family, outcome, &hit, policy, &path, scope)
        })
        .collect()
}

/// Print the log lines to stdout with a flush (mirrors upstream's
/// `print(..., flush=True)`; the native post action reports exact-hit skips,
/// archive sizes, and upload failures later — these lines are policy only).
pub fn log_caches(inputs: &Value, steps: &Value, scope: &str) {
    for line in log_lines(inputs, steps, scope) {
        println!("{line}");
    }
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
}
