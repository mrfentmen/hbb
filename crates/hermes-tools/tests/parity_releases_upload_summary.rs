//! Parity oracles for `scripts/releases/upload_summary.py` @ a6d60ed,
//! mirroring `tests/scripts/test_upload_summary.py`.
//!
//! Evidence tier: unit (env-var gated; cases in this binary run
//! sequentially under a process-global lock because the summary path, the
//! public base, and the note log are all process-global).

use std::sync::Mutex;

use hermes_tools::releases_upload_summary::{
    auto_flush_registered, clear_notes, encode_key, flush, main_output, note, parse_upload_keys,
    pending_keys, public_base_url, public_url_for, render, render_with, UPLOAD_KEYS_ERROR,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

const BASE: &str = "https://hermes-assets.nousresearch.com";

fn key() -> String {
    format!("releases/commit/{}/HermesBundled-1.2.3-win-x64.msix", "a".repeat(40))
}

fn set(key: &str, value: Option<&str>) {
    match value {
        Some(v) => unsafe { std::env::set_var(key, v) },
        None => unsafe { std::env::remove_var(key) },
    }
}

fn clean_public_env() {
    set("CLOUDFLARE_R2_PUBLIC_URL", None);
    set("R2_DISPOSABLE_RUN", None);
    set("GITHUB_REPOSITORY_ID", None);
}

struct Guard {
    saved: Vec<(&'static str, Option<String>)>,
}

impl Guard {
    fn take(names: &[&'static str]) -> Self {
        let saved = names
            .iter()
            .map(|n| (*n, std::env::var(n).ok()))
            .collect();
        Self { saved }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        for (name, value) in self.saved.drain(..) {
            match value {
                Some(v) => unsafe { std::env::set_var(name, v) },
                None => unsafe { std::env::remove_var(name) },
            }
        }
        clear_notes();
    }
}

#[test]
fn render_uses_the_public_asset_host() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&[
        "CLOUDFLARE_R2_PUBLIC_URL",
        "R2_DISPOSABLE_RUN",
        "GITHUB_REPOSITORY_ID",
    ]);
    // test_render_uses_the_public_asset_host
    clean_public_env();
    clear_notes();
    let text = render(&[key()]).unwrap();
    assert!(text.contains(&format!("[download]({BASE}/{})", key())));
    assert!(text.starts_with("\n### R2 uploads\n"));
    assert_eq!(render(&[]).unwrap(), "");
}

#[test]
fn render_names_a_key_whose_url_cannot_be_built() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&[
        "CLOUDFLARE_R2_PUBLIC_URL",
        "R2_DISPOSABLE_RUN",
        "GITHUB_REPOSITORY_ID",
    ]);
    // Upstream monkeypatches r2.public_url_for to raise; the seam here is
    // render_with with a failing builder.
    let text = render_with(&["../escape".to_string()], BASE, |_, _| Err::<String, String>("bad key".to_string()));
    assert!(text.contains("`../escape`"));
    assert!(text.contains("| — |"));
}

#[test]
fn note_dedupes_and_flush_appends_once() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&[
        "CLOUDFLARE_R2_PUBLIC_URL",
        "R2_DISPOSABLE_RUN",
        "GITHUB_REPOSITORY_ID",
        "GITHUB_STEP_SUMMARY",
    ]);
    // test_note_dedupes_and_flush_appends_once
    let dir = tempfile::TempDir::new().expect("tmp dir");
    let summary = dir.path().join("summary.md");
    std::fs::write(&summary, "existing\n").unwrap();
    let summary_str = summary.to_string_lossy().into_owned();
    set("GITHUB_STEP_SUMMARY", Some(&summary_str));
    clean_public_env();
    clear_notes();
    note(&key());
    note(&key());
    assert!(auto_flush_registered());
    flush();
    flush();
    let text = std::fs::read_to_string(&summary).unwrap();
    assert_eq!(text.matches("### R2 uploads").count(), 1);
    assert!(text.starts_with("existing\n"));
    assert!(text.contains(&format!("{BASE}/{}", key())));
}

#[test]
fn flush_without_a_summary_keeps_the_notes() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&["GITHUB_STEP_SUMMARY"]);
    // test_flush_without_a_summary_keeps_the_notes
    set("GITHUB_STEP_SUMMARY", None);
    clear_notes();
    note(&key());
    flush();
    assert_eq!(pending_keys(), vec![key()]);
}

#[test]
fn note_ignores_empty_and_duplicate_keys() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&["GITHUB_STEP_SUMMARY"]);
    set("GITHUB_STEP_SUMMARY", None);
    clear_notes();
    note("");
    assert!(pending_keys().is_empty());
    assert!(!auto_flush_registered());
    note(&key());
    note(&key());
    assert_eq!(pending_keys(), vec![key()]);
}

#[test]
fn upload_keys_must_be_a_json_list_of_strings() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&["R2_UPLOAD_KEYS"]);
    // Mirrors main(): raw env JSON must be a list of strings.
    assert_eq!(parse_upload_keys("").unwrap(), Vec::<String>::new());
    assert_eq!(
        parse_upload_keys("[\"a\", \"b\"]").unwrap(),
        vec!["a".to_string(), "b".to_string()]
    );
    assert_eq!(
        parse_upload_keys("{\"a\": 1}").unwrap_err(),
        UPLOAD_KEYS_ERROR
    );
    assert_eq!(
        parse_upload_keys("[\"a\", 1]").unwrap_err(),
        UPLOAD_KEYS_ERROR
    );
    assert_eq!(
        parse_upload_keys("not json").unwrap_err(),
        UPLOAD_KEYS_ERROR
    );
    // main_output reads the same env and renders nothing for no keys.
    set("R2_UPLOAD_KEYS", None);
    assert_eq!(main_output().unwrap(), "");
}

#[test]
fn public_url_keeps_slashes_and_encodes_spaces() {
    let _guard = ENV_LOCK.lock().unwrap();
    // urllib.parse.quote(key, safe='/') contract.
    assert_eq!(encode_key("a/b c~d"), "a/b%20c~d");
    assert_eq!(
        public_url_for("https://cdn.example/", "a/b"),
        "https://cdn.example/a/b"
    );
    assert_eq!(public_base_url(Some("https://cdn.example/")).unwrap(), "https://cdn.example");
}

#[test]
fn disposable_run_scopes_the_public_base() {
    let _guard = ENV_LOCK.lock().unwrap();
    let _env = Guard::take(&[
        "CLOUDFLARE_R2_PUBLIC_URL",
        "R2_DISPOSABLE_RUN",
        "GITHUB_REPOSITORY_ID",
    ]);
    set("CLOUDFLARE_R2_PUBLIC_URL", Some("https://cdn.example"));
    set("R2_DISPOSABLE_RUN", Some("123"));
    set("GITHUB_REPOSITORY_ID", Some("456"));
    assert_eq!(
        public_base_url(None).unwrap(),
        "https://cdn.example/ci-disposable/456/123"
    );
    // Fail closed like R2Scope.configured: a bad lease is a typed error,
    // never a silent production fallback.
    set("R2_DISPOSABLE_RUN", Some("0"));
    assert!(public_base_url(None).is_err());
}
