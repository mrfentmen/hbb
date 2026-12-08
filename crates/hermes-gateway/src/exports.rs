//! Package-level export facade for `gateway`.
//!
//! PARITY: `gateway/__init__.py` @ a6d60ed (whole module, lines 1-27).
//!
//! Upstream keeps the package import cheap: importing `gateway` must not
//! initialize config, plugins or user data. Its nine public names are
//! resolved on first access from the sibling module named in `_EXPORTS`.
//! Rust has no module-level `__getattr__`, so this module carries the same
//! ordered export table and the same lookup/error behavior. The exported
//! values belong to sibling modules; this lookup deliberately does not
//! fabricate them.

/// PARITY: one `_EXPORTS` entry (upstream lines 7-17). `module` is the
/// relative submodule path upstream passes to `import_module`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Export {
    pub name: &'static str,
    pub module: &'static str,
}

/// PARITY: `_EXPORTS` (upstream lines 7-17), in insertion order.
pub const EXPORTS: [Export; 9] = [
    Export {
        name: "GatewayConfig",
        module: ".config",
    },
    Export {
        name: "PlatformConfig",
        module: ".config",
    },
    Export {
        name: "HomeChannel",
        module: ".config",
    },
    Export {
        name: "load_gateway_config",
        module: ".config",
    },
    Export {
        name: "SessionContext",
        module: ".session",
    },
    Export {
        name: "SessionStore",
        module: ".session",
    },
    Export {
        name: "build_session_context_prompt",
        module: ".session",
    },
    Export {
        name: "DeliveryRouter",
        module: ".delivery",
    },
    Export {
        name: "DeliveryTarget",
        module: ".delivery",
    },
];

/// PARITY: `__all__ = list(_EXPORTS)` (upstream line 19), in insertion order.
pub fn all_exports() -> Vec<&'static str> {
    EXPORTS.iter().map(|export| export.name).collect()
}

/// PARITY: the `AttributeError` raised by `__getattr__` (upstream line 25).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownAttribute {
    pub name: String,
}

impl std::fmt::Display for UnknownAttribute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "module 'gateway' has no attribute '{}'", self.name)
    }
}

impl std::error::Error for UnknownAttribute {}

/// PARITY: `__getattr__` (upstream lines 23-27). Known names resolve to the
/// declaring submodule; unknown names get the exact upstream error text.
/// Pure lookup: no config, plugin or user-data initialization happens here.
pub fn resolve(name: &str) -> Result<Export, UnknownAttribute> {
    EXPORTS
        .iter()
        .copied()
        .find(|export| export.name == name)
        .ok_or_else(|| UnknownAttribute {
            name: name.to_owned(),
        })
}
