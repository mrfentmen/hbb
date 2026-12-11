//! Parity tests for `tools/browser_vault_context.py` @ a6d60ed.
//!
//! Test doubles live in this file only (never in production code). No vault,
//! no browser, no network: backends are in-memory fakes behind the trait.

use std::cell::Cell;
use std::collections::HashMap;

use serde_json::Value;

use hermes_tools::browser_vault_context::{
    guard_plugin_errors, saved_origins, snapshot_refusal, write_backend_code, PluginBackendError,
    VaultBackend, VaultItemMeta,
};

fn meta(id: &str, kind: &str, origin: Option<&str>, allowed: &[&str]) -> VaultItemMeta {
    VaultItemMeta {
        id: id.to_string(),
        kind: kind.to_string(),
        origin: origin.map(str::to_string),
        allowed_origins: allowed.iter().map(|s| s.to_string()).collect(),
    }
}

/// In-memory backend double. `own_context` mirrors a backend with its own
/// `fill_context` (plugin/manager); `fail_enter` mirrors a plugin context
/// that fails to open.
struct FakeBackend {
    own_context: bool,
    fail_enter: bool,
    metas: HashMap<String, VaultItemMeta>,
    otp: Option<String>,
    writes: Cell<usize>,
}

impl FakeBackend {
    fn base(otp: Option<&str>) -> Self {
        Self {
            own_context: false,
            fail_enter: false,
            metas: HashMap::new(),
            otp: otp.map(str::to_string),
            writes: Cell::new(0),
        }
    }

    fn owned(metas: Vec<VaultItemMeta>, otp: Option<&str>) -> Self {
        Self {
            own_context: true,
            fail_enter: false,
            metas: metas.into_iter().map(|m| (m.id.clone(), m)).collect(),
            otp: otp.map(str::to_string),
            writes: Cell::new(0),
        }
    }
}

impl VaultBackend for FakeBackend {
    fn has_own_fill_context(&self) -> bool {
        self.own_context
    }

    fn get_meta(&self, handle: &str) -> Option<VaultItemMeta> {
        self.metas.get(handle).cloned()
    }

    fn resolve_otp(&self, handle: &str) -> Option<String> {
        self.metas.get(handle).and(self.otp.clone())
    }

    fn enter_fill_context(&self) -> Result<(), PluginBackendError> {
        if self.fail_enter {
            return Err(PluginBackendError::for_backend("fake"));
        }
        Ok(())
    }
}

fn parse(out: &str) -> Value {
    serde_json::from_str(out).expect("refusal must be JSON")
}

#[test]
fn saved_origins_prefers_allowed_list() {
    let m = meta("h", "login", Some("https://a.example"), &["https://a.example", "https://b.example"]);
    assert_eq!(saved_origins(&m), vec!["https://a.example", "https://b.example"]);
}

#[test]
fn saved_origins_falls_back_to_single_origin() {
    let m = meta("h", "login", Some("https://a.example"), &[]);
    assert_eq!(saved_origins(&m), vec!["https://a.example"]);
}

#[test]
fn saved_origins_empty_without_origin() {
    let m = meta("h", "login", None, &[]);
    assert!(saved_origins(&m).is_empty());
}

#[test]
fn base_backend_never_re_reads() {
    let backend = FakeBackend::base(None);
    let m = meta("h", "login", Some("https://a.example"), &[]);
    assert_eq!(snapshot_refusal(&backend, "h", &m, "https://evil.example"), None);
}

#[test]
fn own_context_passes_when_item_still_binds_origin() {
    let m = meta("h", "login", Some("https://a.example"), &["https://a.example", "https://b.example"]);
    let backend = FakeBackend::owned(vec![m.clone()], None);
    assert_eq!(snapshot_refusal(&backend, "h", &m, "https://b.example"), None);
}

#[test]
fn own_context_refuses_changed_item() {
    let old = meta("h", "login", Some("https://a.example"), &[]);
    let new = meta("h", "login", Some("https://other.example"), &[]);
    let backend = FakeBackend::owned(vec![new], None);
    let refusal = snapshot_refusal(&backend, "h", &old, "https://a.example").expect("must refuse");
    assert_eq!(refusal["success"], false);
    assert_eq!(refusal["error_type"], "origin_mismatch");
    assert_eq!(
        refusal["error"],
        "Refused: the saved item changed before the fill and no longer binds https://a.example. Nothing was resolved or written."
    );
}

#[test]
fn own_context_refuses_kind_change_and_missing_item() {
    let old = meta("h", "login", Some("https://a.example"), &[]);
    let changed_kind = meta("h", "payment", Some("https://a.example"), &[]);
    let backend = FakeBackend::owned(vec![changed_kind], None);
    let refusal = snapshot_refusal(&backend, "h", &old, "https://a.example").expect("must refuse");
    assert_eq!(refusal["error_type"], "origin_mismatch");

    let gone = FakeBackend::owned(vec![], None);
    let refusal = snapshot_refusal(&gone, "h", &old, "https://a.example").expect("must refuse");
    assert_eq!(refusal["error_type"], "origin_mismatch");
}

#[test]
fn write_backend_code_mints_and_writes_inside_context() {
    let m = meta("h", "login", Some("https://a.example"), &[]);
    let backend = FakeBackend::base(None);
    // Base backend holds no metadata read; resolve path needs the handle present.
    let backend = FakeBackend {
        metas: [("h".to_string(), m.clone())].into_iter().collect(),
        otp: Some("123456".to_string()),
        ..backend
    };
    let out = write_backend_code(&backend, "h", &m, "https://a.example", |code| {
        backend.writes.set(backend.writes.get() + 1);
        format!("filled:{code}")
    });
    assert_eq!(out.as_deref(), Some("filled:123456"));
    assert_eq!(backend.writes.get(), 1);
}

#[test]
fn write_backend_code_none_without_code() {
    let m = meta("h", "login", Some("https://a.example"), &[]);
    let backend = FakeBackend::owned(vec![m.clone()], None);
    let out = write_backend_code(&backend, "h", &m, "https://a.example", |_| "written".to_string());
    assert_eq!(out, None);
}

#[test]
fn write_backend_code_refuses_on_snapshot_mismatch() {
    let old = meta("h", "login", Some("https://a.example"), &[]);
    let new = meta("h", "login", Some("https://other.example"), &[]);
    let backend = FakeBackend::owned(vec![new], Some("123456"));
    let out = write_backend_code(&backend, "h", &old, "https://a.example", |_| {
        panic!("must not write after refusal")
    });
    let refusal = parse(&out.expect("refusal JSON"));
    assert_eq!(refusal["error_type"], "origin_mismatch");
}

#[test]
fn write_backend_code_none_when_context_fails_to_open() {
    let m = meta("h", "login", Some("https://a.example"), &[]);
    let backend = FakeBackend {
        fail_enter: true,
        ..FakeBackend::owned(vec![m.clone()], Some("123456"))
    };
    let out = write_backend_code(&backend, "h", &m, "https://a.example", |_| {
        panic!("must not write without a context")
    });
    assert_eq!(out, None);
}

#[test]
fn guard_passes_success_and_maps_plugin_failure() {
    assert_eq!(
        guard_plugin_errors(|| Ok("ok".to_string())),
        "ok"
    );
    let refusal = parse(&guard_plugin_errors(|| {
        Err(PluginBackendError::for_backend("fake"))
    }));
    assert_eq!(refusal["success"], false);
    assert_eq!(refusal["error_type"], "backend_unavailable");
    assert_eq!(refusal["error"], "The fake login backend failed.");
}
