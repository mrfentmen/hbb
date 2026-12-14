//! Parity oracles for `scripts/bundles/desktop.py` @ `a6d60ed`.
//!
//! Mirrors `tests/scripts/test_bundle_pnpm.py` (pnpm identity),
//! `tests/scripts/test_desktop_preparation.py::test_flavored_icon_staging_hands_the_admitted_checkout_back`
//! (asset swap + restore after failure),
//! `tests/scripts/test_desktop_bundle_frontends.py` (payload bundles plant
//! tui/web/webapp; non-light variants need payload deps), and
//! `tests/scripts/test_commit_bundle_entrypoints.py` (commit/tag composition
//! guards owned here: channel targets, builder passthrough).

use hermes_tools::bundles_desktop::{
    clean_builder_args, electron_targets, format_bundle_command, host_electron_targets,
    not_release_tag_message, package_args, parse_args, pnpm_command, require_payload,
    resolve_variant, restore_flavored_assets, should_stamp_store_version, snapshot_assets,
    store_version_args, trim_capture_output, validate_channel_target, validate_variant,
    with_flavored_assets, CHANNEL_TARGET_ERROR, DEFAULT_VARIANT, DESCRIPTION,
    PAYLOAD_MISSING_ERROR, PREPARED_EXCLUSIVE_ERROR, PREPARE_ONLY_BUILDER_ARGS_ERROR,
    DesktopBuildError, VARIANTS,
};
use std::path::{Path, PathBuf};

fn owned(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|arg| arg.to_string()).collect()
}

#[test]
fn description_matches_upstream_docstring() {
    assert_eq!(
        DESCRIPTION,
        "Build a complete desktop bundle with the shared Python payload tools."
    );
}

#[test]
fn pnpm_command_resolves_through_the_same_node() {
    let node = Path::new("/tools/node");
    let repo = Path::new("/repo");
    assert_eq!(
        pnpm_command(node, repo),
        vec![
            "/tools/node".to_string(),
            "/repo/scripts/build/node-deps.mjs".to_string(),
            "--pnpm".to_string(),
        ]
    );
}

#[test]
fn not_release_tag_message_matches_python_repr() {
    assert_eq!(
        not_release_tag_message("bogus"),
        "Not a release tag: 'bogus'"
    );
    assert_eq!(
        DesktopBuildError::not_release_tag("v9").to_string(),
        "Not a release tag: 'v9'"
    );
}

#[test]
fn bundle_display_line_has_bundle_prefix() {
    let argv = owned(&["node", "scripts/run-electron-builder.mjs", "--mac"]);
    let rendered = format_bundle_command(&argv);
    assert!(rendered.starts_with("bundle: "));
    assert!(rendered.contains("scripts/run-electron-builder.mjs"));
}

#[test]
fn bundle_display_quotes_words_with_spaces() {
    let argv = owned(&["node", "two words"]);
    assert_eq!(
        format_bundle_command(&argv),
        "bundle: node \"two words\""
    );
}

#[test]
fn capture_output_is_stripped() {
    assert_eq!(trim_capture_output("  1.2.3\n"), "1.2.3");
    assert_eq!(trim_capture_output("\n"), "");
}

#[test]
fn clean_builder_args_drops_double_dash_separators() {
    let argv = owned(&["--win", "--", "msix", "--"]);
    assert_eq!(clean_builder_args(&argv), owned(&["--win", "msix"]));
}

#[test]
fn electron_targets_match_sys_platform_table() {
    assert_eq!(electron_targets("win32"), Some(&["--win", "msix"][..]));
    assert_eq!(
        electron_targets("darwin"),
        Some(&["--mac", "dmg", "zip"][..])
    );
    assert_eq!(electron_targets("linux"), Some(&["--linux", "AppImage"][..]));
    assert_eq!(electron_targets("sunos"), None);
}

#[test]
fn host_targets_come_from_the_same_table() {
    let host = host_electron_targets();
    assert!(!host.is_empty());
    assert!(
        host == ["--win", "msix"]
            || host == ["--mac", "dmg", "zip"]
            || host == ["--linux", "AppImage"]
    );
}

