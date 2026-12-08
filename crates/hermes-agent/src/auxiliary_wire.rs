//! Message hygiene at the resolved auxiliary client boundary.
//!
//! PARITY: `agent/auxiliary_wire.py` @ a6d60ed (whole module, 33 LOC).
//!
//! The Python helpers delegate to `shape_wire_carriers` and
//! `ChatCompletionsTransport.convert_messages`. Rust collapses the parts those
//! delegates use at this boundary — the route's carrier set and the strict
//! message sanitizer — into this leaf module. Durable history is never
//! mutated: a wire copy is returned. Native Messages/Responses adapters keep
//! their reasoning sidecars because the guard only accepts a real Chat
//! Completions SDK client.

use hermes_providers::{ChatCompletionsProvider, Provider};
use hermes_utils::{base_url_host_matches, base_url_hostname};
use serde_json::{Map, Value};

/// The resolved client at the auxiliary wire boundary.
///
/// PARITY: the `isinstance(client, (OpenAI, AsyncOpenAI))` guard (line 15).
/// Rust uses the concrete chat-completions transport as the real SDK client;
/// native adapter replay is the other variant.
pub enum AuxiliaryWireClient<'a> {
    ChatCompletions(&'a ChatCompletionsProvider),
    NativeAdapter,
}

const REASONING_KEYS: &[&str] = &["reasoning_content", "reasoning", "reasoning_details"];
const REASONING_DETAILS: &str = "reasoning_details";

/// PARITY: `_STRIP_MSG_KEYS` (upstream `agent/transports/chat_completions.py`
/// lines 40-47) plus the `_`-prefixed scaffolding keys dropped by
/// `_sanitize_message`.
const STRIP_MSG_KEYS: &[&str] = &[
    "codex_reasoning_items",
    "codex_message_items",
    "tool_name",
    "effect_disposition",
    "timestamp",
    "platform_message_id",
    "message_id",
    "api_content",
    "anthropic_content_blocks",
    "bedrock_content_blocks",
    "message_uid",
    "data_use",
];

const NO_CARRIERS: &[&str] = &[];
const DEFAULT_CARRIERS: &[&str] = &["reasoning_content"];
const LOCAL_CARRIERS: &[&str] = &["reasoning_content", "reasoning"];
const ALL_CARRIERS: &[&str] = &["reasoning_content", "reasoning", "reasoning_details"];
const VENDOR_CARRIERS: &[&str] = &["reasoning_content", "reasoning_details"];

/// Route-scoped reasoning carriers.
///
/// PARITY: `_wire_reasoning_carriers` /
/// `message_sanitization.route_reasoning_carriers` (`_REASONING_CARRIER_ROUTES`,
/// upstream lines 692-710). Strict schemas read none; OpenRouter-format
/// gateways read all three; vendors documenting `reasoning_details` read two;
/// a local server reads the two string carriers; any other route reads only
/// `reasoning_content`.
fn reasoning_carriers(base_url: &str) -> &'static [&'static str] {
    const STRICT_HOSTS: &[&str] = &[
        "mistral.ai",
        "groq.com",
        "cerebras.ai",
        "sambanova.ai",
        "hunyuan.cloud.tencent.com",
    ];
    const ALL_HOSTS: &[&str] = &[
        "openrouter.ai",
        "kilo.ai",
        "ai-gateway.vercel.sh",
        "nousresearch.com",
    ];
    const VENDOR_HOSTS: &[&str] = &[
        "novita.ai",
        "tokenhub.tencentmaas.com",
        "tokenhub-intl.tencentcloudmaas.com",
        "minimax.io",
        "minimaxi.com",
    ];
    const LOCAL_HOSTS: &[&str] = &["ollama.com", "upstage.ai"];

    if STRICT_HOSTS
        .iter()
        .any(|host| base_url_host_matches(base_url, host))
    {
        return NO_CARRIERS;
    }
    // Fireworks' schema accepts only `reasoning_content`.
    if base_url_host_matches(base_url, "fireworks.ai") {
        return DEFAULT_CARRIERS;
    }
    if ALL_HOSTS
        .iter()
        .any(|host| base_url_host_matches(base_url, host))
    {
        return ALL_CARRIERS;
    }
    if VENDOR_HOSTS
        .iter()
        .any(|host| base_url_host_matches(base_url, host))
    {
        return VENDOR_CARRIERS;
    }
    if LOCAL_HOSTS
        .iter()
        .any(|host| base_url_host_matches(base_url, host))
        || is_local_endpoint(base_url)
    {
        return LOCAL_CARRIERS;
    }
    DEFAULT_CARRIERS
}

