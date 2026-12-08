//! Parity oracles for `bots/desktop/idle_watch.py` @ a6d60ed (reached via the
//! `tools/bot_desktop/idle_watch.py` shim).
//!
//! Mirrors `tests/bots/desktop/test_bot_desktop_idle.py`:
//! `test_the_launchers_idle_check_sleeps_until_the_screen_could_be_due` and
//! the `next_check_in` half of
//! `test_an_infinite_idle_window_is_off_and_never_overflows_the_next_check`.
//! The launcher-loop, process-group, and live-screen cases in
//! `test_bot_desktop_idle_self_stop.py` need a real Linux Xvnc/Xfce screen and
//! are deferred to CI/system tests. `main()` is a process driver (calls
//! `runtime.stop_if_idle`, prints the delay); only the scheduling half it
//! depends on is ported here.

use hermes_tools::idle_watch::{own_launcher, OFF_DELAY_S, next_check_in};

#[test]
fn wakes_when_the_window_runs_out_at_the_current_age() {
    assert_eq!(next_check_in(1800.0, Some(600.0)), 1200);
}

#[test]
fn never_a_tight_loop_near_the_edge() {
    assert_eq!(next_check_in(1800.0, Some(1795.0)), 30);
}

#[test]
fn human_holding_past_the_window_rechecks_a_window_later() {
    assert_eq!(next_check_in(1800.0, Some(7200.0)), 1800);
}

#[test]
fn window_shorter_than_the_floor_checked_at_its_own_length() {
    assert_eq!(next_check_in(1.2, None), 2);
}

#[test]
fn auto_stop_off_re_reads_the_setting_a_default_window_later() {
    assert_eq!(next_check_in(0.0, None), OFF_DELAY_S);
    assert_eq!(OFF_DELAY_S, 1800);
    assert_eq!(next_check_in(-5.0, Some(100.0)), OFF_DELAY_S);
}

#[test]
fn infinite_window_is_off_instead_of_overflowing() {
    // Upstream normalizes inf to 0.0 in runtime.idle_stop_seconds() before
    // this is called; the port is fail-safe if one arrives anyway (upstream
    // math.ceil(inf) would raise OverflowError).
    assert_eq!(next_check_in(f64::INFINITY, Some(0.0)), OFF_DELAY_S);
    assert_eq!(next_check_in(f64::NAN, Some(0.0)), OFF_DELAY_S);
}

#[test]
fn own_launcher_rejects_a_missing_or_non_numeric_pid() {
    let none = |_: i64| Some(1.0);
    let empty: Vec<String> = vec![];
    assert_eq!(own_launcher(&empty, none), None);
    assert_eq!(own_launcher(&["x".to_string()], none), None);
    assert_eq!(own_launcher(&["12a".to_string()], none), None);
    assert_eq!(own_launcher(&["".to_string()], none), None);
}

#[test]
fn own_launcher_returns_pid_and_create_time() {
    let argv = vec!["4242".to_string()];
    assert_eq!(own_launcher(&argv, |_| Some(111.5)), Some((4242, 111.5)));
}

#[test]
fn own_launcher_gone_gets_an_identity_nothing_matches() {
    let argv = vec!["4242".to_string()];
    assert_eq!(own_launcher(&argv, |_| None), Some((4242, -1.0)));
}
