//! Parity oracles for `bots.desktop.sandbox_host` @ a6d60ed, reached via
//! the `tools/bot_desktop/sandbox_host.py` shim (34 LOC).
//! Upstream oracles: `tests/bots/desktop/test_bot_desktop_published_env.py`
//! (read-back boundary, display shape, drop rules) and
//! `test_bot_desktop_sandbox_chromium.py` (multi-arch probe).

use hermes_tools::sandbox_host::{
    alive_cache_is_fresh, browser_profile_dir, docker_inspect_alive, is_builtin_backend,
    parse_published, plugin_image_advice, remote_dir, resolve_desktop_home, valid_published,
    CHROMIUM_PROBE, DESKTOP_USER, PUBLISHED_KEYS, RELAY_SCRIPT, REQUIRED_BINARIES,
    SANDBOX_IMAGE_HINT,
};
use std::collections::BTreeMap;

fn launcher_env() -> String {
    [
        "DISPLAY=:20",
        "XAUTHORITY=/sbx/hermes-bot-desktop/default/Xauthority",
        "DBUS_SESSION_BUS_ADDRESS=unix:path=/sbx/hermes-bot-desktop/default/bus",
        "XDG_CONFIG_HOME=/sbx/hermes-bot-desktop/default/xdg/config",
        "XDG_CACHE_HOME=/sbx/hermes-bot-desktop/default/xdg/cache",
        "XDG_DATA_HOME=/sbx/hermes-bot-desktop/default/xdg/data",
    ]
    .join("\n")
        + "\n"
}

#[test]
fn only_launcher_keys_are_read_back() {
    let text = launcher_env()
        + "LD_PRELOAD=/sbx/lib/extra.so\nPATH=/sbx/bin\nHTTPS_PROXY=http://proxy.sbx.invalid:3128\nSOME_UNRELATED_NAME=unrelated-4242\n";
    let got = parse_published(&text);
    let mut want = BTreeMap::new();
    want.insert("DISPLAY".to_string(), ":20".to_string());
    want.insert(
        "XAUTHORITY".to_string(),
        "/sbx/hermes-bot-desktop/default/Xauthority".to_string(),
    );
    want.insert(
        "DBUS_SESSION_BUS_ADDRESS".to_string(),
        "unix:path=/sbx/hermes-bot-desktop/default/bus".to_string(),
    );
    want.insert(
        "XDG_CONFIG_HOME".to_string(),
        "/sbx/hermes-bot-desktop/default/xdg/config".to_string(),
    );
    want.insert(
        "XDG_CACHE_HOME".to_string(),
        "/sbx/hermes-bot-desktop/default/xdg/cache".to_string(),
    );
    want.insert(
        "XDG_DATA_HOME".to_string(),
        "/sbx/hermes-bot-desktop/default/xdg/data".to_string(),
    );
    assert_eq!(got, want);
}

#[test]
fn non_plain_x_display_means_not_published() {
    for display in [
        "not a display",
        "localhost:20",
        ":20; true",
        ":20.x",
        ":",
        "",
    ] {
        let text = format!("DISPLAY={display}\nXAUTHORITY=/sbx/Xauthority\n");
        assert_eq!(
            parse_published(&text),
            BTreeMap::new(),
            "display {display:?}"
        );
        if display.is_empty() {
            assert!(!valid_published("DISPLAY", display));
        }
    }
    assert_eq!(parse_published("DISPLAY=:20.0\n"), {
        let mut m = BTreeMap::new();
        m.insert("DISPLAY".to_string(), ":20.0".to_string());
        m
    });
}

#[test]
fn empty_or_control_values_are_dropped() {
    let text = "DISPLAY=:20\nXAUTHORITY=\nXDG_DATA_HOME=/sbx/a\x1b[0m\n";
    let got = parse_published(text);
    assert!(!got.contains_key("XAUTHORITY"));
    assert!(!got.contains_key("XDG_DATA_HOME"));
    assert_eq!(got.get("DISPLAY").map(String::as_str), Some(":20"));
}

