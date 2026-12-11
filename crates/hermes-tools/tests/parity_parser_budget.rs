//! Parity tests for `hermes_tools::parser_budget`
//! (`approval/detection/parser_budget.py` @ a6d60ed).
//!
//! No dedicated upstream test file exists; oracles are the module docstring,
//! the constant definitions, and the scanner contracts consumed by
//! `approval/detection/patterns.py`, `shell_tokens.py`, `quoted_newlines.py`,
//! `self_repo_guard.py`, and `sudo_stdin.py`.

use std::sync::Mutex;

use hermes_tools::parser_budget::{
    _scan_shell, active, charge, memo, parser_budget, record_scan, recorded_scan,
    scan_backtick_end, scan_dollar_paren_end, substitution_depth, MemoKind, ParserBudgetExceeded,
    ScanKind, ScanStep, MAX_SCAN_UNITS, SCAN_UNITS_PER_CHAR,
};

// The recorded-scan map is process-global: serialize every test that touches
// it so a parallel eviction run cannot reap another test's key mid-assert.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn limit_for(command: &str) -> usize {
    MAX_SCAN_UNITS + SCAN_UNITS_PER_CHAR * command.chars().count()
}

// ── Constants ─────────────────────────────────────────────────────────────

#[test]
fn budget_constants_match_upstream() {
    assert_eq!(MAX_SCAN_UNITS, 4_000_000);
    assert_eq!(SCAN_UNITS_PER_CHAR, 16);
}

// ── parser_budget guard ───────────────────────────────────────────────────

#[test]
fn inactive_outside_guard_and_charge_is_noop() {
    assert!(!active());
    assert!(charge(1_000_000).is_ok());
    assert!(charge(usize::MAX).is_ok());
    assert!(!active());
}

#[test]
fn guard_activates_and_resets() {
    assert!(!active());
    let guard = parser_budget("echo hi");
    assert!(active());
    drop(guard);
    assert!(!active());
}

#[test]
fn nested_guard_shares_outer_budget() {
    let outer = parser_budget("ab");
    assert!(active());
    let limit = limit_for("ab");
    {
        let inner = parser_budget("cd");
        assert!(active());
        // Spend the whole budget through the inner guard.
        assert!(charge(limit).is_ok());
        drop(inner);
        // The inner drop must not reset the shared outer budget.
        assert!(active());
        assert_eq!(charge(1), Err(ParserBudgetExceeded));
    }
    drop(outer);
    assert!(!active());
    // No budget, no charge.
    assert!(charge(1).is_ok());
}

#[test]
fn budget_trips_once_spent() {
    let _guard = parser_budget("ab");
    assert!(charge(limit_for("ab")).is_ok());
    let err = charge(1).unwrap_err();
    assert_eq!(err, ParserBudgetExceeded);
    assert_eq!(err.to_string(), "parser budget exceeded");
}

// ── record_scan / recorded_scan ───────────────────────────────────────────

#[test]
fn unknown_command_returns_none() {
    let _lock = serial();
    assert_eq!(recorded_scan("parser-budget-unknown-command"), None);
}

#[test]
fn record_and_recall_completion() {
    let _lock = serial();
    let key = "parser-budget-recall-command";
    record_scan(key, true);
    assert_eq!(recorded_scan(key), Some(true));
    record_scan(key, false);
    assert_eq!(recorded_scan(key), Some(false));
}

#[test]
fn recorded_scans_evict_oldest_first() {
    let _lock = serial();
    for n in 0..=256 {
        record_scan(&format!("parser-budget-evict-{n:03}"), true);
    }
    assert_eq!(recorded_scan("parser-budget-evict-000"), None);
    assert_eq!(recorded_scan("parser-budget-evict-001"), Some(true));
    assert_eq!(recorded_scan("parser-budget-evict-256"), Some(true));
}

// ── substitution_depth ────────────────────────────────────────────────────

#[test]
fn substitution_depth_plain_command_is_zero() {
    assert_eq!(substitution_depth("echo hi"), 0);
    assert_eq!(substitution_depth("(echo hi)"), 0);
}

#[test]
fn substitution_depth_counts_nesting() {
    assert_eq!(substitution_depth("echo $(echo hi)"), 1);
    assert_eq!(substitution_depth("$(echo $(echo hi))"), 2);
    assert_eq!(substitution_depth("echo $((1 + 2))"), 1);
}

