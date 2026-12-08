//! Row parity: `tests.tools.test_voice_credential_pool_resolution` @ a6d60ed.
//!
//! Mirrors every upstream case through the real
//! `hermes_tools::tool_backend_helpers::resolve_provider_secret_full`:
//! pool fallback per provider, pool-read failure degrading to `""`, env
//! winning over the pool, caller `env_getter` consulted, config winning over
//! both, multiplex scope authoritative (hit + miss), and the `custom:<name>`
//! second pool key.
//!
//! Seam notes: `multiplex_active` + `scope_value` stand in for
//! `agent.secret_scope`, `pool_loader` for `agent.credential_pool.load_pool`
//! (a loader `Err` IS the upstream "disk error" branch — the resolver still
//! returns `""`), and env reads for `hermes_cli.config.get_env_value`.
//! The speech-crate wiring (`speech.transcription` delegating to the shared
//! resolver) lives outside this crate; its shape is pinned by the existing
//! `resolve_openai_audio_api_key` parity tests.

use std::sync::{Mutex, MutexGuard};

use hermes_tools::tool_backend_helpers::{resolve_provider_secret_full, EnvGetter};

static ENV_LOCK: Mutex<()> = Mutex::new(());

/// Holds the env lock and restores every touched variable on drop.
struct EnvGuard {
    _guard: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn lock(vars: &[&'static str]) -> Self {
        let guard = ENV_LOCK.lock().unwrap();
        let mut saved = Vec::with_capacity(vars.len());
        for var in vars {
            saved.push((*var, std::env::var(var).ok()));
            std::env::remove_var(var);
        }
        EnvGuard { _guard: guard, saved }
    }

    fn with_env(mut self, key: &'static str, value: &str) -> Self {
        std::env::set_var(key, value);
        self.saved.push((key, Some(value.to_string())));
        self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        // Restore the FIRST saved value per key (the pre-test original
        // recorded by `lock`); later `with_env` entries for the same key
        // are test-local noise.
        let mut seen = std::collections::HashSet::new();
        for (key, value) in &self.saved {
            if seen.insert(*key) {
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

const VOICE_VARS: &[&'static str] = &[
    "GROQ_API_KEY",
    "MISTRAL_API_KEY",
    "ELEVENLABS_API_KEY",
    "DEEPINFRA_API_KEY",
    "MINIMAX_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "XAI_API_KEY",
    "OPENAI_API_KEY",
];

fn no_pool(
    env_var: &str,
    provider_id: &str,
    config_value: &str,
    env_getter: Option<&EnvGetter>,
) -> String {
    resolve_provider_secret_full(
        env_var,
        provider_id,
        config_value,
        env_getter,
        false,
        false,
        None,
        None,
    )
}

// ── Pool fallback ───────────────────────────────────────────────────────────

#[test]
fn pool_entry_resolves_when_env_empty() {
    // Upstream (parametrized over 8 providers): pool key resolves when env
    // is empty; other pool keys do not leak across providers.
    for (env_var, provider_id) in [
        ("GROQ_API_KEY", "groq"),
        ("MISTRAL_API_KEY", "mistral"),
        ("ELEVENLABS_API_KEY", "elevenlabs"),
        ("DEEPINFRA_API_KEY", "deepinfra"),
        ("MINIMAX_API_KEY", "minimax"),
        ("GEMINI_API_KEY", "gemini"),
        ("XAI_API_KEY", "xai"),
        ("OPENAI_API_KEY", "openai-api"),
    ] {
        let _guard = EnvGuard::lock(VOICE_VARS);
        let seen = std::cell::RefCell::new(Vec::new());
        let loader = |key: &str| -> Result<Option<String>, String> {
            seen.borrow_mut().push(key.to_string());
            if key == provider_id {
                Ok(Some(format!("pool-key-{provider_id}")))
            } else {
                Ok(None)
            }
        };
        let resolved = resolve_provider_secret_full(
            env_var,
            provider_id,
            "",
            None,
            false,
            false,
            None,
            Some(&loader),
        );
        assert_eq!(resolved, format!("pool-key-{provider_id}"));
        assert!(seen.borrow().contains(&provider_id.to_string()));
    }
}

#[test]
fn custom_pool_key_resolves_config_providers() {
    // Upstream: config.yaml `providers.<name>` entries pool under
    // `custom:<name>`; the second key is consulted on a first-key miss.
    let _guard = EnvGuard::lock(VOICE_VARS);
    let loader = |key: &str| -> Result<Option<String>, String> {
        Ok(key.strip_prefix("custom:").map(str::to_string))
    };
    let resolved = resolve_provider_secret_full(
        "MISTRAL_API_KEY",
        "mistral",
        "",
        None,
        false,
        false,
        None,
        Some(&loader),
    );
    assert_eq!(resolved, "mistral");
}

#[test]
fn pool_read_failure_never_raises() {
    // Upstream: a pool disk error degrades to "" (the `except Exception`
    // branch), it never propagates.
    let _guard = EnvGuard::lock(VOICE_VARS);
    let loader = |_: &str| -> Result<Option<String>, String> { Err("disk error".to_string()) };
    assert_eq!(
        resolve_provider_secret_full(
            "MISTRAL_API_KEY",
            "mistral",
            "",
            None,
            false,
            false,
            None,
            Some(&loader),
        ),
        ""
    );
}

// ── Env precedence ──────────────────────────────────────────────────────────

#[test]
fn env_wins_over_pool() {
    // Upstream: env set => pool never consulted (loader not called).
    let _guard = EnvGuard::lock(VOICE_VARS).with_env("ELEVENLABS_API_KEY", "env-key");
    let loader = |_: &str| -> Result<Option<String>, String> {
        panic!("pool must not be consulted when env is set")
    };
    assert_eq!(
        resolve_provider_secret_full(
            "ELEVENLABS_API_KEY",
            "elevenlabs",
            "",
            None,
            false,
            false,
            None,
            Some(&loader),
        ),
        "env-key"
    );
}

#[test]
fn env_getter_is_consulted() {
    // Upstream: callers pass their module-level get_env_value wrapper; it is
    // read when the raw env is empty.
    let _guard = EnvGuard::lock(&["GROQ_API_KEY"]);
    let getter = |name: &str| -> Option<String> {
        if name == "GROQ_API_KEY" {
            Some("dotenv-key".to_string())
        } else {
            None
        }
    };
    let loader = |_: &str| -> Result<Option<String>, String> { Ok(None) };
    assert_eq!(
        resolve_provider_secret_full(
            "GROQ_API_KEY",
            "groq",
            "",
            Some(&getter),
            false,
            false,
            None,
            Some(&loader),
        ),
        "dotenv-key"
    );
}

// ── Config precedence ───────────────────────────────────────────────────────

#[test]
fn config_value_wins_over_env_and_pool() {
    let _guard = EnvGuard::lock(&["MISTRAL_API_KEY"]).with_env("MISTRAL_API_KEY", "env-key");
    let loader = |_: &str| -> Result<Option<String>, String> { Ok(Some("pool-key".to_string())) };
    assert_eq!(
        resolve_provider_secret_full(
            "MISTRAL_API_KEY",
            "mistral",
            "cfg-key",
            None,
            false,
            false,
            None,
            Some(&loader),
        ),
        "cfg-key"
    );
}

// ── Multiplex scope ─────────────────────────────────────────────────────────

#[test]
fn scope_value_wins() {
    // Upstream: under multiplexing the profile scope is authoritative.
    let _guard = EnvGuard::lock(&["MISTRAL_API_KEY"])
        .with_env("MISTRAL_API_KEY", "sk-other-profile");
    let loader = |_: &str| -> Result<Option<String>, String> {
        panic!("pool must not be consulted under multiplexing")
    };
    assert_eq!(
        resolve_provider_secret_full(
            "MISTRAL_API_KEY",
            "mistral",
            "",
            None,
            false,
            true,
            Some("sk-this-profile"),
            Some(&loader),
        ),
        "sk-this-profile"
    );
}

#[test]
fn scope_miss_does_not_fall_through_to_pool() {
    // Upstream: a scope miss under multiplexing returns "" — no pool borrow
    // from another profile.
    let _guard = EnvGuard::lock(&["MISTRAL_API_KEY"]);
    let loader = |_: &str| -> Result<Option<String>, String> { Ok(Some("pool-key".to_string())) };
    assert_eq!(
        resolve_provider_secret_full(
            "MISTRAL_API_KEY",
            "mistral",
            "",
            None,
            false,
            true,
            None,
            Some(&loader),
        ),
        ""
    );
}

// ── Existing shorthand keeps working without the new seams ──────────────────

#[test]
fn legacy_shorthand_ignores_pool_like_no_pool_turn() {
    // The pre-existing two-tier helper (env/getter only) is unchanged: with
    // no pool entries it resolves env, else "".
    let _guard = EnvGuard::lock(&["WHISPER_KEY"]).with_env("WHISPER_KEY", "env-key");
    assert_eq!(no_pool("WHISPER_KEY", "whisper", "", None), "env-key");
    let _guard = EnvGuard::lock(&["WHISPER_KEY"]);
    assert_eq!(no_pool("WHISPER_KEY", "whisper", "", None), "");
}
