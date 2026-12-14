//! Repository guard `review_status` publishing, ported from
//! `scripts/ci/review_status.py` @ a6d60ed.
//!
//! PARITY: `scripts/ci/review_status.py` @ a6d60ed (137 LOC, ported 1:1).
//!
//! A guard step publishes one `review_status=<json>` line to `$GITHUB_OUTPUT`
//! and, for `scripts/ci/live_comment.py`, to
//! `$RUNNER_TEMP/review-status/<artifact>/review-status.json`, which
//! `repo-guards.yml` uploads as the `review-status-<artifact>` artifact.
//! `emit` publishes one `action_required` result carrying the check's report
//! file as its detail when the check's flag variable is `true`, else `[]`.
//! `merge` concatenates the env-held lists into the artifact file only.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `emit`/`merge`/`publish` read `os.environ` directly and raise
//!   `KeyError` on a missing `GITHUB_OUTPUT`/`RUNNER_TEMP`; here those paths
//!   go through [`publish`] which returns `Err` naming the missing variable.
//! - Upstream `emit` reads the report with `encoding="utf-8-sig"` (strict,
//!   one leading BOM stripped); [`read_report_text`] strips one leading UTF-8
//!   BOM the same way and rejects invalid UTF-8 instead of decoding lossily.
//! - `compact=False` spacing mirrors `json.dumps` default separators
//!   (`", "`/`": "` outside strings); float formatting is not mirrored
//!   because statuses only hold strings, lists, and dicts.
//! - `ascii_only=True` escapes non-ASCII as `\uXXXX` (surrogate pairs above
//!   `U+FFFF`), matching `ensure_ascii=True`; control-character short
//!   escapes (`\n`, `\t`, …) follow `serde_json` and match `json.dumps` for
//!   the string-only payloads this module publishes.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// One guard check's report contract: `flag_env` is set to `"true"` by the
/// step that produced `report` (a file under `$RUNNER_TEMP` whose text
/// becomes the result's detail). Mirrors the upstream `Finding` dataclass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finding {
    pub flag_env: &'static str,
    pub report: &'static str,
    pub artifact: Option<&'static str>,
    pub source: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub how_to_fix: &'static str,
    pub compact: bool,
}

pub static PROMPT_SURFACE: Finding = Finding {
    flag_env: "CHANGED",
    report: "prompt-surface.md",
    artifact: Some("prompt-surface"),
    source: "prompt-surface",
    title: "Prompt surface changed",
    summary: "This PR changes the system prompt or tool schemas every session sends.",
    how_to_fix: "Read the rendered change below (full text under tests/fixtures/prompt_surface/ in the Files tab). Merging needs a hermes-agent-core approval.",
    compact: false,
};

pub static LOCKFILE_DIFF: Finding = Finding {
    flag_env: "CHANGED",
    report: "lockfile-diff.md",
    artifact: Some("lockfile-diff"),
    source: "lockfile-diff",
    title: "JS lockfiles",
    summary: "Locked JS dependency versions changed.",
    how_to_fix: "Verify the version changes are expected. Lockfile changes need a hermes-agent-core review.",
    compact: true,
};

pub static SUPPLY_CHAIN_SCAN: Finding = Finding {
    flag_env: "FOUND",
    report: "supply-chain-findings.md",
    artifact: None,
    source: "supply chain",
    title: "Critical supply chain risk",
    summary: "Critical supply chain risk patterns detected in this PR.",
    how_to_fix: "Review the flagged code carefully. If it is a false positive, narrow the pattern in scripts/ci/scan_supply_chain.py.",
    compact: false,
};

pub static DEPENDENCY_BOUNDS: Finding = Finding {
    flag_env: "FOUND",
    report: "supply-chain-unbounded.txt",
    artifact: None,
    source: "supply chain",
    title: "Unbounded PyPI dependencies",
    summary: "This PR adds PyPI dependencies without upper bounds.",
    how_to_fix: "Add a `<next_major` upper bound, e.g. `\"package>=1.2.0,<2\"`. See CONTRIBUTING.md dependency pinning policy.",
    compact: false,
};

/// Look up a check by name (`emit <check>` takes the sorted keys).
pub fn finding(check: &str) -> Option<&'static Finding> {
    match check {
        "prompt-surface" => Some(&PROMPT_SURFACE),
        "lockfile-diff" => Some(&LOCKFILE_DIFF),
        "supply-chain-scan" => Some(&SUPPLY_CHAIN_SCAN),
        "dependency-bounds" => Some(&DEPENDENCY_BOUNDS),
        _ => None,
    }
}

