//! Parity oracles for `scripts/releases/lanes.py` @ `a6d60ed`.
//!
//! Upstream coverage: `tests/scripts/test_release_lanes.py` — the default set,
//! `select` only/with/without edits and refusals, `parse_list` flattening, the
//! desktop-target cross-check (`scripts/releases/desktop_targets.py`
//! `MANIFEST_TARGETS`), job gating (`JOB_LANES`), the Windows-lane split,
//! `flags`/`from_flags` round-trip and refusals, revision-1 claim widening,
//! pre-lanes claims and the macOS-Intel refusal, targets/handoffs, smokes,
//! and desktop-channel motion. Extra tests below pin the policy bases and
//! refusals, policy-gated publication jobs, `effective` derived flags, and
//! `describe` — same upstream table, no new behavior.

use std::collections::{BTreeMap, BTreeSet};

use hermes_tools::releases_lanes as m;

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn claim(entries: &[(&str, m::ClaimValue)]) -> BTreeMap<String, m::ClaimValue> {
    entries.iter().map(|(key, value)| (key.to_string(), value.clone())).collect()
}

fn running(lanes: &[&str], policy: &str) -> BTreeSet<String> {
    m::jobs_to_run(&set(lanes), policy)
        .unwrap()
        .into_iter()
        .filter(|(_, runs)| *runs)
        .map(|(job, _)| job)
        .collect()
}

#[test]
fn default_builds_everything_but_termux_and_diagnostic_linux() {
    let names: BTreeSet<String> = m::NAMES.iter().map(|name| name.to_string()).collect();
    let expected: BTreeSet<String> =
        names.difference(&set(&["termux", "linux"])).cloned().collect();
    assert_eq!(m::default_lanes(), expected);
    assert_eq!(m::select(None, &[], &[], "stable").unwrap(), m::default_lanes());
    assert!(m::canary_lanes().contains("linux"));
    assert!(!m::has_bundles(&set(&["linux"])));
    let diagnostic: BTreeSet<&str> = m::DIAGNOSTIC_CALLS.iter().copied().collect();
    let candidate: BTreeSet<&str> = m::CANDIDATE_CALLS.iter().copied().collect();
    assert!(diagnostic.is_disjoint(&candidate));
}

#[test]
fn lane_table_has_sixteen_lanes_with_fourteen_on_by_default() {
    assert_eq!(m::LANES.len(), 16);
    assert_eq!(m::NAMES.len(), 16);
    assert_eq!(m::default_lanes().len(), 14);
    assert!(!m::default_lanes().contains("termux"));
    assert!(!m::default_lanes().contains("linux"));
    assert_eq!(m::canary_lanes().len(), 15);
    assert!(!m::canary_lanes().contains("upgrade"));
    assert_eq!(m::commit_lanes(), set(&["windows", "macos-arm64", "smoke"]));
    assert!(m::lane("docker").is_some_and(|lane| lane.default));
    assert!(!m::lane("termux").unwrap().default);
    assert!(m::lane("intel").is_none());
    assert_eq!(m::job_needs("ci"), Some(&["ci"][..]));
    assert_eq!(m::target_lane("windows/x64"), Some("windows"));
    assert_eq!(m::handoff_lane("termux"), Some("termux"));
    assert_eq!(
        m::left_out("docker"),
        Some("the Docker image keeps its previous stable tag")
    );
    assert!(m::left_out("ci").is_none());
}

#[test]
fn select_edits_the_default_or_replaces_it() {
    let cases: &[(Option<&[&str]>, &[&str], &[&str], BTreeSet<String>)] = &[
        (Some(&["windows", "docker"][..]), &[], &[], set(&["windows", "docker"])),
        (None, &["termux", "linux"][..], &[], m::NAMES.iter().map(|name| name.to_string()).collect()),
        (
            None,
            &[],
            &["macos-arm64", "upgrade"][..],
            m::default_lanes().difference(&set(&["macos-arm64", "upgrade"])).cloned().collect(),
        ),
        (Some(&["windows"][..]), &["smoke"][..], &["windows"][..], set(&["smoke"])),
        (Some(&[][..]), &[], &[], BTreeSet::new()),
    ];
    for (only, with, without, expected) in cases {
        assert_eq!(m::select(*only, with, without, "stable").unwrap(), *expected);
    }
}

#[test]
fn select_refuses_unknown_and_contradictory_lanes() {
    let error = m::select(None, &["intel"], &[], "stable").unwrap_err();
    assert!(error.message().contains("unknown lane intel"), "{}", error);
    let error = m::select(None, &["macos-intel"], &[], "stable").unwrap_err();
    assert!(error.message().contains("unknown lane macos-intel"), "{}", error);
    let error = m::select(None, &["ci"], &["ci"], "stable").unwrap_err();
    assert!(error.message().contains("both name ci"), "{}", error);
    let error = m::select(None, &[], &[], "nightly").unwrap_err();
    assert!(error.message().contains("unknown release policy"), "{}", error);
}

