//! Parity oracles for `scripts/bundles/dmgbuild_diagnostics.py` @ a6d60ed.
//! Upstream: `tests/scripts/test_dmgbuild_diagnostics.py` (non-macOS arms).
//! The macOS-only live `hdiutil` arm has no portable Rust equivalent and is
//! documented, not replayed.

use std::cell::RefCell;
use std::rc::Rc;

use hermes_tools::dmgbuild_diagnostics::{
    collect_devices, dedup_mounts, raw_device_for, report_detach_failure, select_detach_target,
    AttachInfo, Attachment, HdiutilOutput, NativeHdiutil, ObservedHdiutil, ProbeError, ProbeOutput,
    RunDiagnostics, SystemEntity,
};

struct FixtureNative {
    sink: Rc<RefCell<Vec<(String, Vec<String>)>>>,
    attach: AttachInfo,
    failure: (i32, String),
}

impl NativeHdiutil for FixtureNative {
    fn call(&mut self, command: &str, args: &[String], _plist: bool) -> (i32, HdiutilOutput) {
        self.sink
            .borrow_mut()
            .push((command.to_string(), args.to_vec()));
        if command == "attach" {
            return (0, HdiutilOutput::Attach(self.attach.clone()));
        }
        if command != "detach" || args.iter().any(|a| a == "-force") {
            return (0, HdiutilOutput::Text("detached".to_string()));
        }
        (self.failure.0, HdiutilOutput::Text(self.failure.1.clone()))
    }
}

struct ReportCall {
    target: String,
    image: Option<String>,
    entities: Vec<SystemEntity>,
    output: String,
}

fn fixture_entities() -> Vec<SystemEntity> {
    vec![
        SystemEntity {
            dev_entry: Some("/dev/disk24".to_string()),
            mount_point: None,
        },
        SystemEntity {
            dev_entry: Some("/dev/disk25s1".to_string()),
            mount_point: Some("/Volumes/Install Hermes Agent".to_string()),
        },
    ]
}

fn s(v: &str) -> String {
    v.to_string()
}

#[test]
fn detach_report_runs_before_cleanup_and_preserves_result() {
    let attach = AttachInfo {
        system_entities: fixture_entities(),
    };
    let sink: Rc<RefCell<Vec<(String, Vec<String>)>>> = Rc::new(RefCell::new(Vec::new()));
    let native = FixtureNative {
        sink: Rc::clone(&sink),
        attach,
        failure: (16, "hdiutil: couldn't eject disk25 - Resource busy".to_string()),
    };
    let reports: Rc<RefCell<Vec<ReportCall>>> = Rc::new(RefCell::new(Vec::new()));
    let reports_clone = Rc::clone(&reports);
    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let log_clone = Rc::clone(&log);
    let mut observed = ObservedHdiutil::new(
        native,
        move |target: &str, attachment: Option<&Attachment>, output: &str| {
            reports_clone.borrow_mut().push(ReportCall {
                target: target.to_string(),
                image: attachment.and_then(|a| a.image.clone()),
                entities: attachment.map(|a| a.entities.clone()).unwrap_or_default(),
                output: output.to_string(),
            });
            Ok(())
        },
        Box::new(move |line: String| log_clone.borrow_mut().push(line)),
    );
    let (code, _) = observed.call("attach", &[s("-nobrowse"), s("/tmp/our staging.dmg")], true);
    assert_eq!(code, 0);
    let before = observed.call("detach", &[s("/dev/disk25s1")], false);
    assert_eq!(before.0, 16);
    assert!(matches!(before.1, HdiutilOutput::Text(_)));
    let forced = observed.call("detach", &[s("-force"), s("/dev/disk25s1")], false);
    assert_eq!(forced.0, 0);
    let reports = reports.borrow();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].target, "/dev/disk25s1");
    assert_eq!(reports[0].image.as_deref(), Some("/tmp/our staging.dmg"));
    assert_eq!(reports[0].entities, fixture_entities());
    assert_eq!(
        reports[0].output,
        "hdiutil: couldn't eject disk25 - Resource busy"
    );
    let kinds: Vec<String> = sink.borrow().iter().map(|(c, _)| c.clone()).collect();
    assert_eq!(kinds, vec![s("attach"), s("detach"), s("detach")]);
}

#[test]
fn broken_report_is_logged_and_native_result_survives() {
    let attach = AttachInfo {
        system_entities: fixture_entities(),
    };
    let sink: Rc<RefCell<Vec<(String, Vec<String>)>>> = Rc::new(RefCell::new(Vec::new()));
    let native = FixtureNative {
        sink,
        attach,
        failure: (16, "Resource busy".to_string()),
    };
    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let log_clone = Rc::clone(&log);
    let mut observed = ObservedHdiutil::new(
        native,
        |_: &str, _: Option<&Attachment>, _: &str| {
            Err("diagnostic command unavailable".to_string())
        },
        Box::new(move |line: String| log_clone.borrow_mut().push(line)),
    );
    let (code, _) = observed.call("detach", &[s("/dev/disk25s1")], false);
    assert_eq!(code, 16);
    let text = log.borrow().join("\n");
    assert!(text.contains("diagnostic command unavailable"));
    let (convert_code, _) = observed.call("convert", &[s("input"), s("-o"), s("output")], true);
    assert_eq!(convert_code, 0);
}

