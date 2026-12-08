//! Parity tests for `hermes_cli/secret_prompt.py` and
//! `hermes_cli/cli_output.py` @ a6d60ed. Upstream has dedicated tests for
//! `line_input` (prompt_toolkit-only; its cursor behavior is not portable)
//! and none for the rest, so cases derive from the upstream code as oracle
//! over the injected read/write seams.

use std::cell::RefCell;
use std::rc::Rc;

use hermes_cli::cli_output::{
    prompt_from, prompt_yes_no_localized, prompt_yes_no_with, truncated_line,
};
use hermes_cli::secret_prompt::{collect_masked_input, posix_key_reader, MaskedInputError};

/// Scripted character source: pops from a queue, returning None (EOF-style
/// read failure) when exhausted.
fn scripted(chars: &[Option<char>]) -> impl FnMut() -> Option<char> + '_ {
    let queue: RefCell<VecDeque<Option<char>>> = RefCell::new(chars.iter().copied().collect());
    move || queue.borrow_mut().pop_front().flatten()
}

use std::collections::VecDeque;

#[test]
fn typed_characters_collect_with_mask_feedback() {
    let chars = vec![
        Some('s'),
        Some('e'),
        Some('c'),
        Some('r'),
        Some('e'),
        Some('t'),
        Some('\n'),
    ];
    let output: Rc<RefCell<String>> = Rc::default();
    let out_cb = Rc::clone(&output);
    let mut write = move |text: &str| out_cb.borrow_mut().push_str(text);

    let value = collect_masked_input(&mut scripted(&chars), &mut write, "pass: ", "*").unwrap();
    assert_eq!(value, "secret");
    let out = output.borrow().clone();
    assert_eq!(out, "pass: ******\r\n");
}

#[test]
fn enter_commits_and_writes_crlf() {
    let chars = vec![Some('\n')];
    let output: Rc<RefCell<String>> = Rc::default();
    let out_cb = Rc::clone(&output);
    let mut write = move |text: &str| out_cb.borrow_mut().push_str(text);
    let value = collect_masked_input(&mut scripted(&chars), &mut write, "p: ", "*").unwrap();
    assert_eq!(value, "");
    assert!(output.borrow().ends_with("\r\n"));
}

#[test]
fn backspace_erases_only_when_buffer_nonempty() {
    // 'a', backspace, backspace (second is a no-op), 'b', enter.
    let chars = vec![
        Some('a'),
        Some('\u{7f}'),
        Some('\u{8}'),
        Some('b'),
        Some('\r'),
    ];
    let output: Rc<RefCell<String>> = Rc::default();
    let out_cb = Rc::clone(&output);
    let mut write = move |text: &str| out_cb.borrow_mut().push_str(text);
    let value = collect_masked_input(&mut scripted(&chars), &mut write, "p: ", "*").unwrap();
    assert_eq!(value, "b");
    // One erase sequence for the one real erase.
    assert_eq!(output.borrow().matches("\u{8} \u{8}").count(), 1);
}

#[test]
fn ctrl_c_raises_interrupt_and_ctrl_d_z_raise_eof() {
    for (ch, expected) in [
        ('\u{3}', MaskedInputError::Interrupted),
        ('\u{4}', MaskedInputError::Eof),
        ('\u{1a}', MaskedInputError::Eof),
    ] {
        let chars = vec![Some(ch)];
        let mut write = |_text: &str| {};
        let result =
            collect_masked_input(&mut scripted(&chars), &mut write, "p: ", "*").unwrap_err();
        assert_eq!(result, expected);
    }
}

#[test]
fn reader_exhaustion_is_eof() {
    let chars: Vec<Option<char>> = vec![Some('a'), None];
    let mut write = |_text: &str| {};
    let result = collect_masked_input(&mut scripted(&chars), &mut write, "p: ", "*").unwrap_err();
    assert_eq!(result, MaskedInputError::Eof);
}

#[test]
fn escape_is_ignored_so_navigation_sequences_stay_out() {
    // ESC, 'a', enter: only the 'a' lands.
    let chars = vec![Some('\u{1b}'), Some('a'), Some('\n')];
    let mut write = |_text: &str| {};
    let value = collect_masked_input(&mut scripted(&chars), &mut write, "p: ", "*").unwrap();
    assert_eq!(value, "a");
}

#[test]
fn empty_mask_collects_without_feedback() {
    let chars = vec![Some('x'), Some('\n')];
    let output: Rc<RefCell<String>> = Rc::default();
    let out_cb = Rc::clone(&output);
    let mut write = move |text: &str| out_cb.borrow_mut().push_str(text);
    let value = collect_masked_input(&mut scripted(&chars), &mut write, "p: ", "").unwrap();
    assert_eq!(value, "x");
    // `if mask:` — no mask characters written.
    assert_eq!(output.borrow().clone(), "p: \r\n");
}

// ── cli_output ───────────────────────────────────────────────────────────

