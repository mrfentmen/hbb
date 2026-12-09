//! Parity for `plugins/platforms/whatsapp_cloud/setup_wizard.py` @ `a6d60ed`.
//!
//! Mirrors `tests/hermes_cli/test_whatsapp_cloud_setup.py`: field-shape checks
//! catch the phone-number-in-the-ID-field trap and foreign token pastes, the
//! wizard writes the six Meta fields, generates the verify token, normalizes
//! the allowlist, and prints the tunnel/gateway/Meta follow-up instructions.

use std::collections::HashMap;

use hermes_platforms::whatsapp_cloud_setup_wizard::{
    normalize_allowlist, run_wizard, validate_access_token, validate_app_id, validate_app_secret,
    validate_phone_number_id, validate_waba_id, ACCESS_TOKEN, ALLOWED_USERS, APP_ID, APP_SECRET,
    PHONE_NUMBER_ID, VERIFY_TOKEN, WABA_ID,
};

fn answers(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

fn token_result<'a>(written: &'a [(String, String)], key: &str) -> Option<&'a str> {
    written
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn access_token() -> String {
    format!("EAA{}", "x".repeat(200))
}

fn happy_answers(waba: &str, access: &str) -> Vec<String> {
    answers(&[
        "",
        "7794189252778687",
        access,
        "0123456789abcdef0123456789abcdef",
        "",
        waba,
        "15551234567",
    ])
}

#[test]
fn validators_catch_the_common_paste_mistakes() {
    assert!(validate_phone_number_id("7794189252778687").ok);
    let phone = validate_phone_number_id("15556422442");
    assert!(!phone.ok);
    let reason = phone.reason.unwrap();
    assert!(reason.to_lowercase().contains("phone number"), "{reason}");
    assert!(reason.contains("Phone number ID"), "{reason}");

    assert!(validate_access_token("")
        .reason
        .unwrap()
        .to_lowercase()
        .contains("required"));
    let github = validate_access_token("ghp_abcdefghijklmnop");
    assert!(!github.ok);
    assert!(github.reason.unwrap().contains("GitHub"));
    let short = validate_access_token(&format!("EAA{}", "x".repeat(5)));
    assert!(!short.ok);
    assert!(short.reason.unwrap().contains("too short"));

    let length = validate_app_secret("0123456789abcdef");
    assert!(!length.ok);
    assert!(length.reason.unwrap().contains("32"));
    let non_hex = validate_app_secret("zzzz56789abcdef0123456789abcdezz");
    assert!(!non_hex.ok);
    assert!(non_hex.reason.unwrap().to_lowercase().contains("hex"));

    assert!(!validate_waba_id("abc-def").ok);
    assert!(!validate_app_id("123").ok);
    assert!(validate_app_secret("0123456789ABCDEF0123456789ABCDEF").ok);
}

#[test]
fn happy_path_writes_required_fields_and_prints_next_steps() {
    let env = HashMap::new();
    let generated = "generated-verify-token";
    let access = access_token();
    let result = run_wizard(&env, happy_answers("", &access), generated);

    assert_eq!(result.rc, 0);
    assert_eq!(
        token_result(&result.env_writes, PHONE_NUMBER_ID),
        Some("7794189252778687")
    );
    assert_eq!(
        token_result(&result.env_writes, ACCESS_TOKEN),
        Some(access.as_str())
    );
    assert_eq!(
        token_result(&result.env_writes, APP_SECRET),
        Some("0123456789abcdef0123456789abcdef")
    );
    assert_eq!(
        token_result(&result.env_writes, VERIFY_TOKEN),
        Some(generated)
    );
    assert_eq!(
        token_result(&result.env_writes, ALLOWED_USERS),
        Some("15551234567")
    );
    assert!(token_result(&result.env_writes, APP_ID).is_none());
    assert!(token_result(&result.env_writes, WABA_ID).is_none());

    let output = result.output.join("\n");
    assert!(output.contains("SETUP COMPLETE"), "{output}");
    assert!(output.contains(generated), "{output}");
    assert!(
        output.contains("cloudflared tunnel --url http://localhost:8090"),
        "{output}"
    );
    assert!(output.contains("hermes gateway"), "{output}");
}

#[test]
fn keeping_an_existing_verify_token_does_not_regenerate_it() {
    let mut env = HashMap::new();
    env.insert(VERIFY_TOKEN.to_string(), "OLDTOKEN12345678".to_string());
    let answers = answers(&[
        "",
        "7794189252778687",
        &access_token(),
        "0123456789abcdef0123456789abcdef",
        "",
        "",
        "n",
        "",
    ]);
    let result = run_wizard(&env, answers, "fresh-token");

    assert_eq!(result.rc, 0);
    assert!(token_result(&result.env_writes, VERIFY_TOKEN).is_none());
    let output = result.output.join("\n");
    assert!(output.contains("Keeping existing verify token"), "{output}");
    assert!(output.contains("No allowlist"), "{output}");
}

#[test]
fn a_waba_id_deeplinks_the_profile_instructions() {
    let env = HashMap::new();
    let waba = "987654321098765";
    let result = run_wizard(
        &env,
        happy_answers(waba, &access_token()),
        "generated-verify-token",
    );

    assert_eq!(token_result(&result.env_writes, WABA_ID), Some(waba));
    let output = result.output.join("\n");
    assert!(output.contains(&format!("waba_id={waba}")), "{output}");
    assert!(
        !output.contains("select your WhatsApp Business Account"),
        "{output}"
    );
}

#[test]
fn allowlist_entries_drop_spaces_dashes_and_plus() {
    assert_eq!(
        normalize_allowlist("+1 555-123-4567, 44 20 1234-5678 , ,"),
        "15551234567,442012345678"
    );

    let env = HashMap::new();
    let mut scripted = happy_answers("", &access_token());
    let last = scripted.len() - 1;
    scripted[last] = "+1 555-123-4567, 44 20 1234-5678".to_string();
    let result = run_wizard(&env, scripted, "generated-verify-token");

    assert_eq!(result.rc, 0);
    assert_eq!(
        token_result(&result.env_writes, ALLOWED_USERS),
        Some("15551234567,442012345678")
    );
}
