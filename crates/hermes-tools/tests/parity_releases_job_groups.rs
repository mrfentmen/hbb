//! Parity oracles for `scripts/releases/job_groups.py` @ a6d60ed.
//! Upstream tests: `tests/scripts/test_job_groups.py` (7 tests) pins the
//! `jobs`-input contract; `tests/ci/test_linux_desktop_builds.py` pins that
//! the Linux jobs are diagnostic and never judged by `phase_jobs`.

use std::collections::BTreeMap;

use hermes_tools::releases_job_groups::{
    admission_lines, effective_smokes, gating_jobs, group_jobs, group_smokes, is_diagnostic,
    parse_jobs, phase_jobs, selects_all, ALL_JOBS, BUNDLE_WINDOWS_SMOKES, DIAGNOSTIC_JOBS,
    GROUP_JOBS, GROUP_SMOKES, JOB_GROUPS, SIGNED_WINDOWS_GROUPS,
};

fn every_selected() -> BTreeMap<String, bool> {
    JOB_GROUPS
        .iter()
        .map(|group| ((*group).to_string(), true))
        .collect()
}

fn none_selected() -> BTreeMap<String, bool> {
    JOB_GROUPS
        .iter()
        .map(|group| ((*group).to_string(), false))
        .collect()
}

#[test]
fn constants_match_the_workflow_contract() {
    assert_eq!(
        JOB_GROUPS,
        [
            "darwin-arm64",
            "win32-arm64",
            "win32-x64",
            "win32-bundle",
            "linux-x64",
            "linux-arm64",
            "termux"
        ]
    );
    assert_eq!(ALL_JOBS, JOB_GROUPS.join(","));
    assert_eq!(GROUP_JOBS.len(), 5, "linux groups run no gating builds upstream");
    assert_eq!(GROUP_SMOKES.len(), 3);
    assert_eq!(
        DIAGNOSTIC_JOBS,
        [
            "build-linux-x64",
            "build-linux-arm64",
            "smoke-linux-x64",
            "smoke-linux-arm64"
        ]
    );
    assert_eq!(SIGNED_WINDOWS_GROUPS, ["win32-arm64", "win32-x64"]);
    assert_eq!(BUNDLE_WINDOWS_SMOKES, ["smoke-win32-arm64", "smoke-win32-x64"]);
    assert!(is_diagnostic("build-linux-x64"));
    assert!(is_diagnostic("smoke-linux-arm64"));
    assert!(!is_diagnostic("build-darwin-arm64"));
    assert!(!is_diagnostic("validate"));
}

#[test]
fn the_default_selects_every_group() {
    for raw in [None, Some(ALL_JOBS)] {
        let selected = parse_jobs(raw).expect("default parses");
        assert_eq!(selected.len(), JOB_GROUPS.len());
        for group in JOB_GROUPS {
            assert_eq!(selected.get(group), Some(&true), "group {group}");
        }
        assert!(selected.values().all(|value| *value));
    }
}

#[test]
fn one_group_selects_only_itself() {
    let selected = parse_jobs(Some("termux")).expect("termux parses");
    assert_eq!(selected.get("termux"), Some(&true));
    for (group, value) in &selected {
        if group != "termux" {
            assert!(!value, "group {group}");
        }
    }
    let selected = parse_jobs(Some("darwin-arm64, win32-bundle")).expect("pair parses");
    let mut expected = none_selected();
    expected.insert("darwin-arm64".to_string(), true);
    expected.insert("win32-bundle".to_string(), true);
    assert_eq!(selected, expected);
}

#[test]
fn whitespace_around_names_is_trimmed() {
    let selected = parse_jobs(Some("  termux  ")).expect("padded name parses");
    assert_eq!(selected.get("termux"), Some(&true));
}