#[test]
fn lines_without_equals_are_ignored_and_missing_display_clears() {
    assert_eq!(parse_published("not a line\n"), BTreeMap::new());
    assert_eq!(
        parse_published("XAUTHORITY=/sbx/Xauthority\n"),
        BTreeMap::new()
    );
}

#[test]
fn constants_match_upstream() {
    assert_eq!(DESKTOP_USER, "pn");
    assert_eq!(SANDBOX_IMAGE_HINT, "nousresearch/hermes-sandbox:desktop");
    assert_eq!(
        REQUIRED_BINARIES,
        &[
            "Xvnc",
            "xfwm4",
            "xfce4-panel",
            "xfdesktop",
            "xfsettingsd",
            "dbus-run-session",
            "xauth",
            "xdpyinfo",
            "xprop"
        ]
    );
    assert_eq!(
        PUBLISHED_KEYS,
        &[
            "DISPLAY",
            "XAUTHORITY",
            "DBUS_SESSION_BUS_ADDRESS",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME"
        ]
    );
    assert!(RELAY_SCRIPT.contains("socket.AF_UNIX"));
    assert!(RELAY_SCRIPT.contains("sys.argv[1]"));
}

#[test]
fn plugin_advice_only_for_plugin_backends() {
    assert_eq!(plugin_image_advice(None), None);
    assert_eq!(plugin_image_advice(Some("")), None);
    for builtin in [
        "docker",
        "modal",
        "daytona",
        "vercel_sandbox",
        "local",
        "ssh",
        "managed_modal",
    ] {
        assert!(is_builtin_backend(builtin), "{builtin}");
        assert_eq!(plugin_image_advice(Some(builtin)), None, "{builtin}");
    }
    let advice = plugin_image_advice(Some("myplugin")).expect("plugin advice");
    assert!(advice.contains("myplugin"));
    assert!(advice.contains(SANDBOX_IMAGE_HINT));
}

#[test]
fn sandbox_paths_follow_upstream_layout() {
    assert_eq!(
        remote_dir("/sbx/", "default"),
        "/sbx/hermes-bot-desktop/default"
    );
    assert_eq!(
        remote_dir("/tmp", "p1"),
        "/tmp/hermes-bot-desktop/p1"
    );
    assert_eq!(
        browser_profile_dir("/home/pn"),
        "/home/pn/.hermes/bot-desktop/browser-profile"
    );
    assert_eq!(
        browser_profile_dir("/home/pn/"),
        "/home/pn/.hermes/bot-desktop/browser-profile"
    );
}

#[test]
fn desktop_home_falls_back_to_image_user_or_root() {
    assert_eq!(
        resolve_desktop_home("/home/u\n", true, Some("pn")),
        "/home/u"
    );
    assert_eq!(
        resolve_desktop_home("", true, Some("pn")),
        "/home/pn"
    );
    assert_eq!(resolve_desktop_home("", true, None), "/root");
    assert_eq!(
        resolve_desktop_home("relative/path", true, Some("pn")),
        "/home/pn"
    );
    assert_eq!(resolve_desktop_home("/home/u", false, None), "/root");
}

#[test]
fn docker_inspect_verdict_and_cache_window() {
    assert!(docker_inspect_alive(0, "true\n"));
    assert!(!docker_inspect_alive(0, "false\n"));
    assert!(!docker_inspect_alive(1, "true\n"));
    assert!(!docker_inspect_alive(0, ""));
    assert!(alive_cache_is_fresh(10.0, 7.0));
    assert!(!alive_cache_is_fresh(10.0, 5.0));
    assert!(!alive_cache_is_fresh(10.0, 4.9));
}

#[test]
fn chromium_probe_covers_every_arch_layout() {
    for fragment in [
        "PLAYWRIGHT_BROWSERS_PATH",
        "/opt/playwright",
        ".cache/ms-playwright",
        "chromium-*/chrome-linux*/chrome",
    ] {
        assert!(CHROMIUM_PROBE.contains(fragment), "{fragment}");
    }
}
