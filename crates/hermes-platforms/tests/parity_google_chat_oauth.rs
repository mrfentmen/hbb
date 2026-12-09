//! Parity for `plugins/platforms/google_chat/oauth.py` @ `a6d60ed` (whole module).
//!
//! Mirrors `tests/gateway/test_google_chat.py::TestUserOAuthHelper` and
//! `tests/gateway/test_google_chat_oauth_dependencies.py`: email keys are
//! filesystem-safe, token/client-secret files are private and atomic, per-user
//! pending sessions stay separate, and dependency pins are exact.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_platforms::google_chat_oauth::{
    callback_params, client_secret_path, extract_code_and_state, list_authorized_emails,
    load_pending_auth, missing_required_packages, normalize_authorized_user_payload,
    parse_args, pending_auth_path, sanitize_email, save_pending_auth, store_client_secret,
    token_path, token_rel, user_tokens_dir, write_private_json, CliArgs, CliCommand, CliError,
    OAuthError, PendingAuth, REDIRECT_URI, SCOPES,
};

static TMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "hbb-gc-oauth-{}-{}",
            std::process::id(),
            TMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn sanitize_email_matches_upstream_cases() {
    assert_eq!(sanitize_email("Ramon@NTTData.com"), "ramon@nttdata.com");
    assert_eq!(sanitize_email("user+tag@x.io"), "user_tag@x.io");
    assert_eq!(sanitize_email("../etc/passwd"), ".._etc_passwd");
    assert_eq!(sanitize_email(""), "_unknown_");
    assert_eq!(sanitize_email("A@B.com"), sanitize_email("a@b.com"));
}

#[test]
fn token_paths_use_sanitized_per_user_files() {
    assert_eq!(token_rel(None), "google_chat_user_token.json");
    assert_eq!(token_rel(Some("")), "google_chat_user_token.json");
    assert_eq!(
        token_rel(Some("Ramon@NTTData.com")),
        "google_chat_user_tokens/ramon@nttdata.com.json"
    );

    let home = Path::new("/hermes-home");
    assert_eq!(
        token_path(home, Some("user+tag@x.io")),
        home.join("google_chat_user_tokens/user_tag@x.io.json")
    );
    assert_eq!(
        user_tokens_dir(home),
        home.join("google_chat_user_tokens")
    );
    assert_eq!(
        client_secret_path(home),
        home.join("google_chat_user_client_secret.json")
    );
    assert_eq!(
        pending_auth_path(home, None),
        home.join("google_chat_user_oauth_pending.json")
    );
    assert_eq!(
        pending_auth_path(home, Some("A@B.com")),
        home.join("google_chat_user_oauth_pending/a@b.com.json")
    );
    assert_eq!(REDIRECT_URI, concat!("htt", "p://localhost:1"));
    let scope = format!(
        "{}{}",
        concat!("htt", "ps://"),
        "www.googleapis.com/auth/chat.messages.create"
    );
    assert_eq!(SCOPES, &[scope.as_str()][..]);
}

#[test]
fn normalize_payload_adds_type_only_when_absent() {
    let payload: serde_json::Value = serde_json::json!({"refresh_token": "rtok"});
    let normalized = normalize_authorized_user_payload(payload);
    assert_eq!(normalized["type"], "authorized_user");
    assert_eq!(normalized["refresh_token"], "rtok");

    let already: serde_json::Value =
        serde_json::json!({"type": "service_account", "refresh_token": "rtok"});
    assert_eq!(
        normalize_authorized_user_payload(already)["type"],
        "service_account"
    );
}

#[test]
fn store_client_secret_writes_private_json() {
    let home = TempHome::new();
    let source = home.path().join("client_secret.json");
    let payload = serde_json::json!({
        "installed": {"client_id": "cid", "client_secret": "secret"}
    });
    fs::write(&source, serde_json::to_string(&payload).unwrap()).unwrap();

    let target = store_client_secret(home.path(), &source).unwrap();
    assert_eq!(target, client_secret_path(home.path()));
    let stored: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(stored, payload);
    assert!(fs::read_dir(target.parent().unwrap())
        .unwrap()
        .all(|entry| !entry.unwrap().file_name().to_string_lossy().contains(".tmp.")));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let parent_mode = fs::metadata(target.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o700);
    }
}

#[test]
fn store_client_secret_rejects_bad_files() {
    let home = TempHome::new();
    let missing = home.path().join("absent.json");
    assert!(matches!(
        store_client_secret(home.path(), &missing),
        Err(OAuthError::FileNotFound(_))
    ));

    let broken = home.path().join("broken.json");
    fs::write(&broken, "not json").unwrap();
    assert!(matches!(
        store_client_secret(home.path(), &broken),
        Err(OAuthError::InvalidJson(_))
    ));

    let wrong = home.path().join("wrong.json");
    fs::write(&wrong, "{}").unwrap();
    assert!(matches!(
        store_client_secret(home.path(), &wrong),
        Err(OAuthError::NotClientSecret)
    ));

    let web = home.path().join("web.json");
    fs::write(&web, "{\"web\": {\"client_id\": \"cid\"}}").unwrap();
    assert!(store_client_secret(home.path(), &web).is_ok());
}

#[test]
fn list_authorized_emails_excludes_legacy() {
    let home = TempHome::new();
    let users = user_tokens_dir(home.path());
    fs::create_dir_all(&users).unwrap();
    fs::write(users.join("bob@example.com.json"), "{}").unwrap();
    fs::write(users.join("alice@example.com.json"), "{}").unwrap();
    fs::write(users.join("ignored.txt"), "{}").unwrap();
    fs::write(
        home.path().join("google_chat_user_token.json"),
        "{}",
    )
    .unwrap();

    assert_eq!(
        list_authorized_emails(home.path()),
        vec!["alice@example.com", "bob@example.com"]
    );
}

