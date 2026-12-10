//! Resolver protocols and the results of the two non-passive tiers.
//!
//! PARITY SCOPE: `hermes_platform/resolver/base.py` @ `a6d60ed` — `Effort`,
//! `Inspection`, `Probe`, and the `Resolver`/`Probeable` protocol surfaces.
//!
//! ## Seam: `resolver.core` result types
//!
//! Upstream `base.py` imports `LookupContext`, `Observation`, and `Resolution` from
//! `hermes_platform.resolver.core`. That module is a separate port row (unmerged at
//! the time of this port), so the minimal mirror lives at the bottom of this file:
//! the types, their field names, and the upstream enum string values, but not the
//! core-only behavior (`locate_command`, `Resolution.command`/`source`/`present`/
//! `found`, the `LookupContext` ABSENT tri-state). When the `resolver.core` row
//! merges, delete the seam and re-export the shared types here instead.
//!
//! ## Divergences
//!
//! - `Probe.__bool__` raises `TypeError` upstream ("Probe is not a boolean; read
//!   .running/.answering"). Rust has no implicit boolean coercion, so the guard has
//!   no analogue; `Probe` implements no bool conversion, keeping `.running`/
//!   `.answering` reads the only access path.
//! - Upstream's keyword default `deadline_s: float = 3.0` on `probe` has no Rust
//!   analogue; callers pass [`DEFAULT_PROBE_DEADLINE_S`] to reproduce it.

/// Seam mirror of `resolver.core.CheckState`; `as_str` returns the upstream enum values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    NotChecked,
    Present,
    Absent,
    Unavailable,
    Error,
}

impl CheckState {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckState::NotChecked => "not_checked",
            CheckState::Present => "present",
            CheckState::Absent => "absent",
            CheckState::Unavailable => "unavailable",
            CheckState::Error => "error",
        }
    }
}

/// One checked fact. Consumers branch on `state`; `detail` is never parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation<T> {
    pub state: CheckState,
    pub value: Option<T>,
    pub detail: String,
}

impl<T> Observation<T> {
    pub fn not_checked() -> Self {
        Observation {
            state: CheckState::NotChecked,
            value: None,
            detail: String::new(),
        }
    }
}

/// Seam mirror of `resolver.core.Candidate`.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub value: String,
    pub source: String,
    pub present: bool,
}

/// Seam mirror of `resolver.core.Kind`
/// (`Literal["explicit_path", "path_executable", "known_path", "package_runner", "missing"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionKind {
    ExplicitPath,
    PathExecutable,
    KnownPath,
    PackageRunner,
    Missing,
}

impl ResolutionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ResolutionKind::ExplicitPath => "explicit_path",
            ResolutionKind::PathExecutable => "path_executable",
            ResolutionKind::KnownPath => "known_path",
            ResolutionKind::PackageRunner => "package_runner",
            ResolutionKind::Missing => "missing",
        }
    }
}

/// Seam mirror of `resolver.core.Resolution` (kind + candidates only; the
/// `command`/`source`/`present`/`found` derived properties live with the core row).
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    pub kind: ResolutionKind,
    pub candidates: Vec<Candidate>,
}

/// Seam mirror of `resolver.core.LookupContext` (only what this module's signatures
/// need). The tri-state `path` (ABSENT sentinel vs `None`) and `effective_path()`
/// live with the `resolver.core` row; here `None` covers "caller did not say" and
/// "ambient" alike.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LookupContext {
    pub path: Option<String>,
    pub pathext: Option<String>,
}

/// What `probe` may do. `NETWORK` never implies subprocess; `DIAGNOSTIC` alone may spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Local,
    Network,
    Diagnostic,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Local => "local",
            Effort::Network => "network",
            Effort::Diagnostic => "diagnostic",
        }
    }
}

