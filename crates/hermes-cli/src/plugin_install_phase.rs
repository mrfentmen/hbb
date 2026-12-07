//! The slow steps of a plugin install, as wire ids.
//!
//! PARITY: hermes_cli/plugin_install_phase.py @ a6d60ed (`InstallPhase`).
//! PORT SEAM: upstream uses a `StrEnum` whose members are named lowercase;
//! Rust uses UpperCamelCase variants with `as_str` for the wire ids.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallPhase {
    Downloading,
    PythonPackages,
    LoadingTools,
}

impl InstallPhase {
    pub const ALL: [Self; 3] = [
        Self::Downloading,
        Self::PythonPackages,
        Self::LoadingTools,
    ];

    /// The lowercase id carried on the connector-operation wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::PythonPackages => "python_packages",
            Self::LoadingTools => "loading_tools",
        }
    }

    /// Parse a wire id; unknown and differently-cased values are refused.
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|phase| phase.as_str() == raw)
    }
}

impl fmt::Display for InstallPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
