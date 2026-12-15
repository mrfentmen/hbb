// Tier: unit — mirrors `gateway/bot_peer_notices.py` @ a6d60ed and the
// "bot peer"/"human control" rows of
// `tests/gateway/test_bot_peer_runtime_notices.py`.
//
// `tests/gateway/test_clarify_context_when_interim_off.py:182` patches this rule
// to `lambda _s: True`, so that test cannot pin the deny arm; it relies on a
// non-bot source, pinned in `non_bot_source_allows_automatic_notices` below.

use hermes_gateway::bot_peer_notices::automatic_notices_allowed;

// Oracle: `is_bot=True` → no busy ack, failure copy, progress notice, etc.
#[test]
fn known_bot_source_blocks_automatic_notices() {
    assert!(!automatic_notices_allowed(Some(true)));
}

// Oracle: `is_bot=False` → the human control still gets every notice. This is
// also the clarify test's runner source: `SimpleNamespace(is_bot=False)`.
#[test]
fn non_bot_source_allows_automatic_notices() {
    assert!(automatic_notices_allowed(Some(false)));
}

// Upstream `getattr(source, "is_bot", False) is not True`: a source without the
// flag, or with anything other than a real True, is not a known bot.
#[test]
fn source_without_a_bot_flag_allows_automatic_notices() {
    assert!(automatic_notices_allowed(None));
}
