//! Pet generation — base-draft → hatch pipeline.
//!
//! PARITY: `agent/pet/generate/__init__.py` @ a6d60ed (whole module, 14 lines).
//!
//! Public surface for the gateway RPCs, `hermes pets generate`, and tests:
//! `GenerationError`, `HatchResult`, `generate_base_drafts`, `hatch_pet`,
//! and `atlas` (deterministic frame extraction + atlas composition/validation,
//! testable without any API calls).
//!
//! PENDING: `imagegen`, `orchestrate`, `atlas`, and `prompts` have no ported
//! implementation rows. This module pins the facade's observable export
//! surface; it defines no fake callables.

/// A name in the facade's `__all__`, and the upstream module defining it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Export {
    pub name: &'static str,
    pub module: &'static str,
}

/// `agent.pet.generate.__all__` in upstream declaration order.
pub const EXPORTS: [Export; 4] = [
    Export {
        name: "GenerationError",
        module: "imagegen",
    },
    Export {
        name: "HatchResult",
        module: "orchestrate",
    },
    Export {
        name: "generate_base_drafts",
        module: "orchestrate",
    },
    Export {
        name: "hatch_pet",
        module: "orchestrate",
    },
];

/// Upstream module that supplies an exported facade name.
pub fn export_module(name: &str) -> Option<&'static str> {
    EXPORTS.iter().find(|e| e.name == name).map(|e| e.module)
}
