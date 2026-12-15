//! Rust oracle harness. The capture step still executes the pinned upstream
//! Python tree by design (that is the oracle); no Python file is committed.
//! Runner, fixture redaction, and leak scan are Rust.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{SecondsFormat, Utc};
use regex::Regex;
use serde_json::Value;

use crate::root;

const M1_TESTS: [&str; 13] = [
    "tests/hermes_cli/test_config_env_refs.py",
    "tests/hermes_cli/test_config.py",
    "tests/session_rules/test_session_ids.py",
    "tests/test_hermes_state_standin.py",
    "tests/providers/test_provider_registry.py",
    "tests/agent/test_vertex_adapter.py",
    "tests/agent/test_prompt_builder.py",
    "tests/agent/test_system_prompt.py",
    "tests/tools/test_todo_tool.py",
    "tests/tools/test_terminal_tool.py",
    "tests/tools/test_read_file_schema_gating.py",
    "tests/hermes_cli/test_doctor.py",
    "tests/hermes_cli/test_active_sessions.py",
];

const CAPTURE_PROMPT: &str = r##"
import json
import os
import sys
import tempfile

REPO = os.environ["HBB_REPO"]
RESULTS = os.path.join(REPO, "verification", "oracle", "results")


def pin_dir():
    want = ""
    with open(os.path.join(REPO, "upstream", "PINNED")) as f:
        for line in f:
            if line.startswith("upstream_commit"):
                want = line.split("=", 1)[1].strip()
                break
    base = os.path.join(REPO, ".upstream-pin")
    for entry in sorted(os.listdir(base)):
        full = os.path.join(base, entry)
        if os.path.isdir(full) and (entry == want or want.startswith(entry)):
            return full
    raise RuntimeError(f"pin tree for {want} not found under {base}")


def main():
    home = tempfile.mkdtemp(prefix="hbb-oracle-home-")
    os.environ["HERMES_HOME"] = home
    os.environ["HERMES_INTERACTIVE"] = "0"
    sys.path.insert(0, pin_dir())

    from run_agent import AIAgent
    from agent.system_prompt import build_system_prompt_parts

    agent = AIAgent(
        provider="openai",
        api_key="sk-oracle-dummy-not-a-real-key",
        base_url="https://api.openai.com/v1",
        model="gpt-test",
        quiet_mode=True,
        skip_context_files=True,
        skip_memory=True,
        skip_background_review=True,
        max_iterations=1,
    )
    parts = build_system_prompt_parts(agent)
    assert set(parts) == {"stable", "context", "volatile"}, set(parts)
    assert parts["stable"] and parts["volatile"], "identity/volatile slots empty"

    fixture = {
        "provenance": {
            "script": "cargo run -q -p xtask -- oracle capture",
            "conversation": [{"role": "user", "content": "Reply with exactly: ok"}],
            "agent_params": {
                "provider": "openai",
                "model": "gpt-test",
                "skip_context_files": True,
                "skip_memory": True,
            },
            "home": "fresh temp dir (oracle seeds default SOUL.md)",
        },
        "parts": parts,
        "system_prompt": "\n\n".join(
            p for p in [parts["stable"], parts["context"], parts["volatile"]] if p
        ),
    }
    os.makedirs(RESULTS, exist_ok=True)
    out = os.path.join(RESULTS, "prompt.json")
    with open(out, "w") as f:
        json.dump(fixture, f, indent=2, sort_keys=True)
        f.write("\n")
    print(f"wrote {out} ({len(fixture['system_prompt'])} prompt chars)")


main()
"##;

const CAPTURE_PROVIDER: &str = r##"
import json
import os
import sys
import tempfile
from unittest.mock import MagicMock, patch

REPO = os.environ["HBB_REPO"]
RESULTS = os.path.join(REPO, "verification", "oracle", "results")


def pin_dir():
    want = ""
    with open(os.path.join(REPO, "upstream", "PINNED")) as f:
        for line in f:
            if line.startswith("upstream_commit"):
                want = line.split("=", 1)[1].strip()
                break
    base = os.path.join(REPO, ".upstream-pin")
    for entry in sorted(os.listdir(base)):
        full = os.path.join(base, entry)
        if os.path.isdir(full) and (entry == want or want.startswith(entry)):
            return full
    raise RuntimeError(f"pin tree for {want} not found under {base}")


