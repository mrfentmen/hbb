//! Parity for `plugins/platforms/telegram/telegram_clarify_multi.py` @ `a6d60ed`.
//!
//! Exact strings, callback data and resolution payloads from
//! `tests/gateway/test_telegram_clarify_multiselect.py`.
//! Checks deferred — agent execution disabled (RULES §0.1).

use std::collections::BTreeSet;

use hermes_platforms::telegram_clarify_multi::{
    escape_html, finish_toggle, handle_multi_token, json_array, multi_keyboard,
    multi_prompt_extras, parse_multi_token, pending_multi_entry, resolve_clarify_result,
    send_resolution, toggle_markup, ClarifyEntry, InlineKeyboardMarkup, KeyboardButton,
    MultiAction, MultiToken, ResolveAction, ToggleEdit, ToggleErrorKind, TOAST_INVALID_CHOICE,
    TOAST_SELECT_ONE, TOAST_TOGGLE_FAILED,
};

fn btn(text: &str, callback_data: &str) -> KeyboardButton {
    KeyboardButton {
        text: text.to_string(),
        callback_data: callback_data.to_string(),
    }
}

fn entry(choices: &[&str], multi: bool) -> ClarifyEntry {
    ClarifyEntry {
        choices: choices.iter().map(|c| c.to_string()).collect(),
        multi_select: multi,
    }
}

fn tapped(set: &[usize]) -> BTreeSet<usize> {
    set.iter().copied().collect()
}

#[test]
fn keyboard_has_one_toggle_per_choice_then_other_and_send() {
    let keyboard = multi_keyboard("cidM", 3, &tapped(&[0, 2]));
    assert_eq!(
        keyboard,
        InlineKeyboardMarkup {
            rows: vec![
                vec![btn("☑ 1", "cl:cidM:t0")],
                vec![btn("☐ 2", "cl:cidM:t1")],
                vec![btn("☑ 3", "cl:cidM:t2")],
                vec![btn("✏️ Other (type answer)", "cl:cidM:other")],
                vec![btn("✅ Send", "cl:cidM:go")],
            ],
        }
    );
    assert!(keyboard
        .rows
        .iter()
        .flatten()
        .all(|b| b.callback_data.len() <= 64));
}

#[test]
fn prompt_extras_only_for_a_multi_select_entry() {
    let multi = entry(&["red", "green"], true);
    let (hint, keyboard) = multi_prompt_extras("cidM", 2, Some(&multi)).unwrap();
    assert_eq!(hint, "\n\n<i>Select one or more, then tap Send.</i>");
    assert_eq!(
        keyboard.rows,
        vec![
            vec![btn("☐ 1", "cl:cidM:t0")],
            vec![btn("☐ 2", "cl:cidM:t1")],
            vec![btn("✏️ Other (type answer)", "cl:cidM:other")],
            vec![btn("✅ Send", "cl:cidM:go")],
        ]
    );
    assert!(multi_prompt_extras("cidS", 2, Some(&entry(&["red", "green"], false))).is_none());
    assert!(multi_prompt_extras("cidE", 0, Some(&entry(&[], true))).is_none());
    assert!(pending_multi_entry(None).is_none());
}

#[test]
fn only_toggle_and_send_tokens_are_owned() {
    assert_eq!(parse_multi_token("t0"), Some(MultiToken::Toggle(0)));
    assert_eq!(parse_multi_token("t01"), Some(MultiToken::Toggle(1)));
    assert_eq!(parse_multi_token("go"), Some(MultiToken::Send));
    for token in ["other", "1", "t", "tx", "t-1", ""] {
        assert_eq!(parse_multi_token(token), None, "{token}");
    }
}

#[test]
fn toggle_then_send_resolves_each_pick_as_its_own_answer() {
    let e = entry(&["red", "green", "blue"], true);
    let mut selected = BTreeSet::new();
    assert_eq!(
        handle_multi_token("cl:cidM:t0", Some(&e), &mut selected),
        MultiAction::Toggle {
            markup: multi_keyboard("cidM", 3, &tapped(&[0])),
            toast: "Selected: 1".to_string(),
        }
    );
    assert_eq!(
        handle_multi_token("cl:cidM:t2", Some(&e), &mut selected),
        MultiAction::Toggle {
            markup: multi_keyboard("cidM", 3, &tapped(&[0, 2])),
            toast: "Selected: 2".to_string(),
        }
    );
    assert_eq!(selected, tapped(&[0, 2]));
    assert_eq!(
        handle_multi_token("cl:cidM:go", Some(&e), &mut selected),
        MultiAction::Resolve {
            resolved_text: "[\"red\", \"blue\"]".to_string(),
            shown: "red, blue".to_string(),
        }
    );
}

