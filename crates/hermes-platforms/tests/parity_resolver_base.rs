//! Parity tests for `hermes_platform/resolver/base.py` @ `a6d60ed`.
//!
//! Oracle: `base.py` itself (no dedicated upstream test file covers it;
//! `Probe.__bool__` behavior is pinned by
//! `tests/hermes_platform/test_resolver_app.py::test_probe_is_not_a_boolean`).
//! Each test below mirrors one observable clause: `Effort` spellings,
//! `Inspection.ok`, `Probe` field reads (never a boolean), and the
//! `Resolver` / `Probeable` call shapes including the `deadline_s = 3.0`
//! default. Doubles live in this file only, never in `src/`.

use hermes_platforms::resolver_base::{
    Effort, Inspection, Probe, Probeable, Resolver, DEFAULT_PROBE_DEADLINE_S,
};
use hermes_platforms::resolver_core::{
    Candidate, CheckState, Kind, LookupContext, Observation, Resolution,
};

// PARITY: base.py::Effort — values are exactly local/network/diagnostic.
#[test]
fn effort_spellings_match_upstream_values() {
    assert_eq!(Effort::Local.as_str(), "local");
    assert_eq!(Effort::Network.as_str(), "network");
    assert_eq!(Effort::Diagnostic.as_str(), "diagnostic");
    assert_ne!(Effort::Local, Effort::Network);
    assert_ne!(Effort::Network, Effort::Diagnostic);
}

fn present_str(value: &str) -> Observation<String> {
    Observation {
        state: CheckState::Present,
        value: Some(value.to_string()),
        detail: String::new(),
    }
}

fn error_str() -> Observation<String> {
    Observation {
        state: CheckState::Error,
        value: None,
        detail: "boom".to_string(),
    }
}

// PARITY: base.py::Inspection.ok — true unless either side errored.
#[test]
fn inspection_ok_unless_either_side_errored() {
    let ok = Inspection {
        version: present_str("9.8.7"),
        signer: Observation::not_checked(),
    };
    assert!(ok.ok);
    assert_eq!(ok.version.value.as_deref(), Some("9.8.7"));

    let version_error = Inspection {
        version: error_str(),
        signer: Observation::not_checked(),
    };
    assert!(!version_error.ok);

    let signer_error = Inspection {
        version: present_str("9.8.7"),
        signer: error_str(),
    };
    assert!(!signer_error.ok);

    let both_error = Inspection {
        version: error_str(),
        signer: error_str(),
    };
    assert!(!both_error.ok);
}

// PARITY: test_resolver_app.py::test_probe_is_not_a_boolean — a Probe is
// never a boolean; callers read .running/.answering explicitly. Rust has no
// implicit truthiness, so the parity pin is explicit field reads.
#[test]
fn probe_fields_read_explicitly_never_as_boolean() {
    let pr = Probe {
        running: Observation {
            state: CheckState::Present,
            value: Some(true),
            detail: String::new(),
        },
        answering: Observation::not_checked(),
        endpoint: present_str("http://127.0.0.1:1/mcp"),
    };
    assert_eq!(pr.running.state, CheckState::Present);
    assert_eq!(pr.running.value, Some(true));
    assert_eq!(pr.answering.state, CheckState::NotChecked);
    assert_eq!(pr.endpoint.value.as_deref(), Some("http://127.0.0.1:1/mcp"));
}

struct StubResolver {
    label: String,
}

impl Resolver for StubResolver {
    fn name(&self) -> &str {
        &self.label
    }

    fn locate(&self, _ctx: Option<&LookupContext>) -> Resolution {
        Resolution {
            kind: Kind::Missing,
            candidates: vec![Candidate {
                value: "thing".to_string(),
                source: "PATH".to_string(),
                present: false,
            }],
        }
    }

    fn inspect(&self, res: &Resolution, _ctx: Option<&LookupContext>) -> Inspection {
        if !res.found() {
            return Inspection {
                version: Observation::not_checked(),
                signer: Observation::not_checked(),
            };
        }
        Inspection {
            version: present_str("1.0"),
            signer: Observation::not_checked(),
        }
    }
}

// PARITY: base.py::Resolver — name/locate(ctx=None)/inspect(res, ctx=None).
#[test]
fn resolver_locate_inspect_roundtrip_with_ambient_ctx() {
    let r = StubResolver {
        label: "thing".to_string(),
    };
    assert_eq!(r.name(), "thing");
    let res = r.locate(None);
    assert_eq!(res.kind, Kind::Missing);
    assert_eq!(res.command(), None);
    let insp = r.inspect(&res, None);
    assert_eq!(insp.version.state, CheckState::NotChecked);
    assert_eq!(insp.signer.state, CheckState::NotChecked);
    assert!(insp.ok);
}

struct StubProbeable {
    inner: StubResolver,
    seen: std::cell::Cell<Option<(Effort, f64)>>,
}

impl Resolver for StubProbeable {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn locate(&self, ctx: Option<&LookupContext>) -> Resolution {
        self.inner.locate(ctx)
    }

    fn inspect(&self, res: &Resolution, ctx: Option<&LookupContext>) -> Inspection {
        self.inner.inspect(res, ctx)
    }
}

impl Probeable for StubProbeable {
    fn probe(&self, _res: &Resolution, effort: Effort, deadline_s: f64) -> Probe {
        self.seen.set(Some((effort, deadline_s)));
        Probe {
            running: Observation::not_checked(),
            answering: Observation::not_checked(),
            endpoint: Observation::not_checked(),
        }
    }
}

// PARITY: base.py::Probeable.probe(res, *, effort, deadline_s=3.0) — effort
// passes through verbatim and the default deadline is 3.0 s.
#[test]
fn probeable_receives_effort_and_default_deadline() {
    assert_eq!(DEFAULT_PROBE_DEADLINE_S, 3.0);
    let r = StubProbeable {
        inner: StubResolver {
            label: "thing".to_string(),
        },
        seen: std::cell::Cell::new(None),
    };
    let res = r.locate(None);
    let pr = r.probe(&res, Effort::Local, DEFAULT_PROBE_DEADLINE_S);
    assert_eq!(r.seen.get(), Some((Effort::Local, 3.0)));
    assert_eq!(pr.running.state, CheckState::NotChecked);
    assert_eq!(pr.answering.state, CheckState::NotChecked);
    assert_eq!(pr.endpoint.state, CheckState::NotChecked);

    let pr = r.probe(&res, Effort::Network, 0.5);
    assert_eq!(r.seen.get(), Some((Effort::Network, 0.5)));
    assert_eq!(pr.endpoint.state, CheckState::NotChecked);
}