#[test]
fn options_flatten_repeats_and_commas() {
    assert_eq!(
        m::parse_list(Some(&["windows, docker", "ci"])),
        Some(vec!["windows".to_string(), "docker".to_string(), "ci".to_string()])
    );
    assert_eq!(m::parse_list(None), None);
    assert_eq!(
        m::parse_list(Some(&[" a,,b ", ""])),
        Some(vec!["a".to_string(), "b".to_string()])
    );
}

#[test]
fn desktop_targets_match_the_manifest() {
    // PARITY: `scripts/releases/desktop_targets.py` MANIFEST_TARGETS at a6d60ed
    // is (macos/arm64, windows/arm64, windows/x64); `TARGET_LANE` must serve
    // exactly that desktop set plus termux.
    let desktop: BTreeSet<String> = m::TARGET_LANE
        .iter()
        .filter(|(target, _)| !target.starts_with("termux/"))
        .map(|(target, _)| target.to_string())
        .collect();
    assert_eq!(desktop, set(&["macos/arm64", "windows/arm64", "windows/x64"]));
}

#[test]
fn every_job_names_real_lanes() {
    let valid: BTreeSet<&str> =
        m::NAMES.iter().chain(m::DERIVED.iter()).copied().collect();
    for (job, needs) in m::JOB_LANES {
        for need in *needs {
            assert!(valid.contains(need), "{job} needs {need}");
        }
    }
    for (target, lane) in m::TARGET_LANE {
        assert!(m::NAMES.contains(lane), "{target}");
    }
    for (handoff, lane) in m::HANDOFF_LANE {
        assert!(valid.contains(lane), "{handoff}");
    }
}

#[test]
fn job_runs_only_when_every_lane_it_needs_is_on() {
    assert_eq!(
        running(&["windows", "docker"], "stable"),
        set(&[
            "docker",
            "publish-docker",
            "candidates-win32-arm64",
            "candidates-win32-x64",
            "candidates-win32-bundle",
            "candidate-manifest",
            "publish-bundles",
        ])
    );
    // A test lane for something that is not built is inert.
    assert!(!m::jobs_to_run(&set(&["upgrade", "windows"]), "stable").unwrap()["transitions-darwin-arm64"]);
    assert!(m::jobs_to_run(&set(&["upgrade", "macos-arm64"]), "stable").unwrap()["transitions-darwin-arm64"]);
    // termux-checks needs both the check and the package.
    assert!(!m::jobs_to_run(&set(&["termux-checks"]), "stable").unwrap()["termux-checks"]);
    assert!(m::jobs_to_run(&set(&["termux-checks", "termux"]), "stable").unwrap()["termux-checks"]);
    assert!(!m::jobs_to_run(&BTreeSet::new(), "stable").unwrap().values().any(|runs| *runs));
}

#[test]
fn each_windows_lane_alone_builds_its_own_package_with_shared_jobs() {
    let shared = set(&[
        "candidates-win32-arm64",
        "candidates-win32-x64",
        "candidates-win32-bundle",
        "candidate-manifest",
        "publish-bundles",
    ]);
    for lanes in [&["windows"][..], &["windows-store"][..]] {
        assert_eq!(running(lanes, "stable"), shared, "{lanes:?}");
    }
    // The signed pipeline's test arms need the signed lane, never the Store one.
    let store_only = m::jobs_to_run(&set(&["windows-store", "smoke", "upgrade"]), "stable").unwrap();
    assert!(!store_only["transitions-win32"] && !store_only["windows-packaged"]);
    assert!(m::jobs_to_run(&set(&["windows", "upgrade"]), "stable").unwrap()["transitions-win32"]);
    // A Store-only release has a manifest and smokes nothing.
    assert!(m::has_bundles(&set(&["windows-store"])));
    assert_eq!(m::targets(&set(&["windows-store"])), BTreeSet::new());
    assert!(!m::runs_smokes(&set(&["windows-store", "smoke"])));
    assert!(!m::advances_desktop(&set(&["windows-store", "macos-arm64"])));
    assert_eq!(
        m::handoffs(&set(&["windows-store"]), &["win32-x64", "windows-universal", "termux"]),
        vec!["win32-x64".to_string(), "windows-universal".to_string()]
    );
}

