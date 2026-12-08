//! Parity tests for the pure Desktop/shared contract leaves @ a6d60ed.
//!
//! Oracles are the upstream TypeScript modules and their vitest files. Every
//! expected value below is an independent literal from the oracle, never
//! recomputed from the implementation.

use hermes_desktop::contract_leaves::{
    base64::bytes_to_base64,
    docs::DESKTOP_DOCS_URL,
    drop_affordance::{COMPOSER_DROP_ACTIVE_CLASS, COMPOSER_DROP_FADE_CLASS},
    embed_size::{EMBED_DEFAULT_H, EMBED_MAX_H},
    embed_types::RichFenceProps,
    interpolation::{has_interpolation, INTERPOLATION_RE},
    onboarding_phase::OnboardingPhase,
    profile_id::{is_valid_profile_id, PROFILE_ID_ARG_RE},
    roster_source_status::{roster_source_status, RosterSource},
    thread_types::RestoreMessageTarget,
    version_label::short_version,
    window_size_types::WindowSizeMode,
};

/// Oracle: `window-size-types.ts` — exactly two modes.
#[test]
fn window_size_modes_round_trip() {
    assert_eq!(WindowSizeMode::Normal.as_str(), "normal");
    assert_eq!(WindowSizeMode::Onboarding.as_str(), "onboarding");
    assert_eq!(WindowSizeMode::parse("normal"), Some(WindowSizeMode::Normal));
    assert_eq!(
        WindowSizeMode::parse("onboarding"),
        Some(WindowSizeMode::Onboarding)
    );
    assert_eq!(WindowSizeMode::parse("compact"), None);
}

/// Oracle: `drop-affordance.ts` — exact Tailwind classes.
#[test]
fn composer_drop_classes_are_exact() {
    assert_eq!(
        COMPOSER_DROP_FADE_CLASS,
        "transition-opacity duration-150 ease-out"
    );
    assert_eq!(COMPOSER_DROP_ACTIVE_CLASS, "opacity-60");
}

/// Oracle: `interpolation.ts` — non-empty `{!...}` with no newline.
#[test]
fn interpolation_predicate_matches_js_regex() {
    assert_eq!(INTERPOLATION_RE, r"\{!(.+?)\}");
    assert!(has_interpolation("hello {!name}"));
    assert!(has_interpolation("{!a}{!b}"));
    assert!(!has_interpolation("{!}"));
    assert!(!has_interpolation("{!a\nb}"));
    assert!(!has_interpolation("plain text"));
}

/// Oracle: `thread/types.ts` — `userOrdinal` is nullable.
#[test]
fn restore_target_keeps_nullable_ordinal() {
    let target = RestoreMessageTarget {
        text: "hello".to_string(),
        user_ordinal: None,
    };
    assert_eq!(target.user_ordinal, None);
    assert_eq!(
        RestoreMessageTarget {
            text: "hello".to_string(),
            user_ordinal: Some(2),
        }
        .user_ordinal,
        Some(2)
    );
}

/// Oracle: `onboarding-phase.ts` — default is idle; all five values parse.
#[test]
fn onboarding_phase_default_and_values() {
    assert_eq!(OnboardingPhase::default(), OnboardingPhase::Idle);
    assert_eq!(OnboardingPhase::Idle.as_str(), "idle");
    for phase in [
        OnboardingPhase::Idle,
        OnboardingPhase::Shown,
        OnboardingPhase::Done,
        OnboardingPhase::Failed,
        OnboardingPhase::Skipped,
    ] {
        assert_eq!(OnboardingPhase::parse(phase.as_str()), Some(phase));
    }
    assert_eq!(OnboardingPhase::parse("cancelled"), None);
}

/// Oracle: `roster-source-status.ts` — reachable, error spread, sign-in spread.
#[test]
fn roster_source_status_matches_upstream_rules() {
    let healthy = roster_source_status(&RosterSource {
        profiles: Some(vec!["p1".to_string()]),
        error: None,
        needs_sign_in: false,
    });
    assert!(healthy.reachable);
    assert_eq!(healthy.error, None);
    assert!(!healthy.needs_sign_in);

    let on_demand = roster_source_status(&RosterSource {
        profiles: Some(vec![]),
        error: Some("connect-on-demand".to_string()),
        needs_sign_in: true,
    });
    assert!(on_demand.reachable);
    assert_eq!(on_demand.error.as_deref(), Some("connect-on-demand"));
    assert!(on_demand.needs_sign_in);

    let broken = roster_source_status(&RosterSource {
        profiles: None,
        error: Some("offline".to_string()),
        needs_sign_in: false,
    });
    assert!(!broken.reachable);
    assert_eq!(broken.error.as_deref(), Some("offline"));
}

/// Oracle: `embed-size.ts` — 33dvh cap and 320px fallback.
#[test]
fn embed_size_constants_are_exact() {
    assert_eq!(EMBED_MAX_H, "33dvh");
    assert_eq!(EMBED_DEFAULT_H, 320);
}

/// Oracle: `embeds/types.ts` — optional streaming flag.
#[test]
fn rich_fence_props_keep_optional_streaming() {
    let props = RichFenceProps {
        code: "graph TD".to_string(),
        streaming: None,
    };
    assert_eq!(props.streaming, None);
    assert_eq!(
        RichFenceProps {
            code: "graph TD".to_string(),
            streaming: Some(true),
        }
        .streaming,
        Some(true)
    );
}

/// Oracle: `profile-id.ts` — 1 lowercase/digit lead, then 0–63 safe chars.
#[test]
fn profile_id_grammar_matches_upstream() {
    assert_eq!(PROFILE_ID_ARG_RE, r"^[a-z0-9][a-z0-9_-]{0,63}$");
    assert!(is_valid_profile_id("default"));
    assert!(is_valid_profile_id("a"));
    assert!(is_valid_profile_id("a_1-b"));
    assert!(is_valid_profile_id(&"a".repeat(64)));
    assert!(!is_valid_profile_id(""));
    assert!(!is_valid_profile_id(&"a".repeat(65)));
    assert!(!is_valid_profile_id("Default"));
    assert!(!is_valid_profile_id("-a"));
    assert!(!is_valid_profile_id("a.b"));
}

/// Oracle: `version-label.test.ts` — keep `+distance`, drop commit/dirty.
#[test]
fn short_version_drops_commit_metadata() {
    assert_eq!(short_version("0.21.5+1913.gf83a9e9"), "0.21.5+1913");
    assert_eq!(short_version("v0.21.5+1913.gf83a9e9.dirty"), "0.21.5+1913");
    assert_eq!(short_version("0.21.5+1913"), "0.21.5+1913");
    assert_eq!(short_version("0.21.5"), "0.21.5");
    assert_eq!(short_version("0.21.5+1913.GF83A9E9"), "0.21.5+1913");
}

/// Oracle: `docs.ts` — one canonical desktop docs URL.
#[test]
fn desktop_docs_url_is_exact() {
    assert_eq!(
        DESKTOP_DOCS_URL,
        "https://hermes-agent.nousresearch.com/docs/user-guide/desktop"
    );
}

/// Oracle: `base64.test.ts` — standard alphabet with padding.
#[test]
fn bytes_to_base64_matches_browser_oracle() {
    assert_eq!(bytes_to_base64(&[0x89, 0x50, 0x4e, 0x47]), "iVBORw==");
    assert_eq!(bytes_to_base64(b"hello"), "aGVsbG8=");
    assert_eq!(bytes_to_base64(b""), "");
}
