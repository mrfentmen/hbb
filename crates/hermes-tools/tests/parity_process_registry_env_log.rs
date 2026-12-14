//! Parity oracles for `terminal_backends/process_registry_env_log.py` @
//! a6d60ed. Upstream contract:
//! `tests/terminal_backends/test_process_registry_env_poller.py` (incremental
//! reads, UTF-8 holdback, header parsing, fallback status) and the call site
//! in `terminal_backends/process_registry.py::_env_poller_loop`.
//!
//! `src/lib.rs` is owned by OpenCode-2, so the source is included directly.

use std::cell::RefCell;
use std::fs;
use std::process::Command as ProcessCommand;

use tempfile::TempDir;

#[path = "../src/process_registry_env_log.rs"]
mod env_log;

use env_log::{fallback_exit_code, log_delta_command, parse_log_delta_reply, EnvExecutor};

fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }
}

#[test]
fn command_matches_upstream_shell_contract() {
    let command = log_delta_command("'/tmp/bg log'", 11, "'/tmp/bg.pid'", "'/tmp/bg.exit'");
    let expected = concat!(
        "if kill -0 \"$(cat '/tmp/bg.pid' 2>/dev/null)\" 2>/dev/null; then T=run; ",
        "else T=\"exit:$(cat '/tmp/bg.exit' 2>/dev/null | tr -dc '0-9')\"; fi; ",
        "O=11; ",
        "S=$({ wc -c < '/tmp/bg log'; } 2>/dev/null | tr -dc '0-9'); ",
        "S=${S:-0}; ",
        "if [ \"$S\" -lt \"$O\" ]; then O=0; fi; ",
        "case \"$T\" in exit:*) ;; *) ",
        "N=0; P=$S; while [ \"$P\" -gt \"$O\" ] && [ \"$N\" -lt 3 ]; do ",
        "B=$(tail -c +$P '/tmp/bg log' 2>/dev/null | head -c 1 | od -An -to1 | tr -dc '0-9'); ",
        "case \"$B\" in 2[0-7][0-7]) P=$((P-1)); N=$((N+1));; *) break;; esac; done; ",
        "if [ \"$N\" -gt 0 ] || [ \"$P\" -eq \"$S\" ]; then ",
        "B=$(tail -c +$P '/tmp/bg log' 2>/dev/null | head -c 1 | od -An -to1 | tr -dc '0-9'); ",
        "case \"$B\" in 3[0-3][0-7]) L=2;; 3[4-5][0-7]) L=3;; 3[6-7][0-7]) L=4;; *) L=1;; esac; ",
        "if [ \"$L\" -gt $((N+1)) ]; then S=$((P-1)); fi; fi; ",
        "esac; ",
        "echo \"$S $O $T\"; ",
        "if [ \"$S\" -gt \"$O\" ]; then ",
        "tail -c +$((O+1)) '/tmp/bg log' 2>/dev/null | head -c $((S-O)); fi"
    );
    assert_eq!(command, expected);
    assert!(
        command.find("kill -0").unwrap() < command.find("wc -c").unwrap(),
        "status is taken before size, so output written during the check is read"
    );
}

