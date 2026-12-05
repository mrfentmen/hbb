//! ACP wire types (surface: `verification/acp-contract.md`; round-trip
//! fixtures: `verification/fixtures/acp/`). Struct fields use
//! `rename_all = "camelCase"`; enum literals match the wire exactly.
//! Unknown fields ride [`Extra`] through a round trip; unknown
//! tag/kind/status literals ride the `Unknown(String)` variants.
//! shortcut: a `#[serde(default)]` list field absent from the input
//! re-serializes as `[]`; upgrade to `Option<Vec<_>>` when a real
//! absent-vs-empty distinction is pinned.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Catch-all for fields the contract has not pinned: a map flattened into
/// the parent struct so unknown fields survive a parse/serialize round trip
/// instead of being dropped.
pub type Extra = Map<String, Value>;

/// Client capabilities (fixture sends `{}`; known fields not pin-cited —
/// TODO(contract): `agent-client-protocol==0.9.0` SDK schema).
pub type ClientCapabilities = Extra;

/// One advertised auth method (`authMethods`; contents TBD —
/// TODO(contract): `build_auth_methods()` not read in the pin tree,
/// acp-contract.md:36).
pub type AuthMethod = Extra;

/// One MCP server handle (fixture sends `[]`; entry shape TBD —
/// TODO(contract): `acp-fixture-tests.md` models/modes gap note).
pub type McpServer = Extra;

/// `authenticate` params: only a method id advertised in initialize is
/// acknowledged (acp-contract.md:37). Wire field name unobserved —
/// TODO(contract): SDK-derived; the real id rides `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticateParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `authenticate` result: shape not pin-cited — TODO(contract).
pub type AuthenticateResult = Extra;

/// Implementation identity (`clientInfo` / `agentInfo`;
/// ide-client-session.json).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Implementation {
    pub name: String,
    pub version: String,
}

