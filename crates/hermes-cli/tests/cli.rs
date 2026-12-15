//! CLI integration tests for R0: binary, exit codes, clap root, `--version`,
//! `doctor`, `config path`.
//!
//! Every test runs the real `hbb` binary as a subprocess with a scrubbed
//! environment (no inherited `HOME` / `HERMES_HOME` / `HERMES_PROFILE` unless
//! the test sets them) and, where a home is needed, a throwaway temp dir
//! that the test removes afterwards. No test touches the live `~/.hermes`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A throwaway directory under the system temp dir, removed on drop.
struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new() -> Self {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("hbb-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        TempHome { path }
    }

    fn hermes_home(&self) -> PathBuf {
        self.path.join("hermes-home")
    }

    fn write(&self, rel: &str, contents: &str) -> PathBuf {
        let path = self.hermes_home().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// `hbb` with a scrubbed environment: no `HOME`, `HERMES_HOME`,
/// `HERMES_PROFILE`, or `USERPROFILE` leaks in from the ambient shell.
fn hbb() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hbb"));
    cmd.env_remove("HOME")
        .env_remove("HERMES_HOME")
        .env_remove("HERMES_PROFILE")
        .env_remove("USERPROFILE")
        .stdin(std::process::Stdio::null());
    cmd
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Snapshot a directory tree (relative paths + file bytes) for the
/// read-only check: doctor must not create, delete, or modify anything.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut entries = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().to_path_buf();
                entries.push((rel, fs::read(&path).unwrap()));
            }
        }
    }
    entries.sort();
    entries
}

#[test]
fn version_exits_zero_without_home_or_config() {
    // No HOME, no HERMES_HOME, no config anywhere: --version must still
    // print the version (task 4: it never opens config or state).
    let out = hbb().arg("--version").output().unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "hbb 0.1.0\n");
    assert!(stderr(&out).is_empty());
}

#[test]
fn version_ignores_broken_hermes_home() {
    let out = hbb()
        .env("HERMES_HOME", "/nonexistent-hbb-test-home")
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "hbb 0.1.0\n");
}

#[test]
fn help_lists_the_m1_commands() {
    let out = hbb().arg("--help").output().unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("doctor"), "{text}");
    assert!(text.contains("config"), "{text}");
    assert!(text.contains("sessions"), "{text}");
    assert!(text.contains("--profile"), "{text}");
}

#[test]
fn unknown_command_is_a_usage_error() {
    let out = hbb().arg("frobnicate").output().unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", stderr(&out));
}

#[test]
fn unknown_flag_is_a_usage_error() {
    let out = hbb().arg("--bogus").output().unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", stderr(&out));
}