#[test]
fn prompt_strips_and_takes_default_on_empty_input() {
    let inputs = vec![Some("  padded  \n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert_eq!(prompt_from("q", None, false, &mut read_line), "padded");

    let inputs = vec![Some("\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert_eq!(
        prompt_from("q", Some("fallback"), false, &mut read_line),
        "fallback"
    );
}

#[test]
fn prompt_eof_returns_empty_string() {
    let mut read_line = || None;
    assert_eq!(prompt_from("q", Some("d"), false, &mut read_line), "");
    // Upstream returns "" (not the default) on EOF/Interrupt — verified
    // against `return value if value else (default or "")` reached only on
    // real input; the except arm is a bare `return ""`.
    let inputs = vec![Some("x\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert_eq!(prompt_from("q", Some("d"), false, &mut read_line), "x");
}

#[test]
fn prompt_yes_no_hint_and_default_semantics() {
    // Default true: hint Y/n; empty answer takes the default.
    let inputs = vec![Some("\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(prompt_yes_no_with("ok?", true, &mut read_line));

    // Default false with empty answer.
    let inputs = vec![Some("\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(!prompt_yes_no_with("ok?", false, &mut read_line));

    // Any y-prefixed answer is true; anything else false.
    let inputs = vec![Some("YES\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(prompt_yes_no_with("ok?", false, &mut read_line));

    let inputs = vec![Some("nope\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(!prompt_yes_no_with("ok?", true, &mut read_line));
}

// ── print_truncated ──────────────────────────────────────────────────────
// PARITY: tests/hermes_cli/test_sessions_list_truncation.py (footer shape)
// and the `cli.shared.*` English catalog strings.

#[test]
fn truncated_line_reports_exact_hidden_count_with_hint() {
    assert_eq!(
        truncated_line(
            Some(3),
            "use --limit 40 to see more",
            &|count| format!("{count} more"),
            "more not shown",
        ),
        "  … 3 more (use --limit 40 to see more)"
    );
}

#[test]
fn truncated_line_without_count_reports_probe_only_and_no_hint() {
    assert_eq!(
        truncated_line(None, "", &|count| format!("{count} more"), "more not shown"),
        "  … more not shown"
    );
}

#[test]
fn truncated_line_uses_the_injected_catalog() {
    assert_eq!(
        truncated_line(
            Some(2),
            "",
            &|count| format!("nog {count}"),
            "meer nie gewys nie"
        ),
        "  … nog 2"
    );
}

// ── localized yes/no ──────────────────────────────────────────────────────

#[test]
fn localized_yes_no_accepts_localized_affirmative_initial() {
    let inputs = vec![Some("Ja\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(prompt_yes_no_localized(
        "weiter?",
        false,
        "J/n",
        "j/N",
        "j",
        &mut read_line
    ));

    // English "y" still works beside a non-Latin initial.
    let inputs = vec![Some("yes\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(prompt_yes_no_localized(
        "weiter?",
        false,
        "J/n",
        "j/N",
        "j",
        &mut read_line
    ));

    // An empty initial leaves only the English "y" accepted.
    let inputs = vec![Some("ja\n".to_string())];
    let mut queue = inputs.into_iter();
    let mut read_line = move || queue.next().flatten();
    assert!(!prompt_yes_no_localized(
        "ok?",
        true,
        "Y/n",
        "y/N",
        "",
        &mut read_line
    ));
}

// ── line_input ─────────────────────────────────────────────────────────────
// PARITY @ 5d59366: TTY-gated fancy reader with triple fallback (non-TTY,
// missing prompt_toolkit, runtime failure → plain reader; KI/EOF re-raise).

use hermes_cli::cli_output::{line_input_from, LineInputFailure};

#[test]
fn line_input_non_tty_uses_plain_reader() {
    let out = line_input_from(
        "name: ",
        false,
        &mut || Err(LineInputFailure::Unavailable),
        &mut || Some("plain".to_string()),
    );
    assert_eq!(out, Some("plain".to_string()));
}

#[test]
fn line_input_fancy_success_wins_on_tty() {
    let out = line_input_from(
        "name: ",
        true,
        &mut || Ok(Some("fancy".to_string())),
        &mut || Some("plain".to_string()),
    );
    assert_eq!(out, Some("fancy".to_string()));
}

#[test]
fn line_input_fancy_runtime_failure_falls_back() {
    let out = line_input_from(
        "name: ",
        true,
        &mut || Err(LineInputFailure::Runtime("EINVAL".to_string())),
        &mut || Some("fallback".to_string()),
    );
    assert_eq!(out, Some("fallback".to_string()));
}

#[test]
fn line_input_interrupt_and_eof_propagate() {
    for failure in [LineInputFailure::Interrupted, LineInputFailure::Eof] {
        let out = line_input_from("name: ", true, &mut || Err(failure.clone()), &mut || {
            Some("must-not-use".to_string())
        });
        assert_eq!(out, None);
    }
}

// ── POSIX key folding ──────────────────────────────────────────────────────
// PARITY: tests/hermes_cli/test_secret_prompt.py @ a6d60ed.

fn collect_keys(keys: &str) -> Result<String, MaskedInputError> {
    let mut chars = keys.chars();
    let mut read_key = posix_key_reader(move || chars.next());
    let mut write = |_text: &str| {};
    collect_masked_input(&mut read_key, &mut write, "API key: ", "*")
}

#[test]
fn posix_key_reader_keeps_navigation_and_function_keys_out() {
    // Up, Home, Delete, Linux-console F1, then a lone Escape.
    let keys = "ab\u{1b}[Acd\u{1b}OHef\u{1b}[3~g\u{1b}[[A\u{1b}h\r";
    assert_eq!(collect_keys(keys), Ok("abcdefgh".to_string()));
}

#[test]
fn truncated_key_sequence_never_swallows_control_keys() {
    for keys in ["ab\u{1b}[\u{3}", "ab\u{1b}[1;\u{3}", "ab\u{1b}O\u{3}"] {
        assert_eq!(
            collect_keys(keys).unwrap_err(),
            MaskedInputError::Interrupted,
            "{keys:?}"
        );
    }
    assert_eq!(
        collect_keys("ab\u{1b}[").unwrap_err(),
        MaskedInputError::Eof
    );
    assert_eq!(collect_keys("ab\u{1b}[1\r"), Ok("ab".to_string()));
    assert_eq!(collect_keys("ab\u{1b}[\rzz"), Ok("ab".to_string()));
}
