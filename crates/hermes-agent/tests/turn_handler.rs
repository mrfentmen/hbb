//! Integration tests for the real provider turn-handler seam
//! (`crates/hermes-agent/src/turn_handler.rs`).
//!
//! The transport doubles here are local TCP servers speaking minimal
//! OpenAI chat-completions SSE — allowed test doubles (RULES "No mock
//! code": tests only). No test in this file performs real network I/O;
//! the one live smoke is `#[ignore]`-gated behind an explicit credential.

use hermes_agent::event::AgentEvent;
use hermes_agent::turn::{TurnOutcome, TurnPhase};
use hermes_agent::turn_handler::{
    resolve_credential, AgentTurnHandler, CredentialSource, ProviderTurnHandler, SimpleTurnHandler,
    TurnHandlerError,
};
use hermes_providers::ProviderProfile;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

/// Serialize tests that mutate process-global state (`HERMES_HOME`, env
/// vars, the provider registry) — the crate-suite convention
/// (`AUXILIARY_ENV_MUTEX` et al.).
static ENV_MUTEX: Mutex<()> = Mutex::new(());

/// Isolate the credential store: point `HERMES_HOME` at a fresh temp dir so
/// the developer's real `~/.hermes/auth.json` is never read. Restores the
/// previous value on drop.
struct HermesHome {
    _previous: Option<std::ffi::OsString>,
    _dir: tempfile::TempDir,
}

impl HermesHome {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let previous = std::env::var_os("HERMES_HOME");
        unsafe { std::env::set_var("HERMES_HOME", dir.path()) };
        Self {
            _previous: previous,
            _dir: dir,
        }
    }
}

impl Drop for HermesHome {
    fn drop(&mut self) {
        match &self._previous {
            Some(value) => unsafe { std::env::set_var("HERMES_HOME", value) },
            None => unsafe { std::env::remove_var("HERMES_HOME") },
        }
    }
}

/// A fake API-key-shaped value. Its presence in any Debug/Display output is
/// a test failure everywhere it is used.
const FAKE_KEY: &str = "fake-key-value-hbb-123";

/// base64url (unpadded) of a JSON object, for hand-built JWT doubles.
fn crate_json_base64(value: &serde_json::Value) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string())
}

/// Write an auth store with one nous device_code pool entry at `path`.
fn write_pool_entry(path: &PathBuf, invoke_jwt: &str) {
    let store = serde_json::json!({
        "version": 1,
        "providers": {},
        "credential_pool": {
            "nous": [{
                "id": "pool-entry-1",
                "provider": "nous",
                "label": "device-code-label",
                "auth_type": "oauth",
                "priority": 0,
                "source": "device_code",
                "access_token": invoke_jwt,
                "scope": "inference:invoke",
                "expires_at": "2100-01-01T00:00:00Z"
            }]
        }
    });
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, store.to_string()).expect("write auth store");
}

/// Register a chat-completions profile retargeted at the local double, with
/// its key in the named env var. The env var is restored by the caller.
#[allow(dead_code)] // seam helper: used by the env-var run_turn test wave
fn register_double(name: &str, env_var: &str, address: &std::net::SocketAddr) {
    let mut profile = nous_profile_at(address);
    profile.name = name.into();
    profile.aliases = vec![];
    profile.env_vars = vec![env_var.into()];
    hermes_providers::register_provider(profile);
    unsafe { std::env::set_var(env_var, FAKE_KEY) };
}

/// Minimal OpenAI chat-completions SSE double: reads the request (headers +
/// body, contents ignored), then serves the given data frames and closes.
fn serve_sse(frames: &[String]) -> (std::net::SocketAddr, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let address = listener.local_addr().expect("local addr");
    let owned_frames = frames.to_vec();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("one request");
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = stream.read(&mut chunk).expect("read request");
            buffer.extend_from_slice(&chunk[..read]);
            if read == 0 || buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let mut response = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        );
        for frame in &owned_frames {
            response.push_str(&format!("data: {frame}\n\n"));
        }
        stream.write_all(response.as_bytes()).expect("write body");
    });
    (address, handle)
}

