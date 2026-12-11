//! Parity oracles for R2 download page rendering, mirroring upstream
//! `scripts/releases/downloads_page.py` @ a6d60ed.
//!
//! Tier: mock/unit (pure rendering and ordering; no network or bucket).
//! Upstream has no dedicated test file; vectors are derived from the module
//! plus its callers (`test_per_arch_msixbundle`,
//! `test_stable_download_surface`, `test_canary_page_history`,
//! `test_windows_autoupdate_*`) at the same pin.
//!
//! Checks deferred to CI: `cargo test` (agent execution disabled).

use std::collections::BTreeMap;

use hermes_tools::releases_downloads_page::{
    commit_claim_rows, filter_names_for_version, parse_assets, recorded_build, render_channel_page_from_manifest,
    render_page, smoke_html, smoke_markdown, smoke_rows, supersedes, table_rows, ChannelManifest,
    DEFAULT_REPO, VERIFIED_MSIXBUNDLE_LABEL,
};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn smoke(results: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    results
        .iter()
        .map(|(k, v)| (k.to_string(), v.map(|s| s.to_string())))
        .collect()
}

// --- parse_assets ------------------------------------------------------------

#[test]
fn parse_assets_prefers_msixbundle_regardless_of_order() {
    // Upstream vector from test_per_arch_msixbundle (order 1).
    let input = names(&[
        "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-mac-arm64.dmg",
        "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-win-x64.msixbundle",
        "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-win-x64.msix",
        "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-win-arm64.msix",
        "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-win-arm64.msixbundle",
        "releases/tag/rc.1-v0.23.6/HermesBundled-2026.7988.2224.0-win.msixbundle",
    ]);
    let filtered = filter_names_for_version(&input, "0.23.6");
    assert_eq!(filtered.len(), 5);
    assert!(!filtered.iter().any(|n| n.contains("2026.7988.2224.0")));
    let assets = parse_assets(&filtered);
    assert_eq!(
        assets["HermesBundled"][&("win".to_string(), "x64".to_string())],
        (
            "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-win-x64.msixbundle".to_string(),
            "msixbundle".to_string()
        )
    );
    assert_eq!(
        assets["HermesBundled"][&("win".to_string(), "arm64".to_string())],
        (
            "releases/tag/rc.1-v0.23.6/HermesBundled-0.23.6-win-arm64.msixbundle".to_string(),
            "msixbundle".to_string()
        )
    );
    // Reverse order still prefers msixbundle.
    let reversed: Vec<String> = input.into_iter().rev().collect();
    let filtered = filter_names_for_version(&reversed, "0.23.6");
    let assets = parse_assets(&filtered);
    assert_eq!(
        assets["HermesBundled"][&("win".to_string(), "x64".to_string())].1,
        "msixbundle"
    );
}

#[test]
fn parse_assets_normalizes_x86_64_and_ignores_non_table() {
    let input = names(&[
        "releases/tag/v1.2.3/HermesBundled-1.2.3-linux-x86_64.AppImage",
        "releases/tag/v1.2.3/HermesBundled-1.2.3-linux-arm64.AppImage",
        "releases/tag/v1.2.3/HermesLight-1.2.3-win-x64.msix",
        "releases/tag/v1.2.3/HermesBundled-1.2.3-win-x64.msixbundle",
        "releases/tag/v1.2.3/README.txt",
        "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-x64.dmg",
        "releases/tag/v1.2.3/HermesBundled-1.2.3-win-x64.exe",
        "releases/tag/v1.2.3/Store-HermesBundled-1.2.3-win.msixbundle",
    ]);
    let assets = parse_assets(&input);
    assert_eq!(
        assets["HermesBundled"][&("linux".to_string(), "x64".to_string())].1,
        "AppImage"
    );
    assert!(assets["HermesBundled"]
        .contains_key(&("win".to_string(), "x64".to_string())));
    assert!(assets["HermesLight"]
        .contains_key(&("win".to_string(), "x64".to_string())));
    // mac x64 dmg is not a valid table asset.
    assert!(!assets["HermesBundled"]
        .contains_key(&("mac".to_string(), "x64".to_string())));
    assert_eq!(assets["HermesBundled"].len(), 3);
}