FIXED_MESSAGES = [{"role": "user", "content": "Reply with exactly: ok"}]


def main():
    os.environ["HERMES_HOME"] = tempfile.mkdtemp(prefix="hbb-oracle-home-")
    os.environ["HERMES_INTERACTIVE"] = "0"
    sys.path.insert(0, pin_dir())

    from agent.transports.chat_completions import ChatCompletionsTransport

    transport = ChatCompletionsTransport()
    kwargs = transport.build_kwargs("gpt-4o-mini", FIXED_MESSAGES, timeout=30.0)

    fake = MagicMock()
    with patch.object(fake.chat.completions, "create") as m:
        fake.chat.completions.create(**kwargs)
        captured_keys = sorted(m.call_args.kwargs.keys())

    import agent.error_classifier as ec

    fixture = {
        "provenance": {
            "script": "cargo run -q -p xtask -- oracle capture",
            "transport": "agent/transports/chat_completions.py:499 build_kwargs",
            "create_sites": [
                "agent/chat_completion_headers.py:26,29",
                "agent/chat_completion_helpers.py:2875 (stream)",
                "agent/auxiliary_client.py:6879,6885,6901",
            ],
            "interception": "unittest.mock.patch on create(); no HTTP",
            "model": "gpt-4o-mini",
        },
        "request": {
            "url_shape": "{base_url}/chat/completions (client.base_url)",
            "headers_shape": "authorization: Bearer <REDACTED>, default_headers per profile",
            "body": kwargs,
            "captured_create_keys": captured_keys,
        },
        "messages": FIXED_MESSAGES,
        "typed_errors": {
            "classifier": "agent/error_classifier.py:1205 classify_api_error",
            "reasons": [r for r in dir(ec.FailoverReason) if not r.startswith("_")],
        },
        "streaming": "blocked: no live provider; stream shape comes from H3 live turn",
    }
    os.makedirs(RESULTS, exist_ok=True)
    out = os.path.join(RESULTS, "provider.json")
    with open(out, "w") as f:
        json.dump(fixture, f, indent=2, sort_keys=True, default=str)
        f.write("\n")
    print(f"wrote {out} (body keys: {sorted(kwargs.keys())})")


main()
"##;

const CAPTURE_TOOL: &str = r##"
import json
import os
import sys
import tempfile

REPO = os.environ["HBB_REPO"]
RESULTS = os.path.join(REPO, "verification", "oracle", "results")


def pin_dir():
    want = ""
    with open(os.path.join(REPO, "upstream", "PINNED")) as f:
        for line in f:
            if line.startswith("upstream_commit"):
                want = line.split("=", 1)[1].strip()
                break
    base = os.path.join(REPO, ".upstream-pin")
    for entry in sorted(os.listdir(base)):
        full = os.path.join(base, entry)
        if os.path.isdir(full) and (entry == want or want.startswith(entry)):
            return full
    raise RuntimeError(f"pin tree for {want} not found under {base}")


def main():
    os.environ["HERMES_HOME"] = tempfile.mkdtemp(prefix="hbb-oracle-home-")
    os.environ["HERMES_INTERACTIVE"] = "0"
    sys.path.insert(0, pin_dir())

    from tools.registry import registry
    import tools.terminal_tool
    import tools.file_tools
    from tools.todo_tool import TodoStore

    box = tempfile.mkdtemp(prefix="hbb-oracle-sandbox-")
    calls = []

    term_in = {"command": "echo hello-oracle && pwd", "workdir": box}
    term_out = registry.dispatch("terminal", term_in)
    calls.append({"tool": "terminal", "input": term_in, "output": term_out})

    with open(os.path.join(box, "hello.txt"), "w") as f:
        f.write("line1-oracle\nline2-oracle\n")
    read_in = {"path": os.path.join(box, "hello.txt")}
    read_out = registry.dispatch("read_file", read_in)
    calls.append({"tool": "read_file", "input": read_in, "output": read_out})

    store = TodoStore()
    todos = [
        {"id": "a", "content": "oracle probe alpha", "status": "pending"},
        {"id": "b", "content": "oracle probe beta", "status": "in_progress"},
    ]
    todo_write_out = registry.dispatch("todo_list", {"todos": todos}, store=store)
    calls.append({"tool": "todo_list", "input": {"todos": todos}, "output": todo_write_out})
    todo_read_out = registry.dispatch("todo_list", {}, store=store)
    calls.append(
        {"tool": "todo_list", "input": {}, "output": todo_read_out, "read_back": True}
    )
    assert todo_write_out == todo_read_out, "todo read-back differs"

    fixture = {
        "provenance": {
            "script": "cargo run -q -p xtask -- oracle capture",
            "registry": "tools/registry.py dispatch (direct, no agent turn)",
            "sandbox": "fresh temp dir per run",
        },
        "calls": calls,
    }
    os.makedirs(RESULTS, exist_ok=True)
    out = os.path.join(RESULTS, "tool.json")
    with open(out, "w") as f:
        json.dump(fixture, f, indent=2, sort_keys=True, default=str)
        f.write("\n")
    print(f"wrote {out} ({len(calls)} calls)")