#[test]
fn flags_round_trip_and_refuse_anything_loose() {
    let flags = m::flags(&set(&["windows", "docker"]));
    assert!(flags["bundles"]);
    assert!(!flags["macos-arm64"]);
    assert!(!flags["desktop-channel"]);
    assert!(m::flags(&m::default_lanes())["desktop-channel"]);
    assert_eq!(m::from_flags(Some(&flags)).unwrap(), set(&["windows", "docker"]));
    assert!(!m::flags(&set(&["docker"]))["bundles"]);
    // A non-boolean flag value is unrepresentable in the Rust type, so the
    // upstream `{**flags, "ci": "true"}` case is enforced statically.
    assert!(m::from_flags(None).unwrap_err().message().contains("boolean for every lane"));
    assert!(m::from_flags(Some(&BTreeMap::new())).unwrap_err().message().contains("boolean for every lane"));
    let mut extra = flags.clone();
    extra.insert("extra".to_string(), true);
    assert!(m::from_flags(Some(&extra)).unwrap_err().message().contains("boolean for every lane"));
    let mut missing = flags.clone();
    missing.remove("ci");
    assert!(m::from_flags(Some(&missing)).unwrap_err().message().contains("boolean for every lane"));
}

#[test]
fn claim_without_a_lanes_revision_keeps_the_store_bundle() {
    // rc.2-v0.22.1 recorded ["docker","windows"] when `windows` also built
    // and submitted the Store bundle.
    let legacy = claim(&[("lanes", m::ClaimValue::List(vec![
        m::ClaimValue::Str("docker".to_string()),
        m::ClaimValue::Str("windows".to_string()),
    ]))]);
    assert_eq!(m::claim_lanes(&legacy).unwrap(), set(&["docker", "windows", "windows-store"]));
    let mut current = legacy.clone();
    current.insert("lanesRevision".to_string(), m::ClaimValue::Int(m::LANES_REVISION));
    assert_eq!(m::claim_lanes(&current).unwrap(), set(&["docker", "windows"]));
    let docker_only = claim(&[("lanes", m::ClaimValue::List(vec![
        m::ClaimValue::Str("docker".to_string()),
    ]))]);
    assert_eq!(m::claim_lanes(&docker_only).unwrap(), set(&["docker"]));
    let mut bad_revision = legacy.clone();
    bad_revision.insert("lanesRevision".to_string(), m::ClaimValue::Int(3));
    assert!(m::claim_lanes(&bad_revision).unwrap_err().message().contains("invalid"));
}

#[test]
fn claim_lanes_refuses_unsorted_duplicate_unknown_and_mistyped_lists() {
    let unsorted = claim(&[("lanes", m::ClaimValue::List(vec![
        m::ClaimValue::Str("windows".to_string()),
        m::ClaimValue::Str("docker".to_string()),
    ]))]);
    assert!(m::claim_lanes(&unsorted).unwrap_err().message().contains("invalid"));
    let duplicated = claim(&[("lanes", m::ClaimValue::List(vec![
        m::ClaimValue::Str("docker".to_string()),
        m::ClaimValue::Str("docker".to_string()),
    ]))]);
    assert!(m::claim_lanes(&duplicated).unwrap_err().message().contains("invalid"));
    let unknown = claim(&[("lanes", m::ClaimValue::List(vec![
        m::ClaimValue::Str("intel".to_string()),
    ]))]);
    assert!(m::claim_lanes(&unknown).unwrap_err().message().contains("invalid"));
    let not_a_list =
        claim(&[("lanes", m::ClaimValue::Str("docker".to_string())), ("lanesRevision", m::ClaimValue::Int(2))]);
    assert!(m::claim_lanes(&not_a_list).unwrap_err().message().contains("invalid"));
    let non_string_item = claim(&[("lanes", m::ClaimValue::List(vec![m::ClaimValue::Int(1)]))]);
    assert!(m::claim_lanes(&non_string_item).unwrap_err().message().contains("invalid"));
}

#[test]
fn pre_lanes_claim_reads_only_while_it_left_macos_intel_out() {
    // Published pre-lanes claims carry includeMacosIntel:false; no build can
    // honour true any more.
    let legacy =
        claim(&[("skipBundles", m::ClaimValue::Bool(false)), ("skipTests", m::ClaimValue::Bool(false))]);
    let mut with_false = legacy.clone();
    with_false.insert("includeMacosIntel".to_string(), m::ClaimValue::Bool(false));
    assert_eq!(m::claim_lanes(&with_false).unwrap(), m::default_lanes());
    assert_eq!(m::claim_lanes(&legacy).unwrap(), m::default_lanes());
    let mut with_true = legacy.clone();
    with_true.insert("includeMacosIntel".to_string(), m::ClaimValue::Bool(true));
    let error = m::claim_lanes(&with_true).unwrap_err();
    assert!(error.message().contains("no longer built"), "{error}");
    let mut with_termux = legacy.clone();
    with_termux.insert("includeTermux".to_string(), m::ClaimValue::Bool(true));
    assert!(m::claim_lanes(&with_termux).unwrap().contains("termux"));
    let skipped_bundles = claim(&[
        ("skipBundles", m::ClaimValue::Bool(true)),
        ("skipTests", m::ClaimValue::Bool(false)),
    ]);
    assert!(!m::has_bundles(&m::claim_lanes(&skipped_bundles).unwrap()));
    let missing = claim(&[("skipBundles", m::ClaimValue::Bool(false))]);
    assert!(m::claim_lanes(&missing).unwrap_err().message().contains("invalid"));
    let mistyped = claim(&[
        ("skipBundles", m::ClaimValue::Int(0)),
        ("skipTests", m::ClaimValue::Bool(false)),
    ]);
    assert!(m::claim_lanes(&mistyped).unwrap_err().message().contains("invalid"));
}

