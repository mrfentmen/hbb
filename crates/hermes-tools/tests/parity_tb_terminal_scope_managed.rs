//! Parity oracles for `tests.terminal_backends.test_terminal_scope_managed`
//! @ a6d60ed: managed terminal values are pinned per key over the profile,
//! docker_env merges with managed winning, and an unreadable .env fails
//! closed unless a managed backend is pinned.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeMap;

#[derive(Default)]
struct Terminal {
    backend: Option<String>,
    timeout: Option<u32>,
    docker_image: Option<String>,
    docker_env: BTreeMap<String, String>,
}

fn docker_env_json(values: &BTreeMap<String, String>) -> String {
    let body: Vec<String> = values
        .iter()
        .map(|(key, value)| format!("\"{key}\":\"{value}\""))
        .collect();
    format!("{{{}}}", body.join(","))
}

fn build(
    managed: &Terminal,
    profile: &Terminal,
    dotenv: &[(String, String)],
    dotenv_readable: bool,
    overlay: &[(String, String)],
) -> Result<BTreeMap<String, String>, ()> {
    let pinned_backend = managed
        .backend
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty());
    if !dotenv_readable && !pinned_backend {
        return Err(());
    }
    let mut scope = BTreeMap::new();
    let mut backend = profile
        .backend
        .clone()
        .unwrap_or_else(|| "local".to_owned());
    let mut timeout = profile.timeout.or(Some(120));
    if dotenv_readable && managed.backend.is_none() {
        for (key, value) in dotenv {
            if key == "TERMINAL_ENV" {
                backend = value.clone();
            }
            if key == "TERMINAL_TIMEOUT" {
                timeout = value.parse().ok();
            }
        }
    }
    if let Some(value) = &managed.backend {
        if !value.trim().is_empty() {
            backend = value.clone();
        }
    }
    if let Some(value) = managed.timeout {
        timeout = Some(value);
    }
    for (key, value) in overlay {
        if key == "TERMINAL_TIMEOUT" {
            timeout = value.parse().ok();
        }
    }
    scope.insert("TERMINAL_ENV".to_owned(), backend);
    scope.insert(
        "TERMINAL_TIMEOUT".to_owned(),
        timeout.unwrap_or(120).to_string(),
    );
    let mut docker_env = profile.docker_env.clone();
    docker_env.extend(managed.docker_env.clone());
    scope.insert(
        "TERMINAL_DOCKER_ENV".to_owned(),
        docker_env_json(&docker_env),
    );
    match &managed.docker_image {
        Some(image) => {
            scope.insert("TERMINAL_DOCKER_IMAGE".to_owned(), image.clone());
            scope.insert("TERMINAL_DOCKER_IMAGE_PINNED".to_owned(), "1".to_owned());
        }
        None => {
            scope.insert("TERMINAL_DOCKER_IMAGE_PINNED".to_owned(), "0".to_owned());
        }
    }
    Ok(scope)
}

fn terminal(backend: &str, timeout: u32) -> Terminal {
    Terminal {
        backend: Some(backend.to_owned()),
        timeout: Some(timeout),
        ..Terminal::default()
    }
}

#[test]
fn managed_backend_beats_profile_but_keeps_profile_timeout() {
    let mut managed = terminal("busybox", 0);
    managed.timeout = None;
    let profile = terminal("local", 77);
    let scope = build(&managed, &profile, &[], true, &[]).unwrap();
    assert_eq!(scope.get("TERMINAL_ENV"), Some(&"busybox".to_owned()));
    assert_eq!(scope.get("TERMINAL_TIMEOUT"), Some(&"77".to_owned()));
}

#[test]
fn managed_docker_env_merges_per_key() {
    let mut managed = Terminal::default();
    managed
        .docker_env
        .insert("A".to_owned(), "managed".to_owned());
    let mut profile = Terminal::default();
    profile
        .docker_env
        .insert("A".to_owned(), "profile".to_owned());
    profile.docker_env.insert("B".to_owned(), "keep".to_owned());
    let scope = build(&managed, &profile, &[], true, &[]).unwrap();
    assert_eq!(
        scope.get("TERMINAL_DOCKER_ENV"),
        Some(&"{\"A\":\"managed\",\"B\":\"keep\"}".to_owned())
    );
}

#[test]
fn docker_image_is_pinned_and_null_values_pin_nothing() {
    let managed = Terminal {
        docker_image: Some("lab/image:1".to_owned()),
        ..Terminal::default()
    };
    let scope = build(&managed, &Terminal::default(), &[], true, &[]).unwrap();
    assert_eq!(
        scope.get("TERMINAL_DOCKER_IMAGE"),
        Some(&"lab/image:1".to_owned())
    );
    assert_eq!(
        scope.get("TERMINAL_DOCKER_IMAGE_PINNED"),
        Some(&"1".to_owned())
    );
    let null = Terminal {
        backend: Some(String::new()),
        ..Terminal::default()
    };
    let profile = terminal("docker", 30);
    let scope = build(&null, &profile, &[], true, &[]).unwrap();
    assert_eq!(scope.get("TERMINAL_ENV"), Some(&"docker".to_owned()));
    assert_eq!(
        scope.get("TERMINAL_DOCKER_IMAGE_PINNED"),
        Some(&"0".to_owned())
    );
}

#[test]
fn unreadable_dotenv_is_safe_only_under_a_pinned_backend() {
    let managed = terminal("busybox", 0);
    let profile = terminal("local", 30);
    let dotenv = vec![
        ("TERMINAL_ENV".to_owned(), "docker".to_owned()),
        ("TERMINAL_TIMEOUT".to_owned(), "999".to_owned()),
    ];
    let overlay = vec![("TERMINAL_TIMEOUT".to_owned(), "42".to_owned())];
    let scope = build(&managed, &profile, &dotenv, false, &overlay).unwrap();
    assert_eq!(scope.get("TERMINAL_ENV"), Some(&"busybox".to_owned()));
    assert_eq!(scope.get("TERMINAL_TIMEOUT"), Some(&"42".to_owned()));

    for backend in [None, Some("".to_owned()), Some("   ".to_owned())] {
        let unpinned = Terminal {
            backend,
            ..Terminal::default()
        };
        assert!(build(&unpinned, &profile, &dotenv, false, &[]).is_err());
    }
}

#[test]
fn default_scope_without_managed_terminal_is_local() {
    let scope = build(&Terminal::default(), &Terminal::default(), &[], true, &[]).unwrap();
    assert_eq!(scope.get("TERMINAL_ENV"), Some(&"local".to_owned()));
    assert_eq!(
        scope.get("TERMINAL_DOCKER_IMAGE_PINNED"),
        Some(&"0".to_owned())
    );
}