/// The registered builtin `nous` profile retargeted at the local double.
fn nous_profile_at(address: &std::net::SocketAddr) -> ProviderProfile {
    let mut profile = hermes_providers::get_provider_profile("nous").expect("nous profile");
    profile.base_url = format!("http://{address}/v1");
    profile
}

fn chat_frames(text_chunks: &[&str], usage: Option<serde_json::Value>) -> Vec<String> {
    let mut frames: Vec<String> = text_chunks
        .iter()
        .map(|text| serde_json::json!({"choices":[{"delta":{"content":text}}]}).to_string())
        .collect();
    let mut last = serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}]});
    if let Some(usage) = usage {
        last["usage"] = usage;
    }
    frames.push(last.to_string());
    frames.push("[DONE]".to_string());
    frames
}

// ── resolve_credential ─────────────────────────────────────────────────────

#[test]
fn resolve_credential_without_env_or_pool_is_no_credential() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
    let _home = HermesHome::new();
    // The fresh HERMES_HOME has no auth.json and no .env, so neither source
    // can resolve. A stale process-env NOUS_API_KEY would still win, so
    // prove the env arm off first.
    let previous = std::env::var_os("NOUS_API_KEY");
    unsafe { std::env::remove_var("NOUS_API_KEY") };

    let error = resolve_credential("nous").expect_err("nothing to resolve");

    assert!(
        matches!(error, TurnHandlerError::NoCredential { ref provider } if provider == "nous"),
        "unexpected error: {error:?}"
    );
    match previous {
        Some(value) => unsafe { std::env::set_var("NOUS_API_KEY", value) },
        None => unsafe { std::env::remove_var("NOUS_API_KEY") },
    }
}

#[test]
fn resolve_credential_prefers_the_profile_named_env_var() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
    let _home = HermesHome::new();
    let previous = std::env::var_os("NOUS_API_KEY");
    unsafe { std::env::set_var("NOUS_API_KEY", FAKE_KEY) };

    let source = resolve_credential("nous").expect("env credential resolves");

    assert_eq!(
        source,
        CredentialSource::Env {
            var: "NOUS_API_KEY".into()
        }
    );
    // The label never carries the value; no Debug/Display of the source or
    // any handler built from it may contain the fake key.
    assert!(!format!("{source:?}").contains(FAKE_KEY));
    match previous {
        Some(value) => unsafe { std::env::set_var("NOUS_API_KEY", value) },
        None => unsafe { std::env::remove_var("NOUS_API_KEY") },
    }
}

#[test]
fn resolve_credential_falls_back_to_the_pool_store_entry() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
    let home = HermesHome::new();
    let previous = std::env::var_os("NOUS_API_KEY");
    unsafe { std::env::remove_var("NOUS_API_KEY") };

    // A pool entry whose invoke JWT decodes with `inference:invoke` scope
    // and a far-future expiry: `runtime_api_key` returns it unchanged.
    let claims = serde_json::json!({"scope": "inference:invoke", "exp": 4_102_444_800i64});
    let payload = crate_json_base64(&claims);
    let invoke_jwt = format!("header.{payload}.signature");
    write_pool_entry(&home._dir.path().join("auth.json"), &invoke_jwt);

    let source = resolve_credential("nous").expect("pool credential resolves");

    let CredentialSource::Pool { path, entry_id } = &source else {
        panic!("expected a pool source, got {source:?}");
    };
    assert_eq!(entry_id, "pool-entry-1");
    assert!(path.starts_with(home._dir.path()));
    assert!(!format!("{source:?}").contains(FAKE_KEY));
    assert!(!invoke_jwt.contains(FAKE_KEY));
    match previous {
        Some(value) => unsafe { std::env::set_var("NOUS_API_KEY", value) },
        None => unsafe { std::env::remove_var("NOUS_API_KEY") },
    }
}

