//! Parity tests for the pinned `plugins/platforms/google_chat/setup_files.py` port.
//! Mirrors `tests/gateway/test_google_chat_setup_files_authz.py` and the
//! `TestSetupFilesSlashCommand` / `TestPerUserAttachmentRouting` cases in
//! `tests/gateway/test_google_chat.py`: the flow consumes every subcommand,
//! replies with the catalog text, scopes the OAuth key to the sender, and a
//! revoke evicts only that sender's credential slot.

use hermes_platforms::google_chat_setup_files::{
    English, GoogleChatSetupAdapter, handle_setup_files_command, HelperFailure, key,
    UserCredentialSlots,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, PartialEq)]
struct Reply {
    chat_id: String,
    thread_id: Option<String>,
    text: String,
}

struct Adapter {
    replies: RefCell<Vec<Reply>>,
    slots: UserCredentialSlots<String, String>,
    secret: bool,
    token_path: PathBuf,
    load_credentials: Option<String>,
    auth_url: Result<String, HelperFailure>,
    exchange: Result<String, HelperFailure>,
    revoke: Result<String, HelperFailure>,
    auth_keys: RefCell<Vec<Option<String>>>,
    exchange_args: RefCell<Vec<(String, Option<String>)>>,
    revoke_keys: RefCell<Vec<Option<String>>>,
    set_calls: RefCell<Vec<(Option<String>, Option<String>, Option<String>)>>,
}

fn adapter(token_path: PathBuf) -> Adapter {
    Adapter {
        replies: RefCell::new(Vec::new()),
        slots: UserCredentialSlots::default(),
        secret: false,
        token_path,
        load_credentials: None,
        auth_url: Ok("noise\nAUTH_URL\n".to_string()),
        exchange: Ok("OK: token saved".to_string()),
        revoke: Ok("Token revoked with Google.\nDeleted token".to_string()),
        auth_keys: RefCell::new(Vec::new()),
        exchange_args: RefCell::new(Vec::new()),
        revoke_keys: RefCell::new(Vec::new()),
        set_calls: RefCell::new(Vec::new()),
    }
}

impl GoogleChatSetupAdapter<String, String> for Adapter {
    fn create_message(
        &self,
        chat_id: &str,
        thread_id: Option<&str>,
        text: &str,
    ) -> Result<(), String> {
        let mut replies = self.replies.borrow_mut();
        replies.push(Reply {
            chat_id: chat_id.to_string(),
            thread_id: thread_id.map(str::to_string),
            text: text.to_string(),
        });
        Ok(())
    }

    fn t(&self, key: &str, vars: &[(&str, &str)]) -> String {
        English::translate(key, vars)
    }

    fn client_secret_present(&self) -> bool {
        self.secret
    }

    fn token_path(&self, _sender_key: Option<&str>) -> PathBuf {
        self.token_path.clone()
    }

    fn load_user_credentials(&self, _sender_key: Option<&str>) -> Option<String> {
        self.load_credentials.clone()
    }

    fn build_user_chat_service(&self, creds: &String) -> Result<String, String> {
        Ok(format!("api:{creds}"))
    }

    fn get_auth_url(&self, sender_key: Option<&str>) -> Result<String, HelperFailure> {
        let mut keys = self.auth_keys.borrow_mut();
        keys.push(sender_key.map(str::to_string));
        self.auth_url.clone()
    }

    fn exchange_auth_code(
        &self,
        code: &str,
        sender_key: Option<&str>,
    ) -> Result<String, HelperFailure> {
        let mut args = self.exchange_args.borrow_mut();
        args.push((code.to_string(), sender_key.map(str::to_string)));
        self.exchange.clone()
    }

    fn revoke(&self, sender_key: Option<&str>) -> Result<String, HelperFailure> {
        let mut keys = self.revoke_keys.borrow_mut();
        keys.push(sender_key.map(str::to_string));
        self.revoke.clone()
    }

    fn set_user_creds(
        &mut self,
        sender_key: Option<&str>,
        creds: Option<String>,
        api: Option<String>,
    ) {
        let mut calls = self.set_calls.borrow_mut();
        calls.push((sender_key.map(str::to_string), creds.clone(), api.clone()));
        self.slots.set_user_creds(sender_key, creds, api);
    }
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_token_path(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("hbb-gc-setup-{label}-{}-{n}", std::process::id()))
}

fn touch(path: &Path) {
    std::fs::write(path, "{}").expect("write temp token file");
}

fn texts(a: &Adapter) -> Vec<String> {
    a.replies.borrow().iter().map(|r| r.text.clone()).collect()
}

#[test]
fn status_reports_not_configured_when_no_client_secret() {
    let path = temp_token_path("status-none");
    let mut a = adapter(path);
    let consumed = handle_setup_files_command(&mut a, "spaces/S", None, "/setup-files", None);

    assert!(consumed);
    assert_eq!(texts(&a), vec![English::translate(key::NOT_CONFIGURED, &[])]);
    assert_eq!(a.replies.borrow()[0].chat_id, "spaces/S");
    assert_eq!(a.replies.borrow()[0].thread_id, None);
}

