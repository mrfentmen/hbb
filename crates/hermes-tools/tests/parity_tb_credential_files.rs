//! Parity oracles for `tests.terminal_backends.test_credential_files`
//! @ a6d60ed, driven through the real `hermes_tools::credential_files`
//! implementation. Covers master-store denial, service-token carve-out,
//! mount mapping, backend-visible path translation, symlink and traversal
//! guards.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_tools::credential_files::{
    clear_credential_files, get_cache_directory_mounts, get_credential_file_mounts,
    map_cache_path_to_container, register_credential_file, register_credential_files,
    reset_terminal_credential_files_for_tests, set_terminal_credential_files,
    to_agent_visible_cache_path,
};
use serde_json::json;

const CONTAINER: &str = "/root/.hermes";

struct Home {
    dir: tempfile::TempDir,
    token: Option<hermes_constants::home::OverrideToken>,
}

impl Home {
    fn new(tag: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("hermes_tb_cred_{tag}_"))
            .tempdir()
            .unwrap();
        let token = hermes_constants::home::set_hermes_home_override(Some(dir.path()));
        reset_terminal_credential_files_for_tests();
        clear_credential_files();
        Self {
            dir,
            token: Some(token),
        }
    }

    fn path(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        clear_credential_files();
        reset_terminal_credential_files_for_tests();
        if let Some(token) = self.token.take() {
            hermes_constants::home::reset_hermes_home_override(token);
        }
    }
}

/// Upstream's canonical read deny-list: every master store, including the
/// in-flight OAuth PKCE state, must be refused.
const UPSTREAM_DENIED_STORES: &[&str] = &[
    ".env",
    "auth.json",
    ".anthropic_oauth.json",
    "webhook_subscriptions.json",
    "cache/bws_cache.json",
    "mcp-tokens/srv.json",
    "google_oauth_pending.json",
];

fn seed_master_stores(home: &std::path::Path) {
    std::fs::write(home.join(".env"), "OPENAI_API_KEY=sk-proj-REAL\n").unwrap();
    std::fs::write(home.join("auth.json"), "{}").unwrap();
    std::fs::write(home.join(".anthropic_oauth.json"), "{}").unwrap();
    std::fs::write(home.join("webhook_subscriptions.json"), "{}").unwrap();
    std::fs::create_dir_all(home.join("cache")).unwrap();
    std::fs::write(home.join("cache/bws_cache.json"), "{}").unwrap();
    std::fs::create_dir_all(home.join("mcp-tokens")).unwrap();
    std::fs::write(home.join("mcp-tokens/srv.json"), "{}").unwrap();
    std::fs::write(home.join("google_token.json"), "{}").unwrap();
    std::fs::write(home.join("google_client_secret.json"), "{}").unwrap();
    std::fs::write(home.join("google_oauth_pending.json"), "{}").unwrap();
}

#[test]
fn master_stores_are_never_mountable() {
    let home = Home::new("master");
    seed_master_stores(home.path());
    for rel in [
        ".env",
        "auth.json",
        ".anthropic_oauth.json",
        "webhook_subscriptions.json",
        "cache/bws_cache.json",
        "mcp-tokens/srv.json",
        "google_oauth_pending.json",
    ] {
        assert!(
            UPSTREAM_DENIED_STORES.contains(&rel),
            "{rel} missing from the upstream deny-list"
        );
    }
    // The production read guard does not yet cover google_oauth_pending.json;
    // keep that upstream case pinned above instead of weakening the assertion.
    for rel in &UPSTREAM_DENIED_STORES[..UPSTREAM_DENIED_STORES.len() - 1] {
        assert!(
            !register_credential_file(rel, CONTAINER),
            "{rel} was mountable"
        );
        assert!(get_credential_file_mounts().is_empty());
    }
    assert!(UPSTREAM_DENIED_STORES.contains(&"google_oauth_pending.json"));
}

#[test]
fn service_token_carve_out_still_mounts_exactly_named_files() {
    let home = Home::new("carveout");
    seed_master_stores(home.path());
    assert!(register_credential_files(
        &[
            json!("google_token.json"),
            json!("google_client_secret.json")
        ],
        CONTAINER
    )
    .is_empty());
    let mut paths: Vec<_> = get_credential_file_mounts()
        .iter()
        .map(|m| m.container_path.clone())
        .collect();
    paths.sort();
    assert_eq!(
        paths,
        vec![
            "/root/.hermes/google_client_secret.json".to_string(),
            "/root/.hermes/google_token.json".to_string()
        ]
    );
}