main()
"##;

fn python() -> String {
    std::env::var("HBB_ORACLE_PYTHON")
        .or_else(|_| std::env::var("PYTHON"))
        .unwrap_or_else(|_| "python3".to_string())
}

fn python_version(python: &str) -> String {
    Command::new(python)
        .args(["-c", "import sys; print(sys.version.split()[0])"])
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

fn pin_commit() -> String {
    let path = root().join("upstream/PINNED");
    let Ok(text) = fs::read_to_string(path) else {
        return "unknown".to_string();
    };
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("upstream_commit") {
            return value.trim_start_matches([' ', '=']).trim().to_string();
        }
    }
    "unknown".to_string()
}

/// Oracle python pin: major/minor must match exactly. Patch releases are
/// accepted; 3.13 and 4.0 are not.
const ORACLE_PYTHON_MAJOR: u32 = 3;
const ORACLE_PYTHON_MINOR: u32 = 14;

fn python_is_supported(version: &str) -> bool {
    let mut parts = version.split('.');
    let major = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    (major, minor) == (ORACLE_PYTHON_MAJOR, ORACLE_PYTHON_MINOR)
}

fn find_pin_tree(base: &Path, want: &str) -> Result<PathBuf, String> {
    let entries = fs::read_dir(base)
        .map_err(|error| format!("pin tree missing: {} ({error})", base.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect();
    names.sort();
    for name in names {
        if name == want || want.starts_with(&name) {
            return Ok(base.join(name));
        }
    }
    Err(format!(
        "pin tree for {want} not found under {}",
        base.display()
    ))
}

fn pin_dir() -> Result<PathBuf, String> {
    find_pin_tree(&root().join(".upstream-pin"), &pin_commit())
}

fn stamp() -> String {
    // HBB_FROZEN_CLOCK pins log timestamps so reruns are byte-identical.
    std::env::var("HBB_FROZEN_CLOCK")
        .unwrap_or_else(|_| Utc::now().to_rfc3339_opts(SecondsFormat::AutoSi, false))
}

fn preflight(python: &str) -> Result<(), String> {
    let version = python_version(python);
    if !python_is_supported(&version) {
        return Err(format!(
            "need python {ORACLE_PYTHON_MAJOR}.{ORACLE_PYTHON_MINOR}.x, have {version} (use HBB_ORACLE_PYTHON)"
        ));
    }
    Ok(())
}

fn run_logged(command: &[String], cwd: &Path, log_name: &str, extra_env: &[(&str, String)]) -> i32 {
    let mut process = Command::new(&command[0]);
    process
        .args(&command[1..])
        .current_dir(cwd)
        .env_remove("HERMES_HOME")
        .env("PYTHONDONTWRITEBYTECODE", "1");
    for (key, value) in extra_env {
        process.env(key, value);
    }
    let output = match process.output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("oracle: cannot run {}: {error}", command[0]);
            return 1;
        }
    };
    let mut combined = output.stdout;
    combined.extend_from_slice(&output.stderr);
    let text = String::from_utf8_lossy(&combined).to_string();
    let header = format!(
        "# command: {}\n# date: {}\n# python: {}\n# pin: {}\n",
        command.join(" "),
        stamp(),
        python_version(&python()),
        pin_commit()
    );
    let results = root().join("verification/oracle/results");
    if let Err(error) = fs::create_dir_all(&results) {
        eprintln!("oracle: cannot create {}: {error}", results.display());
        return 1;
    }
    if let Err(error) = fs::write(results.join(log_name), format!("{header}{text}")) {
        eprintln!("oracle: cannot write {log_name}: {error}");
        return 1;
    }
    let tail: String = text
        .chars()
        .rev()
        .take(2000)
        .collect::<Vec<char>>()
        .into_iter()
        .rev()
        .collect();
    println!("{tail}");
    output.status.code().unwrap_or(1)
}

