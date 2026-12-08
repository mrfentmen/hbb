//! Rust parity test for `agent/redaction/field_dumps.py` @ a6d60ed.
//!
//! Mirrors the shape matrix of `tests/agent/redaction/test_field_dumps.py`
//! at the module's own seam: upstream drives it through `redact_sensitive_text`
//! with the real policy callbacks; here the callbacks are stand-ins that
//! record what they receive, so the MODULE's logic is what's under test —
//! the labelled-field regex, the quote/escape/`''`-doubling handling, the
//! placeholder and Helm/Jinja exemptions, the `api_token` policy-key switch,
//! and the verbatim rest.

use hermes_agent::redaction_field_dumps::redact_labelled_fields;
use std::cell::RefCell;

/// Stand-in for agent.redact's policy callbacks, recording the policy keys it
/// saw. `redact_values` mirrors the real policy's verdict for the shapes the
/// upstream test exercises: real-looking secrets redact, words like `true`
/// and paths do not.
struct Policy {
    seen_policy_keys: RefCell<Vec<String>>,
    pub deny_values: Vec<&'static str>,
}

impl Policy {
    fn new(deny_values: Vec<&'static str>) -> Self {
        Self {
            seen_policy_keys: RefCell::new(vec![]),
            deny_values,
        }
    }

    fn redact(&self, key: &str, value: &str, _check_keyword: bool) -> bool {
        self.seen_policy_keys.borrow_mut().push(key.to_owned());
        !self.deny_values.contains(&value)
    }
}

fn redact_with(text: &str, policy: &Policy) -> String {
    redact_labelled_fields(
        text,
        |_| "***".to_owned(),
        |key| {
            key.to_lowercase().contains(&"password".to_owned())
                || key.to_lowercase().contains("token")
                || key.to_lowercase().contains("key")
        },
        |key| {
            key.to_lowercase().contains("password")
        },
        |key, value, check_keyword| policy.redact(key, value, check_keyword),
    )
}

// TIER: unit — mirrors the mask-preserves-dump-format matrix: the value is
// masked, the quote style and the whole prefix survive verbatim.
// PARITY: tests/agent/redaction/test_field_dumps.py lines 15-44
#[test]
fn mask_preserves_the_dump_format() {
    let policy = Policy::new(vec![]);
    for (prefix, value) in [
        ("field password: CONCEALED = ", "\"synthpass\""),
        ("field token: STRING = ", "'synthtok123'"),
        ("field token: STRING = ", "synthtok123"),
        ("field api_key: STRING = ", "\"synthkey789\""),
        ("db field token: STRING = ", "\"synthtok123\""),
        ("5|      field password: CONCEALED = ", "\"synthpass\""),
        ("field token: Optional[str] = ", "\"synthtok123\""),
        ("field token: STRING = ", "<Zq8x>"),
        ("field password: ", "\"quoted-direct\""),
        ("  field api_key:\tSTRING\t=\t", "\"synthkey789\""),
        ("field password: CONCEALED = ", "\"escaped\\\"secret\""),
        ("field password: CONCEALED = ", "'doubled''secret'"),
    ] {
        let out = redact_with(&format!("{prefix}{value}"), &policy);
        let quote = if value.starts_with('"') || value.starts_with('\'') {
            &value[0..1]
        } else {
            ""
        };
        let expected = format!("{prefix}{quote}***{quote}");
        assert_eq!(out, expected, "{prefix}{value}");
    }
}

// TIER: unit — the untouched matrix: placeholders, prose, Helm/Jinja values,
// and non-secret-shaped values pass through verbatim.
// PARITY: tests/agent/redaction/test_field_dumps.py lines 46-56
#[test]
fn placeholders_and_prose_unchanged() {
    // The deny list mirrors the real policy's rejections for these shapes:
    // a filesystem path is not a secret value.
    for text in [
        "Secretary: J.Smith",
        "tokenizer: cl100k_base",
        "debug: password is required",
        "Discuss field password: \"not a structured dump\"",
        "field password:",
        "field token: STRING",
        "",
        "field password: CONCEALED = \"\"",
        "field password: CONCEALED = \"${API_KEY}\"",
        "field password: CONCEALED = \"{{ .Values.dbPassword }}\"",
        "field token: STRING = \"/home/user/token\"",
        "field password: CONCEALED = \"$DB_PASSWORD\"",
    ] {
        let policy = Policy::new(vec!["/home/user/token"]);
        assert_eq!(redact_with(text, &policy), text, "{text}");
    }
}

// TIER: unit — the typed dump's `= value` is judged as a token value
// (`api_token`) when the key has no password keyword; a password key keeps
// its own name. PARITY: agent/redaction/field_dumps.py line 51
#[test]
fn typed_dump_switches_the_policy_key_to_api_token() {
    let policy = Policy::new(vec![]);
    redact_with("field token: STRING = \"svckey123\"", &policy);
    assert_eq!(policy.seen_policy_keys.borrow().last(), Some(&"api_token".to_string()));

    redact_with("field password: CONCEALED = \"svcpass\"", &policy);
    assert_eq!(
        policy.seen_policy_keys.borrow().last(),
        Some(&"field password".to_string())
    );
}

// TIER: unit — the assignment policy's NO is honored: the line passes through
// verbatim (the token-like value the real policy rejects, e.g. "true").
// PARITY: tests/agent/redaction/test_field_dumps.py line 51 ('... = "true"')
#[test]
fn policy_refusal_keeps_the_line_verbatim() {
    let policy = Policy::new(vec!["true"]);
    let text = "field token: STRING = \"true\"";
    assert_eq!(redact_with(text, &policy), text);
}
