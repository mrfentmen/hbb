//! Parity oracles for `scripts/code_health/py_rules_log_content.py` @ a6d60ed.
//! Upstream tests: `tests/scripts/test_code_health_log_content_rule.py`
//! (HX017 flags gateway/adapter INFO+ log calls printing user content).

use hermes_tools::py_rules_log_content::{
    is_content_name, is_transport_base, prints_content, user_content_in_log, CHECKER_ID,
};

fn flagged(src: &str) -> bool {
    !user_content_in_log(src).is_empty()
}

fn hits(src: &str) -> Vec<usize> {
    user_content_in_log(src)
}

#[test]
fn checker_id_is_hx017() {
    assert_eq!(CHECKER_ID, "HX017");
}

#[test]
fn content_names_match() {
    assert!(is_content_name("text"));
    assert!(is_content_name("body"));
    assert!(is_content_name("content"));
    assert!(is_content_name("subject"));
    assert!(is_content_name("quote_text"));
    assert!(is_content_name("user_name"));
    assert!(is_content_name("username"));
    assert!(is_content_name("display_name"));
    assert!(is_content_name("from_number"));
    assert!(!is_content_name("error_text"));
    assert!(!is_content_name("stderr_text"));
    assert!(!is_content_name("user_id"));
    assert!(!is_content_name("chat_id"));
    assert!(!is_content_name("sender"));
}

#[test]
fn transport_bases_match() {
    assert!(is_transport_base("resp"));
    assert!(is_transport_base("exc"));
    assert!(is_transport_base("e"));
    assert!(!is_transport_base("event"));
    assert!(!is_transport_base("source"));
}

// ── Upstream flagged shapes ──────────────────────────────────────────────

#[test]
fn flags_sliced_content_arg() {
    assert!(flagged("logger.info('Response for %s: %s', chat_id, content[:200])"));
}

#[test]
fn flags_sender_addr_and_subject() {
    assert!(flagged(
        "logger.info('[Email] New message from %s: %s', sender_addr, subject)"
    ));
}

#[test]
fn flags_attribute_user_name_but_not_user_id() {
    assert!(flagged(
        "logger.warning('Unauthorized user: %s (%s)', source.user_id, source.user_name)"
    ));
    assert!(!flagged("logger.info('user=%s', source.user_id)"));
}

#[test]
fn flags_or_default_slice_and_string_method() {
    assert!(flagged(
        "logger.info('msg=%r', (event.text or '')[:80].replace('\\n', ' '))"
    ));
}

#[test]
fn flags_nested_attribute_display_name() {
    assert!(flagged("logger.info('by %s', interaction.user.display_name)"));
}

#[test]
fn flags_fstring_interpolation() {
    assert!(flagged("logger.info(f'reply text={text}')"));
}

#[test]
fn flags_json_dumps_ifexp_slice() {
    assert!(flagged(
        "logger.error('body=%s', json.dumps(body, ensure_ascii=False)[:500] if body else None)"
    ));
}

#[test]
fn flags_self_log_receiver_and_quote_text() {
    assert!(flagged("self._log.warning('quote=%s', quote_text)"));
}

#[test]
fn flags_logging_module_and_from_number() {
    assert!(flagged("logging.info('from %s', from_number)"));
}

#[test]
fn flags_percent_format_binop() {
    assert!(flagged("logger.info('x %s' % text)"));
}

#[test]
fn flags_transcript_slice() {
    assert!(flagged(
        "logger.info('Voice input from user %d: %s', user_id, transcript[:100])"
    ));
}

#[test]
fn flags_user_display() {
    assert!(flagged("logger.info('resolved (user=%s)', user_display)"));
}

#[test]
fn flags_getattr_display_name() {
    assert!(flagged(
        "logger.info('from %s', getattr(message.author, 'display_name', 'unknown'))"
    ));
}

// ── Upstream ignored shapes ──────────────────────────────────────────────

#[test]
fn ignores_debug_level() {
    assert!(!flagged("logger.debug('Response text: %s', content)"));
}

#[test]
fn ignores_len_wrapper() {
    assert!(!flagged(
        "logger.info('Response for %s (%d chars)', chat_id, len(content))"
    ));
}

#[test]
fn ignores_redaction_wrapper() {
    assert!(!flagged("logger.info('from %s', redact_phone(from_number))"));
}

#[test]
fn ignores_hash_wrapper() {
    assert!(!flagged("logger.info('chat %s', hash_for_log(chat_id))"));
}

#[test]
fn ignores_transport_payload() {
    assert!(!flagged(
        "logger.warning('HTTP %s: %s', resp.status, resp.text[:200])"
    ));
}

#[test]
fn ignores_error_and_stderr_text_names() {
    assert!(!flagged(
        "logger.error('stderr=%s err=%s', stderr_text, error_text)"
    ));
}

#[test]
fn ignores_ids() {
    assert!(!flagged("logger.info('user=%s chat=%s', user_id, chat_id)"));
}

#[test]
fn ignores_print() {
    assert!(!flagged("print('text', text)"));
}

#[test]
fn ignores_bool_wrapper() {
    assert!(!flagged("logger.info('has text: %s', bool(text))"));
}

#[test]
fn ignores_getattr_id() {
    assert!(!flagged(
        "logger.info('from %s', getattr(message.author, 'id', 'unknown'))"
    ));
}

#[test]
fn ignores_getattr_transport_text() {
    assert!(!flagged("logger.warning('HTTP %s', getattr(resp, 'text', ''))"));
}

// ── Docstring edges ──────────────────────────────────────────────────────

#[test]
fn exc_body_is_transport_not_content() {
    assert!(!flagged("logger.info('%s', exc.body)"));
    assert!(!prints_content("exc.body"));
}

#[test]
fn bare_sender_msg_payload_are_missed() {
    assert!(!flagged("logger.info('%s', sender)"));
    assert!(!flagged("logger.info('%s', msg)"));
    assert!(!flagged("logger.info('%s', payload)"));
}

#[test]
fn str_passthrough_still_prints() {
    assert!(flagged("logger.info('%s', str(text))"));
    assert!(flagged("logger.info('%s', repr(content))"));
}

#[test]
fn string_method_still_prints() {
    assert!(flagged("logger.info('%s', text.strip())"));
}

#[test]
fn warn_level_is_info_and_above() {
    assert!(flagged("logger.warn('%s', content)"));
    assert!(flagged("logger.exception('%s', body)"));
}

#[test]
fn multiline_call_reports_start_line() {
    let src = "logger.info(\n    'msg %s',\n    content,\n)\n";
    assert_eq!(hits(src), vec![1]);
}

#[test]
fn clean_source_has_no_hits() {
    assert_eq!(
        hits("logger.info('user=%s chat=%s', user_id, chat_id)\n"),
        Vec::<usize>::new()
    );
}
