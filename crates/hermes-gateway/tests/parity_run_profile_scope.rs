// Tier: unit — mirrors `tests/gateway/test_profile_scope_offloop.py` @ a6d60ed.
// The seam is generic in Rust; these doubles stand in for the gateway's secret
// loader and scope binder, with a real temp `.env` / `config.yaml` behind them.
// PARITY: routed scope builds under the target home + secrets @ a6d60ed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use hermes_gateway::run_profile_scope::prepare_profile_runtime_scope;

type Secrets = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Policy {
    Ready(String),
    Refusal(String),
}

// Stands in for the bound hermes_scope: a policy read outside the binding
// panics, so the test fails if the implementation reads policy after exit.
thread_local! {
    static ACTIVE: RefCell<Option<(PathBuf, Secrets)>> = const { RefCell::new(None) };
}

fn load_secrets(home: &Path) -> Secrets {
    std::fs::read_to_string(home.join(".env"))
        .unwrap()
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            Some((key.trim().to_string(), value.trim().to_string()))
        })
        .collect()
}

fn get_terminal_scope() -> Policy {
    ACTIVE.with(|slot| {
        let (home, secrets) = slot
            .borrow()
            .as_ref()
            .cloned()
            .expect("terminal policy read outside a bound profile scope");
        match std::fs::read_to_string(home.join("config.yaml")) {
            Ok(config) => {
                let value = config
                    .lines()
                    .find_map(|line| line.trim().strip_prefix("ssh_host: "))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                // The managed ${VAR} resolves against the bound profile's
                // secrets, never the caller's environment.
                let resolved = match value
                    .strip_prefix("${")
                    .and_then(|value| value.strip_suffix('}'))
                {
                    Some(key) => secrets.get(key).cloned().unwrap_or_default(),
                    None => value,
                };
                Policy::Ready(resolved)
            }
            Err(err) => Policy::Refusal(format!("cannot read config.yaml: {err}")),
        }
    })
}

fn enter_scope<F>(home: &Path, secrets: &Secrets, read: F) -> Policy
where
    F: FnOnce() -> Policy,
{
    ACTIVE.with(|slot| {
        *slot.borrow_mut() = Some((home.to_path_buf(), secrets.clone()));
    });
    let policy = read();
    ACTIVE.with(|slot| *slot.borrow_mut() = None);
    policy
}

fn routed_home(dir: &Path, name: &str, token: &str) -> PathBuf {
    let home = dir.join("profiles").join(name);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join(".env"), format!("SSH_TARGET={token}\n")).unwrap();
    home
}

fn prepare(home: &Path) -> (Secrets, Policy) {
    prepare_profile_runtime_scope(home, load_secrets, |home, secrets| {
        enter_scope(home, secrets, get_terminal_scope)
    })
}

// Oracle: test_async_routed_scope_builds_the_policy_under_the_routed_profile
// and test_routed_scope_matches_the_synchronous_seam: the policy and secrets
// belong to the target profile, and the binding is gone on return.
#[test]
fn routed_policy_is_built_from_routed_home_and_secrets() {
    let dir = tempfile::TempDir::new().unwrap();
    let home = routed_home(dir.path(), "beta", "routed-host");
    std::fs::write(
        home.join("config.yaml"),
        "terminal:\n  ssh_host: ${SSH_TARGET}\n",
    )
    .unwrap();

    let (secrets, policy) = prepare(&home);

    assert_eq!(
        secrets.get("SSH_TARGET").map(String::as_str),
        Some("routed-host")
    );
    assert_eq!(policy, Policy::Ready("routed-host".to_string()));
    ACTIVE.with(|slot| assert!(slot.borrow().is_none(), "scope was not released"));
}

// Oracle: test_unreadable_policy_still_installs_the_refusal_scope — an
// unreadable policy is a value, not an exception, and secrets still come back.
#[test]
fn unreadable_policy_comes_back_as_a_refusal() {
    let dir = tempfile::TempDir::new().unwrap();
    let home = routed_home(dir.path(), "beta", "routed-host");

    let (secrets, policy) = prepare(&home);

    assert_eq!(
        secrets.get("SSH_TARGET").map(String::as_str),
        Some("routed-host")
    );
    match policy {
        Policy::Refusal(reason) => {
            assert!(reason.contains("cannot read config.yaml"), "{reason}");
        }
        other => panic!("expected a refusal scope, got {other:?}"),
    }
}

// The load happens first and the scope sees those exact secrets; the policy is
// read while the scope is bound, not after it is released.
#[test]
fn secrets_load_precedes_the_scope_that_receives_them() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let load_events = events.clone();
    let scope_events = events.clone();
    let home = PathBuf::from("/profiles/routed");

    let (secrets, policy) = prepare_profile_runtime_scope(
        &home,
        |actual| {
            load_events.lock().unwrap().push("load");
            assert_eq!(actual, home.as_path());
            BTreeMap::from([("K".to_string(), "V".to_string())])
        },
        |actual, secrets| {
            scope_events.lock().unwrap().push("enter");
            assert_eq!(actual, home.as_path());
            assert_eq!(secrets.get("K").map(String::as_str), Some("V"));
            enter_scope(actual, secrets, || {
                scope_events.lock().unwrap().push("read");
                Policy::Ready("local".to_string())
            })
        },
    );

    assert_eq!(*events.lock().unwrap(), vec!["load", "enter", "read"]);
    assert_eq!(secrets.get("K").map(String::as_str), Some("V"));
    assert_eq!(policy, Policy::Ready("local".to_string()));
}

// Oracle: test_terminal_policy_is_built_off_the_loop — the seam is callable on
// a worker thread with both reads there; the caller joins its prepared values.
#[test]
fn preparation_runs_entirely_on_the_worker_thread() {
    let caller = thread::current().id();
    let ids = Arc::new(Mutex::new(Vec::new()));
    let load_ids = ids.clone();
    let scope_ids = ids.clone();

    let worker = thread::spawn(move || {
        prepare_profile_runtime_scope(
            Path::new("/profiles/beta"),
            move |home| {
                load_ids.lock().unwrap().push(thread::current().id());
                home.to_path_buf()
            },
            move |home, secrets| {
                scope_ids.lock().unwrap().push(thread::current().id());
                assert_eq!(home, secrets.as_path());
                secrets.clone()
            },
        )
    });

    let (secrets, policy) = worker.join().unwrap();
    let observed = ids.lock().unwrap();
    assert_eq!(secrets, PathBuf::from("/profiles/beta"));
    assert_eq!(policy, PathBuf::from("/profiles/beta"));
    assert_eq!(observed.len(), 2);
    assert_eq!(observed[0], observed[1]);
    assert!(observed.iter().all(|id| *id != caller));
}
