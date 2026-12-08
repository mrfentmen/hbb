//! Parity oracles for `skills/software-development/github/scripts/git-credential-token.py`
//! @ a6d60ed, mirroring `tests/skills/test_github_credential_token.py`.
//!
//! Fixture tokens are the upstream test doubles (`password-form-token`,
//! `ghp_token_only`, ...), never real secrets; nothing here logs a token.

use std::fs;

use hermes_tools::git_credential_token::{first_token_in_bytes, token_from_url};
use tempfile::TempDir;

fn first_token_in_file_text(dir: &TempDir, name: &str, value: &str) -> Option<String> {
    let path = dir.path().join(name);
    fs::write(&path, value).expect("fixture write");
    hermes_tools::git_credential_token::first_token_in_file(&path)
}

#[test]
fn extracts_supported_git_credential_url_forms() {
    for (credential, token) in [
        (
            "https://octocat:password-form-token@github.com\n",
            "password-form-token",
        ),
        (
            "https://oauth-token:x-oauth-basic@github.com\n",
            "oauth-token",
        ),
        ("https://ghp_token_only@github.com\n", "ghp_token_only"),
        (
            "https://github_pat_token_only@github.com\n",
            "github_pat_token_only",
        ),
    ] {
        assert_eq!(token_from_url(credential.trim_end()), Some(token.to_string()));
        assert_eq!(
            first_token_in_bytes(credential.as_bytes()),
            Some(token.to_string())
        );
    }
}

#[test]
fn extracts_password_from_exact_github_https_credential() {
    let dir = TempDir::new().expect("temp dir");
    let token = first_token_in_file_text(
        &dir,
        "credentials",
        "https://ignored:wrong@example.com\nhttps://octocat:secret%2Ftoken@github.com\n",
    );
    assert_eq!(token, Some("secret/token".to_string()));
}

#[test]
fn rejects_ambiguous_lookalike_or_malformed_credentials() {
    for credential in [
        "https://octocat:stolen@github.com.attacker.example\n",
        "https://octocat@github.com\n",
        "https://%6fctocat@github.com\n",
        "https://octocat:token@github.com%2eattacker.example\n",
        "https://octocat:token%0D%0AX-Injected%3Ayes@github.com\n",
        "https://ghp_token%0Ainjected@github.com\n",
        "https://octocat:token%00suffix@github.com\n",
        "https://octocat:token%09suffix@github.com\n",
        "https://octocat:token%C2%85suffix@github.com\n",
        "https://ghp_token%1Fsuffix@github.com\n",
        "https://ghp_token%C2%9Fsuffix@github.com\n",
        "https://octocat:bad%ZZtoken@github.com\n",
        "https://octocat:token@github.com:bogus\n",
        "http://octocat:token@github.com\n",
    ] {
        assert_eq!(token_from_url(credential.trim_end()), None, "{credential}");
        assert_eq!(first_token_in_bytes(credential.as_bytes()), None);
    }
}

#[test]
fn first_match_wins_and_crlf_lines_are_skipped() {
    assert_eq!(
        first_token_in_bytes(
            b"https://octocat:first-token@github.com\nhttps://octocat:second-token@github.com\n"
        ),
        Some("first-token".to_string())
    );
    // `read_bytes().split(b"\n")` leaves a trailing `\r`, which upstream
    // rejects via the `\r` guard; the next clean line still resolves.
    assert_eq!(
        first_token_in_bytes(b"https://octocat:bad\r\nhttps://octocat:good-token@github.com\n"),
        Some("good-token".to_string())
    );
}

#[test]
fn skips_non_utf8_lines_and_missing_files() {
    assert_eq!(
        first_token_in_bytes(b"\xff\xfe\nhttps://octocat:good-token@github.com\n"),
        Some("good-token".to_string())
    );
    let dir = TempDir::new().expect("temp dir");
    assert_eq!(
        hermes_tools::git_credential_token::first_token_in_file(&dir.path().join("absent")),
        None
    );
}

#[test]
fn explicit_443_matches_and_other_ports_reject() {
    assert_eq!(
        token_from_url("https://octocat:good-token@github.com:443"),
        Some("good-token".to_string())
    );
    assert_eq!(token_from_url("https://octocat:good-token@github.com:8443"), None);
}