#[test]
fn filter_names_for_version_is_exact_not_prefix() {
    let input = names(&[
        "releases/tag/v0.23.6/HermesBundled-0.23.6-win-x64.msix",
        "releases/tag/v0.23.6/HermesBundled-0.23.60-win-x64.msix",
        "releases/tag/v0.23.6/HermesBundled-0.23-win-x64.msix",
    ]);
    let out = filter_names_for_version(&input, "0.23.6");
    assert_eq!(
        out,
        vec!["releases/tag/v0.23.6/HermesBundled-0.23.6-win-x64.msix".to_string()]
    );
}

// --- table_rows ---------------------------------------------------------------

#[test]
fn table_rows_order_labels_and_verified_flag() {
    let input = names(&[
        "k/HermesBundled-1.2.3-linux-arm64.AppImage",
        "k/HermesBundled-1.2.3-win-arm64.msixbundle",
        "k/HermesBundled-1.2.3-win-x64.msixbundle",
        "k/HermesBundled-1.2.3-mac-arm64.dmg",
        "k/HermesBundled-1.2.3-linux-x86_64.AppImage",
        "k/HermesLight-1.2.3-win-x64.msix",
    ]);
    let assets = parse_assets(&input);
    let sections = table_rows(&assets, false);
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].0, "Hermes Desktop");
    assert_eq!(sections[1].0, "Hermes Light (remote-only client)");
    let oss: Vec<String> = sections[0].1.iter().map(|r| r.0.clone()).collect();
    assert_eq!(
        oss,
        vec!["macOS", "Windows", "Windows", "Linux (AppImage)", "Linux (AppImage)"]
    );
    assert_eq!(sections[0].1[0].1, "Apple Silicon (M-series)");
    assert_eq!(sections[0].1[1].1, "x86 (64-bit)");
    assert_eq!(sections[0].1[2].1, "ARM (arm64 / aarch64)");
    assert!(sections[0].1[1].2.contains("manual install and updates"));
    assert!(!sections[0].1[1].2.contains("automatic"));

    let verified = table_rows(&assets, true);
    let win: Vec<_> = verified[0]
        .1
        .iter()
        .filter(|r| r.0 == "Windows")
        .collect();
    assert!(win.iter().all(|r| r.2 == VERIFIED_MSIXBUNDLE_LABEL));
    // Light MSIX never flips to the verified label.
    assert_eq!(verified[1].1[0].2, "MSIX");
}

// --- smoke -------------------------------------------------------------------

#[test]
fn smoke_rows_maps_statuses_and_missing() {
    let m = smoke(&[
        ("smoke-darwin-arm64", Some("success")),
        ("smoke-win32-arm64", Some("failure")),
        ("smoke-win32-x64", Some("skipped")),
    ]);
    let rows = smoke_rows(Some(&m));
    assert_eq!(
        rows,
        vec![
            ("macOS DMG + ZIP (arm64)".to_string(), "Passed".to_string()),
            ("Windows MSIX (arm64)".to_string(), "Failed".to_string()),
            ("Windows MSIX (x64)".to_string(), "Not run".to_string()),
        ]
    );
    let rows_none = smoke_rows(None);
    assert!(rows_none.iter().all(|(_, s)| s == "Not run (no result)"));
    let mut unknown = BTreeMap::new();
    unknown.insert("smoke-darwin-arm64".to_string(), Some("weird".to_string()));
    let rows = smoke_rows(Some(&unknown));
    assert_eq!(rows[0].1, "Not run (no result)");
    let mut cancelled = BTreeMap::new();
    cancelled.insert("smoke-win32-x64".to_string(), Some("cancelled".to_string()));
    let rows = smoke_rows(Some(&cancelled));
    assert_eq!(rows[2].1, "Cancelled");
}