#[test]
fn config_path_from_hermes_home() {
    let tmp = TempHome::new();
    let home = tmp.hermes_home();
    fs::create_dir_all(&home).unwrap();
    let out = hbb()
        .env("HERMES_HOME", &home)
        .args(["config", "path"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        stdout(&out),
        format!("{}\n", home.join("config.yaml").display())
    );
}

#[test]
fn config_path_from_home_dot_hermes() {
    let tmp = TempHome::new();
    let home = tmp.path.join("fake-home");
    fs::create_dir_all(home.join(".hermes")).unwrap();
    let out = hbb()
        .env("HOME", &home)
        .args(["config", "path"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        stdout(&out),
        format!("{}\n", home.join(".hermes").join("config.yaml").display())
    );
}

#[test]
fn config_path_profile_resolves_under_hermes_home() {
    let tmp = TempHome::new();
    let profile_dir = tmp.hermes_home().join("profiles").join("dev");
    fs::create_dir_all(&profile_dir).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["--profile", "dev", "config", "path"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        stdout(&out),
        format!("{}\n", profile_dir.join("config.yaml").display())
    );
}

#[test]
fn config_path_missing_profile_is_an_error() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["--profile", "nope", "config", "path"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("profile 'nope' not found"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn config_path_honors_active_profile_selector() {
    let tmp = TempHome::new();
    let profile_dir = tmp.hermes_home().join("profiles").join("work");
    fs::create_dir_all(&profile_dir).unwrap();
    tmp.write("active_profile", "work\n");
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "path"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        stdout(&out),
        format!("{}\n", profile_dir.join("config.yaml").display())
    );
}

#[test]
fn config_path_rejects_profile_traversal() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    for bad in ["..", "a/b", "a\\b"] {
        let out = hbb()
            .env("HERMES_HOME", tmp.hermes_home())
            .args(["--profile", bad, "config", "path"])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "profile {bad:?}: stderr: {}",
            stderr(&out)
        );
        assert!(
            stderr(&out).contains("invalid profile name"),
            "stderr: {}",
            stderr(&out)
        );
    }
}

#[test]
fn config_path_without_any_home_is_an_error() {
    let out = hbb().args(["config", "path"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("HERMES_HOME"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn doctor_reports_checks_and_exits_zero_when_healthy() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    tmp.write("state.db", "");
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .arg("doctor")
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Config:      ok"), "{text}");
    assert!(text.contains("State DB:    ok"), "{text}");
    assert!(text.contains("hbb version: 0.1.0"), "{text}");
}

#[test]
fn doctor_fails_when_config_is_missing() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .arg("doctor")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Config:      missing"),
        "stdout: {}",
        stdout(&out)
    );
    assert!(
        stderr(&out).contains("config.yaml not found"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn doctor_is_read_only() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    tmp.write("state.db", "fake-db-bytes");
    tmp.write("auth.json", "{\"token\": \"must-not-be-read\"}");
    let home = tmp.hermes_home();
    let before = snapshot(&home);
    let out = hbb()
        .env("HERMES_HOME", &home)
        .arg("doctor")
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        snapshot(&home),
        before,
        "doctor modified the home directory"
    );
    assert!(
        !stdout(&out).contains("must-not-be-read"),
        "doctor leaked auth contents: {}",
        stdout(&out)
    );
}

#[test]
fn config_show_masked_hides_secrets_and_keeps_structure() {
    let tmp = TempHome::new();
    tmp.write(
        "config.yaml",
        "model:\n  default: m\n  provider: p\n  api_key: sk-do-not-print\n  aliases:\n    mistral:\n      key_env: MISTRAL_API_KEY\nagent:\n  max_turns: 150\n",
    );
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "show", "--masked"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(!text.contains("sk-do-not-print"), "secret leaked: {text}");
    assert!(text.contains("api_key: \"****\""), "{text}");
    assert!(text.contains("default: m"), "{text}");
    assert!(text.contains("key_env: MISTRAL_API_KEY"), "{text}");
    assert!(text.contains("max_turns: 150"), "{text}");
}

#[test]
fn config_show_without_flags_is_masked_too() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  api_key: sk-do-not-print\n");
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "show"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(!stdout(&out).contains("sk-do-not-print"));
    assert!(stdout(&out).contains("****"));
}

#[test]
fn config_show_json_uses_the_same_mask() {
    let tmp = TempHome::new();
    tmp.write(
        "config.yaml",
        "model:\n  default: m\n  api_key: sk-do-not-print\nagent:\n  max_turns: 42\n",
    );
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "show", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(!text.contains("sk-do-not-print"), "secret leaked: {text}");
    assert!(text.contains("\"api_key\": \"****\""), "{text}");
    assert!(text.contains("\"default\": \"m\""), "{text}");
    assert!(text.contains("\"max_turns\": 42"), "{text}");
}

#[test]
fn config_show_json_and_masked_combine() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  api_key: sk-do-not-print\n");
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "show", "--masked", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(!stdout(&out).contains("sk-do-not-print"));
    assert!(stdout(&out).contains("\"api_key\": \"****\""));
}

#[test]
fn config_show_missing_file_is_an_empty_config() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "show"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
}

#[test]
fn config_show_missing_profile_is_an_error() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["--profile", "nope", "config", "show"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
}