#[test]
fn status_reports_not_authorized_when_secret_present_but_token_missing() {
    let path = temp_token_path("status-secret");
    let mut a = adapter(path);
    a.secret = true;

    handle_setup_files_command(&mut a, "spaces/S", None, "/setup-files", None);

    assert_eq!(
        texts(&a),
        vec![English::translate(key::NOT_AUTHORIZED_YET, &[])]
    );
}

#[test]
fn status_reports_active_for_sender_and_legacy() {
    let path = temp_token_path("status-active");
    touch(&path);
    let path_str = path.to_string_lossy().into_owned();
    let mut a = adapter(path.clone());
    a.load_credentials = Some("creds".to_string());

    handle_setup_files_command(
        &mut a,
        "spaces/S",
        Some("spaces/S/threads/T"),
        "/setup-files",
        Some(" Alice@Example.com "),
    );
    handle_setup_files_command(&mut a, "spaces/S", None, "/setup-files", None);

    let expected = format!(
        "✅ Native attachment delivery is **active** for `alice@example.com`.\n\
         Token: `{path_str}`\nSend `/setup-files revoke` to disable."
    );
    let legacy = English::translate(
        key::ACTIVE,
        &[("who", "shared (legacy)"), ("token_path", path_str.as_str())],
    );
    assert_eq!(texts(&a), vec![expected, legacy]);
    assert_eq!(
        a.replies.borrow()[0].thread_id,
        Some("spaces/S/threads/T".to_string())
    );
    std::fs::remove_file(&path).expect("remove temp token file");
}

#[test]
fn start_requires_client_secret_and_uses_last_auth_url_line() {
    let path = temp_token_path("start");
    let mut a = adapter(path.clone());
    handle_setup_files_command(&mut a, "spaces/S", None, "/setup-files start", None);
    assert_eq!(
        texts(&a),
        vec![English::translate(key::NO_CLIENT_CREDENTIALS, &[])]
    );
    assert!(a.auth_keys.borrow().is_empty());

    a.secret = true;
    a.replies.borrow_mut().clear();
    handle_setup_files_command(
        &mut a,
        "spaces/S",
        Some(""),
        "/setup-files  start",
        Some(" Bob@Example.com "),
    );
    assert_eq!(
        texts(&a),
        vec![English::translate(key::START_INSTRUCTIONS, &[("auth_url", "AUTH_URL")])]
    );
    assert_eq!(
        *a.auth_keys.borrow(),
        vec![Some("bob@example.com".to_string())]
    );
    assert_eq!(a.replies.borrow()[0].thread_id, None);
}

#[test]
fn start_reports_helper_failures() {
    let path = temp_token_path("start-fail");
    let mut exited = adapter(path.clone());
    exited.secret = true;
    exited.auth_url = Err(HelperFailure::SystemExit);
    handle_setup_files_command(&mut exited, "spaces/S", None, "/setup-files start", None);
    assert_eq!(
        texts(&exited),
        vec![English::translate(key::START_FAILED, &[])]
    );

    let mut failed = adapter(path);
    failed.secret = true;
    failed.auth_url = Err(HelperFailure::Error("boom".to_string()));
    handle_setup_files_command(&mut failed, "spaces/S", None, "/setup-files start", None);
    assert_eq!(
        texts(&failed),
        vec![English::translate(key::HELPER_ERROR, &[("error", "boom")])]
    );
}

#[test]
fn revoke_evicts_only_the_sender_slot() {
    let path = temp_token_path("revoke");
    let mut a = adapter(path);
    a.slots.legacy_credentials = Some("legacy-creds".to_string());
    a.slots.legacy_api = Some("legacy-api".to_string());
    a.slots
        .credentials_by_email
        .insert("alice@example.com".to_string(), "alice-creds".to_string());
    a.slots
        .api_by_email
        .insert("alice@example.com".to_string(), "alice-api".to_string());
    a.slots
        .credentials_by_email
        .insert("bob@example.com".to_string(), "bob-creds".to_string());
    a.slots
        .api_by_email
        .insert("bob@example.com".to_string(), "bob-api".to_string());

    handle_setup_files_command(
        &mut a,
        "spaces/S",
        None,
        "/setup-files revoke",
        Some(" Alice@Example.com "),
    );

    assert!(!a.slots.credentials_by_email.contains_key("alice@example.com"));
    assert!(!a.slots.api_by_email.contains_key("alice@example.com"));
    assert_eq!(
        a.slots.credentials_by_email.get("bob@example.com"),
        Some(&"bob-creds".to_string())
    );
    assert_eq!(a.slots.legacy_credentials.as_deref(), Some("legacy-creds"));
    assert_eq!(a.slots.legacy_api.as_deref(), Some("legacy-api"));
    assert_eq!(
        *a.revoke_keys.borrow(),
        vec![Some("alice@example.com".to_string())]
    );
    assert_eq!(
        *a.set_calls.borrow(),
        vec![(Some("alice@example.com".to_string()), None, None)]
    );
    assert_eq!(
        texts(&a),
        vec![English::translate(
            key::DONE_OUTPUT,
            &[("output", "Token revoked with Google.\nDeleted token")],
        )]
    );
}

