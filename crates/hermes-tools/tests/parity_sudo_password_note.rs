//! Parity oracle for `terminal_backends.sudo_password_note` @ a6d60ed.
//!
//! Mirrors `tests/tools/test_sudo_password_backend_note.py`: the note is one
//! WARNING per backend class, never contains the password, and leaves command
//! text and sudo stdin untouched (those live in the backend, not here).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_sudo_password_note

use std::sync::{Mutex, Once};

use hermes_tools::sudo_password_note::{
    backend_label, note_sudo_password_sent, reset_noted_backends, SudoBackend,
};
use log::{LevelFilter, Log, Metadata, Record};

const NOTE_TARGET: &str = "terminal_backends.sudo_password_note";
const PW: &str = "synthetic-note-pw-3";

static RECORDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl Log for Capture {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.target() == NOTE_TARGET
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            RECORDS.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

static LOGGER: Capture = Capture;

fn setup() -> std::sync::MutexGuard<'static, ()> {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    static INIT: Once = Once::new();

    let guard = TEST_LOCK.lock().unwrap();
    INIT.call_once(|| {
        log::set_logger(&LOGGER).expect("install sudo note capture logger");
        log::set_max_level(LevelFilter::Warn);
    });
    reset_noted_backends();
    RECORDS.lock().unwrap().clear();
    guard
}

fn notes() -> Vec<String> {
    RECORDS.lock().unwrap().clone()
}

struct DockerEnvironment;
impl SudoBackend for DockerEnvironment {}

struct SSHEnvironment;
impl SudoBackend for SSHEnvironment {}

struct VercelSandboxEnvironment;
impl SudoBackend for VercelSandboxEnvironment {}

struct Environment;
impl SudoBackend for Environment {}

struct LocalEnvironment;
impl SudoBackend for LocalEnvironment {
    fn is_local(&self) -> bool {
        true
    }
}

struct AcmeBox;
impl SudoBackend for AcmeBox {
    fn backend_name(&self) -> Option<&str> {
        // `_stamp_plugin_env` lowercases and strips the registered name.
        Some("  acme-box  ")
    }
}

#[test]
fn backend_label_uses_registered_name_or_class_name() {
    let _guard = setup();

    assert_eq!(backend_label(&DockerEnvironment), "docker");
    assert_eq!(backend_label(&SSHEnvironment), "ssh");
    assert_eq!(backend_label(&VercelSandboxEnvironment), "vercel_sandbox");
    assert_eq!(backend_label(&Environment), "environment");
    assert_eq!(backend_label(&AcmeBox), "acme-box");
}

#[test]
fn non_local_backend_logs_one_warning_across_repeated_calls() {
    let _guard = setup();

    note_sudo_password_sent(&DockerEnvironment, Some(PW));
    note_sudo_password_sent(&DockerEnvironment, Some(PW));
    note_sudo_password_sent(&DockerEnvironment, Some(PW));

    let messages = notes();
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0],
        "The sudo password is sent to the docker terminal backend, where programs running in it \
         can read it. Use a password that is only valid there, or passwordless sudo in that \
         environment's image, rather than the password of the machine running Hermes."
    );
    assert!(!messages[0].contains(PW));
}

#[test]
fn plugin_backend_note_uses_registered_name() {
    let _guard = setup();

    note_sudo_password_sent(&AcmeBox, Some(PW));

    let messages = notes();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("the acme-box terminal backend"));
    assert!(!messages[0].contains("acme_box"));
    assert!(!messages[0].contains(PW));
}

#[test]
fn each_backend_type_logs_its_own_note_once() {
    let _guard = setup();

    note_sudo_password_sent(&DockerEnvironment, Some(PW));
    note_sudo_password_sent(&SSHEnvironment, Some(PW));
    note_sudo_password_sent(&DockerEnvironment, Some(PW));
    note_sudo_password_sent(&VercelSandboxEnvironment, Some(PW));
    note_sudo_password_sent(&SSHEnvironment, Some(PW));

    let messages = notes();
    assert_eq!(messages.len(), 3);
    assert!(messages[0].contains("docker terminal backend"));
    assert!(messages[1].contains("ssh terminal backend"));
    assert!(messages[2].contains("vercel_sandbox terminal backend"));
    assert!(messages.iter().all(|m| !m.contains(PW)));
}

#[test]
fn local_backend_logs_no_note() {
    let _guard = setup();

    note_sudo_password_sent(&LocalEnvironment, Some(PW));

    assert!(notes().is_empty());
}

#[test]
fn no_password_logs_no_note() {
    let _guard = setup();

    for password in [None, Some(""), Some("\n"), Some("\n\n")] {
        reset_noted_backends();
        note_sudo_password_sent(&DockerEnvironment, password);
    }

    assert!(notes().is_empty());
}

#[test]
fn only_newlines_count_as_empty_password() {
    let _guard = setup();

    note_sudo_password_sent(&DockerEnvironment, Some(" \t "));

    assert_eq!(notes().len(), 1);
}
