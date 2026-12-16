//! Parity tests for `agent/redact_zhipu.py` @ a6d60ed and its only consumer,
//! `_ZHIPU_API_KEY_RE.sub` in `agent/redact.py` (line 1538).
//!
//! Cases derive from `tests/agent/test_redact.py::TestKnownPrefixes` plus the
//! boundary branches of the upstream regex. The key below is a constructed
//! test value, not a credential.

use hermes_agent::redact_zhipu::{redact_zhipu_keys, zhipu_api_key_spans};

const MASK: &str = "<redacted>";
const ID: &str = "50aaed1234567890abcdef1234567890";
const SUFFIX: &str = "ZpSh99AbCdEfGh12";

fn key() -> String {
    format!("{ID}.{SUFFIX}")
}

#[test]
fn zhipu_key_in_yaml_is_fully_masked() {
    // Upstream test_dotted_sk_and_prefixless_zhipu_keys_fully_masked_on_every_surface.
    let yaml = format!("a:\n  api_key: {}\n", key());
    let spans = zhipu_api_key_spans(&yaml);
    let start = yaml.find(ID).expect("key id present");
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0], start..start + ID.len() + 1 + SUFFIX.len());

    let redacted = redact_zhipu_keys(&yaml, MASK);
    assert!(redacted.contains(MASK));
    assert!(!redacted.contains(ID), "key id survived redaction");
    assert!(!redacted.contains(SUFFIX), "key suffix survived redaction");
}

#[test]
fn benign_hash_filenames_and_short_fragments_are_untouched() {
    // Upstream test_dotted_and_prefixless_matchers_leave_benign_tokens_alone.
    let benign = format!(
        "blob 0123456789abcdef0123456789abcdef.png\n\
         git bundle create 0123456789abcdef0123456789abcdef01234567.bundle\n\
         /cache/0123456789abcdef0123456789abcdef.sqlite3\n\
         cp {}.example\n\
         commit 0123456789abcdef0123456789abcdef01234567\n\
         sk-short sk-abc.def\n\
         release={}.{}\n",
        "a1".repeat(18),
        "a".repeat(31),
        SUFFIX
    );
    assert!(zhipu_api_key_spans(&benign).is_empty());
    assert_eq!(redact_zhipu_keys(&benign, MASK), benign);
}

#[test]
fn boundary_class_bytes_block_matches_on_both_sides() {
    // A trailing alphanumeric extends the secret run and still matches; only
    // `[A-Za-z0-9_.-]` immediately outside the run blocks it.
    for prefix in ["", "x", "X", "_", ".", "-", "7"] {
        for suffix in ["", "x", "_", ".", "-", "7"] {
            let text = format!("{prefix}{}{suffix}", key());
            let blocked = !prefix.is_empty() || matches!(suffix, "_" | "." | "-");
            assert_eq!(
                zhipu_api_key_spans(&text).len(),
                usize::from(!blocked),
                "prefix {prefix:?}, suffix {suffix:?}"
            );
        }
    }
    // Non-boundary neighbours, including multi-byte UTF-8, keep the match.
    for (prefix, suffix) in [(" ", " "), ("é", "°"), ("\n", ":")] {
        let text = format!("{prefix}{}{suffix}", key());
        assert_eq!(zhipu_api_key_spans(&text).len(), 1);
        assert_eq!(redact_zhipu_keys(&text, MASK), format!("{prefix}{MASK}{suffix}"));
    }
}

#[test]
fn id_must_be_exactly_32_lowercase_hex_chars() {
    let key = key();
    assert_eq!(zhipu_api_key_spans(&key).len(), 1);
    assert_eq!(zhipu_api_key_spans(&format!("a{key}")).len(), 0);
    let upper_id = format!("{}.{}", ID.replacen('a', "A", 1), SUFFIX);
    assert_eq!(zhipu_api_key_spans(&upper_id).len(), 0);
    let short_id = format!("{}.{}", &ID[..ID.len() - 1], SUFFIX);
    assert_eq!(zhipu_api_key_spans(&short_id).len(), 0);
}

#[test]
fn suffix_needs_at_least_16_alphanumerics_and_masks_the_whole_run() {
    let long_suffix = SUFFIX.repeat(2);
    for len in [15, 16, 24] {
        let text = format!("{ID}.{}", &long_suffix[..len]);
        let expected = usize::from(len >= 16);
        assert_eq!(zhipu_api_key_spans(&text).len(), expected, "suffix len {len}");
        if expected == 1 {
            assert_eq!(zhipu_api_key_spans(&text)[0], 0..ID.len() + 1 + len);
        }
    }
}

#[test]
fn every_key_in_a_line_is_masked() {
    let key = key();
    let text = format!("{key} then {key}");
    assert_eq!(zhipu_api_key_spans(&text).len(), 2);
    let redacted = redact_zhipu_keys(&text, MASK);
    assert_eq!(redacted, format!("{MASK} then {MASK}"));
    assert!(!redacted.contains(SUFFIX));
}