#[test]
fn duplicates_unknown_names_and_empty_are_refused() {
    let err = parse_jobs(Some("darwin-arm64,darwin-arm64")).unwrap_err();
    assert!(err.to_string().contains("duplicate"), "{err}");
    let err = parse_jobs(Some("mac")).unwrap_err();
    assert_eq!(err.to_string(), "unknown job group: mac");
    let err = parse_jobs(Some("")).unwrap_err();
    assert!(err.to_string().contains("at least one group"), "{err}");
    assert!(err.to_string().contains(ALL_JOBS), "{err}");
    let err = parse_jobs(Some("termux,")).unwrap_err();
    assert_eq!(err.to_string(), "jobs contains an empty group name");
    let err = parse_jobs(Some("termux,smoke-win32")).unwrap_err();
    assert_eq!(err.to_string(), "unknown job group: smoke-win32");
}

#[test]
fn selects_all_refuses_partial_selections() {
    assert!(selects_all(None).expect("default"));
    assert!(selects_all(Some(ALL_JOBS)).expect("all"));
    assert!(!selects_all(Some("termux")).expect("termux"));
    assert!(!selects_all(Some("darwin-arm64,win32-arm64,win32-x64")).expect("subset"));
    // Intel macOS is not a job group: no caller can select a darwin-x64 build.
    let err = selects_all(Some("darwin-arm64,darwin-x64")).unwrap_err();
    assert_eq!(err.to_string(), "unknown job group: darwin-x64");
    selects_all(Some("bogus")).expect_err("bogus must fail");
}

#[test]
fn phase_jobs_judge_only_the_selected_groups() {
    let every = every_selected();
    let candidate = phase_jobs(&every, "candidate", false, false, false).expect("candidate");
    assert_eq!(
        candidate,
        [
            "validate",
            "build-darwin-arm64",
            "smoke-darwin-arm64",
            "build-win32-arm64",
            "smoke-win32-arm64",
            "build-win32-x64",
            "smoke-win32-x64",
            "assemble-win32-bundle",
            "termux-deb"
        ]
    );
    // B4 moved candidate-manifest into stable-release.yml; the desktop phase
    // result judges only the group jobs themselves.
    assert!(!candidate.contains(&"candidate-manifest".to_string()));

    let mut termux_only = none_selected();
    termux_only.insert("termux".to_string(), true);
    assert_eq!(
        phase_jobs(&termux_only, "candidate", false, false, false).expect("termux"),
        ["validate", "termux-deb"]
    );

    let mut partial = none_selected();
    partial.insert("darwin-arm64".to_string(), true);
    assert_eq!(
        phase_jobs(&partial, "candidate", false, false, false).expect("partial"),
        ["validate", "build-darwin-arm64", "smoke-darwin-arm64"]
    );

    // A claim that skipped tests still judges every build, and no smoke.
    let untested = phase_jobs(&every, "candidate", true, false, false).expect("untested");
    assert_eq!(
        untested,
        candidate
            .iter()
            .filter(|job| !job.starts_with("smoke-"))
            .cloned()
            .collect::<Vec<_>>()
    );

    // A claim without the signed Windows lane smokes only the other groups.
    let unsigned = phase_jobs(&every, "candidate", false, true, false).expect("unsigned");
    assert_eq!(
        unsigned,
        candidate
            .iter()
            .filter(|job| !job.starts_with("smoke-win32-"))
            .cloned()
            .collect::<Vec<_>>()
    );
    assert!(unsigned.contains(&"build-win32-x64".to_string()));
    assert!(unsigned.contains(&"assemble-win32-bundle".to_string()));

    assert_eq!(
        phase_jobs(&every, "publish", false, false, false).expect("publish"),
        ["validate", "stable-publish"]
    );
    let err = phase_jobs(&every, "promote", false, false, false).unwrap_err();
    assert_eq!(err.to_string(), "Unknown release phase: promote");
}

#[test]
fn linux_groups_never_gate_the_phase_result() {
    let mut linux_only = none_selected();
    linux_only.insert("linux-x64".to_string(), true);
    linux_only.insert("linux-arm64".to_string(), true);
    assert_eq!(
        phase_jobs(&linux_only, "candidate", false, false, false).expect("linux"),
        ["validate"]
    );
    for phase in ["candidate", "publish"] {
        let judged = phase_jobs(&linux_only, phase, false, false, false).expect("phase");
        for job in DIAGNOSTIC_JOBS {
            assert!(!judged.contains(&job.to_string()), "{phase} judges {job}");
        }
    }
}