/// `initialize` params (observed probe shapes,
/// `evals/acp_empty_session_wire.py:115-117` via the fixture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// TODO(contract): numeric value TBD against `acp.PROTOCOL_VERSION`;
    /// fixture uses `1` (verification/acp-fixture-tests.md).
    pub protocol_version: u32,
    pub client_capabilities: ClientCapabilities,
    pub client_info: Implementation,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `agentCapabilities` (acp-contract.md:36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilities {
    #[serde(default)]
    pub load_session: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_capabilities: Option<PromptCapabilities>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_capabilities: Option<SessionCapabilities>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Prompt capabilities (fixture: `{"image": true}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptCapabilities {
    #[serde(default)]
    pub image: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Session capabilities (fixture: `{"fork":{}, "list":{}, "resume":{}}`;
/// payload shapes TODO(contract): SDK-derived).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCapabilities {
    #[serde(default)]
    pub fork: Extra,
    #[serde(default)]
    pub list: Extra,
    #[serde(default)]
    pub resume: Extra,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `initialize` result (acp-contract.md:36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    /// TODO(contract): see [`InitializeParams::protocol_version`].
    pub protocol_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_info: Option<Implementation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_capabilities: Option<AgentCapabilities>,
    #[serde(default)]
    pub auth_methods: Vec<AuthMethod>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/new` params (fixture; `evals/acp_empty_session_wire.py:117`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionParams {
    pub cwd: String,
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One model row (`availableModels`; `modelId`+`name` observed in the
/// fixture — TODO(contract): entry shapes TBD, acp-fixture-tests.md).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub model_id: String,
    pub name: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Model state (fixture `models` object; shapes TBD — TODO(contract)).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelState {
    #[serde(default)]
    pub available_models: Vec<ModelInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_model: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One mode row (ids/names/descriptions verbatim from
/// `acp_adapter/modes.py:8-16`, fixture-proven).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMode {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Mode state (fixture `modes` object).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeState {
    pub current_mode_id: String,
    #[serde(default)]
    pub available_modes: Vec<SessionMode>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/new` result (acp-contract.md:38: session_id, models, modes,
/// field_meta — field_meta is not pin-cited and rides `extra`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionResult {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<ModelState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<ModeState>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/load` params. `session_id` is semantically required (unknown id
/// -> `None`, acp-contract.md:39); the remaining shape is not pin-cited —
/// TODO(contract): cwd/mcpServers derived from the standard load shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadSessionParams {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/load` result: `LoadSessionResponse | None` (acp-contract.md:39).
/// TODO(contract): field list not pin-cited; reuses the new-session shape
/// as the working assumption.
pub type LoadSessionResult = Option<NewSessionResult>;

/// `session/resume` params. `session_id` is semantically required (unknown
/// id falls back to a new session, acp-contract.md:40); the remaining shape
/// is not pin-cited — TODO(contract).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeSessionParams {
    pub session_id: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/resume` result (acp-contract.md:40: models, modes, field_meta —
/// field_meta not pin-cited, rides `extra`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeSessionResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<ModelState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<ModeState>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/fork` params (response proven at acp-contract.md:41; params
/// shape TODO(contract): sessionId derived).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkSessionParams {
    pub session_id: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/fork` result; failed fork returns `session_id: ""`
/// (acp-contract.md:41).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkSessionResult {
    pub session_id: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/list` params; `cursor` is a session id (acp-contract.md:42).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSessionsParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// One listed session. Shape not pin-cited — TODO(contract): sessionId
/// derived from the cursor semantics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/list` result. Page field names not pin-cited — TODO(contract):
/// `sessions`/`nextCursor` derived from ACP naming convention.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSessionsResult {
    #[serde(default)]
    pub sessions: Vec<SessionInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Prompt content block (fixture:
/// `{"type":"text","text":..}`, `{"type":"image","data":..,"mimeType":..}`).
/// The pin's `PromptBlock` union (content.py:11-14) also names audio,
/// resource, and embedded-resource blocks whose shapes are not pin-cited;
/// those deserialize into [`ContentBlock::Unknown`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContentBlock {
    Text {
        #[serde(rename = "type")]
        block_type: TextBlockTag,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    Image {
        #[serde(rename = "type")]
        block_type: ImageBlockTag,
        data: String,
        mime_type: String,
    },
    Unknown(Value),
}

/// `type` marker for [`ContentBlock::Text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextBlockTag {
    #[serde(rename = "text")]
    Text,
}

/// `type` marker for [`ContentBlock::Image`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageBlockTag {
    #[serde(rename = "image")]
    Image,
}

/// `session/prompt` params (fixture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptParams {
    pub session_id: String,
    pub prompt: Vec<ContentBlock>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Prompt stop reason; exactly the values in code
/// (acp-contract.md:43: end_turn, refusal, cancelled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    Refusal,
    Cancelled,
}

/// Token usage (fixture: `inputTokens`/`outputTokens`/`totalTokens`,
/// ide-client-session.json PromptResponse).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

/// `session/prompt` result (acp-contract.md:43).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResult {
    pub stop_reason: StopReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/cancel` params. Shape not pin-cited (notification; sets the
/// cancel event, this turn only — acp-contract.md:44) — TODO(contract):
/// sessionId derived from handler semantics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelParams {
    pub session_id: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Session settings methods (`session/set_model`, `session/set_mode`,
/// `set_config_option`; acp-contract.md:45-47). Shape not pin-cited —
/// TODO(contract): server.py:1091 settings block; option id/value ride
/// `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSettingsParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Session settings result: shape not pin-cited — TODO(contract).
pub type SessionSettingsResult = Extra;

/// Update tag literal; `agent_message_chunk` and `tool_call_update` are
/// pin-observed (both fixtures). The rest derive from contract prose
/// (agent message/thinking deltas, tool-call open/update/close, plan
/// updates — acp-contract.md:49-53) — TODO(contract): `agent_thought_chunk`
/// and the tool-call open literal not wire-observed; tool-call close is
/// modeled as `tool_call_update` with a terminal status. Unknown literals
/// (session info, usage updates) survive as
/// [`SessionUpdateTag::Unknown`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SessionUpdateTag {
    Known(KnownSessionUpdateTag),
    Unknown(String),
}

/// Pin-derived update tag literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownSessionUpdateTag {
    AgentMessageChunk,
    AgentThoughtChunk,
    ToolCall,
    ToolCallUpdate,
    Plan,
}

/// Content field of a [`SessionUpdate`]: a message/thinking chunk carries
/// one content block; a tool-call payload carries a list of tool-call
/// content entries (same wire key, different shape — distinguished
/// object-vs-array by the untagged match).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UpdateContent {
    Block(ContentBlock),
    Tool(Vec<ToolCallContent>),
}

/// Tool-call content entry (fixture:
/// `{"type":"content","content":{..}}`). Other entry shapes are not
/// pin-cited and fall to [`ToolCallContent::Unknown`] — TODO(contract).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolCallContent {
    Content {
        #[serde(rename = "type")]
        block_type: ContentEntryTag,
        content: ContentBlock,
    },
    Unknown(Value),
}

/// `type` marker for [`ToolCallContent::Content`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentEntryTag {
    #[serde(rename = "content")]
    Content,
}

/// One `session/update` payload AND the `toolCall` object of a permission
/// request (same wire shape: tag + flat fields; permission-denied.json
/// provenance `tool_call_payload`). Payload shapes the contract does not
/// pin (plan entries, session info, usage updates) ride `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdate {
    #[serde(rename = "sessionUpdate")]
    pub tag: SessionUpdateTag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToolKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ToolCallStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<UpdateContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<Value>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Tool kind; only `execute` is pin-observed (permission-denied.json). The
/// remaining literals are the standard ACP kind set — TODO(contract): not
/// wire-observed in the pin tree. Unknown literals survive as
/// [`ToolKind::Unknown`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolKind {
    Known(KnownToolKind),
    Unknown(String),
}

/// Pin-derived tool kind literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    Other,
}

/// Tool-call status; only `pending` is pin-observed
/// (permission-denied.json) — TODO(contract): remaining literals derived
/// from the standard ACP status set. Unknown literals survive as
/// [`ToolCallStatus::Unknown`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolCallStatus {
    Known(KnownToolCallStatus),
    Unknown(String),
}