#[test]
fn package_args_order_matches_upstream() {
    let args = package_args(
        Path::new("/job/packager"),
        Path::new("/job/native"),
        "1.2.3",
        &["--mac", "dmg", "zip"],
    );
    assert_eq!(
        args,
        vec![
            "--prepared".to_string(),
            "/job/packager".to_string(),
            "--native-deps".to_string(),
            "/job/native".to_string(),
            "--mac".to_string(),
            "dmg".to_string(),
            "zip".to_string(),
            "-c.extraMetadata.version=1.2.3".to_string(),
        ]
    );
}

#[test]
fn channel_builds_need_macos_or_windows_targets() {
    assert!(validate_channel_target(false, "linux-x64").is_ok());
    assert!(validate_channel_target(true, "darwin-arm64").is_ok());
    assert!(validate_channel_target(true, "win32-x64").is_ok());
    assert_eq!(
        validate_channel_target(true, "linux-x64"),
        Err(DesktopBuildError::ChannelTarget)
    );
    assert_eq!(
        DesktopBuildError::ChannelTarget.to_string(),
        CHANNEL_TARGET_ERROR
    );
}

#[test]
fn payload_guard_matches_variant_gate() {
    assert!(require_payload("light", false).is_ok());
    assert!(require_payload("bundled", true).is_ok());
    assert!(require_payload("store", true).is_ok());
    assert_eq!(
        require_payload("bundled", false),
        Err(DesktopBuildError::PayloadMissing)
    );
    assert_eq!(
        require_payload("store", false),
        Err(DesktopBuildError::PayloadMissing)
    );
    assert_eq!(
        DesktopBuildError::PayloadMissing.to_string(),
        PAYLOAD_MISSING_ERROR
    );
}

#[test]
fn store_quad_only_on_windows_tag_builds_without_channel() {
    assert!(should_stamp_store_version("win32", false, Some("v1.2.3")));
    assert!(!should_stamp_store_version("win32", true, Some("v1.2.3")));
    assert!(!should_stamp_store_version("win32", false, None));
    assert!(!should_stamp_store_version("darwin", false, Some("v1.2.3")));
    assert!(!should_stamp_store_version("linux", false, Some("v1.2.3")));
}

#[test]
fn store_version_args_carry_both_keys() {
    assert_eq!(
        store_version_args("1.2.3.0"),
        vec![
            "-c.extraMetadata.shortVersion=1.2.3.0".to_string(),
            "-c.extraMetadata.shortVersionWindows=1.2.3.0".to_string(),
        ]
    );
}

#[test]
fn variant_default_and_choices_match_argparse() {
    assert_eq!(VARIANTS, &["bundled", "store", "light"]);
    assert_eq!(DEFAULT_VARIANT, "bundled");
    assert_eq!(resolve_variant(None), "bundled");
    assert_eq!(resolve_variant(Some("store")), "store");
    assert_eq!(validate_variant("light"), Ok("light"));
    assert!(matches!(
        validate_variant("nightly"),
        Err(DesktopBuildError::InvalidVariant(_))
    ));
}

#[test]
fn minimal_cli_parses_and_defaults_variant() {
    let args = parse_args(&owned(&["--tag", "v1.2.3"])).expect("minimal parse");
    assert_eq!(args.tag.as_deref(), Some("v1.2.3"));
    assert_eq!(args.commit_build, None);
    assert_eq!(resolve_variant(args.variant.as_deref()), "bundled");
    assert!(args.builder_args.is_empty());
}

#[test]
fn cli_accepts_equals_form_and_passes_builders_through() {
    let args = parse_args(&owned(&[
        "--tag=v1.2.3",
        "--variant=light",
        "--publish=never",
        "--win",
    ]))
    .expect("equals parse");
    assert_eq!(args.tag.as_deref(), Some("v1.2.3"));
    assert_eq!(args.variant.as_deref(), Some("light"));
    assert_eq!(args.builder_args, owned(&["--publish=never", "--win"]));
}

#[test]
fn cli_drops_double_dash_from_builders() {
    let args = parse_args(&owned(&["--tag", "v1.2.3", "--", "--win"])).expect("dash parse");
    assert_eq!(args.builder_args, owned(&["--win"]));
}