#[test]
fn resize_logs_timings_and_preserves_failure() {
    struct Resize {
        sink: Rc<RefCell<Vec<(String, Vec<String>)>>>,
        failure: (i32, String),
    }
    impl NativeHdiutil for Resize {
        fn call(&mut self, command: &str, args: &[String], _plist: bool) -> (i32, HdiutilOutput) {
            self.sink
                .borrow_mut()
                .push((command.to_string(), args.to_vec()));
            (self.failure.0, HdiutilOutput::Text(self.failure.1.clone()))
        }
    }
    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let log_clone = Rc::clone(&log);
    let sink: Rc<RefCell<Vec<(String, Vec<String>)>>> = Rc::new(RefCell::new(Vec::new()));
    let mut observed = ObservedHdiutil::new(
        Resize {
            sink: Rc::clone(&sink),
            failure: (6, String::new()),
        },
        |_: &str, _: Option<&Attachment>, _: &str| Ok(()),
        Box::new(move |line: String| log_clone.borrow_mut().push(line)),
    );
    let args = vec![
        s("-quiet"),
        s("-sectors"),
        s("min"),
        s("image.dmg"),
    ];
    let (code, _) = observed.call("resize", &args, false);
    assert_eq!(code, 6);
    assert_eq!(sink.borrow().as_slice(), &[(s("resize"), args.clone())]);
    let text = log.borrow().join("\n");
    assert!(text.contains("[dmg-hdiutil] start resize"));
    assert!(text.contains("[dmg-hdiutil] end resize"));
    assert!(text.contains("status=6"));
    assert!(text.contains("elapsed="));
}

struct RecordingRunner {
    calls: Vec<Vec<String>>,
    sudo_code: i32,
    lsof_stdout: String,
}

impl RunDiagnostics for RecordingRunner {
    fn run(&mut self, argv: &[String], timeout_secs: u64) -> Result<ProbeOutput, ProbeError> {
        assert!(timeout_secs <= 15);
        self.calls.push(argv.to_vec());
        if argv.last().map(String::as_str) == Some("/usr/bin/true") {
            return Ok(ProbeOutput {
                returncode: self.sudo_code,
                stdout: String::new(),
                stderr: String::new(),
            });
        }
        Ok(ProbeOutput {
            returncode: 0,
            stdout: self.lsof_stdout.clone(),
            stderr: String::new(),
        })
    }
}

#[test]
fn report_builds_filesystem_and_file_queries() {
    let mut runner = RecordingRunner {
        calls: Vec::new(),
        sudo_code: 0,
        lsof_stdout: "COMMAND PID PPID USER FD TYPE NAME\nmds 4321 1 root 7r DIR /Volumes/Install Hermes Agent\n"
            .to_string(),
    };
    let mut lines = Vec::new();
    let attachment = Attachment {
        image: Some("/tmp/our staging.dmg".to_string()),
        entities: fixture_entities(),
    };
    {
        let mut log = |line: String| lines.push(line);
        report_detach_failure(
            "/dev/disk25s1",
            Some(&attachment),
            "hdiutil: couldn't eject disk25 - Resource busy",
            &mut runner,
            &mut log,
        );
    }
    let text = lines.join("\n");
    assert!(text.contains("mds 4321 1 root 7r"));
    assert!(
        runner.calls.iter().any(|argv| argv.contains(&s("+f"))
            && runner
                .calls
                .iter()
                .any(|argv| argv.last().map(String::as_str) == Some("/Volumes/Install Hermes Agent")))
    );
    let file_query = runner
        .calls
        .iter()
        .find(|argv| argv.contains(&s("-f")))
        .expect("file query");
    for expected in [
        "/tmp/our staging.dmg",
        "/dev/disk24",
        "/dev/disk25s1",
        "/dev/rdisk25s1",
    ] {
        assert!(file_query.contains(&s(expected)), "missing {expected}");
    }
    assert!(!runner.calls.iter().any(|argv| argv.contains(&s("+D"))));
}

#[test]
fn report_timeout_path_logs_partial_output_and_privilege_note() {
    struct TimeoutRunner;
    impl RunDiagnostics for TimeoutRunner {
        fn run(&mut self, argv: &[String], timeout_secs: u64) -> Result<ProbeOutput, ProbeError> {
            assert!(timeout_secs <= 15);
            if argv.last().map(String::as_str) == Some("/usr/bin/true") {
                return Ok(ProbeOutput {
                    returncode: 1,
                    stdout: String::new(),
                    stderr: "sudo: a password is required".to_string(),
                });
            }
            Err(ProbeError::TimedOut {
                stdout: Some("partial holder data".to_string()),
                stderr: None,
            })
        }
    }
    let mut runner = TimeoutRunner;
    let mut lines = Vec::new();
    let attachment = Attachment {
        image: Some("/tmp/our staging.dmg".to_string()),
        entities: fixture_entities(),
    };
    {
        let mut log = |line: String| lines.push(line);
        report_detach_failure(
            "/dev/disk25s1",
            Some(&attachment),
            "hdiutil: couldn't eject disk25 - Resource busy",
            &mut runner,
            &mut log,
        );
    }
    let text = lines.join("\n");
    assert!(text.contains("unprivileged"));
    assert!(text.contains("partial holder data"));
    assert!(text.contains("timed out"));
}

#[test]
fn helpers_match_upstream_selection_rules() {
    assert_eq!(dedup_mounts(&fixture_entities()), vec![s("/Volumes/Install Hermes Agent")]);
    assert_eq!(
        collect_devices("/dev/disk25s1", &fixture_entities()),
        vec![s("/dev/disk25s1"), s("/dev/disk24")]
    );
    assert_eq!(
        raw_device_for("/dev/disk25s1").as_deref(),
        Some("/dev/rdisk25s1")
    );
    assert_eq!(raw_device_for("/Volumes/X"), None);
    assert_eq!(
        select_detach_target(&[s("-force"), s("/dev/disk25s1")]),
        "/dev/disk25s1"
    );
    assert_eq!(select_detach_target(&[s("-force")]), "");
}
