//! Parity tests for `gateway/session_cron_commands.py` @ a6d60ed.
//!
//! Upstream evidence: `tests/hermes_cli/test_gateway_setting_commands.py`
//! (`test_cron_reads_keep_the_answer_deadline` and
//! `test_cron_writes_run_on_the_gateway_not_in_the_cli`) and
//! `tests/gateway/test_tui_session_reads.py` use `/cron`, `/cron list`,
//! `/cron LIST -a`, `/cron list --all`, `/cron list -a` as reads and
//! `/cron add ...`, `/cron pause ...` as writes. The owner's `exec` reply is
//! the joined lines with outer newlines stripped.

use std::sync::{Arc, Mutex};

use hermes_gateway::session_cron_commands::{cron_read, run_cron, CronRead};

#[test]
fn cron_read_forms_match_upstream() {
    assert_eq!(cron_read(&[]), Some(CronRead::Overview));
    assert_eq!(cron_read(&["list"]), Some(CronRead::List));
    assert_eq!(cron_read(&["LIST"]), Some(CronRead::List));
    assert_eq!(cron_read(&["list", "--all"]), Some(CronRead::ListAll));
    assert_eq!(cron_read(&["list", "-a"]), Some(CronRead::ListAll));
    // set(tokens[1:]) <= {'--all', '-a'}: order and duplicates do not matter.
    assert_eq!(cron_read(&["list", "-a", "--all"]), Some(CronRead::ListAll));
    assert_eq!(cron_read(&["list", "-a", "-a"]), Some(CronRead::ListAll));
    assert_eq!(cron_read(&["LIST", "-a"]), Some(CronRead::ListAll));

    assert_eq!(cron_read(&["--all"]), None);
    assert_eq!(cron_read(&["list", "--bogus"]), None);
    // Flags are case-sensitive upstream; only the subcommand is lowercased.
    assert_eq!(cron_read(&["list", "-A"]), None);
    assert_eq!(cron_read(&["LIST", "--ALL"]), None);
    assert_eq!(cron_read(&["add", "every 2h"]), None);
    assert_eq!(cron_read(&["pause", "probe"]), None);
    assert_eq!(cron_read(&["run", "probe"]), None);
}

#[test]
fn cron_read_strings_match_upstream_forms() {
    assert_eq!(CronRead::Overview.as_str(), "overview");
    assert_eq!(CronRead::List.as_str(), "list");
    assert_eq!(CronRead::ListAll.as_str(), "list-all");
}

#[test]
fn run_cron_binds_arg_and_returns_exec_reply() {
    let seen = Arc::new(Mutex::new(String::new()));
    let seen_builder = Arc::clone(&seen);
    let reply = run_cron("list --all".to_string(), move |arg: &str| {
        *seen_builder.lock().unwrap() = arg.to_string();
        vec![String::new(), format!("  /cron {arg}"), String::new()]
    });
    assert_eq!(*seen.lock().unwrap(), "list --all");
    assert_eq!(reply["type"].as_str(), Some("exec"));
    assert_eq!(reply["output"].as_str(), Some("  /cron list --all"));
}

#[test]
fn run_cron_offload_hop_runs_builder_off_the_caller_thread() {
    let caller = std::thread::current().id();
    let builder_thread = Arc::new(Mutex::new(None));
    let seen_builder = Arc::clone(&builder_thread);
    let reply = run_cron("list".to_string(), move |_arg: &str| {
        *seen_builder.lock().unwrap() = Some(std::thread::current().id());
        vec!["alpha".to_string(), String::new(), "beta".to_string()]
    });
    assert_ne!(*builder_thread.lock().unwrap(), Some(caller));
    assert_eq!(reply["output"].as_str(), Some("alpha\n\nbeta"));
}