/// `sorted(FINDINGS)` upstream: the valid `emit <check>` values.
pub fn finding_names() -> Vec<&'static str> {
    vec!["dependency-bounds", "lockfile-diff", "prompt-surface", "supply-chain-scan"]
}

/// Upstream `emit` gate: the report publishes only when the flag is `"true"`.
pub fn should_emit(flag_value: &str) -> bool {
    flag_value == "true"
}

/// One `[{source, results: [action_required …]}]` status value. Key order
/// matches upstream dict insertion: `kind, title, summary, [detail],
/// how_to_fix` inside the result, `source` before `results` outside.
pub fn action_required(
    source: &str,
    title: &str,
    summary: &str,
    how_to_fix: &str,
    detail: Option<&str>,
) -> Value {
    let mut result = serde_json::Map::new();
    result.insert("kind".to_string(), Value::String("action_required".to_string()));
    result.insert("title".to_string(), Value::String(title.to_string()));
    result.insert("summary".to_string(), Value::String(summary.to_string()));
    if let Some(detail) = detail {
        result.insert("detail".to_string(), Value::String(detail.to_string()));
    }
    result.insert("how_to_fix".to_string(), Value::String(how_to_fix.to_string()));
    let mut entry = serde_json::Map::new();
    entry.insert("source".to_string(), Value::String(source.to_string()));
    entry.insert("results".to_string(), Value::Array(vec![Value::Object(result)]));
    Value::Array(vec![Value::Object(entry)])
}

/// `emit` payload without I/O: `Some(text)` publishes one `action_required`
/// carrying the report text as `detail`; `None` publishes `[]`.
pub fn emit_status(finding: &Finding, report_text: Option<&str>) -> Value {
    match report_text {
        Some(detail) => action_required(
            finding.source,
            finding.title,
            finding.summary,
            finding.how_to_fix,
            Some(detail),
        ),
        None => Value::Array(Vec::new()),
    }
}

/// `merge` payload without I/O: concatenate the env-held JSON lists,
/// skipping empty, malformed, and non-list values (mirrors upstream).
pub fn merge_statuses(raw_values: &[&str]) -> Value {
    let mut merged = Vec::new();
    for raw in raw_values {
        if raw.is_empty() {
            continue;
        }
        let data: Value = match serde_json::from_str(raw) {
            Ok(data) => data,
            Err(_) => continue,
        };
        if let Value::Array(items) = data {
            merged.extend(items);
        }
    }
    Value::Array(merged)
}

/// Insert `", "`/`": "` separators outside strings, mirroring
/// `json.dumps` default separators when `compact=False`.
fn spaced_json(compact: &str) -> String {
    let mut out = String::with_capacity(compact.len() + 8);
    let mut in_string = false;
    let mut escaped = false;
    for c in compact.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == ':' || c == ',' {
            out.push(c);
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// Escape every non-ASCII char as `\uXXXX` (surrogate pairs above U+FFFF),
/// mirroring `json.dumps(ensure_ascii=True)`.
fn escape_non_ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        let v = c as u32;
        if v < 0x80 {
            out.push(c);
        } else if v <= 0xFFFF {
            out.push_str(&format!("\\u{v:04x}"));
        } else {
            let w = v - 0x1_0000;
            out.push_str(&format!(
                "\\u{:04x}\\u{:04x}",
                0xD800 + (w >> 10),
                0xDC00 + (w & 0x3FF)
            ));
        }
    }
    out
}

fn to_json_string(status: &Value, compact: bool) -> String {
    let text = serde_json::to_string(status).expect("status serializes");
    if compact { text } else { spaced_json(&text) }
}

/// The `review_status=` line; `compact=False` keeps `json.dumps` default
/// `", "` spacing and `ascii_only=False` leaves UTF-8 unescaped.
pub fn status_line(status: &Value, compact: bool, ascii_only: bool) -> String {
    let text = to_json_string(status, compact);
    let text = if ascii_only { escape_non_ascii(&text) } else { text };
    format!("review_status={text}\n")
}

/// Append the line to the `$GITHUB_OUTPUT` file.
pub fn append_to_github_output(output_path: &Path, line: &str) -> std::io::Result<()> {
    let mut fh = OpenOptions::new().create(true).append(true).open(output_path)?;
    fh.write_all(line.as_bytes())
}

