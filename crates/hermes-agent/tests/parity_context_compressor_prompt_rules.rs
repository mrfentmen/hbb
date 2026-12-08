// Tier: unit — mirrors `tests/agent/test_context_compressor_stance_preservation.py`
// and the upstream module `agent/context_compressor_prompt_rules.py` @ a6d60ed.

use chrono::TimeZone;
use hermes_agent::context_compressor_prompt_rules::{
    today_for_prompt, today_for_prompt_at, EPISTEMIC_STANCE_RULE, UNVERIFIED_HYPOTHESES_SECTION,
    UNVERIFIED_SECTION_HEADING,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[test]
fn stance_rule_labels_uncertain_claims_under_the_unverified_section() {
    assert_eq!(
        UNVERIFIED_SECTION_HEADING,
        "## Unverified / Working Hypotheses"
    );
    assert!(EPISTEMIC_STANCE_RULE.starts_with("Never restate an uncertain claim"));
    assert!(EPISTEMIC_STANCE_RULE.contains(UNVERIFIED_SECTION_HEADING));
    assert!(EPISTEMIC_STANCE_RULE.contains("UNVERIFIED: <claim> — <basis>"));
    // Upstream's f-string ends with a space after the final period.
    assert!(EPISTEMIC_STANCE_RULE.ends_with(". "));

    // The output template carries the same heading, one labelled line per
    // claim, and the explicit empty case.
    let template_heading = "\n\n## Unverified / Working Hypotheses\n";
    assert!(UNVERIFIED_HYPOTHESES_SECTION.starts_with(template_heading));
    assert!(UNVERIFIED_HYPOTHESES_SECTION.contains(
        "[UNVERIFIED: <claim> — <basis so far>, one per line. If none, write \"None.\"]"
    ));

    // Wiring contract from the upstream test: the rule sits ahead of the
    // section in the summarizer instructions, and the two are distinct.
    let instructions = format!("{EPISTEMIC_STANCE_RULE}\n{UNVERIFIED_HYPOTHESES_SECTION}");
    assert!(
        instructions.find(EPISTEMIC_STANCE_RULE).unwrap()
            < instructions.find(UNVERIFIED_HYPOTHESES_SECTION).unwrap()
    );
}

#[test]
fn today_for_prompt_is_a_date_in_the_user_timezone() {
    let today = today_for_prompt();
    assert_eq!(today.len(), 10, "{today}");
    assert!(
        today.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 {
            c == '-'
        } else {
            c.is_ascii_digit()
        }),
        "{today}"
    );

    // Fixed instant: the local-time conversion is what upstream's
    // `hermes_time.now().strftime("%Y-%m-%d")` performs on the fallback path.
    const SECS: i64 = 1_700_000_000;
    let expected = chrono::Local
        .timestamp_opt(SECS, 0)
        .earliest()
        .expect("instant maps to a local time")
        .format("%Y-%m-%d")
        .to_string();
    let at = today_for_prompt_at(UNIX_EPOCH + Duration::from_secs(SECS as u64));
    assert_eq!(at, expected);
}

#[test]
fn clock_failure_fails_open_to_an_empty_date() {
    // A clock before the Unix epoch is the Rust equivalent of upstream's
    // `hermes_time.now()` raising: compaction must not be blocked by it.
    let before_epoch = UNIX_EPOCH - Duration::from_secs(1);
    assert_eq!(today_for_prompt_at(before_epoch), "");
}
