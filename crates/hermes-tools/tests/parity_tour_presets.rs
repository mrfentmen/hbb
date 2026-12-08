//! Parity tests for `tools/tour_presets.py` @ a6d60ed.
//! Upstream coverage: tests/tools/test_tour_tool.py (preset validation).

use std::str::FromStr;

use hermes_tools::tour_presets::{TourPreset, TOUR_PRESETS};

#[test]
fn preset_members_use_upstream_wire_names_in_order() {
    let names: Vec<&str> = TOUR_PRESETS.iter().map(|preset| preset.as_str()).collect();
    assert_eq!(names, ["quick", "full"]);
    assert_eq!(TOUR_PRESETS, [TourPreset::Quick, TourPreset::Full]);

    for preset in TOUR_PRESETS {
        assert_eq!(preset.to_string(), preset.as_str());
        assert_eq!(TourPreset::from_str(preset.as_str()), Ok(preset));
    }
}

#[test]
fn preset_parsing_accepts_only_exact_wire_names() {
    assert_eq!("full".parse::<TourPreset>(), Ok(TourPreset::Full));

    for invalid in ["medium", "QUICK", " quick", ""] {
        assert_eq!(
            TourPreset::from_str(invalid),
            Err("preset must be one of: quick, full.".to_string())
        );
    }
}
