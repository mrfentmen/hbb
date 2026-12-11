//! Parity oracles for `terminal_backends.local_pythonpath` @ a6d60ed.
//!
//! Upstream monkeypatches CPython interpreter state and PM provenance. Rust
//! receives that real state as `HermesState` / `RuntimeProvenance`; these
//! tests drive the real stripping code with tempdirs and fixture values.
//! Windows-only path spelling cases stay on Windows upstream; this file
//! exercises the host-independent provenance contract.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::local_pythonpath::{
    build_hermes_repo_root_aliases, get_hermes_site_packages, same_path,
    strip_hermes_owned_pythonpath, strip_hermes_owned_pythonpath_and_runtime_markers, HermesState,
    RuntimeProvenance,
};
use tempfile::TempDir;

fn sep() -> &'static str {
    if cfg!(windows) {
        ";"
    } else {
        ":"
    }
}

fn env(entries: &[&str]) -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("PYTHONPATH".to_string(), entries.join(sep()));
    env
}

fn entries(env: &HashMap<String, String>) -> Vec<String> {
    env.get("PYTHONPATH")
        .map(|value| value.split(sep()).map(str::to_string).collect())
        .unwrap_or_default()
}

fn state(aliases: &[PathBuf], sites: &[PathBuf]) -> HermesState {
    HermesState {
        repo_root_aliases: aliases.to_vec(),
        interpreter_site_packages: sites.to_vec(),
        ..HermesState::default()
    }
}

fn text(path: &Path) -> &str {
    path.to_str().expect("utf-8 test path")
}

fn expected(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_string()).collect()
}

#[cfg(unix)]
#[test]
fn literal_pythonpath_policy() {
    let repo = PathBuf::from("/hermes-agent");
    let site = PathBuf::from("/opt/hermes/lib/python3.11/site-packages");
    let cases: Vec<(Option<Vec<&str>>, Option<Vec<&str>>)> = vec![
        (Some(vec!["SITE", "/user/lib"]), Some(vec!["/user/lib"])),
        (Some(vec!["REPO", "/user/lib"]), Some(vec!["/user/lib"])),
        (
            Some(vec!["SITE", "/user/lib", "SITE", "/user/lib"]),
            Some(vec!["/user/lib", "/user/lib"]),
        ),
        (Some(vec!["SITE", "REPO"]), None),
        (
            Some(vec!["/first", "REPO", "", "SITE", "/last"]),
            Some(vec!["/first", "", "/last"]),
        ),
        (
            Some(vec![
                " /opt/user-lib ",
                "relative/../lib",
                "",
                "/opt/user-lib",
                "/opt/user-lib",
            ]),
            Some(vec![
                " /opt/user-lib ",
                "relative/../lib",
                "",
                "/opt/user-lib",
                "/opt/user-lib",
            ]),
        ),
        (
            Some(vec![
                "/nix/store/user-plugin/lib/python3.12/site-packages",
                "/old/lib/python2.7/site-packages",
            ]),
            Some(vec![
                "/nix/store/user-plugin/lib/python3.12/site-packages",
                "/old/lib/python2.7/site-packages",
            ]),
        ),
        (Some(vec![""]), Some(vec![""])),
        (None, None),
    ];

    for (input, expected) in cases {
        let mut env = HashMap::new();
        if let Some(input) = &input {
            let expanded: Vec<String> = input
                .iter()
                .map(|entry| match entry.as_str() {
                    "REPO" => text(&repo).to_string(),
                    "SITE" => text(&site).to_string(),
                    other => other.to_string(),
                })
                .collect();
            env.insert(
                "PYTHONPATH".to_string(),
                expanded
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(sep()),
            );
        }
        let mut st = state(&[repo.clone()], &[site.clone()]);
        strip_hermes_owned_pythonpath(&mut env, &mut st, &RuntimeProvenance::default());

        let expected: Option<Vec<String>> = expected.map(|entries| {
            entries
                .into_iter()
                .map(|entry| match entry {
                    "REPO" => text(&repo).to_string(),
                    "SITE" => text(&site).to_string(),
                    other => other.to_string(),
                })
                .collect()
        });
        assert_eq!(entries(&env), expected.clone().unwrap_or_default());
        assert_eq!(env.contains_key("PYTHONPATH"), expected.is_some());
    }
}

