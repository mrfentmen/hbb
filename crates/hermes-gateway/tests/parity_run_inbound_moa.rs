//! Parity tests for `gateway/run_inbound_moa.py` @ a6d60ed, mirroring
//! `tests/gateway/test_local_moa_routing.py`, `test_messaging_moa_admission.py` and
//! `test_moa_one_shot_restore.py`. Runner seams are recorded here; the handler is production code.

use std::any::Any;
use std::sync::Arc;

use serde_json::{json, Value};

use hermes_gateway::run_inbound_moa::{
    run_inbound_moa, LocalPolicy, MoaEvent, MoaHost, MoaSource, DEFAULT_MOA_PRESET,
    MOA_MANAGED_SESSION, MOA_PREPARE_FAILED, MOA_USAGE,
};

#[derive(Default)]
struct FakeEvent {
    args: String,
    text: String,
    message_id: String,
    moa_preset: Option<String>,
}

impl MoaEvent for FakeEvent {
    fn command_args(&self) -> &str {
        &self.args
    }

    fn message_id(&self) -> &str {
        &self.message_id
    }

    fn set_text(&mut self, text: String) {
        self.text = text;
    }

    fn set_moa_preset(&mut self, preset: String) {
        self.moa_preset = Some(preset);
    }
}

struct FakeSource {
    platform: &'static str,
}

impl MoaSource for FakeSource {
    fn platform(&self) -> &str {
        self.platform
    }
}

struct FakeHost {
    preset: Result<String, String>,
    policy: Option<LocalPolicy>,
    sink_active: bool,
    managed: bool,
    rebind_ok: bool,
    admitted: bool,
    fail_at: Option<&'static str>,
    calls: Vec<&'static str>,
    rebind: Option<Value>,
    arm_override: Option<Value>,
}

fn host() -> FakeHost {
    FakeHost {
        preset: Ok("review".to_owned()),
        policy: None,
        sink_active: false,
        managed: false,
        rebind_ok: true,
        admitted: false,
        fail_at: None,
        calls: Vec::new(),
        rebind: None,
        arm_override: None,
    }
}

fn event(args: &str) -> FakeEvent {
    FakeEvent {
        args: args.to_owned(),
        text: String::new(),
        message_id: "m1".to_owned(),
        moa_preset: None,
    }
}

impl MoaHost for FakeHost {
    fn default_preset(&self) -> Result<String, String> {
        self.preset.clone()
    }

    fn policy_for_source(&self, _source: &dyn MoaSource) -> Option<LocalPolicy> {
        self.policy.clone()
    }

    fn command_sink_active(&self) -> bool {
        self.sink_active
    }

    fn policy_is_managed(&self, _policy: &LocalPolicy) -> bool {
        self.managed
    }

    fn rebind_model_override(&mut self, _message_id: &str, model_override: &Value) -> bool {
        self.calls.push("rebind");
        self.rebind = Some(model_override.clone());
        self.rebind_ok
    }

    fn command_turn_admitted(&self, _event: &dyn MoaEvent, _session_key: &str) -> bool {
        self.admitted
    }

    fn claim_one_turn_restore(&mut self, _session_key: &str) -> Result<(), String> {
        self.calls.push("claim");
        if self.fail_at == Some("claim") {
            return Err("claim failed".to_owned());
        }
        Ok(())
    }

    fn set_model_override(
        &mut self,
        _session_key: &str,
        model_override: Value,
    ) -> Result<(), String> {
        self.calls.push("set_override");
        self.arm_override = Some(model_override);
        if self.fail_at == Some("set_override") {
            return Err("override failed".to_owned());
        }
        Ok(())
    }

    fn evict_cached_agent(&mut self, _session_key: &str) -> Result<(), String> {
        self.calls.push("evict");
        if self.fail_at == Some("evict") {
            return Err("evict failed".to_owned());
        }
        Ok(())
    }
}

fn moa_override(preset: &str) -> Value {
    json!({
        "provider": "moa",
        "model": preset,
        "base_url": "moa://local",
        "api_key": "moa-virtual-provider",
        "api_mode": "chat_completions",
    })
}

#[test]
fn empty_prompt_returns_usage_without_binding_a_preset() {
    let mut h = host();
    let mut ev = event("   ");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "telegram" },
        "agent:main:telegram:dm:1",
    );
    assert_eq!(outcome, (true, Some(MOA_USAGE.to_owned())));
    assert!(h.calls.is_empty());
    assert_eq!(ev.text, "");
    assert_eq!(ev.moa_preset, None);
}

