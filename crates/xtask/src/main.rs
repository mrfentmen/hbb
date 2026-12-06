//! Repo tooling. Rust replacements for the former Python/shell scripts:
//! gates, inventory/ledger regeneration, and the upstream oracle harness.

mod inventory;
mod ledger;
mod oracle;

use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn git(args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(root())
        .output()
        .expect("run git")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("docs") => docs(),
        Some("scan-secrets") => scan_secrets(),
        Some("scan-no-mock") => scan_no_mock(),
        Some("inventory") => inventory::run(&args[1..]),
        Some("ledger") => ledger::run(&args[1..]),
        Some("oracle") => oracle::run(&args[1..]),
        Some("redact") => oracle::redact(),
        Some("oracle-scan") => oracle::scan(),
        _ => {
            eprintln!(
                "usage: xtask <docs|scan-secrets|scan-no-mock|inventory|ledger|oracle|redact|oracle-scan>"
            );
            2
        }
    };
    std::process::exit(code);
}

fn docs() -> i32 {
    let root = root();
    let listing = git(&["ls-files", "*.md"]);
    if !listing.status.success() {
        eprintln!("docs gate: git ls-files failed");
        return 1;
    }
    let link = Regex::new(r"\[[^\]]*\]\(([^)]+)\)").expect("link regex");
    let task_line = Regex::new(r"^- \[[ xX]\]").expect("task regex");
    let mut failures = Vec::new();

    for rel in String::from_utf8_lossy(&listing.stdout).lines() {
        let doc = root.join(rel);
        let text = match fs::read_to_string(&doc) {
            Ok(text) => text,
            Err(_) => continue,
        };
        for capture in link.captures_iter(&text) {
            let raw = capture[1].trim();
            if raw.starts_with("http://")
                || raw.starts_with("https://")
                || raw.starts_with("mailto:")
                || raw.starts_with('#')
            {
                continue;
            }
            let target = raw
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches(|c| c == '<' || c == '>');
            if target.is_empty() || target.starts_with('/') {
                continue;
            }
            let resolved = doc.parent().unwrap_or(&root).join(target);
            if !resolved.exists() {
                failures.push(format!("{rel}: broken link {raw}"));
            }
        }
    }

    // Active lanes only. Lyra, Rowan, Lapis, and Codex are folded into
    // Buffy or superseded by the W ledger; only the six active files count.
    let task_counts = [
        ("agents/buffy.md", 2000usize),
        ("agents/vibe-2.md", 2500),
        ("agents/opencode-1.md", 2500),
        ("agents/opencode-2.md", 2500),
        ("agents/hermes.md", 2500),
        ("agents/vibe.md", 2500),
    ];
    for (rel, expected) in task_counts {
        let count = fs::read_to_string(root.join(rel))
            .map(|text| text.lines().filter(|line| task_line.is_match(line)).count())
            .unwrap_or(0);
        if count != expected {
            failures.push(format!("{rel}: {count} tasks, expected {expected}"));
        }
    }
    let todo = fs::read_to_string(root.join("TODO.md"))
        .map(|text| text.lines().filter(|line| task_line.is_match(line)).count())
        .unwrap_or(0);
    if todo != 80 {
        failures.push(format!("TODO.md: {todo} tasks, expected 80"));
    }

    if failures.is_empty() {
        println!("docs gate: clean");
        0
    } else {
        eprintln!("{}", failures.join("\n"));
        1
    }
}

fn scan_secrets() -> i32 {
    let mut status = 0;
    let env = Regex::new(r"(^|/)\.env($|\.)").expect("env regex");
    let allowed = Regex::new(r"\.env\.(example|sample|template)$").expect("allowed regex");
    let tracked = git(&["ls-files"]);
    if tracked.status.success() {
        for path in String::from_utf8_lossy(&tracked.stdout).lines() {
            if env.is_match(path) && !allowed.is_match(path) {
                eprintln!("secret scan: tracked .env file above");
                eprintln!("{path}");
                status = 1;
            }
        }
    }

    let patterns = r"-----BEGIN (RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{36}|gho_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,}";
    let found = git(&[
        "grep",
        "-nEI",
        "-e",
        patterns,
        "--",
        ".",
        ":!upstream/golden_redact.json",
        ":!crates/hermes-logging/src/redact.rs",
        ":!crates/hermes-agent/tests/parity_monitoring_redaction_cron.rs",
    ]);
    match found.status.code() {
        Some(0) => {
            let stdout = String::from_utf8_lossy(&found.stdout);
            let hits: Vec<&str> = stdout
                .lines()
                .filter(|line| !line.contains("secret-scan: allow"))
                .collect();
            if !hits.is_empty() {
                for line in hits {
                    eprintln!("{line}");
                }
                eprintln!("secret scan: potential secret above");
                status = 1;
            }
        }
        Some(1) => {}
        _ => {
            eprintln!("secret scan: git grep failed");
            status = 1;
        }
    }

    if status == 0 {
        println!("secret scan: clean");
    }
    status
}

fn scan_no_mock() -> i32 {
    let mut status = 0;
    for (pattern, label) in [
        (r"todo!\(|unimplemented!\(", "placeholder macro"),
        (
            r#"panic!\("(not implemented|unimplemented|todo)"#,
            "not-implemented panic",
        ),
    ] {
        let found = git(&["grep", "-nE", pattern, "--", ":(glob)crates/**/*.rs"]);
        match found.status.code() {
            Some(0) => {
                eprintln!("{}", String::from_utf8_lossy(&found.stdout).trim_end());
                eprintln!("no-mock scan: {label} above");
                status = 1;
            }
            Some(1) => {}
            _ => {
                eprintln!("no-mock scan: git grep failed");
                status = 1;
            }
        }
    }
    if status == 0 {
        println!("no-mock scan: clean");
    }
    status
}
