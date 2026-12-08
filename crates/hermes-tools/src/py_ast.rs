//! AST helpers shared by the HX checkers, ported from
//! `scripts/code_health/py_ast.py` @ a6d60ed (68 LOC, leaf module).
//!
//! Upstream works directly on CPython `ast.AST` nodes. Rust has no Python
//! parser here, so this module models exactly the shapes the checkers query:
//! `Name`, `Attribute`, and `Call` for dotted-name resolution, plus the three
//! deferred node kinds (`Lambda`, function defs, generator expressions).
//! Every other node folds into `Other` with explicit children so eager
//! traversal stays faithful without a full grammar.
//!
//! DOCUMENTED DIVERGENCES:
//! - `frozenset` (`first_party`) is `HashSet`; membership semantics match.
//! - `call_name` on a non-`Call` returns `""` instead of raising
//!   `AttributeError` (fail-closed for checker probes).
//! - `eager` returns `Vec<&PyNode>` in identical DFS order rather than a
//!   generator; deferred bodies are skipped the same way.

use std::collections::HashSet;

/// Checker context: environment names and first-party top-level packages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ctx {
    pub known_env: HashSet<String>,
    pub first_party: HashSet<String>,
}

/// Structural model of the Python AST shapes `py_ast` queries.
#[derive(Debug, Clone, PartialEq)]
pub enum PyNode {
    Name(String),
    Attribute {
        value: Box<PyNode>,
        attr: String,
    },
    Call {
        func: Box<PyNode>,
        args: Vec<PyNode>,
    },
    Lambda {
        defaults: Vec<PyNode>,
        kw_defaults: Vec<Option<PyNode>>,
        body: Box<PyNode>,
    },
    FunctionDef {
        decorators: Vec<PyNode>,
        defaults: Vec<PyNode>,
        kw_defaults: Vec<Option<PyNode>>,
        body: Vec<PyNode>,
    },
    AsyncFunctionDef {
        decorators: Vec<PyNode>,
        defaults: Vec<PyNode>,
        kw_defaults: Vec<Option<PyNode>>,
        body: Vec<PyNode>,
    },
    /// Only `first_iter` (the first generator's iterable) runs at
    /// evaluation; `element` runs on consumption and is skipped by `eager`.
    GeneratorExp {
        first_iter: Box<PyNode>,
        element: Box<PyNode>,
    },
    /// Any other node; children in `ast.iter_child_nodes` field order.
    Other { children: Vec<PyNode> },
}

/// Upstream `_FUNCS`: `FunctionDef` and `AsyncFunctionDef` (`Lambda` excluded;
/// callers add it explicitly where needed).
pub fn is_func(node: &PyNode) -> bool {
    matches!(
        node,
        PyNode::FunctionDef { .. } | PyNode::AsyncFunctionDef { .. }
    )
}

/// Upstream `_dotted`: `os.environ.get` for an attribute chain, `""` else.
/// A trailing call renders as `name()` (`path.stat().st_mtime`).
pub fn dotted(node: &PyNode) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let mut current = node;
    while let PyNode::Attribute { value, attr } = current {
        parts.push(attr.as_str());
        current = value;
    }
    match current {
        PyNode::Name(id) => {
            parts.push(id.as_str());
            parts.into_iter().rev().collect::<Vec<_>>().join(".")
        }
        PyNode::Call { func, .. } => {
            let inner = dotted(func);
            if inner.is_empty() {
                String::new()
            } else {
                let mut out = format!("{inner}()");
                for part in parts.into_iter().rev() {
                    out.push('.');
                    out.push_str(part);
                }
                out
            }
        }
        _ => String::new(),
    }
}

/// Upstream `_call_name`: dotted name of a call's function.
pub fn call_name(call: &PyNode) -> String {
    match call {
        PyNode::Call { func, .. } => dotted(func),
        _ => String::new(),
    }
}

fn non_none(defaults: &[PyNode], kw_defaults: &[Option<PyNode>]) -> Vec<PyNode> {
    let mut out: Vec<PyNode> = defaults.to_vec();
    out.extend(kw_defaults.iter().flatten().cloned());
    out
}

fn deferred_refs(node: &PyNode) -> Option<Vec<&PyNode>> {
    match node {
        PyNode::Lambda {
            defaults,
            kw_defaults,
            ..
        } => Some(
            defaults
                .iter()
                .chain(kw_defaults.iter().flatten())
                .collect(),
        ),
        PyNode::FunctionDef {
            decorators,
            defaults,
            kw_defaults,
            ..
        }
        | PyNode::AsyncFunctionDef {
            decorators,
            defaults,
            kw_defaults,
            ..
        } => Some(
            decorators
                .iter()
                .chain(defaults.iter())
                .chain(kw_defaults.iter().flatten())
                .collect(),
        ),
        PyNode::GeneratorExp { first_iter, .. } => Some(vec![first_iter.as_ref()]),
        _ => None,
    }
}

/// Upstream `_deferred_parts`: the parts that run NOW for a deferred node,
/// else `None`. `None` kw-defaults are filtered; bodies are never included.
pub fn deferred_parts(node: &PyNode) -> Option<Vec<PyNode>> {
    match node {
        PyNode::Lambda {
            defaults,
            kw_defaults,
            ..
        } => Some(non_none(defaults, kw_defaults)),
        PyNode::FunctionDef {
            decorators,
            defaults,
            kw_defaults,
            ..
        }
        | PyNode::AsyncFunctionDef {
            decorators,
            defaults,
            kw_defaults,
            ..
        } => {
            let mut out = decorators.clone();
            out.extend(non_none(defaults, kw_defaults));
            Some(out)
        }
        PyNode::GeneratorExp { first_iter, .. } => Some(vec![(**first_iter).clone()]),
        _ => None,
    }
}

fn children(node: &PyNode) -> Vec<&PyNode> {
    match node {
        PyNode::Name(_) => Vec::new(),
        PyNode::Attribute { value, .. } => vec![value.as_ref()],
        PyNode::Call { func, args } => {
            let mut out = Vec::with_capacity(1 + args.len());
            out.push(func.as_ref());
            out.extend(args.iter());
            out
        }
        // Deferred nodes never reach here via `eager`; list nothing extra.
        PyNode::Lambda { .. }
        | PyNode::FunctionDef { .. }
        | PyNode::AsyncFunctionDef { .. }
        | PyNode::GeneratorExp { .. } => Vec::new(),
        PyNode::Other { children } => children.iter().collect(),
    }
}

/// Upstream `_eager`: every node evaluated when `node` is evaluated, root
/// included; deferred bodies skipped, decorators/defaults/first-iter kept.
/// DFS with an explicit stack; children pushed in field order so the visit
/// order matches Python's `stack.extend` + `pop` sequence.
pub fn eager(node: &PyNode) -> Vec<&PyNode> {
    let mut out = Vec::new();
    let mut stack: Vec<&PyNode> = vec![node];
    while let Some(current) = stack.pop() {
        if let Some(parts) = deferred_refs(current) {
            stack.extend(parts);
            continue;
        }
        out.push(current);
        stack.extend(children(current));
    }
    out
}