#[test]
fn handler_construction_carries_labels_only_and_errors_never_embed_credentials() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
    let _home = HermesHome::new();
    // Set the env var so the handler resolves a credential, then assert the
    // handler's Debug output (and every error variant's) never carries it.
    let previous = std::env::var_os("NOUS_API_KEY");
    unsafe { std::env::set_var("NOUS_API_KEY", FAKE_KEY) };

    let handler = ProviderTurnHandler::new("nous", "test-model").expect("handler builds");
    assert_eq!(handler.provider_name(), "nous");
    assert_eq!(handler.model(), "test-model");
    assert_eq!(
        handler.credential_source(),
        &CredentialSource::Env {
            var: "NOUS_API_KEY".into()
        }
    );
    assert!(!format!("{handler:?}").contains(FAKE_KEY));

    let errors = [
        TurnHandlerError::NoCredential {
            provider: "nous".into(),
        },
        TurnHandlerError::Provider {
            source: hermes_providers::ProviderError::Auth {
                provider: "nous".into(),
            },
        },
        TurnHandlerError::InvalidState("invalid state".into()),
    ];
    for error in &errors {
        assert!(!format!("{error:?}").contains(FAKE_KEY));
        assert!(!format!("{error}").contains(FAKE_KEY));
    }
    match previous {
        Some(value) => unsafe { std::env::set_var("NOUS_API_KEY", value) },
        None => unsafe { std::env::remove_var("NOUS_API_KEY") },
    }
}

// ── run_turn over the local SSE double ─────────────────────────────────────

#[test]
fn run_turn_streams_deltas_usage_and_completion_with_phase_transitions() {
    let (address, server) = serve_sse(&chat_frames(
        &["hello", " world"],
        Some(serde_json::json!({
            "prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5
        })),
    ));
    // Build through the public path with the double's base URL: the
    // test-only constructor is in the unit module; here the profile is
    // re-registered under a scratch name via the public registry seam.
    let mut profile = nous_profile_at(&address);
    profile.name = "hbb-turn-double".into();
    profile.aliases = vec![];
    profile.env_vars = vec!["HBB_TURN_DOUBLE_KEY".into()];
    hermes_providers::register_provider(profile.clone());
    hermes_providers::register_provider_factory("hbb-turn-double", |_| {
        Err(hermes_providers::ProviderError::Transport {
            provider: "hbb-turn-double".into(),
            message: "factory not used".into(),
        })
    });
    unsafe { std::env::set_var("HBB_TURN_DOUBLE_KEY", FAKE_KEY) };
    let mut handler = ProviderTurnHandler::new("hbb-turn-double", "test-model")
        .expect("handler builds over the double");
    unsafe { std::env::remove_var("HBB_TURN_DOUBLE_KEY") };

    let mut events = Vec::new();
    let snapshot = handler
        .run_turn("sess-1", "say hello", &mut |event| events.push(event))
        .expect("turn completes");
    server.join().expect("sse server thread");

    let types: Vec<&str> = events.iter().map(AgentEvent::event_type).collect();
    assert_eq!(
        types,
        [
            "turn.start",
            "message.delta",
            "message.delta",
            "usage",
            "message.complete",
            "turn.end",
        ]
    );
    let turn_id = events[0].turn_id().clone();
    assert_eq!(
        events[1],
        AgentEvent::MessageDelta {
            turn_id: turn_id.clone(),
            text: "hello".into(),
        }
    );
    assert_eq!(
        events[2],
        AgentEvent::MessageDelta {
            turn_id: turn_id.clone(),
            text: " world".into(),
        }
    );
    assert_eq!(
        events[3],
        AgentEvent::Usage {
            turn_id: turn_id.clone(),
            input_tokens: Some(3),
            output_tokens: Some(2),
        }
    );
    assert_eq!(
        events[4],
        AgentEvent::MessageComplete {
            turn_id: turn_id.clone(),
            text: "hello world".into(),
        }
    );
    assert_eq!(snapshot.outcome, TurnOutcome::Completed);
    assert_eq!(snapshot.phase, TurnPhase::Done);
    assert_eq!(snapshot.message_count, 1);
    assert!(!format!("{handler:?}").contains(FAKE_KEY));
}