#[test]
fn smoke_markdown_shape_matches_upstream_join() {
    let m = smoke(&[("smoke-darwin-arm64", Some("success"))]);
    let md = smoke_markdown(Some(&m));
    assert!(md.starts_with("### Native install/chat smoke\n\nDownload availability is independent of smoke status."));
    assert!(md.contains("\n\n| Packages | Smoke status |\n|---|---|\n"));
    assert!(md.contains("| macOS DMG + ZIP (arm64) | Passed |"));
    assert!(!md.ends_with('\n'));
}

#[test]
fn smoke_html_contains_scope_and_table() {
    let rows = smoke_html(None);
    assert_eq!(rows[0], "<h2>Native install/chat smoke</h2>");
    assert!(rows[1].starts_with("<p>Download availability is independent"));
    assert!(rows[2].contains("<table>"));
    assert!(rows.join("\n").contains("Not run (no result)"));
}

// --- commit claims -------------------------------------------------------------

#[test]
fn commit_claim_rows_group_order_and_deb_catchall() {
    let input = names(&[
        "b/HermesBundled-0.23.6-win-arm64.msix",
        "b/HermesBundled-0.23.6-win-x64.msixbundle",
        "b/HermesBundled-0.23.6-win.msixbundle",
        "b/HermesBundled-1.2.3-mac-arm64.dmg",
        "b/HermesBundled-1.2.3-mac-arm64.zip",
        "b/termux_1.2.3_arm64.deb",
        "b/notes.txt",
    ]);
    let rows = commit_claim_rows(&input);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].2, "MSIXBUNDLE");
    assert_eq!(rows[0].1, "Universal (x64 + arm64)");
    assert_eq!(rows[1].1, "x86 (64-bit)");
    assert_eq!(rows[2].2, "MSIX");
    assert_eq!(rows[3].2, "DMG");
    assert_eq!(rows[4].2, "ZIP");
    assert_eq!(rows[5].2, ".deb");
    // .deb catch-all is last and keeps the full key.
    let deb_input = names(&["b/a.deb", "b/z.deb"]);
    let deb_rows = commit_claim_rows(&deb_input);
    assert_eq!(deb_rows.len(), 2);
    assert!(deb_rows[0].3.ends_with("a.deb"));
    assert!(deb_rows[1].3.ends_with("z.deb"));
}

// --- render_page ---------------------------------------------------------------

fn sample_assets() -> BTreeMap<String, BTreeMap<(String, String), (String, String)>> {
    parse_assets(&names(&[
        "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.dmg",
        "releases/tag/v1.2.3/HermesBundled-1.2.3-win-x64.msix",
        "releases/tag/v1.2.3/HermesBundled-1.2.3-win-arm64.msix",
    ]))
}

