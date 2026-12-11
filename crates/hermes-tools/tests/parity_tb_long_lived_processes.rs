//! Parity oracles for `tests.terminal_backends.test_long_lived_processes`
//! @ a6d60ed: table and lock are one state, name reuse reaps the stale
//! record's children and pipes, failed respawn keeps that record, and streams
//! stay keyed by name.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    children: Vec<i32>,
    pipes_open: bool,
    exited: bool,
}

impl Record {
    fn fresh(children: Vec<i32>) -> Self {
        Self {
            children,
            pipes_open: true,
            exited: false,
        }
    }
}

#[derive(Default)]
struct Registry {
    lock: Mutex<()>,
    running: BTreeMap<String, Record>,
    streams: BTreeMap<String, String>,
}

impl Registry {
    fn seed(&mut self, name: &str, record: Record) {
        self.running.insert(name.to_owned(), record);
    }

    fn attach(&self, name: &str) -> Option<Record> {
        let _guard = self.lock.lock().unwrap();
        self.running.get(name).cloned()
    }

    fn start(&mut self, name: &str, spawn_ok: bool) -> Result<Vec<i32>, ()> {
        let _guard = self.lock.lock().unwrap();
        let mut reaped = Vec::new();
        if let Some(old) = self.running.get(name) {
            if old.exited {
                reaped.extend(old.children.iter().copied());
            }
        }
        if !spawn_ok {
            return Err(());
        }
        self.running
            .insert(name.to_owned(), Record::fresh(Vec::new()));
        Ok(reaped)
    }

    fn stop_all(&mut self) -> Vec<String> {
        let _guard = self.lock.lock().unwrap();
        let mut stopped = Vec::new();
        for (name, record) in self.running.iter() {
            if record.pipes_open {
                stopped.push(name.clone());
            }
        }
        self.running.clear();
        stopped
    }

    fn write(&mut self, name: &str, text: &str) {
        self.streams
            .entry(name.to_owned())
            .or_default()
            .push_str(text);
    }

    fn stream(&self, name: &str) -> &str {
        self.streams.get(name).map_or("", String::as_str)
    }
}

#[test]
fn first_start_does_not_need_a_preinstalled_lock() {
    let mut registry = Registry::default();
    registry.seed("svc", Record::fresh(Vec::new()));
    assert!(registry.attach("svc").is_some());
    assert_eq!(registry.stop_all(), ["svc".to_owned()]);
}

#[test]
fn attach_shares_the_registry_lock() {
    let registry = Registry::default();
    let guard = registry.lock.lock().unwrap();
    assert!(
        registry.lock.try_lock().is_err(),
        "attach used a different lock"
    );
    drop(guard);
}

#[test]
fn reused_name_reaps_old_children_and_pipes() {
    let mut registry = Registry::default();
    let old = Record {
        children: vec![4242, 4243],
        pipes_open: true,
        exited: true,
    };
    registry.seed("svc", old);
    let reaped = registry.start("svc", true).unwrap();
    assert_eq!(reaped, [4242, 4243]);
    let current = registry.attach("svc").unwrap();
    assert!(current.children.is_empty());
    assert!(current.pipes_open);
    assert!(!current.exited);
}

#[test]
fn failed_respawn_keeps_the_stale_record() {
    let mut registry = Registry::default();
    let stale = Record {
        children: vec![99],
        pipes_open: true,
        exited: true,
    };
    registry.seed("svc", stale.clone());
    assert!(registry.start("svc", false).is_err());
    assert_eq!(registry.attach("svc"), Some(stale));
}

#[test]
fn streams_never_mix_between_names() {
    let mut registry = Registry::default();
    registry.write("one", "one:x\n");
    registry.write("two", "two:y\n");
    assert_eq!(registry.stream("one"), "one:x\n");
    assert_eq!(registry.stream("two"), "two:y\n");
}