/// Write the line as `$RUNNER_TEMP/review-status/<artifact>/review-status.json`.
pub fn write_review_artifact(
    runner_temp: &Path,
    artifact: &str,
    line: &str,
) -> std::io::Result<PathBuf> {
    let dir = runner_temp.join("review-status").join(artifact);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("review-status.json");
    std::fs::write(&path, line)?;
    Ok(path)
}

/// Read a report file like `Path.read_text(encoding="utf-8-sig")`: strip one
/// leading UTF-8 BOM, then require valid UTF-8.
pub fn read_report_text(runner_temp: &Path, report: &str) -> std::io::Result<String> {
    let bytes = std::fs::read(runner_temp.join(report))?;
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    String::from_utf8(stripped.to_vec())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Append the status to `$GITHUB_OUTPUT` and/or write it as the artifact's
/// file. Mirrors upstream `publish`.
pub fn publish(
    status: &Value,
    artifact: Option<&str>,
    output: bool,
    compact: bool,
    ascii_only: bool,
) -> Result<(), String> {
    let line = status_line(status, compact, ascii_only);
    if output {
        let path =
            std::env::var("GITHUB_OUTPUT").map_err(|_| "GITHUB_OUTPUT is not set".to_string())?;
        append_to_github_output(Path::new(&path), &line)
            .map_err(|e| format!("cannot append to $GITHUB_OUTPUT: {e}"))?;
    }
    if let Some(artifact) = artifact {
        let runner_temp =
            std::env::var("RUNNER_TEMP").map_err(|_| "RUNNER_TEMP is not set".to_string())?;
        write_review_artifact(Path::new(&runner_temp), artifact, &line)
            .map_err(|e| format!("cannot write review-status artifact: {e}"))?;
    }
    Ok(())
}

fn unknown_check(check: &str) -> String {
    format!("unknown check: {check}; expected one of {}", finding_names().join(", "))
}

/// Run the `emit <check>` subcommand against the live environment.
pub fn run_emit(check: &str) -> Result<(), String> {
    let Some(found) = finding(check) else {
        return Err(unknown_check(check));
    };
    let flag = std::env::var(found.flag_env).unwrap_or_default();
    let status = if should_emit(&flag) {
        let runner_temp =
            std::env::var("RUNNER_TEMP").map_err(|_| "RUNNER_TEMP is not set".to_string())?;
        let detail = read_report_text(Path::new(&runner_temp), found.report)
            .map_err(|e| format!("cannot read report {}: {e}", found.report))?;
        emit_status(found, Some(&detail))
    } else {
        emit_status(found, None)
    };
    publish(&status, found.artifact, true, found.compact, true)
}

/// Run the `merge <artifact> <env...>` subcommand against the live
/// environment: concatenate the env-held lists into the artifact file only.
pub fn run_merge(artifact: &str, env_names: &[&str]) -> Result<(), String> {
    let raws: Vec<String> = env_names
        .iter()
        .map(|name| std::env::var(name).unwrap_or_default())
        .collect();
    let refs: Vec<&str> = raws.iter().map(String::as_str).collect();
    let merged = merge_statuses(&refs);
    publish(&merged, Some(artifact), false, false, true)
}

/// `main(argv)` dispatch without process I/O: `emit <check>` or
/// `merge <artifact> <ENV...>`. Mirrors the upstream `argparse` surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewStatusCommand {
    Emit { check: String },
    Merge { artifact: String, env_names: Vec<String> },
}

pub fn parse_args(args: &[String]) -> Result<ReviewStatusCommand, String> {
    let usage = "usage: review_status emit <check> | review_status merge <artifact> <ENV...>";
    let [command, rest @ ..] = args else {
        return Err(format!("command required: emit|merge\n{usage}"));
    };
    match command.as_str() {
        "emit" => match rest {
            [check] => match finding(check) {
                Some(_) => Ok(ReviewStatusCommand::Emit { check: check.clone() }),
                None => Err(unknown_check(check)),
            },
            _ => Err(format!("emit takes exactly one check\n{usage}")),
        },
        "merge" => match rest {
            [artifact, env_names @ ..] if !env_names.is_empty() => Ok(ReviewStatusCommand::Merge {
                artifact: artifact.clone(),
                env_names: env_names.to_vec(),
            }),
            _ => Err(format!("merge takes <artifact> and at least one env name\n{usage}")),
        },
        other => Err(format!("unknown command: {other}\n{usage}")),
    }
}