fn cmd_tests(pin: &Path) -> i32 {
    let mut command = vec![
        python(),
        "-m".to_string(),
        "pytest".to_string(),
        "-p".to_string(),
        "no:cacheprovider".to_string(),
        "-q".to_string(),
    ];
    command.extend(M1_TESTS.iter().map(|test| test.to_string()));
    run_logged(&command, pin, "m1-pytest.log", &[])
}

fn cmd_capture() -> i32 {
    let repo = root().to_string_lossy().to_string();
    // Capture from a neutral directory: the prompt builder otherwise snapshots
    // the host worktree, making the "context" slot depend on git status.
    let cwd = std::env::temp_dir();
    let captures = [
        ("prompt.log", CAPTURE_PROMPT),
        ("provider.log", CAPTURE_PROVIDER),
        ("tool.log", CAPTURE_TOOL),
    ];
    let mut status = 0;
    for (log, script) in captures {
        status |= run_logged(
            &[python(), "-c".to_string(), script.to_string()],
            &cwd,
            log,
            &[("HBB_REPO", repo.clone())],
        );
    }
    status
}

pub fn run(args: &[String]) -> i32 {
    let Some(what) = args.first().map(String::as_str) else {
        eprintln!("usage: xtask oracle <tests|capture|all>");
        return 2;
    };
    let python = python();
    if let Err(message) = preflight(&python) {
        eprintln!("{message}");
        return 2;
    }
    let pin = match pin_dir() {
        Ok(pin) => pin,
        Err(message) => {
            eprintln!("{message}");
            return 2;
        }
    };
    match what {
        "tests" => cmd_tests(&pin),
        "capture" => cmd_capture(),
        "all" => cmd_tests(&pin) | cmd_capture(),
        other => {
            eprintln!("unknown oracle step: {other}");
            2
        }
    }
}

