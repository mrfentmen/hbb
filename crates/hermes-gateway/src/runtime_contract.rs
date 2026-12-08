//! Gateway launch decisions independent of operating-system probes.
//!
//! PARITY: `gateway/runtime_contract.py` @ a6d60ed (whole module, lines
//! 1-36).

/// PARITY: `RuntimeObservation` (upstream lines 11-16).
///
/// `state` is owned text, not an enum, so an unrecognized state can reach
/// `next_start_action` and take the upstream `ValueError` path.
#[derive(Debug, PartialEq, Eq)]
pub struct RuntimeObservation {
    pub state: String,
    pub installed_service: bool,
    pub service_may_start: bool,
    pub update_paused: bool,
}

impl RuntimeObservation {
    /// Upstream dataclass constructor: state given, all flags default false.
    pub fn new(state: &str) -> Self {
        Self {
            state: state.to_string(),
            installed_service: false,
            service_may_start: false,
            update_paused: false,
        }
    }
}

/// PARITY: `next_start_action` (upstream lines 19-36).
///
/// `Err("unknown runtime state")` is the Rust form of upstream's
/// `ValueError("unknown runtime state")`. An update pause wins over every
/// other field, including an invalid state.
pub fn next_start_action(observation: &RuntimeObservation) -> Result<&'static str, &'static str> {
    if observation.update_paused {
        return Ok("wait-update");
    }
    match observation.state.as_str() {
        "ready" => Ok("attach"),
        "starting" | "draining" => Ok("wait-owner"),
        "incompatible" => Ok("reject-version"),
        "inaccessible" => Ok("reject-access"),
        "conflict" => Ok("reject-conflict"),
        // Upstream checks `service_may_start` before `installed_service`.
        "absent" if observation.service_may_start => Ok("wait-service"),
        "absent" if observation.installed_service => Ok("start-service"),
        "absent" => Ok("spawn-unmanaged"),
        _ => Err("unknown runtime state"),
    }
}
