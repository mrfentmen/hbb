//! Parity oracles for `scripts/code_health/py_ast.py` @ a6d60ed.
//! Upstream has no direct test; the contract is fixed by the docstrings and
//! the callers (`py_rules.py`, `py_rules_sleep.py`, `py_rules_error_predicate.py`).

use hermes_tools::py_ast::{call_name, deferred_parts, dotted, eager, is_func, Ctx, PyNode};

fn name(id: &str) -> PyNode {
    PyNode::Name(id.to_string())
}

fn attr(value: PyNode, attr_name: &str) -> PyNode {
    PyNode::Attribute {
        value: Box::new(value),
        attr: attr_name.to_string(),
    }
}

fn call(func: PyNode, args: Vec<PyNode>) -> PyNode {
    PyNode::Call {
        func: Box::new(func),
        args,
    }
}

#[test]
fn dotted_resolves_attribute_chains() {
    // py_rules.py:248: `_dotted(node.value) in ("os.environ", "environ")`.
    let node = attr(attr(name("os"), "environ"), "get");
    assert_eq!(dotted(&node), "os.environ.get");
    assert_eq!(dotted(&name("os")), "os");
}

#[test]
fn dotted_rejects_non_chains() {
    let constant = PyNode::Other { children: vec![] };
    assert_eq!(dotted(&constant), "");
    // An attribute rooted in a non-name, non-call yields "".
    assert_eq!(dotted(&attr(constant, "x")), "");
}

#[test]
fn dotted_renders_call_bases() {
    // py_rules_sleep.py `_duration`: `self.timeout`, not `path.stat().st_mtime`.
    let stat = call(attr(name("path"), "stat"), vec![]);
    assert_eq!(dotted(&attr(stat, "st_mtime")), "path.stat().st_mtime");
    // `_SLEEPS` key: `threading.Event().wait`.
    let event = call(attr(name("threading"), "Event"), vec![]);
    assert_eq!(dotted(&attr(event, "wait")), "threading.Event().wait");
}

#[test]
fn call_name_uses_dotted_func() {
    // py_rules.py:244: `os.getenv` / `os.environ.get` probes.
    let getenv = call(attr(name("os"), "getenv"), vec![name("HOME")]);
    assert_eq!(call_name(&getenv), "os.getenv");
    let monotonic = call(attr(name("time"), "monotonic"), vec![]);
    assert_eq!(call_name(&monotonic), "time.monotonic");
    assert_eq!(call_name(&name("not_a_call")), "");
}

#[test]
fn deferred_parts_lambda_keeps_only_defaults() {
    let body = name("x");
    let node = PyNode::Lambda {
        defaults: vec![name("d")],
        kw_defaults: vec![None, Some(name("k"))],
        body: Box::new(body),
    };
    assert_eq!(
        deferred_parts(&node),
        Some(vec![name("d"), name("k")])
    );
}

#[test]
fn deferred_parts_func_keeps_decorators_and_defaults() {
    let node = PyNode::FunctionDef {
        decorators: vec![name("dec")],
        defaults: vec![name("d")],
        kw_defaults: vec![None],
        body: vec![name("skipped")],
    };
    assert_eq!(
        deferred_parts(&node),
        Some(vec![name("dec"), name("d")])
    );
    assert!(is_func(&node));
    let async_node = PyNode::AsyncFunctionDef {
        decorators: vec![],
        defaults: vec![],
        kw_defaults: vec![],
        body: vec![],
    };
    assert!(is_func(&async_node));
    assert!(!is_func(&name("f")));
}

#[test]
fn deferred_parts_generator_keeps_only_first_iter() {
    let node = PyNode::GeneratorExp {
        first_iter: Box::new(name("it")),
        element: Box::new(name("elt")),
    };
    assert_eq!(deferred_parts(&node), Some(vec![name("it")]));
    assert_eq!(deferred_parts(&name("x")), None);
}

#[test]
fn eager_skips_deferred_bodies_but_keeps_root() {
    // `yield stmt  # _eager keeps only a def's decorators and defaults`.
    let def = PyNode::FunctionDef {
        decorators: vec![name("dec")],
        defaults: vec![name("d")],
        kw_defaults: vec![],
        body: vec![name("body_should_not_appear")],
    };
    let seen: Vec<String> = eager(&def)
        .iter()
        .filter_map(|n| match n {
            PyNode::Name(id) => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert!(seen.contains(&"dec".to_string()));
    assert!(seen.contains(&"d".to_string()));
    assert!(!seen.contains(&"body_should_not_appear".to_string()));

    let gen = PyNode::GeneratorExp {
        first_iter: Box::new(name("it")),
        element: Box::new(name("elt")),
    };
    let seen: Vec<String> = eager(&gen)
        .iter()
        .filter_map(|n| match n {
            PyNode::Name(id) => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(seen, vec!["it".to_string()]);
}

#[test]
fn ctx_defaults_empty() {
    let ctx = Ctx::default();
    assert!(ctx.known_env.is_empty());
    assert!(ctx.first_party.is_empty());
}