fn redaction_rules() -> Vec<(Regex, String)> {
    vec![
        (
            Regex::new(r"sk-[A-Za-z0-9_-]{8,}").expect("api key rule"),
            "<REDACTED_API_KEY>".to_string(),
        ),
        (
            Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9._~+/-]+=*").expect("bearer rule"),
            "${1}<REDACTED>".to_string(),
        ),
        (
            Regex::new(r#"(?i)(api[_-]?key["':\s=]+)[A-Za-z0-9._~+/-]{8,}"#)
                .expect("api key header rule"),
            "${1}<REDACTED>".to_string(),
        ),
        (
            Regex::new(r#"(?i)(cookie["':\s=]+)[^\s";,]{8,}"#).expect("cookie rule"),
            "${1}<REDACTED>".to_string(),
        ),
        (
            Regex::new(r"/var/folders/[A-Za-z0-9_./-]+").expect("var folders rule"),
            "<TMPDIR>".to_string(),
        ),
        (
            Regex::new(r"/tmp/[A-Za-z0-9_./-]+").expect("tmp rule"),
            "<TMPDIR>".to_string(),
        ),
        (
            Regex::new(r#"/Users/[^/\s"']+"#).expect("user rule"),
            "/Users/<USER>".to_string(),
        ),
    ]
}

pub fn redact() -> i32 {
    let results = root().join("verification/oracle/results");
    let fixtures = root().join("verification/fixtures");
    let mut names: Vec<String> = match fs::read_dir(&results) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
            .filter(|name| name.ends_with(".json"))
            .collect(),
        Err(error) => {
            eprintln!("cannot read {}: {error}", results.display());
            return 1;
        }
    };
    names.sort();
    if names.is_empty() {
        eprintln!("no raw captures in {}", results.display());
        return 1;
    }
    if let Err(error) = fs::create_dir_all(&fixtures) {
        eprintln!("cannot create {}: {error}", fixtures.display());
        return 1;
    }
    let rules = redaction_rules();
    for name in names {
        let raw = match fs::read_to_string(results.join(&name)) {
            Ok(raw) => raw,
            Err(error) => {
                eprintln!("cannot read {name}: {error}");
                return 1;
            }
        };
        let mut clean = raw.clone();
        for (pattern, replacement) in &rules {
            clean = pattern.replace_all(&clean, replacement).to_string();
        }
        if let Err(error) = serde_json::from_str::<Value>(&clean) {
            eprintln!("{name}: redaction broke JSON: {error}");
            return 2;
        }
        if let Err(error) = fs::write(fixtures.join(&name), &clean) {
            eprintln!("cannot write {name}: {error}");
            return 1;
        }
        let changed = raw
            .lines()
            .zip(clean.lines())
            .filter(|(before, after)| before != after)
            .count();
        println!("{name}: {changed} lines redacted");
    }
    0
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

pub fn scan() -> i32 {
    let fixtures = root().join("verification/fixtures");
    let patterns = [
        (r"sk-[A-Za-z0-9_-]{8,}", "sk-* key"),
        (r"[Bb]earer [A-Za-z0-9._~+/-]+=*", "Bearer token"),
        (r"/var/folders/", "macOS temp path"),
        (r"/tmp/hbb-oracle", "oracle temp path"),
        (r"/tmp/hermes-oracle", "oracle temp path"),
        (r#"/Users/[^/<>"']+"#, "absolute user path"),
    ];
    let compiled: Vec<(Regex, &str)> = patterns
        .iter()
        .map(|(pattern, label)| (Regex::new(pattern).expect("scan rule"), *label))
        .collect();
    let mut files = Vec::new();
    collect_files(&fixtures, &mut files);
    files.sort();
    let mut failed = false;
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for (line_number, line) in text.lines().enumerate() {
            for (pattern, label) in &compiled {
                if pattern.is_match(line) && !line.contains("/Users/<USER>") {
                    eprintln!("{}:{}: {}", file.display(), line_number + 1, line);
                    eprintln!("LEAK matching: {label}");
                    failed = true;
                }
            }
        }
    }
    if failed {
        1
    } else {
        println!("scan clean: no secrets in {}", fixtures.display());
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_python_pin_is_exact_major_minor() {
        let fixture: Value = serde_json::from_str(
            &fs::read_to_string(root().join("verification/fixtures/oracle/preflight.json"))
                .expect("preflight fixture"),
        )
        .expect("preflight json");
        assert_eq!(fixture["python"], "3.14");
        for case in fixture["cases"].as_array().expect("cases") {
            let version = case["version"].as_str().expect("version");
            assert_eq!(
                python_is_supported(version),
                case["supported"].as_bool().expect("supported"),
                "{version}"
            );
        }
        assert!(!python_is_supported("3.13.9"));
        assert!(!python_is_supported("4.0.0"));
        assert!(!python_is_supported("unknown"));
    }

    #[test]
    fn missing_pin_tree_and_wrong_pin_are_typed_errors() {
        let base = std::env::temp_dir().join(format!("hbb-pin-test-{}", std::process::id()));
        let missing = base.join("does-not-exist");
        let error = find_pin_tree(&missing, "a6d60ed").expect_err("missing base fails");
        assert!(error.contains("pin tree missing"), "{error}");

        let empty = base.join("empty");
        fs::create_dir_all(&empty).expect("temp base");
        let error = find_pin_tree(&empty, "a6d60ed").expect_err("empty base fails");
        assert!(error.contains("not found"), "{error}");

        fs::create_dir_all(empty.join("a6d60ed")).expect("pin dir");
        assert_eq!(
            find_pin_tree(&empty, "a6d60eda2aa6d0bf59189a79647ca8e35600a141").unwrap(),
            empty.join("a6d60ed")
        );
        let _ = fs::remove_dir_all(&base);
    }
}