#[test]
fn prepared_supplies_the_complete_request() {
    let err = parse_args(&owned(&["--prepared", "/job.json", "--tag", "v1.2.3"])).unwrap_err();
    assert_eq!(err, DesktopBuildError::PreparedExclusive);
    assert_eq!(err.to_string(), PREPARED_EXCLUSIVE_ERROR);
    for extra in [
        owned(&["--prepared", "/job.json", "--commit", "a"]),
        owned(&["--prepared", "/job.json", "--clean"]),
        owned(&["--prepared", "/job.json", "--work", "/w"]),
    ] {
        assert_eq!(parse_args(&extra), Err(DesktopBuildError::PreparedExclusive));
    }
    let ok = parse_args(&owned(&["--prepared", "/job.json", "--variant", "store"]))
        .expect("prepared with variant override parses");
    assert_eq!(ok.prepared, Some(PathBuf::from("/job.json")));
    assert_eq!(ok.variant.as_deref(), Some("store"));
}

#[test]
fn prepare_only_rejects_builder_args() {
    let err = parse_args(&owned(&["--prepare-only", "--win"])).unwrap_err();
    assert_eq!(err, DesktopBuildError::PrepareOnlyWithBuilderArgs);
    assert_eq!(err.to_string(), PREPARE_ONLY_BUILDER_ARGS_ERROR);
    let ok = parse_args(&owned(&["--prepare-only", "--tag", "v1.2.3"])).expect("prepare parse");
    assert!(ok.prepare_only);
    assert!(ok.builder_args.is_empty());
}

#[test]
fn invalid_variant_is_rejected() {
    assert!(matches!(
        parse_args(&owned(&["--variant", "nightly"])),
        Err(DesktopBuildError::InvalidVariant(_))
    ));
}

fn write_tree(root: &Path, files: &[(&str, &[u8])]) {
    for (name, bytes) in files {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&path, bytes).expect("write fixture");
    }
}

#[test]
fn flavored_swap_hands_the_admitted_checkout_back() {
    let tmp = tempfile::TempDir::new().expect("tmp dir");
    let assets = tmp.path().join("assets");
    let rendered = tmp.path().join("rendered");
    write_tree(
        &assets,
        &[
            ("icon.png", b"admitted icon"),
            ("appx/Square150x150Logo.png", b"admitted tile"),
        ],
    );
    write_tree(
        &rendered,
        &[
            ("icon.png", b"canary icon"),
            ("icon-mac.png", b"canary dock icon"),
            ("appx/Square150x150Logo.png", b"canary tile"),
        ],
    );

    let admitted = snapshot_assets(&assets).expect("snapshot");
    assert_eq!(admitted.len(), 2);
    with_flavored_assets(&rendered, &assets, || {
        assert_eq!(
            std::fs::read(assets.join("icon.png")).expect("read"),
            b"canary icon"
        );
        assert!(assets.join("icon-mac.png").is_file());
    })
    .expect("swap");

    assert_eq!(
        std::fs::read(assets.join("icon.png")).expect("read"),
        b"admitted icon"
    );
    assert_eq!(
        std::fs::read(assets.join("appx/Square150x150Logo.png")).expect("read"),
        b"admitted tile"
    );
    assert!(!assets.join("icon-mac.png").exists());
}

#[test]
fn flavored_swap_restores_after_packaging_failure() {
    let tmp = tempfile::TempDir::new().expect("tmp dir");
    let assets = tmp.path().join("assets");
    let rendered = tmp.path().join("rendered");
    write_tree(&assets, &[("icon.png", b"admitted icon")]);
    write_tree(&rendered, &[("icon.png", b"canary icon")]);

    let admitted = snapshot_assets(&assets).expect("snapshot");
    install_flavored_assets(&rendered, &assets).expect("install");
    assert_eq!(
        std::fs::read(assets.join("icon.png")).expect("read"),
        b"canary icon"
    );
    restore_flavored_assets(&assets, &admitted).expect("restore");
    assert_eq!(
        std::fs::read(assets.join("icon.png")).expect("read"),
        b"admitted icon"
    );
}