#[test]
fn substitution_depth_double_quoted_substitution_counts() {
    // The shell expands `"$(...)"`, so it counts (single quotes differ below).
    assert_eq!(substitution_depth("echo \"$(foo)\""), 1);
}

#[test]
fn substitution_depth_single_quoted_region_counts_as_own_script() {
    // Literal at its level, but measured as its own script on top.
    assert_eq!(substitution_depth("echo '$(foo)'"), 1);
}

#[test]
fn substitution_depth_escapes_and_comments_are_data() {
    assert_eq!(substitution_depth("echo \\$\\(foo\\)"), 0);
    assert_eq!(substitution_depth("echo hi # $(foo)"), 0);
}

#[test]
fn substitution_depth_heredoc_bodies() {
    assert_eq!(substitution_depth("cat <<'E'\n$(foo)\nE"), 0);
    assert_eq!(substitution_depth("cat <<E\n$(foo)\nE"), 1);
    assert_eq!(substitution_depth("cat <<< $(foo)"), 1);
}

// ── _scan_shell ───────────────────────────────────────────────────────────

fn collect(
    text: &str,
    subst: &str,
    brace: bool,
    stop_unterminated: bool,
    naive_backtick: bool,
    comments: bool,
) -> Vec<ScanStep> {
    _scan_shell(text, 0, None, subst, brace, stop_unterminated, naive_backtick, comments)
        .collect::<Result<Vec<_>, _>>()
        .expect("scan within budget")
}

fn plain(text: &str) -> Vec<ScanStep> {
    collect(text, "", false, false, false, false)
}

#[test]
fn scan_shell_quote_walk() {
    assert_eq!(
        plain("a\"b\"c"),
        vec![
            ScanStep { kind: ScanKind::Char, i: 0, j: Some(1), quote: None },
            ScanStep { kind: ScanKind::Quote, i: 1, j: Some(2), quote: None },
            ScanStep { kind: ScanKind::Char, i: 2, j: Some(3), quote: Some('"') },
            ScanStep { kind: ScanKind::Quote, i: 3, j: Some(4), quote: Some('"') },
            ScanStep { kind: ScanKind::Char, i: 4, j: Some(5), quote: None },
        ]
    );
}

#[test]
fn scan_shell_escape_span() {
    assert_eq!(
        plain("a\\bc"),
        vec![
            ScanStep { kind: ScanKind::Char, i: 0, j: Some(1), quote: None },
            ScanStep { kind: ScanKind::Esc, i: 1, j: Some(3), quote: None },
            ScanStep { kind: ScanKind::Char, i: 3, j: Some(4), quote: None },
        ]
    );
}

#[test]
fn scan_shell_backslash_literal_inside_single_quotes() {
    assert_eq!(
        plain("'a\\b'"),
        vec![
            ScanStep { kind: ScanKind::Quote, i: 0, j: Some(1), quote: None },
            ScanStep { kind: ScanKind::Char, i: 1, j: Some(2), quote: Some('\'') },
            ScanStep { kind: ScanKind::Char, i: 2, j: Some(3), quote: Some('\'') },
            ScanStep { kind: ScanKind::Char, i: 3, j: Some(4), quote: Some('\'') },
            ScanStep { kind: ScanKind::Quote, i: 4, j: Some(5), quote: Some('\'') },
        ]
    );
}

#[test]
fn scan_shell_dollar_paren_span() {
    let steps = collect("echo $(foo)", "u", false, false, false, false);
    assert_eq!(steps.len(), 6);
    assert_eq!(
        steps[5],
        ScanStep { kind: ScanKind::Subst, i: 5, j: Some(11), quote: None }
    );
    // Without the `u` flag there is no substitution.
    assert!(plain("echo $(foo)").iter().all(|s| s.kind != ScanKind::Subst));
}

#[test]
fn scan_shell_quoted_subst_needs_q_flag() {
    assert!(
        collect("\"$(foo)\"", "u", false, false, false, false)
            .iter()
            .all(|s| s.kind != ScanKind::Subst)
    );
    let steps = collect("\"$(foo)\"", "uq", false, false, false, false);
    let subst = steps.iter().find(|s| s.kind == ScanKind::Subst).expect("subst step");
    assert_eq!((subst.i, subst.j, subst.quote), (1, Some(7), Some('"')));
}