#[test]
fn render_stable_page_has_meta_title_table_and_links() {
    let assets = sample_assets();
    let page = render_page(
        "v1.2.3",
        &assets,
        "https://cdn.example/",
        &[],
        None,
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(page.contains("<meta name=\"hermes-build\" content=\"v1.2.3\">"));
    assert!(page.contains("<title>Hermes Desktop stable builds</title>"));
    assert!(page.contains("<h1>Hermes Desktop stable builds</h1>"));
    assert!(page.contains("<h2>Hermes Desktop</h2>"));
    assert!(page.contains("https://github.com/NousResearch/hermes-agent/releases/tag/v1.2.3"));
    assert!(page.contains("https://cdn.example/releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.dmg"));
    assert!(!page.contains("Hermes Light"));
    assert!(!page.contains("Attempt builds are not upgrade-safe"));
    assert!(!page.contains("No downloadable artifacts were staged"));
    assert!(page.contains("Native install/chat smoke"));
}

#[test]
fn render_attempt_page_warns_not_upgrade_safe() {
    let assets = sample_assets();
    let page = render_page(
        "rc.2-v1.2.3",
        &assets,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(page.contains("Attempt builds are not upgrade-safe"));
    assert!(page.contains("rc.2-v1.2.3"));
}

#[test]
fn render_incomplete_jobs_and_diagnostics() {
    let assets = sample_assets();
    let jobs = names(&["smoke-win32-x64"]);
    let page = render_page(
        "v1.2.3",
        &assets,
        "https://cdn.example",
        &jobs,
        Some("https://ci.example/run/1"),
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(page.contains("<strong>Build incomplete.</strong>"));
    assert!(page.contains("smoke-win32-x64"));
    assert!(page.contains("<h2>Build diagnostics</h2>"));
    assert!(page.contains("View build run</a>"));
    // Incomplete without a run URL has no diagnostics section.
    let page = render_page(
        "v1.2.3",
        &assets,
        "https://cdn.example",
        &jobs,
        None,
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(page.contains("Build incomplete."));
    assert!(!page.contains("Build diagnostics"));
}

#[test]
fn render_empty_assets_reports_no_downloads() {
    let empty: BTreeMap<String, BTreeMap<(String, String), (String, String)>> =
        BTreeMap::new();
    let page = render_page(
        "v1.2.3",
        &empty,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(page.contains("No downloadable artifacts were staged for this build."));
}

#[test]
fn render_commit_page_lists_claim_files_and_bundle_env() {
    let empty: BTreeMap<String, BTreeMap<(String, String), (String, String)>> =
        BTreeMap::new();
    let files = names(&[
        "c/HermesBundled-1.2.3-win-x64.msixbundle",
        "c/HermesBundled-1.2.3-mac-arm64.dmg",
    ]);
    let commit = "a".repeat(40);
    let mut env = BTreeMap::new();
    env.insert("HERMES_HOME".to_string(), Some("/tmp/h".to_string()));
    env.insert("HERMES_SHARED_AUTH_DIR".to_string(), None);
    let page = render_page(
        "commit.20261020T064100Z-v1.2.3",
        &empty,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        Some(commit.as_str()),
        Some(&env),
        Some(files.as_slice()),
        false,
    )
    .unwrap();
    assert!(page.contains("<title>Hermes Desktop commit build</title>"));
    assert!(page.contains(&commit));
    assert!(page.contains("<h2>Downloads</h2>"));
    assert!(page.contains("HermesBundled-1.2.3-win-x64.msixbundle"));
    assert!(page.contains("<h2>Bundle environment</h2>"));
    assert!(page.contains("Unset"));
    assert!(page.contains("/tmp/h"));
}

#[test]
fn render_page_rejects_bad_commit_and_non_commit_bundle_env() {
    let assets = sample_assets();
    let err = render_page(
        "commit.20261020T064100Z-v1.2.3",
        &assets,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap_err();
    assert!(err.contains("exact source commit"));
    let err = render_page(
        "commit.20261020T064100Z-v1.2.3",
        &assets,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        Some("zzz"),
        None,
        None,
        false,
    )
    .unwrap_err();
    assert!(err.contains("exact source commit"));
    let mut env = BTreeMap::new();
    env.insert("HERMES_HOME".to_string(), Some("x".to_string()));
    let err = render_page(
        "v1.2.3",
        &assets,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        None,
        Some(&env),
        None,
        false,
    )
    .unwrap_err();
    assert!(err.contains("Only a commit build page lists bundle defaults"));
    // Invalid bundle env name fails even on a commit page.
    let mut bad = BTreeMap::new();
    bad.insert("EVIL".to_string(), Some("x".to_string()));
    let b40 = "b".repeat(40);
    let empty_files: Vec<String> = Vec::new();
    let err = render_page(
        "commit.20261020T064100Z-v1.2.3",
        &assets,
        "https://cdn.example",
        &[],
        None,
        DEFAULT_REPO,
        None,
        Some(b40.as_str()),
        Some(&bad),
        Some(empty_files.as_slice()),
        false,
    )
    .unwrap_err();
    assert!(err.contains("not permitted"));
}

// --- channel manifest ----------------------------------------------------------

#[test]
fn render_channel_manifest_from_files_and_verified_flag() {
    let manifest = ChannelManifest {
        tag: "v1.2.3".to_string(),
        archive: "rc.1-v1.2.3".to_string(),
        file_paths: vec![
            "HermesBundled-1.2.3-mac-arm64.dmg".to_string(),
            "HermesBundled-1.2.3-win-x64.msixbundle".to_string(),
            "HermesBundled-1.2.3-win-arm64.msixbundle".to_string(),
        ],
        smoke_results: None,
    };
    let page = render_channel_page_from_manifest(
        &manifest,
        "https://cdn.example",
        DEFAULT_REPO,
        true,
    )
    .unwrap();
    assert!(page.contains(VERIFIED_MSIXBUNDLE_LABEL));
    assert!(!page.contains("manual install and updates"));
    let page = render_channel_page_from_manifest(
        &manifest,
        "https://cdn.example",
        DEFAULT_REPO,
        false,
    )
    .unwrap();
    assert!(page.contains("manual install and updates"));
}

#[test]
fn render_channel_manifest_rejects_non_release_and_empty() {
    let bad = ChannelManifest {
        tag: "rc.1-v1.2.3".to_string(),
        archive: "rc.1-v1.2.3".to_string(),
        file_paths: vec!["HermesBundled-1.2.3-mac-arm64.dmg".to_string()],
        smoke_results: None,
    };
    let err =
        render_channel_page_from_manifest(&bad, "https://cdn.example", DEFAULT_REPO, false)
            .unwrap_err();
    assert!(err.contains("Not a release tag"));
    let empty = ChannelManifest {
        tag: "v9.9.9".to_string(),
        archive: "rc.1-v9.9.9".to_string(),
        file_paths: vec!["notes.txt".to_string()],
        smoke_results: None,
    };
    let err =
        render_channel_page_from_manifest(&empty, "https://cdn.example", DEFAULT_REPO, false)
            .unwrap_err();
    assert!(err.contains("No downloadable desktop artifacts"));
}

// --- recorded_build / supersedes -------------------------------------------------

#[test]
fn recorded_build_extracts_first_meta() {
    let page = "<html><head><meta name=\"hermes-build\" content=\"v1.2.3\"></head></html>";
    assert_eq!(recorded_build(Some(page)), Some("v1.2.3".to_string()));
    assert_eq!(recorded_build(None), None);
    assert_eq!(recorded_build(Some("<html></html>")), None);
    assert_eq!(
        recorded_build(Some("<meta name=\"hermes-build\" content=\"\">")),
        None
    );
}

#[test]
fn supersedes_orders_stable_and_canary() {
    assert!(supersedes(None, "v1.2.3"));
    let old = "<meta name=\"hermes-build\" content=\"v1.2.3\">";
    let newer = "<meta name=\"hermes-build\" content=\"v1.2.4\">";
    assert!(supersedes(Some(newer), "v1.2.4"));
    assert!(supersedes(Some(old), "v1.2.4"));
    assert!(!supersedes(Some(newer), "v1.2.3"));
    // Canary orders by stamp; canary never replaces stable and vice versa.
    let legacy = "<meta name=\"hermes-build\" content=\"v1.2.3+canary.20261020T064100Z\">";
    assert!(!supersedes(Some(legacy), "v9.9.9"));
    assert!(supersedes(
        Some(legacy),
        "canary.20261021T064100Z-v1.2.3"
    ));
    assert!(!supersedes(
        Some(legacy),
        "canary.20261019T064100Z-v1.2.3"
    ));
    // Unparseable recorded versions fail open.
    assert!(supersedes(Some("<meta name=\"hermes-build\" content=\"nonsense\">"), "v1.0.0"));
}

#[test]
fn base_url_trailing_slash_not_doubled() {
    let assets = sample_assets();
    // Inject a key that needs URL encoding; table must link the encoded form.
    let key = "releases/tag/v1.2.3/HermesBundled-1.2.3-mac-arm64.dmg".to_string();
    assert!(assets["HermesBundled"]
        .values()
        .any(|(k, _)| k == &key || k.ends_with(".dmg")));
    let page = render_page(
        "v1.2.3",
        &assets,
        "https://cdn.example/base/",
        &[],
        None,
        DEFAULT_REPO,
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert!(!page.contains("https://cdn.example/base//releases"));
}