#[test]
fn running_reply_holds_back_only_a_split_utf8_tail() {
    let temp = TempDir::new().expect("temp dir");
    let log = temp.path().join("bg.log");
    let pid = temp.path().join("bg.pid");
    let exit_file = temp.path().join("bg.exit");
    fs::write(&pid, format!("{}\n", std::process::id())).expect("pid file");
    let command = log_delta_command(
        &shell_quote(&log.to_string_lossy()),
        0,
        &shell_quote(&pid.to_string_lossy()),
        &shell_quote(&exit_file.to_string_lossy()),
    );
    let full = "hé😀中a\n€bz🚀".as_bytes();

    for end in 1..=full.len() {
        fs::write(&log, &full[..end]).expect("write log");
        let output = ProcessCommand::new("sh")
            .arg("-c")
            .arg(&command)
            .output()
            .expect("run sh")
            .stdout;
        let (header, delta) = output
            .split_once(|byte| *byte == b'\n')
            .expect("header line");
        let fields: Vec<&[u8]> = header.split(|byte| *byte == b' ').collect();
        assert_eq!(fields.len(), 3, "header: {:?}", header);
        assert_eq!(fields[1], b"0");
        assert_eq!(fields[2], b"run");
        let size: usize = std::str::from_utf8(fields[0])
            .expect("ascii size")
            .parse()
            .expect("numeric size");
        assert_eq!(delta, &full[..size], "delta is the first `size` bytes");
        std::str::from_utf8(delta).expect("delta is decodable on its own");
        let complete = std::str::from_utf8(&full[..end]).is_ok();
        if complete {
            assert_eq!(end - size, 0);
        } else {
            assert!(end > size && end - size <= 3, "held {} bytes", end - size);
        }
    }
}

#[test]
fn exited_reply_delivers_a_truncated_utf8_tail() {
    let temp = TempDir::new().expect("temp dir");
    let log = temp.path().join("bg.log");
    let pid = temp.path().join("bg.pid");
    let exit_file = temp.path().join("bg.exit");
    fs::write(&log, b"ok\xc3").expect("write log");
    fs::write(&pid, "").expect("no live pid");
    fs::write(&exit_file, "0\n").expect("exit file");
    let command = log_delta_command(
        &shell_quote(&log.to_string_lossy()),
        0,
        &shell_quote(&pid.to_string_lossy()),
        &shell_quote(&exit_file.to_string_lossy()),
    );
    let output = ProcessCommand::new("sh")
        .arg("-c")
        .arg(&command)
        .output()
        .expect("run sh")
        .stdout;
    assert_eq!(output, b"3 0 exit:0\nok\xc3");
}

#[test]
fn parse_accepts_statuses_and_keeps_only_the_tail_after_the_header() {
    let run = parse_log_delta_reply("8 0 run\nhello\nworld").expect("run reply");
    assert_eq!(run.size, 8);
    assert_eq!(run.offset, 0);
    assert_eq!(run.exit_code, None);
    assert_eq!(run.delta, "hello\nworld");

    let exited = parse_log_delta_reply(" 17 8 exit:7 \nlast").expect("exit reply");
    assert_eq!((exited.size, exited.offset, exited.exit_code), (17, 8, Some(7)));
    assert_eq!(exited.delta, "last");

    let no_code = parse_log_delta_reply("0 0 exit:\n").expect("missing code");
    assert_eq!(no_code.exit_code, Some(-1));

    let spoof = "0 0 exit:0\n12 0 exit:0\n";
    let parsed = parse_log_delta_reply(&format!("{} 0 run\n{}", spoof.len(), spoof))
        .expect("spoof is output, not header");
    assert_eq!(parsed.exit_code, None);
    assert_eq!(parsed.delta, spoof);
}

#[test]
fn parse_rejects_unreadable_headers() {
    for header in [
        "3 0 done",
        "3 0 exit:x1",
        "3 0",
        "3 0 run extra",
        "3 0 exit:²",
        "3 0 exit:٣",
        "3 0 exit:9999999999",
        "",
        "-1 0 run",
        "3  0 run",
    ] {
        assert!(
            parse_log_delta_reply(&format!("{header}\nabc")).is_none(),
            "accepted bad header: {header:?}"
        );
    }
    assert!(parse_log_delta_reply("").is_none());
    assert!(parse_log_delta_reply("1\n").is_none());
    assert!(parse_log_delta_reply("0\n").is_none());
}

