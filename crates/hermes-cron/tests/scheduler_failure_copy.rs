//! Rust parity for `cron/scheduler_failure_copy.py` at a6d60ed (193 LOC).
//!
//! Upstream contract tests: `tests/cron/test_cron_failure_notice_copy.py` and
//! `tests/cron/test_run_one_job.py:179-183`. Executable checks deferred to CI
//! (agent execution disabled per RULES §0.1).

use hermes_cron::scheduler_failure_copy::{
    blocked_config_notice, classify_cron_failure_reason, cron_output_dir_display,
    failure_cause_gloss, generic_failure_notice, inactivity_notice, provider_failure_notice,
    script_timeout_notice,
};

#[test]
fn every_glossed_reason_yields_a_provider_notice_with_a_cron_command() {
    // Mirrors `test_cron_cause_gloss_is_the_shared_table`: every reason in the
    // shared gloss table is provider-shaped; "unknown" is not.
    let reasons = [
        "timeout",
        "rate_limit",
        "upstream_rate_limit",
        "overloaded",
        "server_error",
        "billing",
        "billing_unverified",
        "auth",
        "auth_permanent",
        "upstream_blocked",
        "region_blocked",
        "reasoning_configuration",
        "guardrail_blocked",
        "model_not_found",
        "content_policy_blocked",
        "provider_policy_blocked",
        "data_policy_denied",
        "context_overflow",
        "payload_too_large",
    ];
    for reason in reasons {
        let notice = provider_failure_notice("Morning brief", "ab12cd34", reason, "x.", None)
            .unwrap_or_else(|| panic!("reason {reason} lost its gloss"));
        assert!(notice.contains("`hermes cron"), "{reason}: {notice}");
    }
    assert!(provider_failure_notice("Morning brief", "ab12cd34", "unknown", "x.", None).is_none());
}

#[test]
fn gloss_uses_the_job_subject_and_possessive() {
    assert_eq!(
        failure_cause_gloss("model_not_found", "this job", "the job's").unwrap(),
        "the model this job uses was not found at the AI model service"
    );
    assert_eq!(
        failure_cause_gloss("context_overflow", "this job", "the job's").unwrap(),
        "the job's request grew too large for the model"
    );
    assert!(failure_cause_gloss("unknown", "this job", "the job's").is_none());
}

#[test]
fn transient_notice_uses_backup_phrase_and_next_scheduled_time() {
    assert_eq!(
        provider_failure_notice(
            "Morning brief",
            "ab12cd34",
            "rate_limit",
            "A backup provider is configured.",
            None,
        )
        .unwrap(),
        "⚠️ Cron 'Morning brief' failed: the AI model service was rate-limited (too many requests). A backup provider is configured. It will run again at its next scheduled time; `hermes cron run ab12cd34` tries now. Run log: `hermes cron runs ab12cd34`."
    );
}

#[test]
fn fixed_actions_name_the_exact_remedy_command() {
    assert_eq!(
        provider_failure_notice("Morning brief", "ab12cd34", "billing", "x.", None).unwrap(),
        "⚠️ Cron 'Morning brief' failed: the AI model service says the account's usage or credit limit is reached. Top up or wait for the limit to reset, or pin another provider with `hermes cron edit ab12cd34 --provider <name>`. Run log: `hermes cron runs ab12cd34`."
    );
    assert_eq!(
        provider_failure_notice("Morning brief", "ab12cd34", "model_not_found", "x.", None)
            .unwrap(),
        "⚠️ Cron 'Morning brief' failed: the model this job uses was not found at the AI model service. Pick another model with `hermes cron edit ab12cd34 --model <name>`. Run log: `hermes cron runs ab12cd34`."
    );
    // The wire-level twins share the gloss and the action of their reason.
    let overflow =
        provider_failure_notice("Morning brief", "ab12cd34", "context_overflow", "x.", None).unwrap();
    let too_large =
        provider_failure_notice("Morning brief", "ab12cd34", "payload_too_large", "x.", None).unwrap();
    assert_eq!(overflow, too_large);
    assert!(overflow.contains("the job's request grew too large for the model"));
    assert!(overflow.contains("`hermes cron edit ab12cd34 --prompt <text>`"));
}

