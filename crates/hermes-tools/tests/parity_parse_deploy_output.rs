//! Parity oracles for
//! `optional-skills/web-development/cloudflare-temporary-deploy/scripts/parse_deploy_output.py`
//! @ a6d60ed. Upstream's contract is its `--selftest` (three inline samples);
//! these tests replay those samples plus the punctuation/case edges of `_first`
//! and the `main()` exit-status rule.

use hermes_tools::parse_deploy_output::{exit_code, parse};
use serde_json::json;

const SAMPLE: &str = "Continuing means you accept Cloudflare's Terms of Service and Privacy Policy.\n\nTemporary account ready:\n     Account:        example-name (created)\n     Claim within:   60 minutes\n     Claim URL:      https://dash.cloudflare.com/claim-preview?claimToken=abc123XYZ\n\nUploaded example-worker\nDeployed example-worker triggers\n     https://example-worker.example-name.workers.dev\n";

const SAMPLE_REUSED: &str = "Temporary account ready:\n     Account:        example-name (reused)\n     Claim within:   42 minutes\n     Claim URL:      https://dash.cloudflare.com/claim-preview?claimToken=def456\nDeployed example-worker triggers\n     https://example-worker.example-name.workers.dev\n";

const SAMPLE_NO_TEMP: &str = "✘ [ERROR] You are not logged in.\n\nTo continue without logging in, rerun this command with `--temporary`.\n";

#[test]
fn created_sample_matches_selftest() {
    let r = parse(SAMPLE);
    assert_eq!(
        r.live_url.as_deref(),
        Some("https://example-worker.example-name.workers.dev")
    );
    assert_eq!(
        r.claim_url.as_deref(),
        Some("https://dash.cloudflare.com/claim-preview?claimToken=abc123XYZ")
    );
    assert_eq!(r.account.as_deref(), Some("example-name"));
    assert_eq!(r.account_state.as_deref(), Some("created"));
    assert_eq!(r.expires_minutes, Some(60));
    assert!(r.deployed);
    assert_eq!(exit_code(&r), 0);
    assert_eq!(
        r.to_json(),
        json!({
            "live_url": "https://example-worker.example-name.workers.dev",
            "claim_url": "https://dash.cloudflare.com/claim-preview?claimToken=abc123XYZ",
            "account": "example-name",
            "account_state": "created",
            "expires_minutes": 60,
            "deployed": true,
        })
    );
}

#[test]
fn reused_sample_matches_selftest() {
    let r = parse(SAMPLE_REUSED);
    assert_eq!(r.account_state.as_deref(), Some("reused"));
    assert_eq!(r.expires_minutes, Some(42));
    assert!(r.deployed);
    assert_eq!(
        r.live_url.as_deref(),
        Some("https://example-worker.example-name.workers.dev")
    );
    assert_eq!(exit_code(&r), 0);
}

#[test]
fn error_sample_matches_selftest() {
    let r = parse(SAMPLE_NO_TEMP);
    assert_eq!(r.live_url, None);
    assert_eq!(r.claim_url, None);
    assert_eq!(r.account, None);
    assert_eq!(r.account_state, None);
    assert_eq!(r.expires_minutes, None);
    assert!(!r.deployed);
    assert_eq!(exit_code(&r), 1);
    assert_eq!(
        r.to_json(),
        json!({
            "live_url": null,
            "claim_url": null,
            "account": null,
            "account_state": null,
            "expires_minutes": null,
            "deployed": false,
        })
    );
}

#[test]
fn trailing_punctuation_stripped_from_urls() {
    let r = parse("Deployed x\nhttps://example-worker.example-name.workers.dev.\nClaim URL: https://dash.cloudflare.com/claim-preview?claimToken=abc123XYZ),\nAccount: example-name (created)\nClaim within: 60 minutes\n");
    assert_eq!(
        r.live_url.as_deref(),
        Some("https://example-worker.example-name.workers.dev")
    );
    assert_eq!(
        r.claim_url.as_deref(),
        Some("https://dash.cloudflare.com/claim-preview?claimToken=abc123XYZ")
    );
}

#[test]
fn account_name_with_spaces_and_case_insensitive_state() {
    let r = parse("account:   Serene Temple (REUSED)\nclaim within: 7 minute\nUploaded w\nhttps://w.a.workers.dev\n");
    assert_eq!(r.account.as_deref(), Some("Serene Temple"));
    assert_eq!(r.account_state.as_deref(), Some("reused"));
    assert_eq!(r.expires_minutes, Some(7));
    assert!(r.deployed);
}

#[test]
fn uploaded_line_counts_as_deployed_and_indented_deployed_matches() {
    let r = parse("   uploaded my-worker\nhttps://my-worker.acct.workers.dev\n");
    assert!(r.deployed);
    assert_eq!(
        r.live_url.as_deref(),
        Some("https://my-worker.acct.workers.dev")
    );
}

#[test]
fn redeploy_word_alone_does_not_count_as_deployed() {
    let r = parse("Redeploying is not a status line.\n");
    assert!(!r.deployed);
    assert_eq!(r.live_url, None);
    assert_eq!(exit_code(&r), 1);
}

#[test]
fn pretty_json_uses_upstream_keys() {
    let r = parse(SAMPLE);
    let text = r.to_pretty_json();
    let v: serde_json::Value =
        serde_json::from_str(&text).expect("pretty JSON parses");
    assert_eq!(v, r.to_json());
    assert!(text.contains("\"live_url\""));
}
