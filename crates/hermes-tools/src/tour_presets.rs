//! Built-in tour presets for `gui_tour`'s step-free `start`.
//!
//! PARITY: tools/tour_presets.py @ a6d60ed (15 LOC, ported 1:1).
//! Leaf module: it owns only the wire names. Importing it must not register
//! `gui_tour`; that side effect stays with the desktop tool module.

use std::fmt;
use std::str::FromStr;

/// Which built-in tour `start` without steps runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourPreset {
    Quick,
    Full,
}

/// Wire order from `PRESETS = tuple(TourPreset)`; also the schema enum order.
pub const TOUR_PRESETS: [TourPreset; 2] = [TourPreset::Quick, TourPreset::Full];

impl TourPreset {
    /// Lowercase wire value used by the gateway contract and model schema.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Full => "full",
        }
    }
}

impl fmt::Display for TourPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TourPreset {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        TOUR_PRESETS
            .iter()
            .copied()
            .find(|preset| preset.as_str() == value)
            .ok_or_else(|| {
                let names = TOUR_PRESETS.map(TourPreset::as_str).join(", ");
                format!("preset must be one of: {names}.")
            })
    }
}