/// Upstream frozen dataclass: the `inspect` tier result.
#[derive(Debug, Clone, PartialEq)]
pub struct Inspection {
    pub version: Observation<String>,
    pub signer: Observation<String>,
}

impl Inspection {
    pub fn ok(&self) -> bool {
        self.version.state != CheckState::Error && self.signer.state != CheckState::Error
    }
}

/// Upstream frozen dataclass: the `probe` tier result. See the module divergences
/// note for the `__bool__` guard.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub running: Observation<bool>,
    pub answering: Observation<bool>,
    pub endpoint: Observation<String>,
}

/// Upstream `runtime_checkable` `Protocol` for resolvers: a name plus the passive
/// `locate` tier and the in-process `inspect` tier. `ctx` is `None` where upstream
/// callers omit the argument.
pub trait Resolver {
    fn name(&self) -> &str;
    fn locate(&self, ctx: Option<&LookupContext>) -> Resolution;
    fn inspect(&self, res: &Resolution, ctx: Option<&LookupContext>) -> Inspection;
}

/// Upstream `runtime_checkable` `Resolver + Protocol` adding `probe`: fresh, never
/// cached, and the only tier that may open a socket or spawn.
pub trait Probeable: Resolver {
    fn probe(&self, res: &Resolution, effort: Effort, deadline_s: f64) -> Probe;
}