#[test]
fn run_turn_reports_unbound_tool_calls_as_tool_start_then_tool_error() {
    let (address, server) = serve_sse(&[serde_json::json!({
        "choices":[{
            "delta":{"tool_calls":[{"index":0,"id":"call-1","function":{"name":"read_file","arguments":"{}"}}]},
            "finish_reason":"tool_calls"
        }]
    }).to_string(), "[DONE]".to_string()]);
    let mut profile = nous_profile_at(&address);
    profile.name = "hbb-tool-double".into();
    profile.aliases = vec![];
    profile.env_vars = vec!["HBB_TOOL_DOUBLE_KEY".into()];
    hermes_providers::register_provider(profile.clone());
    unsafe { std::env::set_var("HBB_TOOL_DOUBLE_KEY", FAKE_KEY) };
    let mut handler =
        ProviderTurnHandler::new("hbb-tool-double", "test-model").expect("handler builds");
    unsafe { std::env::remove_var("HBB_TOOL_DOUBLE_KEY") };

    let mut events = Vec::new();
    let error = handler
        .run_turn("sess-1", "read the file", &mut |event| events.push(event))
        .expect_err("tool execution is not bound");
    server.join().expect("sse server thread");

    assert!(
        matches!(error, TurnHandlerError::InvalidState(ref message) if message == "tool execution not bound"),
        "unexpected error: {error:?}"
    );
    let types: Vec<&str> = events.iter().map(AgentEvent::event_type).collect();
    assert_eq!(
        types,
        ["turn.start", "tool.start", "tool.error", "turn.end"]
    );
}

#[test]
fn run_turn_maps_provider_failures_to_typed_errors_without_credentials() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let address = listener.local_addr().expect("local addr");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("one request");
        let mut buffer = [0u8; 4096];
        let _ = stream.read(&mut buffer);
        stream
            .write_all(
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .expect("write failure response");
    });
    let mut profile = nous_profile_at(&address);
    profile.name = "hbb-auth-double".into();
    profile.aliases = vec![];
    profile.env_vars = vec!["HBB_AUTH_DOUBLE_KEY".into()];
    hermes_providers::register_provider(profile.clone());
    unsafe { std::env::set_var("HBB_AUTH_DOUBLE_KEY", FAKE_KEY) };
    let mut handler =
        ProviderTurnHandler::new("hbb-auth-double", "test-model").expect("handler builds");
    unsafe { std::env::remove_var("HBB_AUTH_DOUBLE_KEY") };

    let mut events = Vec::new();
    let error = handler
        .run_turn("sess-1", "hello", &mut |event| events.push(event))
        .expect_err("auth failure");
    server.join().expect("failure server thread");

    assert!(matches!(
        error,
        TurnHandlerError::Provider {
            source: hermes_providers::ProviderError::Auth { .. }
        }
    ));
    assert!(!format!("{error:?}").contains(FAKE_KEY));
    assert!(!format!("{error}").contains(FAKE_KEY));
    let types: Vec<&str> = events.iter().map(AgentEvent::event_type).collect();
    assert_eq!(types, ["turn.start", "error", "turn.end"]);
}

#[test]
fn run_turn_without_any_credential_fails_before_the_provider_call() {
    let _guard = ENV_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
    let _home = HermesHome::new();
    let previous = std::env::var_os("NOUS_API_KEY");
    unsafe { std::env::remove_var("NOUS_API_KEY") };

    let error = ProviderTurnHandler::new("nous", "test-model").expect_err("no credential");

    assert!(matches!(
        error,
        TurnHandlerError::NoCredential { ref provider } if provider == "nous"
    ));
    match previous {
        Some(value) => unsafe { std::env::set_var("NOUS_API_KEY", value) },
        None => unsafe { std::env::remove_var("NOUS_API_KEY") },
    }
}