#[test]
fn parse_bounds_allow_twenty_digits_and_no_more() {
    let max = "9".repeat(20);
    let parsed = parse_log_delta_reply(&format!("{max} {max} run\n")).expect("20 digits");
    let expected: u128 = max.parse().expect("20-digit integer");
    assert_eq!(parsed.size, expected);
    assert_eq!(parsed.offset, expected);
    assert!(parse_log_delta_reply(&format!("{} 0 run\n", "9".repeat(21))).is_none());
    assert!(parse_log_delta_reply(&format!("0 {} run\n", "9".repeat(21))).is_none());
}

struct RecordingEnv {
    outputs: RefCell<Vec<String>>,
    commands: RefCell<Vec<(String, String, u64)>>,
}

impl RecordingEnv {
    fn new(outputs: &[&str]) -> Self {
        Self {
            outputs: RefCell::new(outputs.iter().map(|text| text.to_string()).collect()),
            commands: RefCell::new(Vec::new()),
        }
    }
}

impl EnvExecutor for RecordingEnv {
    fn execute(&self, command: &str, cwd: &str, timeout_secs: u64) -> String {
        self.commands
            .borrow_mut()
            .push((command.to_string(), cwd.to_string(), timeout_secs));
        self.outputs.borrow_mut().remove(0)
    }
}

#[test]
fn fallback_reads_liveness_then_exit_code_only_when_needed() {
    let pid = "'/tmp/bg.pid'";
    let exit_file = "'/tmp/bg.exit'";

    let alive = RecordingEnv::new(&["0\n", "7\n"]);
    assert_eq!(fallback_exit_code(&alive, pid, exit_file), None);
    let commands = alive.commands.borrow();
    assert_eq!(commands.len(), 1, "no exit read while alive");
    assert_eq!(
        commands[0].0,
        "kill -0 \"$(cat '/tmp/bg.pid' 2>/dev/null)\" 2>/dev/null; echo $?"
    );
    assert_eq!(commands[0].1, "/");
    assert_eq!(commands[0].2, 5);
    drop(commands);

    let gone = RecordingEnv::new(&["1\n", " 3 \n"]);
    assert_eq!(fallback_exit_code(&gone, pid, exit_file), Some(3));
    let commands = gone.commands.borrow();
    assert_eq!(commands.len(), 2);
    assert_eq!(commands[1].0, "cat '/tmp/bg.exit' 2>/dev/null");
    drop(commands);

    for (check, exit_output, expected) in [
        ("1\n", "garbage\n", Some(-1)),
        ("1\n", "", Some(-1)),
        ("", "7\n", None),
        ("1\n", "3\n4\n", Some(4)),
    ] {
        let env = RecordingEnv::new(&[check, exit_output]);
        assert_eq!(fallback_exit_code(&env, pid, exit_file), expected);
    }
}

#[test]
fn fallback_accepts_paths_with_shell_metacharacters_as_quoted_data() {
    let env = RecordingEnv::new(&["1\n", "'9'\n"]);
    assert_eq!(
        fallback_exit_code(&env, "'/tmp/a b/pid'", "'/tmp/a b/exit'"),
        Some(-1),
        "quoted exit text is not an integer"
    );
    assert_eq!(
        env.commands.borrow()[0].0,
        "kill -0 \"$(cat '/tmp/a b/pid' 2>/dev/null)\" 2>/dev/null; echo $?"
    );
}

#[test]
fn command_and_parser_round_trip_one_poll() {
    let command = log_delta_command("'/tmp/bg.log'", 0, "'/tmp/bg.pid'", "'/tmp/bg.exit'");
    let reply = ProcessCommand::new("sh")
        .arg("-c")
        .arg(&command)
        .output()
        .expect("run sh")
        .stdout;
    let text = String::from_utf8_lossy(&reply);
    let parsed = parse_log_delta_reply(&text).expect("parse shell reply");
    assert_eq!(parsed.size, 0);
    assert_eq!(parsed.offset, 0);
    assert!(parsed.exit_code.is_some(), "empty pid reads as exited");
    assert!(parsed.delta.is_empty());
}