#[cfg(unix)]
#[test]
fn descendants_and_spelling_variants_are_not_owned() {
    let repo = PathBuf::from("/hermes-agent");
    let site = PathBuf::from("/opt/hermes/lib/python3.11/site-packages");
    let original = [
        site.join("user-path"),
        repo.join("tools"),
        repo.join("tools/environments"),
        PathBuf::from("/opt/other-venv/lib/python3.99/site-packages"),
        PathBuf::from("/hermes-agent/./tools//"),
    ];
    let mut env = env(&original.iter().map(|path| text(path)).collect::<Vec<_>>());
    let mut st = state(&[repo], &[site]);
    strip_hermes_owned_pythonpath(&mut env, &mut st, &RuntimeProvenance::default());

    assert_eq!(
        entries(&env),
        expected(&original.iter().map(|path| text(path)).collect::<Vec<_>>())
    );
    assert!(same_path(
        Path::new("/hermes-agent/./tools//"),
        Path::new("/hermes-agent/tools")
    ));
    assert!(!same_path(
        Path::new("/hermes-agent/../elsewhere"),
        Path::new("/elsewhere")
    ));
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).expect("create test symlink");
}

#[cfg(unix)]
#[test]
fn launcher_aliases_recover_configured_spelling_without_aliasing_lookalikes() {
    let tmp: TempDir = tempfile::tempdir().expect("tempdir");
    let physical_home = tmp.path().join("physical-home");
    let physical_root = physical_home.join("hermes-agent");
    fs::create_dir_all(&physical_root).expect("create physical root");
    let configured = tmp.path().join("configured-home");
    link(&physical_home, &configured);
    let profile_home = configured.join("profiles/coder");
    fs::create_dir_all(&profile_home).expect("create profile home");
    let lexical_root = configured.join("hermes-agent");
    let lookalike = profile_home.join("hermes-agent");
    fs::create_dir_all(&lookalike).expect("create lookalike");

    let resolved = fs::canonicalize(&physical_root).expect("resolve physical root");
    let aliases = build_hermes_repo_root_aliases(&resolved, &physical_root, &profile_home);
    assert!(aliases.iter().any(|alias| same_path(alias, &lexical_root)));
    assert!(!aliases.iter().any(|alias| same_path(alias, &lookalike)));

    let nested = lexical_root.join("user-data");
    let mut env = env(&[
        text(&lexical_root),
        text(&nested),
        text(&lookalike),
        "/home/user/lib",
    ]);
    let mut st = state(&aliases, &[]);
    strip_hermes_owned_pythonpath(&mut env, &mut st, &RuntimeProvenance::default());

    assert_eq!(
        entries(&env),
        expected(&[text(&nested), text(&lookalike), "/home/user/lib"])
    );
}

#[cfg(unix)]
#[test]
fn repo_level_link_alias_recovered_by_strict_identity() {
    let tmp: TempDir = tempfile::tempdir().expect("tempdir");
    let physical_root = tmp.path().join("physical/hermes-agent");
    fs::create_dir_all(&physical_root).expect("create physical root");
    let home = tmp.path().join("configured-home");
    fs::create_dir_all(&home).expect("create home");
    let lexical_root = home.join("hermes-agent");
    link(&physical_root, &lexical_root);

    let resolved = fs::canonicalize(&physical_root).expect("resolve physical root");
    let aliases = build_hermes_repo_root_aliases(&resolved, &physical_root, &home);
    assert!(aliases.iter().any(|alias| same_path(alias, &lexical_root)));

    let mut env = env(&[text(&lexical_root), "/home/user/lib"]);
    let mut st = state(&aliases, &[]);
    strip_hermes_owned_pythonpath(&mut env, &mut st, &RuntimeProvenance::default());
    assert_eq!(entries(&env), expected(&["/home/user/lib"]));
}

#[cfg(unix)]
#[test]
fn validated_venv_strips_runtime_site_packages_then_markers() {
    let tmp: TempDir = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("hermes-agent");
    let venv = repo.join("venv");
    let site = venv.join("lib/python3.14/site-packages");
    fs::create_dir_all(&site).expect("create runtime site-packages");
    fs::write(venv.join("pyvenv.cfg"), "version = 3.14\n").expect("write pyvenv.cfg");

    let mut env = env(&[text(&repo), text(&site), "/home/user/lib"]);
    env.insert("VIRTUAL_ENV".to_string(), text(&venv).to_string());
    env.insert("CONDA_PREFIX".to_string(), "/opt/conda".to_string());
    env.insert("PYTHONHOME".to_string(), "/opt/python-home".to_string());
    let mut st = state(&[repo], &[]);
    strip_hermes_owned_pythonpath_and_runtime_markers(
        &mut env,
        &mut st,
        &RuntimeProvenance::default(),
    );

    assert_eq!(entries(&env), expected(&["/home/user/lib"]));
    assert!(!env.contains_key("VIRTUAL_ENV"));
    assert!(!env.contains_key("CONDA_PREFIX"));
    assert!(!env.contains_key("PYTHONHOME"));
}