/// Upstream `deadline_s` keyword default on `Probeable::probe`.
pub const DEFAULT_PROBE_DEADLINE_S: f64 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn present(value: &str) -> Observation<String> {
        Observation {
            state: CheckState::Present,
            value: Some(value.to_string()),
            detail: String::new(),
        }
    }

    fn errored(detail: &str) -> Observation<String> {
        Observation {
            state: CheckState::Error,
            value: None,
            detail: detail.to_string(),
        }
    }

    #[test]
    fn effort_values_match_upstream_enum_values() {
        assert_eq!(Effort::Local.as_str(), "local");
        assert_eq!(Effort::Network.as_str(), "network");
        assert_eq!(Effort::Diagnostic.as_str(), "diagnostic");
    }

    #[test]
    fn check_state_values_match_upstream_enum_values() {
        assert_eq!(CheckState::NotChecked.as_str(), "not_checked");
        assert_eq!(CheckState::Present.as_str(), "present");
        assert_eq!(CheckState::Absent.as_str(), "absent");
        assert_eq!(CheckState::Unavailable.as_str(), "unavailable");
        assert_eq!(CheckState::Error.as_str(), "error");
    }

    #[test]
    fn resolution_kinds_match_upstream_literals() {
        assert_eq!(ResolutionKind::ExplicitPath.as_str(), "explicit_path");
        assert_eq!(ResolutionKind::PathExecutable.as_str(), "path_executable");
        assert_eq!(ResolutionKind::KnownPath.as_str(), "known_path");
        assert_eq!(ResolutionKind::PackageRunner.as_str(), "package_runner");
        assert_eq!(ResolutionKind::Missing.as_str(), "missing");
    }

    #[test]
    fn not_checked_observation_has_no_value_and_empty_detail() {
        let obs: Observation<String> = Observation::not_checked();
        assert_eq!(obs.state, CheckState::NotChecked);
        assert_eq!(obs.value, None);
        assert_eq!(obs.detail, "");
    }

    // Upstream `Inspection.ok` is a plain AND over "state is not error" on both sides.
    #[test]
    fn inspection_ok_tolerates_every_non_error_state() {
        let ok = Inspection {
            version: present("9.8.7"),
            signer: Observation::not_checked(),
        };
        assert!(ok.ok());
        let unchecked = Inspection {
            version: Observation::not_checked(),
            signer: Observation::not_checked(),
        };
        assert!(unchecked.ok());
    }

    #[test]
    fn inspection_ok_is_false_when_version_state_is_error() {
        let insp = Inspection {
            version: errored("boom"),
            signer: present("Developer ID"),
        };
        assert!(!insp.ok());
    }

    #[test]
    fn inspection_ok_is_false_when_signer_state_is_error() {
        let insp = Inspection {
            version: present("9.8.7"),
            signer: errored("boom"),
        };
        assert!(!insp.ok());
    }

    // test_resolver_app.py::test_probe_without_liveness_source_is_all_not_checked
    #[test]
    fn probe_without_liveness_source_is_all_not_checked() {
        let probe = Probe {
            running: Observation::not_checked(),
            answering: Observation::not_checked(),
            endpoint: Observation::not_checked(),
        };
        assert_eq!(probe.running.state, CheckState::NotChecked);
        assert_eq!(probe.answering.state, CheckState::NotChecked);
        assert_eq!(probe.endpoint.state, CheckState::NotChecked);
    }

    // test_resolver_app.py::test_probe_local_reads_pid_and_endpoint_but_never_connects
    // (field shapes and values a local-effort probe carries back).
    #[test]
    fn probe_fields_carry_values_verbatim() {
        let probe = Probe {
            running: Observation {
                state: CheckState::Present,
                value: Some(true),
                detail: String::new(),
            },
            answering: Observation::not_checked(),
            endpoint: present("http://127.0.0.1:1/mcp"),
        };
        assert_eq!(probe.running.value, Some(true));
        assert_eq!(
            probe.endpoint.value.as_deref(),
            Some("http://127.0.0.1:1/mcp")
        );
        assert_eq!(probe.answering.state, CheckState::NotChecked);
    }

    #[test]
    fn probe_deadline_default_matches_upstream() {
        assert_eq!(DEFAULT_PROBE_DEADLINE_S, 3.0);
    }

    // Upstream `runtime_checkable` Protocols accept any duck-typed implementation;
    // trait objects are the Rust analogue, so dispatch through `dyn` here.
    struct SyntheticResolver;

    impl Resolver for SyntheticResolver {
        fn name(&self) -> &str {
            "synthetic"
        }

        fn locate(&self, _ctx: Option<&LookupContext>) -> Resolution {
            Resolution {
                kind: ResolutionKind::Missing,
                candidates: Vec::new(),
            }
        }

        fn inspect(&self, _res: &Resolution, _ctx: Option<&LookupContext>) -> Inspection {
            Inspection {
                version: Observation::not_checked(),
                signer: Observation::not_checked(),
            }
        }
    }

    impl Probeable for SyntheticResolver {
        fn probe(&self, _res: &Resolution, effort: Effort, deadline_s: f64) -> Probe {
            assert_eq!(effort, Effort::Network);
            assert_eq!(deadline_s, DEFAULT_PROBE_DEADLINE_S);
            Probe {
                running: Observation::not_checked(),
                answering: Observation::not_checked(),
                endpoint: Observation::not_checked(),
            }
        }
    }

    #[test]
    fn resolver_protocol_dispatches_name_locate_and_inspect() {
        let resolver: &dyn Resolver = &SyntheticResolver;
        assert_eq!(resolver.name(), "synthetic");
        assert_eq!(resolver.locate(None).kind, ResolutionKind::Missing);
        let resolution = resolver.locate(None);
        // The synthetic inspect tier returns all-not_checked, and upstream
        // `Inspection.ok` is true for every non-error state, so dispatch is
        // asserted on the returned observations rather than the boolean.
        let inspection = resolver.inspect(&resolution, None);
        assert_eq!(inspection.version.state, CheckState::NotChecked);
        assert_eq!(inspection.signer.state, CheckState::NotChecked);
    }

    #[test]
    fn probeable_accepts_effort_and_deadline() {
        let resolver: &dyn Probeable = &SyntheticResolver;
        let resolution = resolver.locate(None);
        let probe = resolver.probe(&resolution, Effort::Network, DEFAULT_PROBE_DEADLINE_S);
        assert_eq!(probe.running.state, CheckState::NotChecked);
    }
}