#[test]
fn messaging_turn_carries_preset_on_its_own_admission() {
    let mut h = host();
    h.admitted = true;
    let mut ev = event("compare the options");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "telegram" },
        "agent:main:telegram:dm:1",
    );
    assert_eq!(outcome, (false, None));
    assert_eq!(ev.text, "compare the options");
    assert_eq!(ev.moa_preset.as_deref(), Some("review"));
    assert!(h.calls.is_empty()); // no one-turn session override was armed
}

#[test]
fn messaging_fallback_arms_one_shot_restore_before_eviction() {
    let mut h = host();
    let mut ev = event("  compare the options  ");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "telegram" },
        "agent:main:telegram:dm:1",
    );
    assert_eq!(outcome, (false, None));
    assert_eq!(ev.text, "compare the options");
    assert_eq!(ev.moa_preset, None);
    assert_eq!(h.calls, vec!["claim", "set_override", "evict"]);
    assert_eq!(h.arm_override, Some(moa_override("review")));
}

#[test]
fn arming_failure_reports_prepare_failed_and_stops() {
    let mut h = host();
    h.fail_at = Some("set_override");
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "telegram" },
        "agent:main:telegram:dm:1",
    );
    assert_eq!(outcome, (true, Some(MOA_PREPARE_FAILED.to_owned())));
    assert_eq!(h.calls, vec!["claim", "set_override"]);
    assert_eq!(ev.text, "compare");
    assert_eq!(ev.moa_preset, None);
}

#[test]
fn unreadable_config_falls_back_to_the_built_in_preset() {
    let mut h = host();
    h.preset = Err("config unreadable".to_owned());
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "telegram" },
        "agent:main:telegram:dm:1",
    );
    assert_eq!(outcome, (false, None));
    assert_eq!(h.arm_override, Some(moa_override(DEFAULT_MOA_PRESET)));
}

#[test]
fn local_source_never_takes_the_messaging_admission() {
    let mut h = host();
    h.admitted = true; // the guard in admit_moa_turn still refuses a LOCAL source
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "local" },
        "agent:main:local:gui",
    );
    assert_eq!(outcome, (false, None));
    assert_eq!(h.calls, vec!["claim", "set_override", "evict"]);
    assert_eq!(ev.moa_preset, None);
}

#[test]
fn local_slash_exec_on_managed_session_is_refused() {
    let mut h = host();
    h.policy = Some(Arc::new(()));
    h.sink_active = true;
    h.managed = true;
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "local" },
        "agent:main:local:gui",
    );
    assert_eq!(outcome, (true, Some(MOA_MANAGED_SESSION.to_owned())));
    assert!(h.calls.is_empty());
    assert_eq!(ev.text, ""); // no admission and no rebound execution
}

#[test]
fn local_slash_exec_on_other_sessions_passes_the_command_through() {
    let mut h = host();
    h.policy = Some(Arc::new(()));
    h.sink_active = true;
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "local" },
        "agent:main:local:gui",
    );
    assert_eq!(outcome, (false, None));
    assert!(h.calls.is_empty());
    assert_eq!(ev.text, "");
}

#[test]
fn local_raw_turn_rebinds_only_its_execution() {
    let mut h = host();
    h.policy = Some(Arc::new(()));
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "local" },
        "agent:main:local:gui",
    );
    assert_eq!(outcome, (false, None));
    assert_eq!(h.calls, vec!["rebind"]);
    assert_eq!(h.rebind, Some(json!({ "model": "review", "provider": "moa" })));
    assert_eq!(ev.text, "compare");
    assert_eq!(h.arm_override, None);
}

#[test]
fn local_rebind_failure_reports_prepare_failed() {
    let mut h = host();
    h.policy = Some(Arc::new(()));
    h.rebind_ok = false;
    let mut ev = event("compare");
    let outcome = run_inbound_moa(
        &mut h,
        &mut ev,
        &FakeSource { platform: "local" },
        "agent:main:local:gui",
    );
    assert_eq!(outcome, (true, Some(MOA_PREPARE_FAILED.to_owned())));
    assert_eq!(h.calls, vec!["rebind"]);
    assert_eq!(ev.text, "");
}