/// Conservative form of upstream `is_local_endpoint`: loopback, unqualified
/// names and `.local` LAN names. Hosts that need IP-range classification fall
/// through to the default route.
fn is_local_endpoint(base_url: &str) -> bool {
    let host = base_url_hostname(base_url).to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
        || host.ends_with(".local")
        || (!host.contains('.') && !host.contains(':'))
}

fn is_native_assistant_record(detail: &Value) -> bool {
    detail
        .as_object()
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.ends_with(".native_assistant"))
}

fn empty_tool_calls(value: &Value) -> bool {
    value.is_null() || value.as_array().is_some_and(Vec::is_empty)
}

/// PARITY: `_sanitize_message` (upstream lines 389-460) and the private-carrier
/// half of `_shape` (`reasoning_carriers.py` lines 190-220).
fn sanitize_message(message: &Value, carriers: &[&str]) -> Value {
    let Some(map) = message.as_object() else {
        return message.clone();
    };
    let role = map.get("role").and_then(Value::as_str).unwrap_or("");
    let keep_reasoning_details = carriers.contains(&REASONING_DETAILS);
    let mut out = Map::new();
    for (key, value) in map {
        if STRIP_MSG_KEYS.contains(&key.as_str()) || key.starts_with('_') {
            continue;
        }
        if role == "assistant"
            && REASONING_KEYS.contains(&key.as_str())
            && !carriers.contains(&key.as_str())
        {
            continue;
        }
        if role == "tool" && key == "name" {
            continue;
        }
        if role == "assistant" && key == "tool_calls" && empty_tool_calls(value) {
            continue;
        }
        if role == "assistant" && key == REASONING_DETAILS {
            let Some(details) = value.as_array() else {
                continue;
            };
            let kept: Vec<Value> = details
                .iter()
                .filter(|detail| !is_native_assistant_record(detail))
                .cloned()
                .collect();
            if !keep_reasoning_details || kept.is_empty() {
                continue;
            }
            out.insert(key.clone(), Value::Array(kept));
            continue;
        }
        out.insert(key.clone(), value.clone());
    }
    Value::Object(out)
}

/// PARITY: `prepare_chat_messages` (upstream lines 8-24).
///
/// A native adapter receives its kwargs unchanged; a real Chat Completions
/// client receives a wire copy with strict-provider scaffolding and unread
/// reasoning carriers removed. The caller's durable history stays intact.
pub fn prepare_chat_messages(
    client: &AuxiliaryWireClient<'_>,
    kwargs: &Map<String, Value>,
) -> Map<String, Value> {
    let Some(messages) = kwargs.get("messages") else {
        return kwargs.clone();
    };
    let AuxiliaryWireClient::ChatCompletions(transport) = client else {
        return kwargs.clone();
    };
    let Some(messages) = messages.as_array() else {
        return kwargs.clone();
    };
    let carriers = reasoning_carriers(transport.profile().base_url.as_str());
    let mut wire = kwargs.clone();
    wire.insert(
        "messages".into(),
        Value::Array(messages.iter().map(|message| sanitize_message(message, carriers)).collect()),
    );
    wire
}

/// PARITY: `relay_chat_metadata` (upstream lines 27-33). Relay intercepts
/// `client.chat.completions.create`, so an auxiliary attempt is always
/// labelled as chat completions even when the adapter speaks another wire.
pub fn relay_chat_metadata(metadata: &Map<String, Value>) -> Map<String, Value> {
    let mut relayed = metadata.clone();
    relayed.insert("api_mode".into(), Value::from("chat_completions"));
    relayed
}
