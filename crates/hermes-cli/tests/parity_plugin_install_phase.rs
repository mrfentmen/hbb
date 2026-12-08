//! Rust parity tests for `hermes_cli.plugin_install_phase` @ a6d60ed.
//!
//! // PARITY: hermes_cli/plugin_install_phase.py @ a6d60ed
//!
//! No dedicated upstream test file at pin; these cases pin the wire ids.

use hermes_cli::InstallPhase;

// TIER: unit — the three slow install steps keep their lowercase wire ids.
#[test]
fn unit_install_phase_wire_ids() {
    assert_eq!(InstallPhase::Downloading.as_str(), "downloading");
    assert_eq!(InstallPhase::PythonPackages.as_str(), "python_packages");
    assert_eq!(InstallPhase::LoadingTools.as_str(), "loading_tools");
    assert_eq!(InstallPhase::Downloading.to_string(), "downloading");
}

// TIER: unit — round-tripping a wire id is exact; unknown ids are refused.
#[test]
fn unit_install_phase_parse() {
    for phase in [
        InstallPhase::Downloading,
        InstallPhase::PythonPackages,
        InstallPhase::LoadingTools,
    ] {
        assert_eq!(InstallPhase::parse(phase.as_str()), Some(phase));
    }
    assert_eq!(InstallPhase::parse("DOWNLOADING"), None);
    assert_eq!(InstallPhase::parse(""), None);
}
