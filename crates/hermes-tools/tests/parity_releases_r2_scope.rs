//! Parity oracles for `scripts/releases/r2_scope.py` @ `a6d60ed`.
//! Upstream tests: `tests/scripts/test_release_r2.py` (scope, encoding,
//! artifact-path and `channel_public_base` cases) and
//! `tests/ci/test_channel_build_publication.py` (disposable `configured`).

use std::sync::Mutex;

use hermes_tools::releases_r2_scope::{
    channel_archive_base, channel_public_base_with, encode_key_path, relative_artifact_path,
    require_run, rfc3986_encode, R2Scope, DEFAULT_PUBLIC_URL,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn with_env(vars: &[(&str, Option<&str>)], f: impl FnOnce()) {
    let _guard = ENV_LOCK.lock().unwrap();
    let old: Vec<(&str, Option<String>)> =
        vars.iter().map(|(k, _)| (*k, std::env::var(k).ok())).collect();
    for (k, v) in vars {
        match v {
            Some(value) => std::env::set_var(k, value),
            None => std::env::remove_var(k),
        }
    }
    f();
    for (k, v) in old {
        match v {
            Some(value) => std::env::set_var(k, value),
            None => std::env::remove_var(k),
        }
    }
}

#[test]
fn require_run_accepts_lease_shape() {
    assert_eq!(require_run("1").unwrap(), "1");
    assert_eq!(require_run("98765").unwrap(), "98765");
    assert_eq!(require_run("12345").unwrap(), "12345");
    assert!(require_run("12345678901234567890").is_ok());
}

#[test]
fn require_run_rejects_non_lease() {
    for bad in ["", "0", "01", "123456789012345678901", "../production", "abc", "12a", "-5", " 17"] {
        assert!(require_run(bad).is_err(), "{bad:?} must fail");
    }
}

#[test]
fn scope_new_validates_namespace() {
    assert_eq!(R2Scope::new("").unwrap().prefix(), "");
    assert!(R2Scope::new("ci-disposable/12345/17/").is_ok());
    for bad in [
        "ci-disposable/12345/17",
        "ci-disposable/0123/17/",
        "ci-disposable/12345/0/",
        "ci-disposable//17/",
        "production/",
        "ci-disposable/12345/17/extra/",
    ] {
        assert!(R2Scope::new(bad).is_err(), "{bad:?} must fail");
    }
}

#[test]
fn configured_with_is_opt_in() {
    assert!(!R2Scope::configured_with("", "12345").unwrap().is_scoped());
    assert!(!R2Scope::configured_with("", "").unwrap().is_scoped());
    let scope = R2Scope::configured_with("98765", "12345").unwrap();
    assert_eq!(scope.prefix(), "ci-disposable/12345/98765/");
    assert!(R2Scope::configured_with("../production", "12345").is_err());
    assert!(R2Scope::configured_with("98765", "").is_err());
    assert!(R2Scope::configured_with("98765", "0").is_err());
    assert!(R2Scope::configured_with("98765", "abc").is_err());
}

#[test]
fn configured_reads_env() {
    with_env(
        &[
            ("R2_DISPOSABLE_RUN", None),
            ("GITHUB_REPOSITORY_ID", None),
        ],
        || assert!(!R2Scope::configured().unwrap().is_scoped()),
    );
    with_env(
        &[
            ("R2_DISPOSABLE_RUN", Some("98765")),
            ("GITHUB_REPOSITORY_ID", Some("12345")),
        ],
        || assert_eq!(R2Scope::configured().unwrap().prefix(), "ci-disposable/12345/98765/"),
    );
}

#[test]
fn key_scopes_only_when_configured() {
    let prod = R2Scope::new("").unwrap();
    assert_eq!(prod.key("../escape").unwrap(), "../escape");
    let scope = R2Scope::new("ci-disposable/12345/98765/").unwrap();
    assert_eq!(
        scope.key("releases/tag/v1/a.msix").unwrap(),
        "ci-disposable/12345/98765/releases/tag/v1/a.msix"
    );
    assert!(scope.key("../escape").is_err());
    assert!(scope.key("releases//x").is_err());
}

#[test]
fn listing_prefix_round_trips_slash() {
    let scope = R2Scope::new("ci-disposable/12345/98765/").unwrap();
    assert_eq!(scope.listing_prefix("").unwrap(), "ci-disposable/12345/98765/");
    assert_eq!(
        scope.listing_prefix("releases/").unwrap(),
        "ci-disposable/12345/98765/releases/"
    );
    assert_eq!(
        scope.listing_prefix("releases").unwrap(),
        "ci-disposable/12345/98765/releases"
    );
    let prod = R2Scope::new("").unwrap();
    assert_eq!(prod.listing_prefix("").unwrap(), "");
    assert_eq!(prod.listing_prefix("releases/").unwrap(), "releases/");
}

#[test]
fn logical_key_fails_closed_on_escape() {
    let scope = R2Scope::new("ci-disposable/12345/98765/").unwrap();
    assert_eq!(
        scope.logical_key("ci-disposable/12345/98765/releases/a").unwrap(),
        "releases/a"
    );
    assert!(scope.logical_key("releases/channels/stable.json").is_err());
    let prod = R2Scope::new("").unwrap();
    assert_eq!(prod.logical_key("releases/a").unwrap(), "releases/a");
}

#[test]
fn bucket_name_never_carries_slash() {
    let scope = R2Scope::new("").unwrap();
    assert_eq!(
        scope.bucket_url("https://cdn.example.com/", "hermes-releases").unwrap(),
        "https://cdn.example.com/hermes-releases"
    );
    assert_eq!(
        scope.bucket_url("https://cdn.example.com///", "b").unwrap(),
        "https://cdn.example.com/b"
    );
    for bad in ["", "a/b", "bucket/ci-disposable", "a b", "-lead"] {
        assert!(scope.bucket_url("https://cdn.example.com", bad).is_err());
    }
    assert!(scope.bucket_url("https://cdn.example.com", "a/b").is_err());
}

#[test]
fn object_url_encodes_segments() {
    let scope = R2Scope::new("").unwrap();
    assert_eq!(
        scope.object_url("https://cdn.example.com/", "b", "a b/c d").unwrap(),
        "https://cdn.example.com/b/a%20b/c%20d"
    );
    let scoped = R2Scope::new("ci-disposable/12345/98765/").unwrap();
    assert_eq!(
        scoped.object_url("https://cdn.example.com", "b", "releases/a b").unwrap(),
        "https://cdn.example.com/b/ci-disposable/12345/98765/releases/a%20b"
    );
}

#[test]
fn public_base_appends_namespace() {
    let prod = R2Scope::new("").unwrap();
    assert_eq!(
        prod.public_base("https://cdn.example.com/").unwrap(),
        "https://cdn.example.com"
    );
    let scope = R2Scope::new("ci-disposable/12345/98765/").unwrap();
    assert_eq!(
        scope.public_base("https://cdn.example.com/").unwrap(),
        "https://cdn.example.com/ci-disposable/12345/98765"
    );
    assert!(scope.public_base("https://cdn.example.com/x?y").is_err());
    assert!(scope
        .public_base("https://cdn.example.com/ci-disposable/1/2")
        .is_err());
}

#[test]
fn channel_public_base_with_covers_both_modes() {
    let scope = R2Scope::new("ci-disposable/12345/98765/").unwrap();
    assert!(channel_public_base_with(&scope, None, "").is_err());
    let expected = "https://cdn.example.com/ci-disposable/12345/98765";
    assert_eq!(
        channel_public_base_with(&scope, None, "https://cdn.example.com/").unwrap(),
        expected
    );
    assert_eq!(
        channel_public_base_with(&scope, Some(expected), "https://cdn.example.com").unwrap(),
        expected
    );
    assert!(channel_public_base_with(&scope, Some("https://elsewhere.example"), "https://cdn.example.com")
        .is_err());
    let prod = R2Scope::new("").unwrap();
    assert_eq!(
        channel_public_base_with(&prod, None, "").unwrap(),
        DEFAULT_PUBLIC_URL
    );
    assert_eq!(
        channel_public_base_with(&prod, None, "https://cdn.example.com").unwrap(),
        "https://cdn.example.com"
    );
    assert_eq!(
        channel_public_base_with(&prod, Some("https://explicit.example.com/"), "").unwrap(),
        "https://explicit.example.com"
    );
}

#[test]
fn encoding_helpers_match_sigv4_vectors() {
    assert_eq!(rfc3986_encode("HermesBundled-0.28.0-win-x64.msix"), "HermesBundled-0.28.0-win-x64.msix");
    assert_eq!(rfc3986_encode("a b!'()*c"), "a%20b%21%27%28%29%2Ac");
    assert_eq!(encode_key_path("a b/c d"), "a%20b/c%20d");
}

#[test]
fn artifact_path_rejects_reserved_and_accepts_real_names() {
    for bad in [
        "nul", "NUL.txt", "con.tar.gz", "desktop/aux.js", "com1", "lpt9.zip", "a/prn.gz",
        "foo.", "foo ", "dir/foo.", "dir/foo..", "releases/%2e%2e/x",
    ] {
        assert!(relative_artifact_path(bad).is_err(), "{bad:?} must fail");
    }
    assert!(relative_artifact_path("COM¹.txt").is_err());
    assert!(relative_artifact_path("x/CONOUT$/y").is_err());
    for good in [
        "app.msix",
        "deb/pool/hermes_0.28.0_aarch64.deb",
        "HermesBundled-0.28.0-win-x64.msix",
        "key.asc",
        "com10.txt",
        "xcom1.tar.gz",
    ] {
        assert_eq!(relative_artifact_path(good).unwrap(), good);
    }
}

#[test]
fn channel_archive_base_trims_and_rejects() {
    assert_eq!(
        channel_archive_base("https://explicit.example.com/").unwrap(),
        "https://explicit.example.com"
    );
    assert!(channel_archive_base("https://host/x?y").is_err());
    assert!(channel_archive_base("http://example.com/x").is_err());
}