#[test]
fn targets_and_handoffs_follow_the_build_lanes() {
    assert_eq!(
        m::targets(&set(&["windows", "termux"])),
        set(&["windows/x64", "windows/arm64", "termux/aarch64"])
    );
    assert_eq!(
        m::handoffs(&set(&["windows"]), &["win32-x64", "darwin-arm64", "windows-universal", "termux"]),
        vec!["win32-x64".to_string(), "windows-universal".to_string()]
    );
}

#[test]
fn smokes_run_only_for_a_built_desktop_package() {
    assert!(m::runs_smokes(&m::default_lanes()));
    assert!(!m::runs_smokes(&set(&["smoke", "docker", "termux"])));
    assert!(!m::runs_smokes(&set(&["windows"])));
}

#[test]
fn desktop_channel_moves_only_for_the_full_desktop_set() {
    assert!(m::advances_desktop(&m::default_lanes()));
    assert!(!m::advances_desktop(&set(&["windows", "docker"])));
    assert!(!m::advances_desktop(&set(&["macos-arm64"])));
    // A release that moves no channel is finished once public.
    assert!(m::moves_channels(&set(&["docker"])));
    assert!(m::moves_channels(&set(&["windows", "macos-arm64"])));
    assert!(!m::moves_channels(&set(&["windows"])));
    assert!(!m::moves_channels(&BTreeSet::new()));
}

#[test]
fn policies_start_from_their_base_and_refuse_their_lanes() {
    assert_eq!(m::policy_base("stable").unwrap(), m::default_lanes());
    assert_eq!(m::policy_base("canary").unwrap(), m::canary_lanes());
    assert_eq!(m::policy_base("commit").unwrap(), m::commit_lanes());
    assert_eq!(m::policy_refused("stable").unwrap(), BTreeSet::new());
    assert_eq!(m::policy_refused("canary").unwrap(), set(&["upgrade"]));
    assert_eq!(m::policy_refused("commit").unwrap(), m::commit_refused());
    let error = m::select(None, &["upgrade"], &[], "canary").unwrap_err();
    assert!(error.message().contains("a canary claim cannot run upgrade"), "{error}");
    let error = m::select(Some(&["smoke"]), &[], &[], "commit").unwrap_err();
    assert!(error.message().contains("must build at least one bundle"), "{error}");
    assert_eq!(
        m::select(Some(&["windows", "smoke"]), &[], &[], "commit").unwrap(),
        set(&["windows", "smoke"])
    );
}

#[test]
fn publication_jobs_belong_to_their_policies() {
    let desktop = set(&["windows", "macos-arm64"]);
    let stable = m::jobs_to_run(&desktop, "stable").unwrap();
    let canary = m::jobs_to_run(&desktop, "canary").unwrap();
    let commit = m::jobs_to_run(&set(&["windows", "smoke"]), "commit").unwrap();
    assert!(stable["publish-bundles"] && !stable["publish-canary"] && !stable["publish-commit"]);
    assert!(canary["publish-canary"] && !canary["publish-bundles"] && !canary["publish-commit"]);
    assert!(commit["publish-commit"] && !commit["publish-bundles"] && !commit["publish-canary"]);
    assert!(stable["publish-docker"] && canary["publish-docker"] && !commit["publish-docker"]);
}

#[test]
fn effective_adds_derived_flags_and_describe_lists_off_lanes() {
    let on = m::effective(&set(&["windows"]));
    assert!(on.contains("bundles") && on.contains("windows-build"));
    assert!(!on.contains("desktop-channel"));
    let full = m::effective(&m::default_lanes());
    assert!(full.contains("bundles") && full.contains("desktop-channel") && full.contains("windows-build"));
    let text = m::describe(&set(&["windows"]));
    assert!(text.starts_with("on: windows; off: "), "{text}");
    assert!(text.contains("docker"));
    assert!(!text.contains("on: windows,"));
    assert_eq!(m::describe(&BTreeSet::new()), format!("on: none; off: {}", m::NAMES.join(", ")));
}
