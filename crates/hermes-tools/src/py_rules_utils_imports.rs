//! HX018: a `utils/` module reaching first-party product code.
//!
//! PARITY: `scripts/code_health/py_rules_utils_imports.py` @ `a6d60ed`
//! (47 LOC). The checker reports the line numbers where a `utils/` module
//! reaches product code: an import statement at any depth,
//! `importlib.import_module` / `__import__` of a literal name, or a
//! `sys.modules` lookup of one (the last reaches a module with no import
//! statement at all).
//!
//! `utils` is importable from every package only while it pulls none of the
//! product in. First-party modules `utils` may build on:
//! `utils`, `hermes_constants`, `hermes_platform`, `hermes_yaml`
//! (`hermes_constants` reaches `agent` and `hermes_cli` inside a few
//! functions; `utils` calls only its home helpers).
//!
//! SEAMS (caller duties, same as upstream):
//! - Alias resolution: upstream runs `canonical_tree` (`py_rules.py`) before
//!   this checker, so `import sys as s` reads as `sys.modules` here. Pass
//!   canonical dotted names (`func`, `base`, `container`); an unresolvable
//!   alias must arrive as its local spelling and will not match.
//! - Relative imports (`from . import x`, `from .gateway import x`) stay
//!   inside `utils` and yield nothing; only `level == 0` absolute
//!   `ImportFrom` with a module yields.
//! - Non-literal first arguments (a variable, call, f-string) yield nothing,
//!   mirroring `_literal` returning `None`.
//! - `# health: allow HX018` waivers are applied by the engine, not here.
//! - `TYPE_CHECKING` guards are not exempt: the walk sees them.

use std::collections::HashSet;

/// First-party modules `utils` may build on. Membership is exact.
pub const ALLOWED: &[&str] = &[
    "utils",
    "hermes_constants",
    "hermes_platform",
    "hermes_yaml",
];

/// Dynamic-import call names that reach by literal argument.
const IMPORT_CALLS: &[&str] = &["importlib.import_module", "__import__"];

/// Top segment of a dotted module name: `agent.redact` -> `agent`.
pub fn top_module(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// Whether a top-level name is exempt from the rule.
pub fn is_allowed(top: &str) -> bool {
    ALLOWED.contains(&top)
}

/// Whether a canonical call name performs a dynamic import of its first
/// argument (`importlib.import_module`, `__import__`, `sys.modules.get`).
pub fn is_import_call(func: &str) -> bool {
    IMPORT_CALLS.contains(&func) || func == "sys.modules.get"
}

/// One AST node of interest, with canonical dotted names and the literal
/// first argument/index/item when it is a plain string (`None` otherwise).
/// `lineno` is the node's 1-based line, passed through to the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// `import a [, b ...]`: reaches every alias target.
    Import { names: Vec<String>, lineno: u32 },
    /// `from m import x`: reaches `m` only when absolute (`level == 0`).
    ImportFrom {
        module: Option<String>,
        level: u32,
        lineno: u32,
    },
    /// `importlib.import_module('m')`, `__import__('m')`,
    /// `sys.modules.get('m')`: reaches the literal argument.
    ImportCall {
        func: String,
        arg0: Option<String>,
        lineno: u32,
    },
    /// `sys.modules['m']` (any alias already canonicalised to `sys.modules`).
    ModulesSubscript {
        base: String,
        index: Option<String>,
        lineno: u32,
    },
    /// `'m' in sys.modules` / `'m' not in sys.modules`: both count.
    ModulesMembership {
        item: Option<String>,
        container: String,
        lineno: u32,
    },
}

impl Node {
    /// 1-based line of this node.
    pub fn lineno(&self) -> u32 {
        match self {
            Self::Import { lineno, .. }
            | Self::ImportFrom { lineno, .. }
            | Self::ImportCall { lineno, .. }
            | Self::ModulesSubscript { lineno, .. }
            | Self::ModulesMembership { lineno, .. } => *lineno,
        }
    }

    /// Absolute module names this node reaches by name (before the
    /// first-party / allowlist filter), mirroring `_reached`.
    pub fn reached_names(&self) -> Vec<&str> {
        match self {
            Self::Import { names, .. } => names.iter().map(String::as_str).collect(),
            Self::ImportFrom { module, level, .. } => {
                if *level == 0 {
                    module.as_deref().into_iter().collect()
                } else {
                    Vec::new()
                }
            }
            Self::ImportCall { func, arg0, .. } => {
                if is_import_call(func) {
                    arg0.as_deref().into_iter().collect()
                } else {
                    Vec::new()
                }
            }
            Self::ModulesSubscript { base, index, .. } => {
                if base == "sys.modules" {
                    index.as_deref().into_iter().collect()
                } else {
                    Vec::new()
                }
            }
            Self::ModulesMembership {
                item, container, ..
            } => {
                if container == "sys.modules" {
                    item.as_deref().into_iter().collect()
                } else {
                    Vec::new()
                }
            }
        }
    }
}

/// Line numbers where `nodes` reach first-party product code outside
/// [`ALLOWED`]. One entry per reached name (an `import a, b` line where both
/// are product code reports its line twice), in walk order.
pub fn product_reach(nodes: &[Node], first_party: &HashSet<String>) -> Vec<u32> {
    let mut out = Vec::new();
    for node in nodes {
        for name in node.reached_names() {
            let top = top_module(name);
            if first_party.contains(top) && !is_allowed(top) {
                out.push(node.lineno());
            }
        }
    }
    out
}
