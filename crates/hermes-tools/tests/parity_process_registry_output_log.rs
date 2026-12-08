//! Parity oracles for `terminal_backends/process_registry_output_log.py` @
//! a6d60ed. Upstream has no direct test module; the contract appears in
//! `tests/tools/test_process_checkpoint_worker_handoff.py:21` (`output_dir`)
//! and in `process_registry.py` / `process_registry_checkpoint.py`, which call
//! every helper here. Tests use a thread-local Hermes-home override and temp
//! directories, never `~/.hermes`.

use std::fs::{self, FileTimes, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use hermes_constants::{reset_hermes_home_override, set_hermes_home_override, OverrideToken};
use hermes_tools::process_registry_output_log::{
    adoptable_log, exit_path, output_dir, record_exit_command, recorded_exit_code, tail_output_log,
    worker_output_log, FinishReason, OutputLogReader, FINAL_DRAIN_MAX_BYTES,
};

struct HomeGuard(Option<OverrideToken>);

impl Drop for HomeGuard {
    fn drop(&mut self) {
        if let Some(token) = self.0.take() {
            reset_hermes_home_override(token);
        }
    }
}

fn temp_home() -> (tempfile::TempDir, HomeGuard) {
    let temp = tempfile::TempDir::new().expect("temp home");
    let home = temp.path().join(".hermes");
    let token = set_hermes_home_override(Some(&home));
    (temp, HomeGuard(Some(token)))
}

fn set_age(path: &Path, age: Duration) {
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open for times");
    file.set_times(FileTimes::new().set_modified(SystemTime::now() - age))
        .expect("set mtime");
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FinishCall {
    code: i32,
    reason: FinishReason,
    source: &'static str,
    with_process: bool,
}

struct RecordingHost {
    ingested: Mutex<Vec<String>>,
    finished: Mutex<Vec<FinishCall>>,
    finish_requested: bool,
    running: bool,
    has_process: bool,
}

impl RecordingHost {
    fn new(running: bool, finish_requested: bool, has_process: bool) -> Self {
        Self {
            ingested: Mutex::new(Vec::new()),
            finished: Mutex::new(Vec::new()),
            finish_requested,
            running,
            has_process,
        }
    }

    fn text(&self) -> String {
        self.ingested.lock().unwrap().concat()
    }
}

impl OutputLogReader for RecordingHost {
    fn clean_shell_noise(&self, text: &str) -> String {
        let mut lines: Vec<&str> = text.split('\n').collect();
        while lines
            .first()
            .is_some_and(|line| line.contains("no job control in this shell"))
        {
            lines.remove(0);
        }
        lines.join("\n")
    }

    fn ingest_output(&self, text: &str) {
        self.ingested.lock().unwrap().push(text.to_string());
    }

    fn finish_requested(&self) -> bool {
        self.finish_requested
    }

    fn process_running(&self) -> bool {
        self.running
    }

    fn has_process_handle(&self) -> bool {
        self.has_process
    }

    fn finish_with_process(&self) {
        self.finished.lock().unwrap().push(FinishCall {
            code: 0,
            reason: FinishReason::Exited,
            source: "",
            with_process: true,
        });
    }

    fn finish_exited(&self, exit_code: i32, reason: FinishReason, source: &'static str) {
        self.finished.lock().unwrap().push(FinishCall {
            code: exit_code,
            reason,
            source,
            with_process: false,
        });
    }
}

#[test]
fn worker_log_is_profile_scoped_and_owner_only() {
    let (temp, _home) = temp_home();
    let directory = output_dir();
    assert_eq!(directory, temp.path().join(".hermes/logs/process-output"));
    assert_eq!(worker_output_log("proc_1", false), None);
    assert!(!directory.exists(), "outside a worker, nothing is created");
    let log = worker_output_log("proc_1", true).expect("worker log");
    assert_eq!(log, directory.join("proc_1.log"));
    assert!(directory.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&directory).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}

#[test]
fn only_recorded_exits_retire_their_logs() {
    let (_temp, _home) = temp_home();
    let directory = output_dir();
    fs::create_dir_all(&directory).unwrap();

    let stale = directory.join("proc_stale.exit");
    let stale_log = directory.join("proc_stale.log");
    fs::write(&stale, b"0\n").unwrap();
    fs::write(&stale_log, b"done\n").unwrap();
    set_age(&stale, Duration::from_secs(8 * 24 * 60 * 60));

    let fresh = directory.join("proc_fresh.exit");
    let fresh_log = directory.join("proc_fresh.log");
    fs::write(&fresh, b"0\n").unwrap();
    fs::write(&fresh_log, b"still running\n").unwrap();

    let orphan_exit = directory.join("proc_orphan.exit");
    fs::write(&orphan_exit, b"0\n").unwrap();
    set_age(&orphan_exit, Duration::from_secs(8 * 24 * 60 * 60));
    fs::write(directory.join("other.exit"), b"0\n").unwrap();

    worker_output_log("proc_new", true);

    assert!(!stale.exists());
    assert!(!stale_log.exists(), "an exit retires its sibling log");
    assert!(fresh.exists());
    assert!(fresh_log.exists(), "a recent exit is still adoptable");
    assert!(!orphan_exit.exists(), "a missing log is tolerated");
    assert!(directory.join("other.exit").exists());
}

#[test]
fn adoptable_log_requires_this_profiles_log_suffix() {
    let (_temp, _home) = temp_home();
    let log = output_dir().join("proc_9.log");
    let path = log.to_string_lossy().into_owned();
    assert_eq!(adoptable_log(&path), path);
    assert_eq!(adoptable_log(""), "");
    assert_eq!(adoptable_log("/foreign/proc_9.log"), "");
    assert_eq!(
        adoptable_log(output_dir().join("proc_9.exit").to_str().unwrap()),
        ""
    );
    assert_eq!(
        adoptable_log(output_dir().join(".log").to_str().unwrap()),
        ""
    );
    assert_eq!(
        adoptable_log(output_dir().join("sub/proc_9.log").to_str().unwrap()),
        ""
    );
}

#[test]
fn output_log_is_owner_only_and_appends() {
    let temp = tempfile::TempDir::new().unwrap();
    let log = temp.path().join("child.log");
    {
        let mut file = open_log(&log);
        file.write_all(b"one").unwrap();
    }
    {
        let mut file = open_log(&log);
        file.write_all(b"two").unwrap();
    }
    assert_eq!(fs::read(&log).unwrap(), b"onetwo".to_vec());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&log).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

fn open_log(path: &Path) -> fs::File {
    hermes_tools::process_registry_output_log::open_output_log(path).expect("open log")
}

#[test]
fn exit_command_quotes_the_sibling_path_and_records_the_status() {
    let expected = r#"__hermes_exit_file='/tmp/hermes out/a'"'"'b.exit'; trap 'printf "%s\n" "$?" > "$__hermes_exit_file"' EXIT
echo hi"#;
    assert_eq!(
        record_exit_command(Path::new("/tmp/hermes out/a'b.log"), "echo hi"),
        expected
    );
    let plain = record_exit_command(Path::new("/tmp/proc_7.log"), "go");
    assert!(plain.starts_with("__hermes_exit_file=/tmp/proc_7.exit; trap "));
    assert!(plain.ends_with("\ngo"));
    assert_eq!(
        exit_path(Path::new("/tmp/proc_7.log")),
        Path::new("/tmp/proc_7.exit").to_path_buf()
    );
}

#[test]
fn recorded_exit_code_tolerates_bom_and_rejects_garbage() {
    let temp = tempfile::TempDir::new().unwrap();
    let log = temp.path().join("proc_7.log");
    fs::write(exit_path(&log), b"\xEF\xBB\xBF -12 \n").unwrap();
    assert_eq!(recorded_exit_code(&log), Some(-12));
    fs::write(exit_path(&log), b"not an integer").unwrap();
    assert_eq!(recorded_exit_code(&log), None);
    fs::remove_file(exit_path(&log)).unwrap();
    assert_eq!(recorded_exit_code(&log), None);
}

#[test]
fn tail_keeps_a_split_multibyte_and_strips_head_noise() {
    let (_temp, _home) = temp_home();
    let directory = output_dir();
    fs::create_dir_all(&directory).unwrap();
    let log = directory.join("proc_x.log");
    let mut data = b"no job control in this shell\n".to_vec();
    data.resize(65_535, b'x');
    data.extend_from_slice("é".as_bytes());
    data.extend_from_slice(b"\nready\n");
    fs::write(&log, &data).unwrap();

    let host = RecordingHost::new(false, false, true);
    tail_output_log(&log, &host);

    let text = host.text();
    assert!(
        text.starts_with("x".repeat(65_506).as_str()),
        "head chunk ingested"
    );
    assert!(text.ends_with("é\nready\n"), "split char is one U+00E9");
    assert!(!text.contains('\u{FFFD}'));
    assert!(!text.contains("no job control"));
    assert_eq!(host.finished.lock().unwrap().len(), 1);
    assert!(host.finished.lock().unwrap()[0].with_process);
}

#[test]
fn adopter_reads_the_shell_recorded_exit() {
    let (_temp, _home) = temp_home();
    let directory = output_dir();
    fs::create_dir_all(&directory).unwrap();
    let log = directory.join("proc_y.log");
    fs::write(&log, b"hello\n").unwrap();
    fs::write(exit_path(&log), b" 3 \n").unwrap();

    let host = RecordingHost::new(false, false, false);
    tail_output_log(&log, &host);

    assert_eq!(host.text(), "hello\n");
    let finished = host.finished.lock().unwrap();
    assert_eq!(finished.len(), 1);
    assert_eq!(
        finished[0],
        FinishCall {
            code: 3,
            reason: FinishReason::Exited,
            source: "",
            with_process: false,
        }
    );
}

#[test]
fn a_vanished_spawner_reports_lost() {
    let (_temp, _home) = temp_home();
    let directory = output_dir();
    fs::create_dir_all(&directory).unwrap();
    let log = directory.join("proc_z.log");
    fs::write(&log, b"bye\n").unwrap();

    let host = RecordingHost::new(false, false, false);
    tail_output_log(&log, &host);
    let finished = host.finished.lock().unwrap();
    assert_eq!(finished.len(), 1);
    assert_eq!(
        finished[0],
        FinishCall {
            code: -1,
            reason: FinishReason::Lost,
            source: "backend_lost",
            with_process: false,
        }
    );

    fs::write(exit_path(&log), b"garbled").unwrap();
    let host = RecordingHost::new(false, false, false);
    tail_output_log(&log, &host);
    assert_eq!(host.finished.lock().unwrap()[0].reason, FinishReason::Lost);
}

#[test]
fn finish_requested_stops_the_tail_without_waiting() {
    let (_temp, _home) = temp_home();
    let directory = output_dir();
    fs::create_dir_all(&directory).unwrap();
    let log = directory.join("proc_stop.log");
    fs::write(&log, b"one\n").unwrap();

    let host = RecordingHost::new(true, true, false);
    tail_output_log(&log, &host);

    assert_eq!(host.text(), "one\n");
    assert_eq!(host.finished.lock().unwrap()[0].code, -1);
}

#[test]
fn final_drain_is_capped_after_the_process_ends() {
    let (_temp, _home) = temp_home();
    let directory = output_dir();
    fs::create_dir_all(&directory).unwrap();
    let log = directory.join("proc_orphan.log");
    let data = vec![b'z'; FINAL_DRAIN_MAX_BYTES + 4096];
    fs::write(&log, &data).unwrap();

    let host = RecordingHost::new(false, false, false);
    tail_output_log(&log, &host);

    let drained: usize = host.ingested.lock().unwrap().iter().map(String::len).sum();
    assert!(drained >= FINAL_DRAIN_MAX_BYTES);
    assert!(
        drained < data.len(),
        "orphan's trailing writes are not drained"
    );
}