#[cfg(unix)]
#[test]
fn unrelated_virtual_env_is_not_ownership_proof() {
    let tmp: TempDir = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("hermes-agent");
    fs::create_dir_all(&repo).expect("create repo");
    let user_venv = tmp.path().join("user-venv");
    let user_site = user_venv.join("Lib/site-packages");
    fs::create_dir_all(&user_site).expect("create user site");
    fs::write(user_venv.join("pyvenv.cfg"), "version = 3.13\n").expect("write pyvenv.cfg");

    let mut env = env(&[text(&user_site), "/home/user/lib"]);
    env.insert("VIRTUAL_ENV".to_string(), text(&user_venv).to_string());
    let mut st = state(&[repo], &[]);
    strip_hermes_owned_pythonpath(&mut env, &mut st, &RuntimeProvenance::default());

    assert_eq!(
        entries(&env),
        expected(&[text(&user_site), "/home/user/lib"])
    );
    assert_eq!(
        env.get("VIRTUAL_ENV").map(String::as_str),
        Some(text(&user_venv))
    );
}

#[cfg(unix)]
#[test]
fn committed_facts_and_shipped_payload_provide_runtime_provenance() {
    let tmp: TempDir = tempfile::tempdir().expect("tempdir");
    let facts = tmp.path().join("facts.json");
    fs::write(&facts, "{}").expect("write facts");
    let runtime = tmp.path().join("runtime");
    let runtime_site = runtime.join("lib/python3.14/site-packages");
    fs::create_dir_all(&runtime_site).expect("create runtime site");
    fs::write(runtime.join("pyvenv.cfg"), "version = 3.14\n").expect("write pyvenv.cfg");

    let mut env = env(&[text(&runtime_site), "/home/user/lib"]);
    let mut st = state(&[], &[]);
    let provenance = RuntimeProvenance {
        runtime_facts_path: facts,
        selected_venv: Some(runtime),
        ..RuntimeProvenance::default()
    };
    strip_hermes_owned_pythonpath(&mut env, &mut st, &provenance);
    assert_eq!(entries(&env), expected(&["/home/user/lib"]));

    let shipped = tmp.path().join("payload/venv");
    let shipped_site = shipped.join("lib/python3.14/site-packages");
    fs::create_dir_all(&shipped_site).expect("create shipped site");
    fs::write(shipped.join("pyvenv.cfg"), "version = 3.14\n").expect("write pyvenv.cfg");
    let mut env = env(&[text(&shipped_site), "/home/user/lib"]);
    let mut st = state(&[], &[]);
    let provenance = RuntimeProvenance {
        payload_venv: Some(shipped),
        ..RuntimeProvenance::default()
    };
    strip_hermes_owned_pythonpath(&mut env, &mut st, &provenance);
    assert_eq!(entries(&env), expected(&["/home/user/lib"]));

    let phantom = tmp.path().join("payload/no-such-venv");
    let mut env = env(&["/home/user/lib"]);
    let mut st = state(&[], &[]);
    let provenance = RuntimeProvenance {
        payload_venv: Some(phantom),
        ..RuntimeProvenance::default()
    };
    strip_hermes_owned_pythonpath(&mut env, &mut st, &provenance);
    assert_eq!(entries(&env), expected(&["/home/user/lib"]));
}

#[cfg(unix)]
#[test]
fn interpreter_site_packages_are_cached() {
    let site = PathBuf::from("/opt/hermes/lib/python3.11/site-packages");
    let env = HashMap::new();
    let mut st = state(&[], &[site.clone()]);
    st.in_venv = true;
    let provenance = RuntimeProvenance::default();

    assert_eq!(
        get_hermes_site_packages(&env, &mut st, &provenance),
        vec![site.clone()]
    );
    st.interpreter_site_packages.clear();
    assert_eq!(
        get_hermes_site_packages(&env, &mut st, &provenance),
        vec![site]
    );
}