#[test]
fn send_keeps_the_recommended_label_for_the_tool_to_strip() {
    let e = entry(&["red (Recommended)", "  green  "], true);
    assert_eq!(
        send_resolution("cidR", &e, &tapped(&[0, 1])),
        MultiAction::Resolve {
            resolved_text: "[\"red (Recommended)\", \"green\"]".to_string(),
            shown: "red (Recommended), green".to_string(),
        }
    );
    assert_eq!(
        json_array(&["a\"b".to_string(), "c\\d".to_string()]),
        "[\"a\\\"b\", \"c\\\\d\"]"
    );
}

#[test]
fn invalid_and_foreign_callbacks_leave_the_prompt_armed() {
    let e = entry(&["red", "green"], true);
    let mut selected = BTreeSet::new();
    assert_eq!(
        handle_multi_token("cl:cid:t9", Some(&e), &mut selected),
        MultiAction::Toast(TOAST_INVALID_CHOICE.to_string())
    );
    assert_eq!(selected, BTreeSet::new());
    assert_eq!(
        handle_multi_token("cl:cid:other", Some(&e), &mut selected),
        MultiAction::None
    );

    let mut stale = tapped(&[0, 1]);
    assert_eq!(
        handle_multi_token("cl:cid:t0", None, &mut stale),
        MultiAction::Expire
    );
    assert!(stale.is_empty());
}

#[test]
fn send_without_a_selection_keeps_the_prompt_armed() {
    let e = entry(&["red", "green"], true);
    let mut selected = BTreeSet::new();
    assert_eq!(
        handle_multi_token("cl:cidE:go", Some(&e), &mut selected),
        MultiAction::Toast(TOAST_SELECT_ONE.to_string())
    );
    handle_multi_token("cl:cidE:t1", Some(&e), &mut selected);
    handle_multi_token("cl:cidE:t1", Some(&e), &mut selected);
    assert!(selected.is_empty());
    assert_eq!(
        handle_multi_token("cl:cidE:go", Some(&e), &mut selected),
        MultiAction::Toast(TOAST_SELECT_ONE.to_string())
    );
}

#[test]
fn a_pick_telegram_refused_to_show_is_not_submitted() {
    let e = entry(&["red", "green", "blue"], true);
    let mut selected = tapped(&[0]);
    let shown = toggle_markup("cidF", &e, &selected, 2).unwrap();
    assert_eq!(shown.rows[2], vec![btn("☑ 3", "cl:cidF:t2")]);
    assert_eq!(selected, tapped(&[0])); // not mutated until the edit may be visible

    for kind in [
        ToggleErrorKind::Refused,
        ToggleErrorKind::Flood,
        ToggleErrorKind::Unsent,
        ToggleErrorKind::Local,
    ] {
        assert_eq!(
            finish_toggle("cidF", &e, &mut selected, 2, ToggleEdit::Failed(kind), true),
            MultiAction::Toast(TOAST_TOGGLE_FAILED.to_string())
        );
        assert_eq!(selected, tapped(&[0]));
    }
    assert_eq!(
        handle_multi_token("cl:cidF:go", Some(&e), &mut selected),
        MultiAction::Resolve {
            resolved_text: "[\"red\"]".to_string(),
            shown: "red".to_string(),
        }
    );
}

#[test]
fn lost_and_not_modified_edits_adopt_the_ticks_the_card_shows() {
    let e = entry(&["red", "green"], true);
    for edit in [
        ToggleEdit::Applied,
        ToggleEdit::NotModified,
        ToggleEdit::Failed(ToggleErrorKind::Lost),
        ToggleEdit::Failed(ToggleErrorKind::ServerError),
    ] {
        let mut selected = BTreeSet::new();
        assert_eq!(
            finish_toggle("cidLost", &e, &mut selected, 0, edit, true),
            MultiAction::Toggle {
                markup: multi_keyboard("cidLost", 2, &tapped(&[0])),
                toast: "Selected: 1".to_string(),
            }
        );
        assert_eq!(selected, tapped(&[0]));
    }
}

#[test]
fn reset_during_the_edit_retires_the_card() {
    let e = entry(&["red", "green"], true);
    let mut selected = tapped(&[0]);
    assert_eq!(
        finish_toggle("cidRace", &e, &mut selected, 1, ToggleEdit::Applied, false),
        MultiAction::Expire
    );
    assert!(selected.is_empty());
}

#[test]
fn resolution_renders_the_callback_toast_and_html_body() {
    assert_eq!(
        resolve_clarify_result(false, "Pick", "Tester", "red"),
        ResolveAction::Expire
    );
    let shown = "abcdefghij".repeat(7);
    assert_eq!(
        resolve_clarify_result(true, "Pick <b>", "A & B", &shown),
        ResolveAction::Done {
            toast: format!("✓ {}", &shown[..60]),
            body: format!("❓ Pick &lt;b&gt;\n\n<b>A &amp; B:</b> {shown}"),
        }
    );
    assert_eq!(escape_html("\"'&<>"), "&quot;&#x27;&amp;&lt;&gt;");
}
