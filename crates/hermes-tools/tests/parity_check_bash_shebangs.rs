//! Parity oracles for `scripts/check_bash_shebangs.py` @ a6d60ed.
//!
//! Upstream oracle: `tests/scripts/test_bash_shebangs.py`
//! (`test_checker_reports_and_clears_fixed_bash_paths`). Unit tiers pin the
//! fixed-path matcher, the portable passes, the `\b` word boundary, and the
//! binary skip; the integration tier replays the upstream red/green repo
//! against a live git binary in a temp dir (no mocks).

use std::fs;
use std::path::Path;
use std::process::Command;

use hermes_tools::check_bash_shebangs::{check, finding, line_has_fixed_bash, scan_bytes, summary};

// TIER: unit — fixed bin paths flag, anywhere in the line (embedded payloads).
// PARITY: FIXED_BASH matches "#!/bin/bash" in activate, example.md:2,
// generator.py:1 @ a6d60ed.
#[test]
fn unit_fixed_paths_flag_anywhere_in_line() {
    assert!(line_has_fixed_bash(b"#!/bin/bash"));
    assert!(line_has_fixed_bash(b"#! /usr/bin/bash"));
    assert!(line_has_fixed_bash(b"#!\t/bin/bash"));
    assert!(line_has_fixed_bash(b"#!/usr/bin/bash"));
    assert!(line_has_fixed_bash(
        b"script = \"#!/bin/bash\\necho ready\\n\""
    ));
    assert!(line_has_fixed_bash(b"#!/bin/bash -e"));
}

// TIER: unit — portable and unrelated shells pass.
// PARITY: other.sh ("#!/bin/sh") and portable.sh ("#!/usr/bin/env bash")
// are clean @ a6d60ed.
#[test]
fn unit_portable_paths_pass() {
    for line in [
        &b"#!/bin/sh"[..],
        &b"#!/usr/bin/env bash"[..],
        &b"#!/usr/bin/env sh"[..],
        &b"echo hello"[..],
        &b""[..],
    ] {
        assert!(!line_has_fixed_bash(line), "passed: {line:?}");
    }
}

// TIER: unit — `\b` after bash: trailing word chars pass, flags still flag.
// PARITY: FIXED_BASH `\b` @ a6d60ed.
#[test]
fn unit_word_boundary_after_bash() {
    assert!(!line_has_fixed_bash(b"#!/bin/bashfoo"));
    assert!(!line_has_fixed_bash(b"#!/bin/bash_bar"));
    assert!(!line_has_fixed_bash(b"#!/bin/bash2"));
    assert!(line_has_fixed_bash(b"#!/bin/bash-e"));
    assert!(line_has_fixed_bash(b"#!/bin/bash"));
}

// TIER: unit — numbering is 1-based per file; binary files are skipped.
// PARITY: check() enumerate(data.splitlines(), 1) and the NUL skip @ a6d60ed.
#[test]
fn unit_scan_bytes_numbering_and_binary_skip() {
    let data = b"#!/usr/bin/env bash\n#!/bin/bash\necho done\n";
    assert_eq!(
        scan_bytes("portable.sh", data),
        vec![finding("portable.sh", 2)]
    );
    assert!(scan_bytes("bin.dat", b"#!/bin/bash\0\n").is_empty());
    assert!(scan_bytes("clean.sh", b"#!/bin/sh\n").is_empty());
    assert_eq!(
        summary(4),
        "Bash shebang check: 4 violation(s)".to_string()
    );
    assert_eq!(
        summary(0),
        "Bash shebang check: 0 violation(s)".to_string()
    );
}

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repo)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

// TIER: integration — upstream red/green replay: fixed paths report with
// exact lines, untracked files stay invisible, fixed tree is clean.
// PARITY: tests/scripts/test_bash_shebangs.py
// (test_checker_reports_and_clears_fixed_bash_paths) @ a6d60ed.
#[test]
fn integration_tracked_fixed_paths_report_then_clear() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init", "-q"]);
    let fixed = "#!/bin/bash";
    let files = [
        ("activate", format!("{fixed}\necho ready\n")),
        ("example.md", format!("```bash\n{fixed}\n```\n")),
        (
            "generator.py",
            format!("script = \"{fixed}\\necho ready\\n\"\n"),
        ),
        ("other.sh", "#!/bin/sh\n".to_string()),
        ("portable.sh", "#!/usr/bin/env bash\n".to_string()),
        ("usr.sh", "#! /usr/bin/bash\n".to_string()),
    ];
    for (name, text) in &files {
        fs::write(root.join(name), text).unwrap();
    }
    let names: Vec<&str> = files.iter().map(|(n, _)| *n).collect();
    let mut argv: Vec<&str> = vec!["add", "--"];
    argv.extend(names.iter().copied());
    git(root, &argv);
    fs::write(root.join("untracked.sh"), fixed).unwrap();

    let red = check(root).unwrap();
    assert_eq!(
        red,
        vec![
            "activate:1: use #!/usr/bin/env bash".to_string(),
            "example.md:2: use #!/usr/bin/env bash".to_string(),
            "generator.py:1: use #!/usr/bin/env bash".to_string(),
            "usr.sh:1: use #!/usr/bin/env bash".to_string(),
        ]
    );
    assert_eq!(summary(red.len()), "Bash shebang check: 4 violation(s)");

    for (name, text) in &files {
        let clean = text
            .replace(fixed, "#!/usr/bin/env bash")
            .replace("#! /usr/bin/bash", "#!/usr/bin/env bash");
        fs::write(root.join(name), clean).unwrap();
    }
    let green = check(root).unwrap();
    assert!(green.is_empty());
    assert_eq!(summary(green.len()), "Bash shebang check: 0 violation(s)");
}