/// Pin-derived tool-call status literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownToolCallStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

/// `session/update` notification params (acp-contract.md:49-53; fixture
/// ide-client-session.json).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdateParams {
    pub session_id: String,
    pub update: SessionUpdate,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Permission option kind; every literal pin-observed
/// (permission-denied.json / permissions.py:12-51).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOptionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

/// One offered permission option (fixture order: optionId, kind, name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    pub kind: PermissionOptionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/request_permission` params (fixture; direction agent -> client,
/// permissions.py:89-90).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionParams {
    pub session_id: String,
    pub tool_call: SessionUpdate,
    pub options: Vec<PermissionOption>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Client outcome kind; both literals pin-observed
/// (permission-denied.json reply + fail-closed cases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionOutcomeKind {
    Selected,
    Cancelled,
}

/// Client reply outcome (fixture:
/// `{"outcome":"selected","optionId":"deny","kind":"reject_once"}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOutcome {
    pub outcome: PermissionOutcomeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PermissionOptionKind>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `session/request_permission` result (fixture client_reply).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionResult {
    pub outcome: PermissionOutcome,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Default for building `session/update` payloads field by field (server
/// modules): every field empty/None, `extra` empty.
impl Default for SessionUpdate {
    fn default() -> Self {
        SessionUpdate {
            tag: SessionUpdateTag::Unknown(String::new()),
            tool_call_id: None,
            title: None,
            kind: None,
            status: None,
            content: None,
            raw_input: None,
            extra: Extra::default(),
        }
    }
}

/// Default `PromptResult` (end_turn, no usage) for server envelope helpers.
impl Default for PromptResult {
    fn default() -> Self {
        PromptResult {
            stop_reason: StopReason::EndTurn,
            usage: None,
            extra: Extra::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Typed round trip: parse `original` into `T`, re-serialize, and
    /// require byte-identical JSON (field names AND field order).
    fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize>(original: &serde_json::Value) {
        let typed: T = serde_json::from_value(original.clone())
            .unwrap_or_else(|e| panic!("deserialize failed: {e}"));
        let back = serde_json::to_value(&typed).unwrap();
        assert_eq!(
            serde_json::to_string(&back).unwrap(),
            serde_json::to_string(original).unwrap(),
            "typed round trip changed the wire shape"
        );
    }

    #[test]
    fn initialize_params_wire_shape() {
        round_trip::<InitializeParams>(&json!({
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": {"name": "local-acp-probe", "version": "1"}
        }));
    }

    #[test]
    fn initialize_result_wire_shape() {
        round_trip::<InitializeResult>(&json!({
            "protocolVersion": 1,
            "agentInfo": {"name": "hermes-agent", "version": "0.23.6"},
            "agentCapabilities": {
                "loadSession": true,
                "promptCapabilities": {"image": true},
                "sessionCapabilities": {"fork": {}, "list": {}, "resume": {}}
            },
            "authMethods": []
        }));
    }

    #[test]
    fn authenticate_params_default_is_empty_object() {
        let p = AuthenticateParams {
            method: None,
            extra: Extra::default(),
        };
        assert_eq!(serde_json::to_value(&p).unwrap(), json!({}));
        round_trip::<AuthenticateParams>(&json!({"method": "env"}));
    }

    #[test]
    fn new_session_wire_shapes() {
        round_trip::<NewSessionParams>(&json!({
            "cwd": "/home/dev/project", "mcpServers": []
        }));
        round_trip::<NewSessionResult>(&json!({
            "sessionId": "9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77",
            "models": {
                "availableModels": [{"modelId": "fixture-model", "name": "fixture-model"}],
                "currentModel": "fixture-model"
            },
            "modes": {
                "currentModeId": "default",
                "availableModes": [
                    {"id": "default", "name": "Default", "description": "Ask before edits."}
                ]
            }
        }));
    }

    #[test]
    fn load_result_none_serializes_null() {
        let none: LoadSessionResult = None;
        assert_eq!(
            serde_json::to_value(&none).unwrap(),
            serde_json::Value::Null
        );
        let some: LoadSessionResult = Some(NewSessionResult {
            session_id: "s1".into(),
            models: None,
            modes: None,
            extra: Extra::default(),
        });
        assert_eq!(
            serde_json::to_value(&some).unwrap(),
            json!({"sessionId": "s1"})
        );
    }

    #[test]
    fn load_and_resume_params_require_session_id() {
        assert!(serde_json::from_value::<LoadSessionParams>(json!({"cwd": "/"})).is_err());
        assert!(serde_json::from_value::<ResumeSessionParams>(json!({})).is_err());
    }

    #[test]
    fn resume_result_wire_shape() {
        round_trip::<ResumeSessionResult>(&json!({
            "models": {"availableModels": [], "currentModel": "m"},
            "modes": {"currentModeId": "default", "availableModes": []}
        }));
    }

    #[test]
    fn fork_result_failed_fork_is_empty_session_id() {
        let f = ForkSessionResult {
            session_id: String::new(),
            extra: Extra::default(),
        };
        assert_eq!(serde_json::to_value(&f).unwrap(), json!({"sessionId": ""}));
    }

    #[test]
    fn list_wire_shapes() {
        round_trip::<ListSessionsParams>(&json!({"cursor": "s1"}));
        round_trip::<ListSessionsResult>(&json!({
            "sessions": [{"sessionId": "s1"}], "nextCursor": "s2"
        }));
    }

    #[test]
    fn prompt_wire_shapes() {
        round_trip::<PromptParams>(&json!({
            "sessionId": "9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77",
            "prompt": [
                {"type": "text", "text": "Describe this image."},
                {"type": "image", "data": "<BASE64>", "mimeType": "image/png"}
            ]
        }));
        for reason in ["end_turn", "refusal", "cancelled"] {
            round_trip::<PromptResult>(&json!({
                "stopReason": reason,
                "usage": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15}
            }));
        }
        assert_eq!(
            serde_json::to_value(StopReason::EndTurn).unwrap(),
            json!("end_turn")
        );
    }

    #[test]
    fn cancel_params_wire_shape() {
        round_trip::<CancelParams>(&json!({"sessionId": "s1"}));
    }

    #[test]
    fn settings_params_wire_shape() {
        round_trip::<SessionSettingsParams>(&json!({"sessionId": "s1", "modelId": "m"}));
    }

    #[test]
    fn permission_wire_shapes() {
        round_trip::<RequestPermissionParams>(&json!({
            "sessionId": "s1",
            "toolCall": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "perm-check-7",
                "title": "dangerous command: rm -rf /",
                "kind": "execute",
                "status": "pending",
                "content": [
                    {"type": "content", "content": {"type": "text", "text": "dangerous command\n$ rm -rf /"}}
                ],
                "rawInput": {"command": "rm -rf /", "description": "dangerous command"}
            },
            "options": [
                {"optionId": "allow_once", "kind": "allow_once", "name": "Allow once"},
                {"optionId": "allow_session", "kind": "allow_always", "name": "Allow for session"},
                {"optionId": "allow_always", "kind": "allow_always", "name": "Allow always"},
                {"optionId": "deny", "kind": "reject_once", "name": "Deny"},
                {"optionId": "deny_always", "kind": "reject_always", "name": "Deny always"}
            ]
        }));
        round_trip::<RequestPermissionResult>(
            &json!({"outcome": {"outcome": "selected", "optionId": "deny", "kind": "reject_once"}}),
        );
        round_trip::<RequestPermissionResult>(&json!({"outcome": {"outcome": "cancelled"}}));
    }

    #[test]
    fn session_update_message_chunk_wire_shape() {
        round_trip::<SessionUpdateParams>(&json!({
            "sessionId": "9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "Local fixture reply."}
            }
        }));
    }

    #[test]
    fn unknown_literals_survive_round_trip() {
        round_trip::<SessionUpdateTag>(&json!("session_info"));
        round_trip::<ToolKind>(&json!("mcp"));
        round_trip::<ToolCallStatus>(&json!("queued"));
        let update = SessionUpdate {
            tag: SessionUpdateTag::Unknown("usage_update".into()),
            tool_call_id: None,
            title: None,
            kind: None,
            status: None,
            content: None,
            raw_input: None,
            extra: Extra::default(),
        };
        assert_eq!(
            serde_json::to_value(&update).unwrap(),
            json!({"sessionUpdate": "usage_update"})
        );
    }

    #[test]
    fn unpinned_fields_survive_round_trip() {
        // An unpinned payload field (session-info shape) and an unpinned
        // content block type must both ride through untouched.
        round_trip::<SessionUpdate>(&json!({
            "sessionUpdate": "session_info",
            "cwd": "/home/dev/project"
        }));
        round_trip::<ContentBlock>(&json!({"type": "resource", "uri": "file:///x"}));
    }

    #[test]
    fn unpinned_content_block_types_do_not_misparse() {
        // An audio block (data+mimeType like an image) must not parse as an
        // image: the type tag discriminates.
        let block: ContentBlock =
            serde_json::from_value(json!({"type": "audio", "data": "x", "mimeType": "audio/wav"}))
                .unwrap();
        assert!(matches!(block, ContentBlock::Unknown(_)));
    }
}