#[test]
fn revoke_system_exit_and_error_paths() {
    let path = temp_token_path("revoke-fail");
    let mut exited = adapter(path.clone());
    exited
        .slots
        .credentials_by_email
        .insert("alice@example.com".to_string(), "alice-creds".to_string());
    exited.revoke = Err(HelperFailure::SystemExit);
    handle_setup_files_command(
        &mut exited,
        "spaces/S",
        None,
        "/setup-files revoke",
        Some("alice@example.com"),
    );
    assert!(!exited.slots.credentials_by_email.contains_key("alice@example.com"));
    let completed = English::translate(key::REVOKE_COMPLETED, &[]);
    assert_eq!(
        texts(&exited),
        vec![English::translate(
            key::DONE_OUTPUT,
            &[("output", completed.as_str())],
        )]
    );

    let mut failed = adapter(path);
    failed
        .slots
        .credentials_by_email
        .insert("alice@example.com".to_string(), "alice-creds".to_string());
    failed.revoke = Err(HelperFailure::Error("no permission".to_string()));
    handle_setup_files_command(
        &mut failed,
        "spaces/S",
        None,
        "/setup-files revoke",
        Some("alice@example.com"),
    );
    assert_eq!(
        a_creds(&failed),
        Some(&"alice-creds".to_string()),
        "a failed revoke must not evict the slot"
    );
    assert!(failed.set_calls.borrow().is_empty());
    assert_eq!(
        texts(&failed),
        vec![English::translate(
            key::REVOKE_ERROR,
            &[("error", "no permission")],
        )]
    );
}

fn a_creds(a: &Adapter) -> Option<&String> {
    a.slots.credentials_by_email.get("alice@example.com")
}

#[test]
fn exchange_sets_credentials_after_reload() {
    let path = temp_token_path("exchange");
    let mut a = adapter(path);
    a.load_credentials = Some("fresh-creds".to_string());

    handle_setup_files_command(
        &mut a,
        "spaces/S",
        Some("spaces/S/threads/T"),
        "/setup-files code=abc",
        Some(" User@Example.com "),
    );

    assert_eq!(
        *a.exchange_args.borrow(),
        vec![("code=abc".to_string(), Some("user@example.com".to_string()))]
    );
    assert_eq!(
        a.slots.credentials_by_email.get("user@example.com"),
        Some(&"fresh-creds".to_string())
    );
    assert_eq!(
        a.slots.api_by_email.get("user@example.com"),
        Some(&"api:fresh-creds".to_string())
    );
    assert_eq!(texts(&a), vec![English::translate(key::AUTHORIZED, &[])]);
    assert_eq!(
        a.replies.borrow()[0].thread_id,
        Some("spaces/S/threads/T".to_string())
    );
}

#[test]
fn exchange_reports_not_loaded_without_reload() {
    let path = temp_token_path("exchange-not-loaded");
    let path_str = path.to_string_lossy().into_owned();
    let mut a = adapter(path);

    handle_setup_files_command(
        &mut a,
        "spaces/S",
        None,
        "/setup-files PASTED_URL",
        None,
    );

    assert_eq!(
        *a.exchange_args.borrow(),
        vec![("PASTED_URL".to_string(), None)]
    );
    assert!(a.set_calls.borrow().is_empty());
    assert_eq!(
        texts(&a),
        vec![English::translate(
            key::EXCHANGED_NOT_LOADED,
            &[
                ("token_path", path_str.as_str()),
                ("output", "OK: token saved"),
            ],
        )]
    );
}

#[test]
fn exchange_failures_and_custom_codes() {
    let path = temp_token_path("exchange-fail");
    let mut exited = adapter(path.clone());
    exited.exchange = Err(HelperFailure::SystemExit);
    handle_setup_files_command(&mut exited, "spaces/S", None, "/setup-files CODE", None);
    assert_eq!(
        texts(&exited),
        vec![English::translate(key::EXCHANGE_FAILED, &[])]
    );

    let mut failed = adapter(path);
    failed.exchange = Err(HelperFailure::Error("bad code".to_string()));
    handle_setup_files_command(&mut failed, "spaces/S", None, "/setup-files CODE", None);
    assert_eq!(
        texts(&failed),
        vec![English::translate(key::HELPER_ERROR, &[("error", "bad code")])]
    );
    assert!(failed.set_calls.borrow().is_empty());
}
