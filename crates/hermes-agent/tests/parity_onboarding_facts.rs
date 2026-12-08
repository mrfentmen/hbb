//! Rust parity test for `agent/onboarding_facts.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream ships no dedicated test for this module (its
//! consumers — setup beat tool, TUI/gateway onboarding — monkeypatch
//! `read_facts` wholesale), so the tests below derive from the module source:
//! the `_OS` mapping, the `or`-fallbacks, and the `facts_source` ternary.

use hermes_agent::onboarding_facts::{
    read_facts, suggested_name, HostSummaryInput, OnboardingFacts,
};

fn host() -> HostSummaryInput<'static> {
    HostSummaryInput {
        os_family: Some("darwin"),
        native_arch: Some("arm64"),
        machine_kind: "Mac",
        nvidia_platform: None,
        locale: Some("en_US"),
        full_name: Some("Ada Lovelace"),
    }
}

// TIER: unit — the class-A fact set on a Mac: `_OS["darwin"] -> "macos"`, host
// locale, catalog plugins, tours flag passed through.
// PARITY: agent/onboarding_facts.py lines 21-27
#[test]
fn darwin_maps_to_macos_with_host_defaults() {
    let facts = read_facts(None, None, host(), vec!["spark-setup".into()], true);
    assert_eq!(
        facts,
        OnboardingFacts {
            os: "macos",
            arch: "arm64".into(),
            machine_kind: "Mac".into(),
            nvidia_platform: None,
            facts_source: "local",
            locale: Some("en_US".into()),
            plugins: vec!["spark-setup".into()],
            tours: true,
        }
    );
}

// TIER: unit — `_OS.get(..., "linux")`: win32 → windows; unknown and missing
// families are Linux. PARITY: agent/onboarding_facts.py lines 12, 24
#[test]
fn unknown_or_missing_os_family_is_linux() {
    for family in [Some("win32"), Some("linux"), Some("OpenBSD"), None] {
        let facts = read_facts(
            None,
            None,
            HostSummaryInput {
                os_family: family,
                ..host()
            },
            vec![],
            false,
        );
        let expected = if family == Some("win32") {
            "windows"
        } else {
            "linux"
        };
        assert_eq!(facts.os, expected, "{family:?}");
    }
}

// TIER: unit — `locale or host["locale"]`: the desktop's UI language wins, but
// an empty string is falsy upstream and falls back to the host locale.
// PARITY: agent/onboarding_facts.py lines 16, 26
#[test]
fn desktop_locale_wins_only_when_truthy() {
    assert_eq!(
        read_facts(None, Some("de_DE"), host(), vec![], true).locale,
        Some("de_DE".into())
    );
    assert_eq!(
        read_facts(None, Some(""), host(), vec![], true).locale,
        Some("en_US".into())
    );
    assert_eq!(
        read_facts(None, None, host(), vec![], true).locale,
        Some("en_US".into())
    );
}

// TIER: unit — the desktop says whose computer this is: only the exact word
// "remote" marks remote facts; any other spelling is local.
// PARITY: agent/onboarding_facts.py line 26
#[test]
fn facts_source_is_remote_only_on_exact_match() {
    assert_eq!(
        read_facts(Some("remote"), None, host(), vec![], true).facts_source,
        "remote"
    );
    for source in [Some("REMOTE"), Some("shared"), Some(""), None] {
        assert_eq!(
            read_facts(source, None, host(), vec![], true).facts_source,
            "local",
            "{source:?}"
        );
    }
}

// TIER: unit — a missing `native_arch` key reads as the empty-string default,
// and the summary's None fields stay None.
// PARITY: agent/onboarding_facts.py lines 24-25 (machine.get defaults)
#[test]
fn missing_keys_take_the_dataclass_defaults() {
    let facts = read_facts(
        None,
        None,
        HostSummaryInput {
            os_family: None,
            native_arch: None,
            machine_kind: "computer",
            nvidia_platform: Some("rtx_spark"),
            locale: None,
            full_name: None,
        },
        vec![],
        false,
    );
    assert_eq!(facts.arch, "");
    assert_eq!(facts.locale, None);
    assert_eq!(facts.nvidia_platform.as_deref(), Some("rtx_spark"));
    assert!(!facts.tours);
}

// TIER: unit — the OS account's real name for the name card; it is not part of
// the fact set. PARITY: agent/onboarding_facts.py lines 30-35
#[test]
fn suggested_name_reads_the_summary_full_name() {
    assert_eq!(suggested_name(&host()), Some("Ada Lovelace"));
    let anonymous = HostSummaryInput {
        full_name: None,
        ..host()
    };
    assert_eq!(suggested_name(&anonymous), None);
}
