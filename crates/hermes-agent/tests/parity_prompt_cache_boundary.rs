//! Rust parity test for `agent/prompt_cache_boundary.py` @ a6d60ed.
//!
//! Mirrors `tests/agent/test_prompt_cache_boundary.py`'s `TestRegistry`
//! class: the proper-prefix requirement, the longest-prefix winner, the LRU
//! refresh, and both eviction bounds.

use hermes_agent::prompt_cache_boundary::{
    _reset_for_tests, find_stable_prefix, register_stable_prefix, MAX_ENTRIES,
};

// TIER: unit — mirrors test_requires_proper_prefix: the split must leave a
// non-whitespace volatile tail; exact matches and whitespace tails never
// split.
// PARITY: tests/agent/test_prompt_cache_boundary.py lines 55-64
#[test]
fn requires_proper_prefix() {
    _reset_for_tests();
    register_stable_prefix("scaffold");
    assert_eq!(find_stable_prefix("scaffold volatile"), Some("scaffold".to_owned()));
    assert_eq!(find_stable_prefix("scaffold"), None);
    assert_eq!(find_stable_prefix("scaffold   "), None);
    assert_eq!(find_stable_prefix("scaffold\n\n\t"), None);
    assert_eq!(find_stable_prefix("other"), None);
}

// TIER: unit — mirrors test_longest_registered_prefix_wins: among the
// registered prefixes the longest proper one wins.
// PARITY: tests/agent/test_prompt_cache_boundary.py lines 66-69
#[test]
fn longest_registered_prefix_wins() {
    _reset_for_tests();
    register_stable_prefix("scaffold");
    register_stable_prefix("scaffold extended");
    assert_eq!(
        find_stable_prefix("scaffold extended tail"),
        Some("scaffold extended".to_owned())
    );
}

// TIER: unit — a hit refreshes the LRU position: the refreshed entry survives
// an eviction burst that sheds its older neighbors.
// PARITY: agent/prompt_cache_boundary.py lines 53-58 (the post-scan move)
#[test]
fn a_hit_refreshes_the_lru_position() {
    _reset_for_tests();
    for index in 0..MAX_ENTRIES {
        register_stable_prefix(&format!("prefix-{index:02}"));
    }
    // "prefix-00" is the oldest — one more registration evicts it.
    assert_eq!(find_stable_prefix("prefix-00 tail"), Some("prefix-00".to_owned()));
    register_stable_prefix("prefix-new");
    assert_eq!(find_stable_prefix("prefix-00 tail"), Some("prefix-00".to_owned()));
    // The next-oldest (never refreshed) was evicted instead.
    assert_eq!(find_stable_prefix("prefix-01 tail"), None);
}

// TIER: unit — the entry-count bound: past 32 the oldest drops; the newest
// always stays.
// PARITY: agent/prompt_cache_boundary.py lines 27-29
#[test]
fn entry_count_bound_evicts_the_oldest() {
    _reset_for_tests();
    for index in 0..(MAX_ENTRIES + 5) {
        register_stable_prefix(&format!("p{index:02}"));
    }
    assert_eq!(find_stable_prefix("p00 tail"), None, "the oldest was evicted");
    assert_eq!(
        find_stable_prefix(format!("p{:02} tail", MAX_ENTRIES + 4).as_str()),
        Some(format!("p{:02}", MAX_ENTRIES + 4))
    );
}

// TIER: unit — an empty prefix is ignored (never registered).
// PARITY: agent/prompt_cache_boundary.py lines 23-24
#[test]
fn empty_prefix_is_ignored() {
    _reset_for_tests();
    register_stable_prefix("");
    assert_eq!(find_stable_prefix("anything"), None);
}