#[test]
fn simple_turn_handler_returns_the_final_text_and_swallows_failures() {
    let (address, server) = serve_sse(&chat_frames(&["hi"], None));
    let mut profile = nous_profile_at(&address);
    profile.name = "hbb-simple-double".into();
    profile.aliases = vec![];
    profile.env_vars = vec!["HBB_SIMPLE_DOUBLE_KEY".into()];
    hermes_providers::register_provider(profile.clone());
    unsafe { std::env::set_var("HBB_SIMPLE_DOUBLE_KEY", FAKE_KEY) };
    let handler =
        ProviderTurnHandler::new("hbb-simple-double", "test-model").expect("handler builds");
    unsafe { std::env::remove_var("HBB_SIMPLE_DOUBLE_KEY") };
    let mut simple = AgentTurnHandler(Arc::new(Mutex::new(handler)));

    let text = SimpleTurnHandler::run_turn(&mut simple, "sess-1", "greet");

    assert_eq!(text, "hi");
    server.join().expect("sse server thread");
}

/// Budget evidence for the adapter seam: an exhausted budget is a typed
/// error, not a fake success. Uses the pool type directly (no network).
#[test]
fn turn_budget_stops_past_the_limit_with_a_typed_error() {
    let budget = hermes_agent::turn::TurnBudget {
        max_turns: 1,
        max_tool_calls: 0,
        max_tokens: None,
        timeout_ms: None,
        max_output_tokens: None,
        max_input_tokens: None,
    };
    let mut turn = hermes_agent::turn::TurnState::new("hello", budget);
    let mut events = Vec::new();
    hermes_agent::turn::TurnState::begin_provider_turn(&mut turn, &mut |event| events.push(event))
        .expect("first provider turn");
    let second = hermes_agent::turn::TurnState::begin_provider_turn(&mut turn, &mut |event| {
        events.push(event)
    });
    assert!(second.is_err());
    assert_eq!(
        turn.snapshot().outcome,
        TurnOutcome::BudgetExceeded(hermes_agent::turn::TurnStopReason::TurnLimit)
    );
    assert_eq!(events.len(), 1);
}

// ── live smoke for task 31 (#[ignore]; never runs in CI) ───────────────────

/// Live one-shot turn against the real Nous inference API.
///
/// Run by hand with a real key (task 31, live evidence):
///
/// ```text
/// NOUS_API_KEY=<key> cargo test -p hermes-agent \
///   --test turn_handler live_nous_turn_prints_event_names_and_final_text \
///   -- --ignored --nocapture
/// ```
///
/// Prints ONLY event names and the final text. The key is read from the
/// environment and never printed, logged, or embedded in an error.
#[test]
#[ignore = "live provider call; requires an explicit NOUS_API_KEY; never in CI"]
fn live_nous_turn_prints_event_names_and_final_text() {
    let key = match std::env::var("NOUS_API_KEY") {
        Ok(key) if !key.trim().is_empty() => key,
        _ => {
            eprintln!("live smoke skipped: NOUS_API_KEY not set");
            return;
        }
    };
    let _guard = ENV_MUTEX.lock().unwrap_or_else(PoisonError::into_inner);
    // Model from the environment so a runner without paid-tier access can
    // substitute a free-tier model id; default preserves the original pin.
    let model = std::env::var("HBB_LIVE_MODEL").unwrap_or_else(|_| "Hermes-4-453B".into());
    let mut handler = ProviderTurnHandler::new("nous", &model).expect("nous handler builds");
    let mut events = Vec::new();
    let snapshot = handler
        .run_turn("live-smoke", "Reply with exactly: ok", &mut |event| {
            events.push(event)
        })
        .expect("live turn completes");
    for event in &events {
        println!("{}", event.event_type());
    }
    if let Some(AgentEvent::MessageComplete { text, .. }) = events
        .iter()
        .find(|event| matches!(event, AgentEvent::MessageComplete { .. }))
    {
        println!("final text: {text}");
    }
    assert_eq!(snapshot.outcome, TurnOutcome::Completed);
    assert!(!format!("{handler:?}").contains(&key));
}