#[test]
fn scan_shell_brace_needs_flag() {
    let no_brace = collect("${foo}", "u", false, false, false, false);
    assert!(no_brace.iter().all(|s| s.kind != ScanKind::Subst));
    let steps = collect("${foo}", "u", true, false, false, false);
    assert_eq!(
        steps.iter().find(|s| s.kind == ScanKind::Subst),
        Some(&ScanStep { kind: ScanKind::Subst, i: 0, j: Some(6), quote: None })
    );
}

#[test]
fn scan_shell_backtick_span() {
    let steps = collect("`echo hi`", "u", false, false, false, false);
    assert_eq!(
        steps.last(),
        Some(&ScanStep { kind: ScanKind::Subst, i: 0, j: Some(9), quote: None })
    );
}

#[test]
fn scan_shell_unterminated_falls_through_or_stops() {
    let plain_steps = collect("echo $(foo", "u", false, false, false, false);
    assert!(plain_steps.iter().all(|s| s.kind != ScanKind::Subst));
    let steps = collect("echo $(foo", "u", false, true, false, false);
    assert_eq!(
        steps.last(),
        Some(&ScanStep { kind: ScanKind::Subst, i: 5, j: None, quote: None })
    );
}

#[test]
fn scan_shell_naive_backtick_closes_at_next_backtick() {
    let text = "`a\\`b`";
    let steps = collect(text, "u", false, false, false, false);
    assert_eq!(steps.last().and_then(|s| s.j), Some(6));
    let naive = collect(text, "u", false, false, true, false);
    assert_eq!(naive.last().and_then(|s| s.j), Some(4));
}

#[test]
fn scan_shell_comment_spans() {
    let steps = collect("# \"unclosed", "", false, false, false, true);
    assert_eq!(steps.len(), 1);
    assert_eq!(
        steps[0],
        ScanStep { kind: ScanKind::Comment, i: 0, j: Some(11), quote: None }
    );
    // Without the flag the quote is lexed, not skipped.
    assert!(plain("# \"unclosed").iter().any(|s| s.kind == ScanKind::Quote));
}

#[test]
fn scan_shell_midline_comment() {
    let steps = collect("echo hi # bye", "", false, false, false, true);
    let last = steps.last().expect("comment step");
    assert_eq!((last.kind, last.i), (ScanKind::Comment, 8));
}

#[test]
fn scan_shell_trips_exhausted_budget() {
    let _guard = parser_budget("x");
    assert!(charge(limit_for("x")).is_ok());
    let mut scanner = _scan_shell("ab", 0, None, "", false, false, false, false);
    assert_eq!(scanner.next(), Some(Err(ParserBudgetExceeded)));
}

// ── substitution-end finders ──────────────────────────────────────────────

#[test]
fn dollar_paren_end_balanced_nested_unbalanced() {
    assert_eq!(scan_dollar_paren_end("$(foo)", 0), Ok(Some(6)));
    assert_eq!(scan_dollar_paren_end("$(a $(b) c)", 0), Ok(Some(11)));
    assert_eq!(scan_dollar_paren_end("$(foo", 0), Ok(None));
}

#[test]
fn backtick_end_balanced_unbalanced() {
    assert_eq!(scan_backtick_end("`foo`", 0), Ok(Some(5)));
    assert_eq!(scan_backtick_end("`foo", 0), Ok(None));
}

#[test]
fn memo_plain_call_outside_budget() {
    assert!(!active());
    let end = memo(MemoKind::DollarParenEnd, "$(foo)", 0, || Ok(Some(6)));
    assert_eq!(end, Ok(Some(6)));
}

#[test]
fn memo_repeat_costs_one_unit() {
    // `$(a)` is 4 chars: limit 4,000,064. A fresh end-scan walks `a` and `)`
    // (2 units) plus the memo unit itself: 3 units total.
    let command = "$(a)";
    let _guard = parser_budget(command);
    assert_eq!(scan_dollar_paren_end(command, 0), Ok(Some(4)));
    assert!(charge(limit_for(command) - 3 - 1).is_ok());
    // One unit left: a recompute (2 units) would trip, the memo hit (1) lands
    // exactly on zero.
    assert_eq!(scan_dollar_paren_end(command, 0), Ok(Some(4)));
    assert_eq!(charge(1), Err(ParserBudgetExceeded));
}