#[test]
fn windows_smokes_move_to_the_bundle_call() {
    let none = none_selected();
    let mut per_arch = none.clone();
    per_arch.insert("win32-x64".to_string(), true);
    assert_eq!(
        phase_jobs(&per_arch, "candidate", false, false, true).expect("per-arch"),
        ["validate", "build-win32-x64"]
    );

    let mut bundle = none.clone();
    bundle.insert("win32-bundle".to_string(), true);
    assert_eq!(
        phase_jobs(&bundle, "candidate", false, false, true).expect("bundle"),
        [
            "validate",
            "assemble-win32-bundle",
            "smoke-win32-arm64",
            "smoke-win32-x64"
        ]
    );
    for (skip_tests, skip_signed) in [(true, false), (false, true)] {
        assert_eq!(
            phase_jobs(&bundle, "candidate", skip_tests, skip_signed, true)
                .expect("skipped bundle smokes nothing"),
            ["validate", "assemble-win32-bundle"],
            "skip_tests={skip_tests} skip_signed={skip_signed}",
        );
    }
    // Callers that build everything in one call keep the smokes on the
    // per-arch groups.
    assert_eq!(
        phase_jobs(&bundle, "candidate", false, false, false).expect("plain bundle"),
        ["validate", "assemble-win32-bundle"]
    );
}

#[test]
fn group_lookups_match_the_upstream_tables() {
    assert_eq!(group_jobs("darwin-arm64"), &["build-darwin-arm64"]);
    assert_eq!(group_jobs("win32-bundle"), &["assemble-win32-bundle"]);
    assert_eq!(group_jobs("termux"), &["termux-deb"]);
    assert!(group_jobs("linux-x64").is_empty());
    assert!(group_jobs("bogus").is_empty());
    assert_eq!(group_smokes("darwin-arm64"), &["smoke-darwin-arm64"]);
    assert!(group_smokes("win32-bundle").is_empty());
    assert!(group_smokes("termux").is_empty());
    assert_eq!(
        effective_smokes("win32-x64", true),
        &[] as &[&str],
        "per-arch smokes move to the bundle call"
    );
    assert_eq!(
        effective_smokes("win32-bundle", true),
        &["smoke-win32-arm64", "smoke-win32-x64"]
    );
    assert_eq!(effective_smokes("win32-x64", false), &["smoke-win32-x64"]);
}

#[test]
fn gating_jobs_keep_only_blocking_results() {
    assert_eq!(
        gating_jobs(["build-darwin-arm64", "build-linux-x64", "validate"]),
        ["build-darwin-arm64", "validate"]
    );
    assert!(gating_jobs(DIAGNOSTIC_JOBS).is_empty());
    let empty: [&str; 0] = [];
    assert!(gating_jobs(empty).is_empty());
}

#[test]
fn admission_emits_all_jobs_only_for_a_full_selection() {
    for (raw, expected) in [
        (None, "true"),
        (Some("termux"), "false"),
        (Some("darwin-arm64,win32-x64"), "false"),
    ] {
        let selected = parse_jobs(raw).expect("parses");
        let lines = admission_lines(&selected);
        let entries: BTreeMap<&str, &str> = lines
            .iter()
            .map(|line| {
                let (key, value) = line.split_once('=').expect("key=value line");
                (key, value)
            })
            .collect();
        assert_eq!(entries.get("all-jobs"), Some(&expected));
        let mut keys: Vec<&str> = entries.keys().copied().collect();
        keys.sort_unstable();
        let mut want: Vec<&str> = JOB_GROUPS.to_vec();
        want.push("all-jobs");
        want.sort_unstable();
        assert_eq!(keys, want);
    }
    let full = admission_lines(&every_selected());
    assert!(full.contains(&"darwin-arm64=true".to_string()));
    assert!(full.contains(&"all-jobs=true".to_string()));
    let mut termux_only = none_selected();
    termux_only.insert("termux".to_string(), true);
    let partial = admission_lines(&termux_only);
    assert!(partial.contains(&"termux=true".to_string()));
    assert!(partial.contains(&"darwin-arm64=false".to_string()));
    assert!(partial.contains(&"all-jobs=false".to_string()));
}