#[test]
fn classifier_recovers_status_and_exception_type_from_text() {
    assert_eq!(classify_cron_failure_reason("Gemini HTTP 503 (UNAVAILABLE)"), "overloaded");
    assert_eq!(classify_cron_failure_reason("Error code: 401 - Unauthorized"), "auth");
    assert_eq!(classify_cron_failure_reason("ReadTimeout: read timed out"), "timeout");
    assert_eq!(
        classify_cron_failure_reason("Nous Portal rate limit active until 15:00"),
        "rate_limit"
    );
    assert_eq!(classify_cron_failure_reason("You have hit your weekly usage limit"), "billing");
    assert_eq!(classify_cron_failure_reason("insufficient quota"), "billing");
    // A bare 429 in an id is not an HTTP status (#83188).
    assert_eq!(classify_cron_failure_reason("job ab12cd34-429"), "unknown");
}

#[test]
fn blocked_config_notice_is_one_shot_and_self_healing() {
    assert_eq!(
        blocked_config_notice("Morning brief", "provider credential missing: no key"),
        "⛔ Cron 'Morning brief' did not run: provider credential missing: no key. Nothing was charged. Hermes will try again at the next scheduled time and will not repeat this alert; check with `hermes cron doctor`."
    );
    let already_punctuated = blocked_config_notice("Morning brief", "key missing.\n");
    assert!(already_punctuated.contains("key missing. Nothing was charged."));
    assert!(!already_punctuated.contains(".."));
}

#[test]
fn notices_name_the_real_profile_output_dir_and_sign_in_command() {
    let temp = tempfile::TempDir::new().unwrap();
    let home = temp.path().join(".hermes");
    let profile = home.join("profiles").join("ops");
    std::fs::create_dir_all(&profile).unwrap();

    let saved_home = std::env::var_os("HOME");
    let saved_hermes_home = std::env::var_os("HERMES_HOME");
    unsafe {
        std::env::set_var("HOME", temp.path());
        std::env::set_var("HERMES_HOME", &profile);
    }

    let output_dir = "~/.hermes/profiles/ops/cron/output/ab12cd34/";
    assert_eq!(cron_output_dir_display("ab12cd34"), format!("{output_dir}"));
    assert_eq!(
        generic_failure_notice("Morning brief", "ab12cd34", "raw error"),
        format!("⚠️ Cron 'Morning brief' failed: raw error. See the full run with `hermes cron runs ab12cd34` (output saved under {output_dir}); run it again with `hermes cron run ab12cd34`, edit it with `hermes cron edit ab12cd34`, or pause it with `hermes cron pause ab12cd34`.")
    );
    assert_eq!(
        script_timeout_notice("Morning brief", "ab12cd34"),
        format!("⚠️ Cron 'Morning brief' failed: its script timed out. No model was invoked. Check the script's output under {output_dir} or `hermes cron runs ab12cd34`, then run it again with `hermes cron run ab12cd34`.")
    );
    assert_eq!(
        inactivity_notice("Morning brief", "ab12cd34"),
        format!("⚠️ Cron 'Morning brief' failed: the job stalled — it stopped doing anything for too long and was cut off. Check what it was doing in the saved output under {output_dir} (`hermes cron runs ab12cd34`), then run it again with `hermes cron run ab12cd34`.")
    );

    let pinned = provider_failure_notice(
        "Morning brief",
        "ab12cd34",
        "auth",
        "x.",
        Some("openai-codex"),
    )
    .unwrap();
    assert!(pinned.contains("`hermes -p ops auth add openai-codex --type oauth`"), "{pinned}");
    assert!(!pinned.contains("<provider>"), "{pinned}");

    let unpinned =
        provider_failure_notice("Morning brief", "ab12cd34", "auth", "x.", None).unwrap();
    assert!(unpinned.contains("`hermes -p ops auth add <provider>`"), "{unpinned}");

    // An inherited `cron.model_provider` with a discontinued sign-in switches
    // providers instead of asking the operator to sign in again.
    std::fs::write(
        profile.join("config.yaml"),
        "cron:\n  model_provider: qwen-oauth\n",
    )
    .unwrap();
    let inherited =
        provider_failure_notice("Morning brief", "ab12cd34", "auth", "x.", None).unwrap();
    assert!(inherited.contains("Qwen OAuth sign-in was discontinued"), "{inherited}");
    assert!(inherited.contains("cron.model_provider"), "{inherited}");
    assert!(!inherited.contains("auth add <provider>"), "{inherited}");

    unsafe {
        match saved_home {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
        match saved_hermes_home {
            Some(value) => std::env::set_var("HERMES_HOME", value),
            None => std::env::remove_var("HERMES_HOME"),
        }
    }
}