#[test]
fn config_show_malformed_yaml_fails_without_leaking_content() {
    let tmp = TempHome::new();
    tmp.write(
        "config.yaml",
        "model:\n  api_key: sk-do-not-print\n  bad: [unclosed\n",
    );
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["config", "show"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("cannot load config"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        !stderr(&out).contains("sk-do-not-print"),
        "secret leaked: {}",
        stderr(&out)
    );
    assert!(
        !stdout(&out).contains("sk-do-not-print"),
        "secret leaked: {}",
        stdout(&out)
    );
}

#[test]
fn config_show_reads_the_selected_profile() {
    let tmp = TempHome::new();
    tmp.write(
        "profiles/dev/config.yaml",
        "model:\n  default: dev-model\n  api_key: sk-dev-secret\n",
    );
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["--profile", "dev", "config", "show"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("default: dev-model"), "{text}");
    assert!(!text.contains("sk-dev-secret"), "secret leaked: {text}");
}

/// Build a real `state.db` in `home` with the given sessions, using the
/// real `SessionDB` API (no hand-built schema). Each entry is
/// `(id, model, message_count)`; messages are appended as user turns.
fn write_state_db(home: &Path, sessions: &[(&str, &str, usize)]) {
    use hermes_state::crud::{MessageInput, NewSession};
    use hermes_state::state::SessionDB;

    let db = SessionDB::open(Some(home.join("state.db")), false).unwrap();
    for (id, model, messages) in sessions {
        db.create_session(
            id,
            "cli",
            &NewSession {
                model: Some(model.to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        for _ in 0..*messages {
            db.append_message(
                id,
                &MessageInput {
                    role: "user".to_string(),
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        }
    }
    db.close();
}

#[test]
fn sessions_list_shows_real_sessions() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    write_state_db(
        &tmp.hermes_home(),
        &[("sess-aaa", "model-one", 2), ("sess-bbb", "model-two", 0)],
    );
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "list"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("sess-aaa"), "{text}");
    assert!(text.contains("sess-bbb"), "{text}");
    assert!(text.contains("model-one"), "{text}");
    assert!(text.contains("model-two"), "{text}");
    assert!(text.contains("ID"), "{text}");
    assert!(text.contains("MSGS"), "{text}");
    // sess-aaa has 2 messages; the count column shows it.
    let aaa = text.lines().find(|l| l.contains("sess-aaa")).unwrap();
    assert!(aaa.trim_end().ends_with('2'), "row: {aaa}");
}

#[test]
fn sessions_list_empty_when_no_sessions() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    write_state_db(&tmp.hermes_home(), &[]);
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "list"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("No sessions found."),
        "stdout: {}",
        stdout(&out)
    );
}

#[test]
fn sessions_list_without_state_db_is_an_error() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "list"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("no state.db found"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn sessions_list_is_read_only() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    write_state_db(&tmp.hermes_home(), &[("sess-aaa", "model-one", 1)]);
    let home = tmp.hermes_home();
    let before = snapshot(&home);
    let out = hbb()
        .env("HERMES_HOME", &home)
        .args(["sessions", "list"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert_eq!(
        snapshot(&home),
        before,
        "sessions list modified the home directory"
    );
}

#[test]
fn sessions_show_prints_stable_columns() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    write_state_db(&tmp.hermes_home(), &[("sess-aaa", "model-one", 2)]);
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "show", "sess-aaa"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("id: sess-aaa"), "{text}");
    assert!(text.contains("source: cli"), "{text}");
    assert!(text.contains("model: model-one"), "{text}");
    assert!(text.contains("messages: 2"), "{text}");
    assert!(text.contains("tool_calls: 0"), "{text}");
    assert!(text.contains("started: "), "{text}");
    assert!(text.contains("archived: false"), "{text}");
}

#[test]
fn sessions_show_resolves_a_unique_prefix() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    write_state_db(&tmp.hermes_home(), &[("sess-aaa", "model-one", 0)]);
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "show", "sess-a"])
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("id: sess-aaa"),
        "stdout: {}",
        stdout(&out)
    );
}

#[test]
fn sessions_show_unknown_id_is_an_error() {
    let tmp = TempHome::new();
    tmp.write("config.yaml", "model:\n  default: test\n");
    write_state_db(&tmp.hermes_home(), &[("sess-aaa", "model-one", 0)]);
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "show", "sess-nope"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("no session matches 'sess-nope'"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn sessions_show_without_state_db_is_an_error() {
    let tmp = TempHome::new();
    fs::create_dir_all(tmp.hermes_home()).unwrap();
    let out = hbb()
        .env("HERMES_HOME", tmp.hermes_home())
        .args(["sessions", "show", "sess-aaa"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("no state.db found"),
        "stderr: {}",
        stderr(&out)
    );
}

#[test]
fn no_arguments_prints_help_and_exits() {
    // R1 task 11: no arguments prints the help text and exits promptly
    // instead of starting a REPL. The harness runs with stdin closed,
    // so this is also the non-TTY case (task 12).
    let out = hbb().output().unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("Usage:"), "{text}");
    assert!(text.contains("doctor"), "{text}");
    assert!(text.contains("config"), "{text}");
    assert!(text.contains("sessions"), "{text}");
    assert!(text.contains("--profile"), "{text}");
}

#[test]
fn help_subcommand_lists_commands() {
    let out = hbb().arg("help").output().unwrap();
    assert!(out.status.success(), "stderr: {}", stderr(&out));
    assert!(stdout(&out).contains("doctor"), "stdout: {}", stdout(&out));
}

#[test]
fn chat_without_a_runtime_is_a_usage_error_not_a_repl() {
    // R1 task 12: `chat` does not exist yet (R2); asking for it must be
    // an immediate usage error, never a stuck REPL waiting on stdin.
    let out = hbb().arg("chat").output().unwrap();
    assert_eq!(out.status.code(), Some(2), "stderr: {}", stderr(&out));
}