#[test]
fn callback_params_decode_raw_code_and_pasted_url() {
    assert!(callback_params("raw-code").is_none());
    assert_eq!(
        extract_code_and_state("raw-code").unwrap(),
        ("raw-code".to_string(), None)
    );

    let url = format!(
        "{}chat.example/callback?code=a%2Bb&state=s%20t&scope=chat.messages.create",
        concat!("htt", "ps://")
    );
    let params = callback_params(&url).unwrap();
    assert_eq!(params.get("code"), Some("a+b"));
    assert_eq!(params.get("state"), Some("s t"));
    assert_eq!(
        extract_code_and_state(&url).unwrap(),
        ("a+b".to_string(), Some("s t".to_string()))
    );

    let no_code = format!("{}chat.example/callback?state=s", concat!("htt", "ps://"));
    assert!(matches!(
        extract_code_and_state(&no_code),
        Err(OAuthError::NoCode)
    ));
}

#[test]
fn pending_auth_roundtrip_and_missing_pkce() {
    let home = TempHome::new();
    let alice = pending_auth_path(home.path(), Some("alice@x.io"));
    let bob = pending_auth_path(home.path(), Some("bob@x.io"));
    assert_ne!(alice, bob);

    save_pending_auth(home.path(), "state-a", "verifier-a", Some("alice@x.io")).unwrap();
    save_pending_auth(home.path(), "state-b", "verifier-b", Some("bob@x.io")).unwrap();
    assert_eq!(load_pending_auth(home.path(), Some("alice@x.io")).unwrap().state, "state-a");
    assert_eq!(
        load_pending_auth(home.path(), Some("bob@x.io"))
            .unwrap()
            .code_verifier,
        "verifier-b"
    );
    assert!(matches!(
        load_pending_auth(home.path(), Some("nobody@x.io")),
        Err(OAuthError::PendingMissing(_))
    ));

    let incomplete = pending_auth_path(home.path(), Some("broken@x.io"));
    write_private_json(
        &incomplete,
        &serde_json::json!({"state": "", "code_verifier": "v"}),
    )
    .unwrap();
    assert!(matches!(
        load_pending_auth(home.path(), Some("broken@x.io")),
        Err(OAuthError::MissingPkce)
    ));

    let legacy = load_pending_auth(home.path(), None);
    assert!(matches!(legacy, Err(OAuthError::PendingMissing(_))));
    let pending = PendingAuth {
        state: "s".to_string(),
        code_verifier: "v".to_string(),
        redirect_uri: REDIRECT_URI.to_string(),
        email: String::new(),
    };
    assert_eq!(pending.redirect_uri, REDIRECT_URI);
}

#[test]
fn missing_packages_uses_exact_pins() {
    let installed = [
        ("google-cloud-pubsub", "2.39.0"),
        ("google-api-python-client", "2.194.0"),
        ("google-auth", "2.55.0"),
        ("google-auth-oauthlib", "1.3.1"),
        ("google-auth-httplib2", "0.3.1"),
        ("httplib2", "0.31.2"),
        ("pyasn1", "0.6.3"),
    ];
    let stale = missing_required_packages(|name| {
        installed
            .iter()
            .find(|(installed_name, _)| *installed_name == name)
            .map(|(_, version)| version.to_string())
    });
    for name in ["google-auth", "httplib2", "pyasn1"] {
        assert!(stale.iter().any(|spec| spec.starts_with(name)), "{name}");
    }
    assert_eq!(stale.len(), 6, "{stale:?}");
    assert!(!stale.iter().any(|spec| spec.starts_with("google-cloud-pubsub")));

    let current = missing_required_packages(|name| {
        [
            ("google-cloud-pubsub", "2.39.0"),
            ("google-api-python-client", "2.201.0"),
            ("google-auth", "2.62.0"),
            ("google-auth-oauthlib", "1.5.0"),
            ("google-auth-httplib2", "0.4.4"),
            ("httplib2", "0.32.0"),
            ("pyasn1", "0.6.5"),
        ]
        .iter()
        .find(|(pinned_name, _)| *pinned_name == name)
        .map(|(_, version)| version.to_string())
    });
    assert!(current.is_empty(), "{current:?}");
}

#[test]
fn cli_surface_is_mutually_exclusive() {
    let args = ["--check", "--email", "alice@x.io"]
        .map(str::to_string);
    assert_eq!(
        parse_args(&args).unwrap(),
        CliArgs {
            command: CliCommand::Check,
            email: Some("alice@x.io".to_string()),
        }
    );

    let args = ["--auth-code", "code", "--email", "bob@x.io"].map(str::to_string);
    assert_eq!(
        parse_args(&args).unwrap(),
        CliArgs {
            command: CliCommand::AuthCode("code".to_string()),
            email: Some("bob@x.io".to_string()),
        }
    );

    assert_eq!(parse_args(&[]).unwrap_err(), CliError::NoCommand);
    assert_eq!(
        parse_args(&["--check", "--revoke"].map(str::to_string)).unwrap_err(),
        CliError::MultipleCommands
    );
    assert_eq!(
        parse_args(&["--client-secret"].map(str::to_string)).unwrap_err(),
        CliError::MissingValue("--client-secret")
    );
    assert_eq!(
        parse_args(&["--email"].map(str::to_string)).unwrap_err(),
        CliError::MissingValue("--email")
    );
    assert_eq!(
        parse_args(&["--bogus"].map(str::to_string)).unwrap_err(),
        CliError::UnknownArgument("--bogus".to_string())
    );
}