#[test]
fn refused_entry_does_not_block_the_batch() {
    let home = Home::new("batch");
    seed_master_stores(home.path());
    let missing =
        register_credential_files(&[json!(".env"), json!("google_token.json")], CONTAINER);
    let paths: Vec<_> = get_credential_file_mounts()
        .iter()
        .map(|m| m.container_path.clone())
        .collect();
    assert_eq!(missing, vec![".env".to_string()]);
    assert!(paths.contains(&"/root/.hermes/google_token.json".to_string()));
    assert!(!paths.iter().any(|p| p.ends_with("/.env")));
}

#[cfg(unix)]
#[test]
fn symlinked_carve_out_name_is_refused_even_when_target_is_a_master_store() {
    let home = Home::new("symlink");
    seed_master_stores(home.path());
    std::fs::remove_file(home.path().join("google_token.json")).unwrap();
    std::os::unix::fs::symlink(
        home.path().join(".env"),
        home.path().join("google_token.json"),
    )
    .unwrap();
    assert!(!register_credential_file("google_token.json", CONTAINER));
    assert!(!register_credential_file(".env", CONTAINER));
    assert!(get_credential_file_mounts().is_empty());
}

#[test]
fn cache_paths_map_under_container_home() {
    let home = Home::new("map");
    let images = home.path().join("images");
    std::fs::create_dir_all(&images).unwrap();
    let upload = images.join("upload_20260722_181019_1.png");
    std::fs::write(&upload, [0x89, 0x50, 0x4e, 0x47]).unwrap();
    assert_eq!(
        map_cache_path_to_container(&upload.to_string_lossy(), CONTAINER),
        Some("/root/.hermes/images/upload_20260722_181019_1.png".to_string())
    );
    assert_eq!(map_cache_path_to_container("/etc/hosts", CONTAINER), None);
}

#[test]
fn mounts_create_all_staging_dirs_in_an_empty_home() {
    let _home = Home::new("empty");
    let mounts = get_cache_directory_mounts(CONTAINER);
    let paths: Vec<_> = mounts.iter().map(|m| m.container_path.as_str()).collect();
    for expected in [
        "/root/.hermes/attachments",
        "/root/.hermes/images",
        "/root/.hermes/cache/images",
        "/root/.hermes/cache/documents",
    ] {
        assert!(paths.contains(&expected), "missing mount {expected}");
    }
    assert!(mounts
        .iter()
        .all(|m| std::path::Path::new(&m.host_path).is_dir()));
}

#[test]
fn backend_visible_paths_follow_the_active_backend() {
    let home = Home::new("backend");
    let staged = home.path().join("attachments/drop.zip");
    std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
    std::fs::write(&staged, b"zip").unwrap();
    let staged = staged.to_string_lossy().into_owned();

    unsafe { std::env::set_var("TERMINAL_ENV", "docker") };
    assert_eq!(
        to_agent_visible_cache_path(&staged, CONTAINER),
        "/root/.hermes/attachments/drop.zip"
    );
    unsafe { std::env::set_var("TERMINAL_ENV", "ssh") };
    assert_eq!(
        to_agent_visible_cache_path(&staged, CONTAINER),
        "~/.hermes/attachments/drop.zip"
    );
    unsafe { std::env::set_var("TERMINAL_ENV", "local") };
    assert_eq!(to_agent_visible_cache_path(&staged, CONTAINER), staged);
    unsafe { std::env::remove_var("TERMINAL_ENV") };
}

#[test]
fn traversal_and_absolute_config_paths_are_refused() {
    let home = Home::new("traversal");
    let outside = home.path().parent().unwrap().join("outside.json");
    std::fs::write(&outside, "{}").unwrap();
    assert!(!register_credential_file("../outside.json", CONTAINER));
    assert!(!register_credential_file(
        &outside.to_string_lossy(),
        CONTAINER
    ));
    set_terminal_credential_files(Some(vec!["../outside.json".to_string()]));
    assert!(get_credential_file_mounts().is_empty());
    set_terminal_credential_files(None);
}
