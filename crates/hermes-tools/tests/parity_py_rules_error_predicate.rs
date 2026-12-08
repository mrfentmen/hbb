//! Parity oracles for `scripts/code_health/py_rules_error_predicate.py` (HX014)
//! @ a6d60ed.
//!
//! Mirrors `tests/scripts/test_code_health_error_predicate_rule.py`: the eight
//! `test_shapes` cases, plus chaining, `not in`, getattr spellings,
//! annotations, nested-scope exclusion, and comment/string guards. Path
//! scoping (`config.py` includes) and the git ratchet live in the engine, not
//! this leaf.

use hermes_tools::py_rules_error_predicate::{find_private_error_predicates, RULE_ID};

fn flagged(src: &str) -> Vec<usize> {
    find_private_error_predicates(src)
}

#[test]
fn rule_id_is_hx014() {
    assert_eq!(RULE_ID, "HX014");
}

// ── Upstream test_shapes ─────────────────────────────────────────────────

#[test]
fn direct_status_code_comparison_flags() {
    assert_eq!(flagged("def f(exc):\n    return exc.response.status_code == 400\n"), vec![2]);
}

#[test]
fn getattr_status_in_tuple_flags() {
    assert_eq!(
        flagged("def f(err):\n    return getattr(err, 'status_code', None) in (502, 503)\n"),
        vec![2]
    );
}

#[test]
fn chained_text_local_flags() {
    assert_eq!(
        flagged("def f(ex):\n    msg = str(ex)\n    low = msg.casefold()\n    return 'x' in low\n"),
        vec![4]
    );
}

#[test]
fn lambda_probe_with_str_arg_flags() {
    assert_eq!(
        flagged("import re\ncheck = lambda last_error: re.search('40[13]', str(last_error))\n"),
        vec![2]
    );
}

#[test]
fn annotated_exception_param_with_startswith_flags() {
    assert_eq!(
        flagged("def f(failure: Exception | None):\n    return str(failure).startswith('429')\n"),
        vec![2]
    );
}

#[test]
fn classified_error_never_flags() {
    assert_eq!(
        flagged("def f(err: ClassifiedError):\n    return err.status_code == 429\n"),
        Vec::<usize>::new()
    );
}

#[test]
fn needle_not_haystack_does_not_flag() {
    assert_eq!(flagged("def f(exc):\n    return str(exc) in SEEN\n"), Vec::<usize>::new());
}

#[test]
fn nested_scope_status_does_not_flag_outer() {
    assert_eq!(
        flagged(
            "def outer(exc):\n    def inner(resp):\n        return resp.status_code\n    return inner\n"
        ),
        Vec::<usize>::new()
    );
}

// ── Chaining, negation, and getattr spellings ────────────────────────────

#[test]
fn multi_link_chain_flags() {
    assert_eq!(
        flagged(
            "def f(exc):\n    a = str(exc)\n    b = a.lower()\n    c = b.strip()\n    return c.startswith('q')\n"
        ),
        vec![5]
    );
}

#[test]
fn endswith_on_upper_chain_flags() {
    assert_eq!(flagged("def f(e):\n    t = str(e).upper()\n    return t.endswith('X')\n"), vec![3]);
}

#[test]
fn quota_probe_flags() {
    assert_eq!(flagged("def _is_quota(exc):\n    return 'quota' in str(exc).lower()\n"), vec![2]);
}

#[test]
fn not_in_repr_flags() {
    assert_eq!(flagged("def f(error):\n    return 'x' not in repr(error)\n"), vec![2]);
}

#[test]
fn double_quoted_getattr_flags() {
    assert_eq!(flagged("def f(err):\n    return getattr(err, \"status_code\") == 500\n"), vec![2]);
}

#[test]
fn getattr_response_dot_status_flags() {
    assert_eq!(
        flagged("def f(exc):\n    return getattr(exc, 'response', None).status_code == 500\n"),
        vec![2]
    );
}

#[test]
fn nested_getattr_status_flags() {
    assert_eq!(
        flagged("def f(exc):\n    return getattr(getattr(exc, 'response'), 'status_code') == 1\n"),
        vec![2]
    );
}

#[test]
fn contains_any_with_text_local_flags() {
    assert_eq!(
        flagged("def f(exc):\n    m = str(exc)\n    return _contains_any(m, ['a'])\n"),
        vec![3]
    );
}

// ── Annotations, async, and guards ───────────────────────────────────────

#[test]
fn optional_annotated_param_flags() {
    assert_eq!(
        flagged("def f(err: Optional[OSError]):\n    return err.status_code == 1\n"),
        vec![2]
    );
}

#[test]
fn typing_optional_annotated_param_flags() {
    assert_eq!(
        flagged("def f(err: typing.Optional[OSError]):\n    return err.status_code == 1\n"),
        vec![2]
    );
}

#[test]
fn string_annotation_flags() {
    assert_eq!(flagged("def f(e: \"Exception\"):\n    return e.status_code == 1\n"), vec![2]);
}

#[test]
fn non_error_annotation_does_not_flag() {
    assert_eq!(flagged("def f(exc: int):\n    return exc.status_code\n"), Vec::<usize>::new());
}

#[test]
fn async_def_flags() {
    assert_eq!(flagged("async def f(exc):\n    return exc.status_code == 1\n"), vec![2]);
}

#[test]
fn comment_and_string_lookalikes_do_not_flag() {
    assert_eq!(
        flagged(
            "def f(exc):\n    # return exc.status_code\n    x = 'exc.status_code'\n    return x\n"
        ),
        Vec::<usize>::new()
    );
}

#[test]
fn one_liner_def_flags() {
    assert_eq!(flagged("def f(exc): return exc.status_code == 1\n"), vec![1]);
}

#[test]
fn semicolon_statements_flag_each_part() {
    assert_eq!(flagged("def f(exc):\n    m = str(exc); return 'a' in m\n"), vec![2]);
}
