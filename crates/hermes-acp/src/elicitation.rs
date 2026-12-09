//! A canonical `clarify` prompt in an ACP editor, answered through
//! `clarify.respond`.
//!
//! PARITY: `acp_adapter/elicitation.py` @ a6d60ed (whole module).
//! A client that advertises `elicitation.form` in `initialize` gets the
//! question as an `elicitation/create` form (free text or the offered
//! choices); any other client gets a permission card whose options are
//! the choices plus Skip.

use serde_json::{json, Map, Value};

use crate::types::{
    ContentBlock, KnownSessionUpdateTag, KnownToolCallStatus, PermissionOption,
    PermissionOptionKind, SessionUpdate, SessionUpdateTag, TextBlockTag, ToolCallStatus,
    UpdateContent,
};

/// The ACP elicitation method name.
///
/// PARITY: `ELICITATION_METHOD`.
pub const ELICITATION_METHOD: &str = "elicitation/create";

/// The permission-card option id that means "skip the question".
///
/// PARITY: `SKIP_OPTION`.
pub const SKIP_OPTION: &str = "skip";

fn obj(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

/// Whether the client supports form elicitation: under v1
/// `clientCapabilities` or v2 `capabilities`, an `elicitation` object
/// whose `form` is present (not null). Read from the raw initialize
/// params because the typed `ClientCapabilities` model drops the field.
///
/// PARITY: `client_supports_form_elicitation`.
pub fn client_supports_form_elicitation(initialize_params: &Value) -> bool {
    let Some(params) = obj(initialize_params) else {
        return false;
    };
    for key in ["clientCapabilities", "capabilities"] {
        let elicitation = params
            .get(key)
            .and_then(obj)
            .and_then(|caps| caps.get("elicitation"))
            .and_then(obj);
        if let Some(elicitation) = elicitation {
            if elicitation.get("form").is_some_and(|form| !form.is_null()) {
                return true;
            }
        }
    }
    false
}

/// One clarify prompt as the callback hands it over: the question, the
/// offered choices (possibly none), multi-select, and the prompt id the
/// permission-card tool call is keyed by.
#[derive(Debug, Clone, PartialEq)]
pub struct ClarifyPrompt {
    pub prompt_id: String,
    pub question: String,
    pub choices: Vec<String>,
    pub multi_select: bool,
}

impl ClarifyPrompt {
    /// Build from the upstream prompt dict (`prompt["question"]`,
    /// `prompt["prompt_id"]` are required; `choices`/`multi_select`
    /// default empty/false).
    pub fn from_dict(prompt: &Value) -> Option<ClarifyPrompt> {
        let prompt = obj(prompt)?;
        let question = prompt.get("question")?.as_str()?.to_string();
        let prompt_id = prompt
            .get("prompt_id")
            .map(|value| value.as_str().unwrap_or_default().to_string())
            .unwrap_or_default();
        let choices = prompt
            .get("choices")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let multi_select = prompt
            .get("multi_select")
            .is_some_and(Value::as_bool)
            .unwrap_or(false);
        Some(ClarifyPrompt {
            prompt_id,
            question,
            choices,
            multi_select,
        })
    }
}

/// The `elicitation/create` form request for a clarify prompt:
/// `{"sessionId", "mode": "form", "message", "requestedSchema"}` with a
/// single `answer` property — a string schema, an enum of the choices,
/// or (multi-select) an array of that enum schema.
///
/// PARITY: `build_clarify_elicitation`.
pub fn build_clarify_elicitation(session_id: &str, prompt: &ClarifyPrompt) -> Value {
    let mut schema = json!({"type": "string"});
    if !prompt.choices.is_empty() {
        schema = json!({"type": "string", "enum": prompt.choices});
        if prompt.multi_select {
            schema = json!({"type": "array", "items": schema});
        }
    }
    json!({
        "sessionId": session_id,
        "mode": "form",
        "message": prompt.question,
        "requestedSchema": {
            "type": "object",
            "properties": {"answer": schema},
            "required": ["answer"],
        },
    })
}

/// Read the answer out of an elicitation response.
///
/// PARITY: `elicited_answer` — accept -> the answer (a multi-select list
/// of strings as the JSON array clarify decodes, `ensure_ascii=false`
/// upstream); decline or cancel -> `""`, the skip every surface sends;
/// anything else (non-dict, unknown action, non-string accept value)
/// -> `None`, not answered.
pub fn elicited_answer(response: &Value) -> Option<String> {
    let response = obj(response)?;
    let action = response.get("action").and_then(Value::as_str)?;
    if !matches!(action, "accept" | "decline" | "cancel") {
        return None;
    }
    if action != "accept" {
        return Some(String::new());
    }
    let content = response
        .get("content")
        .and_then(obj)
        .and_then(|content| content.get("answer"))?;
    if let Some(items) = content.as_array() {
        let items: Option<Vec<&str>> = items.iter().map(Value::as_str).collect();
        let items = items?;
        return Some(
            serde_json::to_string(&items)
                .unwrap_or_else(|_| "[]".to_string()),
        );
    }
    content.as_str().map(str::to_string)
}

/// `(tool_call, options, answers)` for clients without form elicitation:
/// one `allow_once` option per offered choice plus a `reject_once` Skip;
/// `answers` maps each option id to the exact `clarify.respond` answer
/// (Skip -> `""`).
///
/// PARITY: `build_clarify_permission`.
pub fn build_clarify_permission(
    prompt: &ClarifyPrompt,
) -> (SessionUpdate, Vec<PermissionOption>, Vec<(String, String)>) {
    let mut options: Vec<PermissionOption> = prompt
        .choices
        .iter()
        .enumerate()
        .map(|(index, choice)| PermissionOption {
            option_id: format!("choice-{index}"),
            kind: PermissionOptionKind::AllowOnce,
            name: Some(choice.clone()),
            extra: Default::default(),
        })
        .collect();
    options.push(PermissionOption {
        option_id: SKIP_OPTION.to_string(),
        kind: PermissionOptionKind::RejectOnce,
        name: Some("Skip".to_string()),
        extra: Default::default(),
    });
    let mut answers: Vec<(String, String)> = prompt
        .choices
        .iter()
        .enumerate()
        .map(|(index, choice)| (format!("choice-{index}"), choice.clone()))
        .collect();
    answers.push((SKIP_OPTION.to_string(), String::new()));
    let tool_call = SessionUpdate {
        tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate),
        tool_call_id: Some(format!("clarify-{}", prompt.prompt_id)),
        title: Some(prompt.question.clone()),
        kind: Some(crate::types::ToolKind::Known(crate::types::KnownToolKind::Other)),
        status: Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)),
        content: Some(UpdateContent::Block(ContentBlock::Text {
            block_type: TextBlockTag::Text,
            text: prompt.question.clone(),
        })),
        raw_input: Some(json!({"question": prompt.question, "choices": prompt.choices})),
        ..Default::default()
    };
    (tool_call, options, answers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(choices: &[&str], multi: bool) -> ClarifyPrompt {
        ClarifyPrompt {
            prompt_id: "p1".into(),
            question: "Which one?".into(),
            choices: choices.iter().map(|s| s.to_string()).collect(),
            multi_select: multi,
        }
    }

    #[test]
    fn form_support_reads_v1_and_v2_capabilities() {
        assert!(client_supports_form_elicitation(
            &json!({"clientCapabilities": {"elicitation": {"form": {}}}})
        ));
        assert!(client_supports_form_elicitation(
            &json!({"capabilities": {"elicitation": {"form": {"x": 1}}}})
        ));
        assert!(!client_supports_form_elicitation(
            &json!({"clientCapabilities": {"elicitation": {"form": null}}})
        ));
        assert!(!client_supports_form_elicitation(
            &json!({"clientCapabilities": {"elicitation": {}}})
        ));
        assert!(!client_supports_form_elicitation(&json!("nope")));
        assert!(!client_supports_form_elicitation(&json!({})));
    }

    #[test]
    fn form_schema_free_text_enum_and_multi() {
        let free = build_clarify_elicitation("s1", &prompt(&[], false));
        assert_eq!(free["sessionId"], json!("s1"));
        assert_eq!(free["mode"], json!("form"));
        assert_eq!(free["message"], json!("Which one?"));
        assert_eq!(free["requestedSchema"]["properties"]["answer"], json!({"type": "string"}));
        assert_eq!(free["requestedSchema"]["required"], json!(["answer"]));

        let single = build_clarify_elicitation("s1", &prompt(&["a", "b"], false));
        assert_eq!(
            single["requestedSchema"]["properties"]["answer"],
            json!({"type": "string", "enum": ["a", "b"]})
        );

        let multi = build_clarify_elicitation("s1", &prompt(&["a", "b"], true));
        assert_eq!(
            multi["requestedSchema"]["properties"]["answer"],
            json!({"type": "array", "items": {"type": "string", "enum": ["a", "b"]}})
        );
    }

    #[test]
    fn answer_decoding_matches_upstream() {
        assert_eq!(
            elicited_answer(&json!({"action": "accept", "content": {"answer": "a"}})).as_deref(),
            Some("a")
        );
        assert_eq!(
            elicited_answer(&json!({"action": "accept", "content": {"answer": ["a", "b"]}})).as_deref(),
            Some("[\"a\",\"b\"]")
        );
        assert_eq!(elicited_answer(&json!({"action": "decline"})).as_deref(), Some(""));
        assert_eq!(elicited_answer(&json!({"action": "cancel"})).as_deref(), Some(""));
        assert_eq!(elicited_answer(&json!({"action": "walk-away"})), None);
        assert_eq!(elicited_answer(&json!({"action": "accept", "content": {"answer": 3}})), None);
        assert_eq!(elicited_answer(&json!({"action": "accept", "content": {"answer": [1]}})), None);
        assert_eq!(elicited_answer(&json!("text")), None);
    }

    #[test]
    fn permission_card_offers_choices_plus_skip() {
        let (tool_call, options, answers) = build_clarify_permission(&prompt(&["a", "b"], false));
        assert_eq!(tool_call.tool_call_id.as_deref(), Some("clarify-p1"));
        assert_eq!(tool_call.title.as_deref(), Some("Which one?"));
        assert_eq!(tool_call.status, Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)));
        assert_eq!(
            tool_call.raw_input,
            Some(json!({"question": "Which one?", "choices": ["a", "b"]}))
        );
        assert_eq!(options.len(), 3);
        assert_eq!(options[0].option_id, "choice-0");
        assert_eq!(options[0].kind, PermissionOptionKind::AllowOnce);
        assert_eq!(options[0].name.as_deref(), Some("a"));
        assert_eq!(options[2].option_id, SKIP_OPTION);
        assert_eq!(options[2].kind, PermissionOptionKind::RejectOnce);
        assert_eq!(options[2].name.as_deref(), Some("Skip"));
        assert_eq!(
            answers,
            vec![
                ("choice-0".into(), "a".into()),
                ("choice-1".into(), "b".into()),
                (SKIP_OPTION.into(), String::new()),
            ]
        );
    }
}
