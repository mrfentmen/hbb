//! Source-derived parity oracle for `gateway/__init__.py` @ a6d60ed.
//!
//! No dedicated upstream test file exercises this package facade; the
//! pinned source is the oracle. Tier: unit.

use hermes_gateway::exports::{all_exports, resolve, Export, UnknownAttribute, EXPORTS};

const UPSTREAM_EXPORTS: [(&str, &str); 9] = [
    ("GatewayConfig", ".config"),
    ("PlatformConfig", ".config"),
    ("HomeChannel", ".config"),
    ("load_gateway_config", ".config"),
    ("SessionContext", ".session"),
    ("SessionStore", ".session"),
    ("build_session_context_prompt", ".session"),
    ("DeliveryRouter", ".delivery"),
    ("DeliveryTarget", ".delivery"),
];

// `_EXPORTS` and `__all__` are the same nine keys in the same order.
#[test]
fn export_table_and_all_match_upstream_order() {
    assert_eq!(EXPORTS.len(), UPSTREAM_EXPORTS.len());
    for (index, (name, module)) in UPSTREAM_EXPORTS.iter().enumerate() {
        assert_eq!(
            EXPORTS[index],
            Export {
                name: *name,
                module: *module
            }
        );
    }
    assert_eq!(all_exports(), UPSTREAM_EXPORTS.map(|(name, _)| name));
}

// `__getattr__` resolves each known name from its declaring submodule.
#[test]
fn resolve_returns_declaring_module_for_every_export() {
    for (name, module) in UPSTREAM_EXPORTS {
        let export = resolve(name).expect("known export must resolve");
        assert_eq!(export.name, name);
        assert_eq!(export.module, module);
    }
}

// Unknown names raise `module 'gateway' has no attribute '<name>'`.
#[test]
fn unknown_names_raise_upstream_attribute_error() {
    for name in ["", "missing", "GatewayConfigs", "config", "run", "session"] {
        let error = resolve(name).unwrap_err();
        assert_eq!(
            error,
            UnknownAttribute {
                name: name.to_owned()
            }
        );
        assert_eq!(
            error.to_string(),
            format!("module 'gateway' has no attribute '{name}'")
        );
    }
}
