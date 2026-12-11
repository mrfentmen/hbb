//! The one onboarding-only tool (`setup_beat`).
//!
//! PARITY: `tools/setup_beat_tool.py` @ a6d60ed (whole module, 215 lines).
//! It shows a beat's card through the desktop, waits for the user
//! (`CARD_TIMEOUT_S`), and returns their answer with a short reminder of the
//! next beat. The `onboarding` toolset carrying it is folded in only for the
//! onboarding chat at agent build; the run record is the session's
//! `onboarding_run` (`agent/onboarding_record.py`); the order and the options
//! are `session_rules/onboarding_flow.py`.
//!
//! Seam (the pattern used by `clarify` / `close_terminal_tool`): the run
//! store, the flow (`is_active`, `next_beat`, `advance`), the card text
//! (`question`, `reminder`, `finish_reminder`), the machine readers
//! (`present`, `connector_slugs`, `suggested_name`, the beat's base `card`),
//! the skill resolver, and the desktop `callback` / `end_turn` arrive as
//! explicit inputs. Those modules are separate ledger rows; this module owns
//! only the tool driver's observable behavior. A bare registry dispatch has
//! neither store nor callback, so the handler answers the same errors the
//! Python defaults produce (unknown beat, otherwise the run not running
//! here).

use std::sync::Arc;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// Every accepted `beat`, in upstream order: `next`, then the flow's
/// `BEAT_IDS` (`name`, `theme`, `layout`, `connectors`, `plugins`, `tour`,
/// `build`), then `done`.
///
/// PARITY: `BEATS` (upstream line 23).
pub const BEATS: [&str; 9] = [
    "next",
    "name",
    "theme",
    "layout",
    "connectors",
    "plugins",
    "tour",
    "build",
    "done",
];

/// The run phase `Skip setup` writes; a card answer landing after it reports
/// `skipped_all` instead of settling its beat.
///
/// PARITY: `PHASE_SKIPPED` (`session_rules/onboarding_flow.py` line 18).
pub const PHASE_SKIPPED: &str = "skipped";

/// The flow event one driver step applies. Shapes mirror the frozen
/// dataclasses in `session_rules/onboarding_flow.py` (`Shown`, `Answered`,
/// `Wrote`, `TimedOut`, `Recorded`, `Skipped`, `End`, `Done`); `End` never
/// originates here (Skip setup writes the record directly).
#[derive(Debug, Clone, PartialEq)]
pub enum BeatEvent {
    Done,
    Skipped {
        beat: String,
        present: Option<Value>,
    },
    Recorded {
        beat: String,
        value: String,
        present: Option<Value>,
    },
    Shown {
        beat: String,
        tool_call_id: String,
        options: Option<Value>,
        suggest: Option<Value>,
    },
    Answered {
        beat: String,
        answer: Value,
        said: String,
    },
    Wrote {
        beat: String,
        present: Option<Value>,
    },
    TimedOut {
        beat: String,
        present: Option<Value>,
    },
}

/// The record after `event`, the model-facing result, and the reminder key.
///
/// PARITY: `flow.Step` (`session_rules/onboarding_flow.py` line 135-139).
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub record: Value,
    pub result: Value,
    pub reminder_key: String,
}

/// The run store plus the two flow predicates the driver reads. The record
/// itself stays `serde_json::Value` (the `onboarding_run` dict); the facts
/// the text layer needs are `record["facts"]`.
pub trait BeatStore {
    fn load(&self, session_id: &str) -> Option<Value>;
    fn advance(&self, session_id: &str, event: &BeatEvent) -> Step;
    fn is_active(&self, record: &Value) -> bool;
    fn next_beat(&self, record: &Value) -> Option<String>;
}

/// The desktop and machine hooks the driver calls. Every closure mirrors one
/// upstream import: `present` reads what a closed card's beat has on this
/// machine (`_PRESENT`), `connector_slugs` lists the connectable slugs
/// (`hosted_names`, `None` when unreachable), `suggested_name` is the OS
/// account name for the name card only, `base_card` is the beat's own card
/// data (`BEAT_BY_ID[beat].card(facts, picks)`), and the text hooks render
/// `agent/onboarding_text.py` (`question`, `reminder`, `finish_reminder`) and
/// the first-task skill resolver.
pub struct BeatUi {
    pub present: Box<dyn Fn(&str) -> Option<Value> + Send + Sync>,
    pub connector_slugs: Box<dyn Fn() -> Option<Vec<String>> + Send + Sync>,
    pub suggested_name: Box<dyn Fn() -> Option<String> + Send + Sync>,
    pub base_card: Box<dyn Fn(&str, &Value, &Value) -> Value + Send + Sync>,
    pub question: Box<dyn Fn(&str, Option<&str>) -> String + Send + Sync>,
    pub reminder:
        Box<dyn Fn(&str, &Value, &Value, Option<&str>, &dyn Fn(&str) -> Option<String>) -> String + Send + Sync>,
    pub finish_reminder: Box<dyn Fn(&Value) -> String + Send + Sync>,
    pub resolve_skill: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
}

/// Python truthiness for the flag-style inputs (`skip`, `wrote_instead`).
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// `str(item)` for a suggestion slug: strings as-is, otherwise the Python
/// spelling (`True`, `None`, numbers plain).
fn slug_text(item: &Value) -> String {
    match item {
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_string(),
        Value::Null => "None".to_string(),
        Value::Number(n) => n.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// The `beat must be one of: ...` message (upstream line 144).
pub fn unknown_beat_error() -> String {
    tool_error(format!("beat must be one of: {}.", BEATS.join(", ")), &[])
}

/// An event the call carries in itself (no card): done, a value given in
/// words, or a skip. Only the Skip setup button ends onboarding early; the
/// model never decides the user quit.
///
/// PARITY: `_direct_event` (upstream lines 54-62).
pub fn direct_event(beat: &str, args: &Value, present: Option<Value>) -> Option<BeatEvent> {
    if beat == "done" {
        return Some(BeatEvent::Done);
    }
    if truthy(args.get("skip")) {
        return Some(BeatEvent::Skipped {
            beat: beat.to_string(),
            present,
        });
    }
    match args.get("value") {
        Some(Value::String(raw)) if !raw.trim().is_empty() => Some(BeatEvent::Recorded {
            beat: beat.to_string(),
            value: raw.trim().to_string(),
            present,
        }),
        _ => None,
    }
}

/// Map the desktop reply to its flow event. Words typed while the name card
/// waits are the name; a message sent instead closes the card unanswered;
/// anything else is the card answer, or the deadline when empty.
///
/// PARITY: `_reply_event` (upstream lines 65-75).
pub fn reply_event(beat: &str, reply: Option<&Value>, present: Option<Value>) -> BeatEvent {
    let empty = Value::Object(serde_json::Map::new());
    let reply = reply.unwrap_or(&empty);
    if beat == "name" {
        if let Some(said) = reply.get("said").and_then(Value::as_str) {
            if !said.trim().is_empty() {
                let said = said.trim().to_string();
                return BeatEvent::Answered {
                    beat: beat.to_string(),
                    answer: json!({"name": said}),
                    said,
                };
            }
        }
    }
    if truthy(reply.get("wrote_instead")) {
        return BeatEvent::Wrote {
            beat: beat.to_string(),
            present,
        };
    }
    match reply.get("answer") {
        Some(Value::Object(answer)) if !answer.is_empty() => BeatEvent::Answered {
            beat: beat.to_string(),
            answer: Value::Object(answer.clone()),
            said: String::new(),
        },
        _ => BeatEvent::TimedOut {
            beat: beat.to_string(),
            present,
        },
    }
}

/// The connectors this account can connect, as the card lists them.
///
/// PARITY: `_suggest_from` (upstream lines 103-106).
pub fn suggest_from(slugs: Option<&[String]>) -> String {
    match slugs {
        Some(slugs) => {
            let mut sorted = slugs.to_vec();
            sorted.sort();
            format!(
                " Suggest only connectors from this list, by these slugs: {}.",
                sorted.join(", ")
            )
        }
        None => String::new(),
    }
}

/// The refusal for connector suggestions the card cannot show, or `None`
/// when every one is listed (or none was given).
///
/// PARITY: `_unlisted_suggestions` (upstream lines 109-119).
pub fn unlisted_suggestions(args: &Value, slugs: Option<&[String]>) -> Option<String> {
    let suggest = args.get("suggest").and_then(Value::as_array());
    let wanted: Vec<String> = suggest
        .map(|items| {
            items
                .iter()
                .map(|item| slug_text(item).trim().to_lowercase())
                .filter(|slug| !slug.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if wanted.is_empty() {
        return None;
    }
    let unlisted: Vec<String> = wanted
        .iter()
        .filter(|slug| slugs.is_some_and(|listed| !listed.contains(slug)))
        .cloned()
        .collect();
    if unlisted.is_empty() {
        return None;
    }
    Some(
        serde_json::to_string(&json!({
            "error": "not connectors here",
            "reminder": format!(
                "No card shown: {} cannot be connected here. Do not mention them as connections.{} \
                 Then call setup_beat(beat=\"connectors\", suggest=[...]) again, or without suggest when none fits.",
                unlisted.join(", "),
                suggest_from(slugs),
            ),
        }))
        .unwrap_or_default(),
    )
}

/// The beat's card data: the flow's card for the shown step's picks, with the
/// account name on the name card only (the model reads it if the user picks
/// it) and the model's pinned slugs on the connectors card.
///
/// PARITY: `_card` (upstream lines 122-132).
pub fn beat_card(beat: &str, shown: &Step, args: &Value, ui: &BeatUi) -> Value {
    let facts = shown.record.get("facts").cloned().unwrap_or(Value::Null);
    let picks = shown.record.get("picks").cloned().unwrap_or(Value::Null);
    if beat == "name" {
        return match ui.suggested_name() {
            Some(name) => json!({"suggested": name}),
            None => json!({}),
        };
    }
    if beat == "connectors" {
        let pinned: Vec<String> = args
            .get("suggest")
            .and_then(Value::as_array())
            .map(|items| {
                items
                    .iter()
                    .map(|item| slug_text(item).trim().to_string())
                    .filter(|slug| !slug.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        return json!({"suggested": pinned});
    }
    ui.base_card(beat, &facts, &picks)
}

/// Render a settled step: the result plus the reminder text (a first task's
/// reminder names skills, so only it resolves them).
///
/// PARITY: `_result` (upstream lines 88-93).
pub fn render_result(step: &Step, beat: Option<&str>, extra: &str, ui: &BeatUi) -> String {
    let facts = step.record.get("facts").cloned().unwrap_or(Value::Null);
    let resolve: &dyn Fn(&str) -> Option<String> = if step.reminder_key.starts_with("build_") {
        &|name| ui.resolve_skill(name)
    } else {
        &|name| Some(name.to_string())
    };
    let text = format!(
        "{}{}",
        ui.reminder(&step.reminder_key, &step.record, &facts, beat, resolve),
        extra
    );
    let mut result = step.result.clone();
    if !text.is_empty() {
        if let Some(map) = result.as_object_mut() {
            map.insert("reminder".to_string(), Value::String(text));
        }
    }
    serde_json::to_string(&result).unwrap_or_default()
}

/// Run one `setup_beat` call against the store and the desktop. `callback`
/// asks the desktop to show `{beat, question, card}` and blocks until the
/// user answers or the card closes; `end_turn` ends the agent's turn once a
/// result the user wrote past is in.
///
/// PARITY: `setup_beat_tool` (upstream lines 135-177).
#[allow(clippy::too_many_arguments)]
pub fn setup_beat(
    args: &Value,
    session_id: &str,
    tool_call_id: &str,
    store: &dyn BeatStore,
    ui: &BeatUi,
    callback: Option<&dyn Fn(Value) -> Option<Value>>,
    end_turn: Option<&dyn Fn()>,
) -> String {
    let beat = args.get("beat").and_then(Value::as_str).unwrap_or("");
    if !BEATS.contains(&beat) {
        return unknown_beat_error();
    }
    let Some(record) = store.load(session_id) else {
        return tool_error("Onboarding is not running in this chat.", &[]);
    };
    if beat != "next" {
        if let Some(event) = direct_event(beat, args, ui.present(beat)) {
            let step = store.advance(session_id, &event);
            return render_result(&step, None, "", ui);
        }
    }
    let beat = if beat == "next" {
        match (store.is_active(&record), store.next_beat(&record)) {
            (true, Some(next)) => next,
            (true, None) => {
                return serde_json::to_string(&json!({
                    "next": "done",
                    "reminder": ui.finish_reminder(&record),
                }))
                .unwrap_or_default();
            }
            (false, _) => {
                return tool_error(
                    "Onboarding is over in this chat; it is a normal chat now.",
                    &[],
                );
            }
        }
    } else {
        beat.to_string()
    };
    let Some(callback) = callback else {
        return tool_error("setup_beat cards show only in the Hermes desktop app.", &[]);
    };
    if beat == "connectors" {
        let slugs = ui.connector_slugs();
        if let Some(refused) = unlisted_suggestions(args, slugs.as_deref()) {
            return refused;
        }
    }
    let shown = store.advance(
        session_id,
        &BeatEvent::Shown {
            beat: beat.clone(),
            tool_call_id: tool_call_id.to_string(),
            options: args.get("options").cloned(),
            suggest: args.get("suggest").cloned(),
        },
    );
    if shown
        .result
        .as_object()
        .is_some_and(|result| !result.is_empty())
    {
        let extra = if shown.reminder_key == "offer_first" {
            let slugs = ui.connector_slugs();
            suggest_from(slugs.as_deref())
        } else {
            String::new()
        };
        return render_result(&shown, None, &extra, ui);
    }
    let facts = shown.record.get("facts").cloned().unwrap_or(Value::Null);
    let locale = facts.get("locale").and_then(Value::as_str);
    let asked = args
        .get("question")
        .map(slug_text)
        .unwrap_or_default();
    let question = if asked.trim().is_empty() {
        ui.question(&beat, locale)
    } else {
        asked.trim().to_string()
    };
    let reply = callback(json!({
        "beat": beat,
        "question": question,
        "card": beat_card(&beat, &shown, args, ui),
        "tool_call_id": if tool_call_id.is_empty() { Value::Null } else { Value::String(tool_call_id.to_string()) },
    }));
    let after = store.load(session_id);
    if after.as_ref().is_some_and(|record| {
        record.get("phase").and_then(Value::as_str) == Some(PHASE_SKIPPED)
    }) {
        let after = after.unwrap_or(Value::Null);
        return render_result(
            &Step {
                record: after,
                result: json!({"skipped_all": true}),
                reminder_key: "skip_all".to_string(),
            },
            None,
            "",
            ui,
        );
    }
    let wrote = matches!(
        reply_event(&beat, reply.as_ref(), None),
        BeatEvent::Wrote { .. }
    );
    let event = reply_event(&beat, reply.as_ref(), ui.present(&beat));
    let result = render_result(&store.advance(session_id, &event), Some(&beat), "", ui);
    if wrote {
        if let Some(end_turn) = end_turn {
            // Otherwise the model answers a card the user moved past while
            // their message waits for the turn to end.
            end_turn();
        }
    }
    result
}

/// PARITY: `SETUP_BEAT_SCHEMA` (upstream lines 180-206).
pub static SETUP_BEAT_SCHEMA: Lazy<Value> = Lazy::new(|| {
    json!({
        "name": "setup_beat",
        "description": (
            "Run the first-run onboarding in this chat. Shows the card for a beat and waits for the user, then "
            .to_owned() + "returns their answer and what to do next. beat=next shows the next beat. Pass value to record an answer "
            + "they gave in words, skip to record that they skipped a beat. The build card needs options: your picks "
            + "from the list its reminder gives. beat=done ends onboarding after the first "
            + "build is shown and its close card is answered. Nothing here ends it early: a user who wants to stop "
            + "presses Skip setup."
        ),
        "parameters": {
            "type": "object",
            "required": ["beat"],
            "properties": {
                "beat": {"type": "string", "enum": BEATS},
                "question": {"type": "string", "description": "Your line above the card."},
                "value": {"type": "string", "description": "Record an answer given in words (a name, or an option id). No card."},
                "skip": {"type": "boolean", "description": "They skipped this beat in words. No card."},
                "suggest": {"type": "array", "items": {"type": "string"},
                            "description": "connectors only: slugs pinned as Suggested."},
                "options": {"type": "array", "maxItems": 4, "description": "build only: up to four picks, ids from the list.",
                            "items": {"type": "object", "required": ["id", "label"],
                                      "properties": {"id": {"type": "string"},
                                                    "label": {"type": "string", "maxLength": 32}}}},
            },
        },
    })
});

struct SetupBeatHandler;

impl ToolHandler for SetupBeatHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // The agent loop runs it inline with the session's record and card
        // callback (agent/inline_tool_executors.py); a bare registry
        // dispatch has neither, so it answers exactly what the Python
        // defaults produce: the beat error, or the run not running here.
        let beat = args.get("beat").and_then(Value::as_str).unwrap_or("");
        if !BEATS.contains(&beat) {
            return ToolResult::Text(unknown_beat_error());
        }
        ToolResult::Text(tool_error("Onboarding is not running in this chat.", &[]))
    }
}

/// Register the `setup_beat` tool into the registry singleton
/// (`onboarding` toolset, emoji 🎛).
///
/// PARITY: `registry.register(name="setup_beat", toolset="onboarding", ...)`
/// (upstream lines 209-215).
pub fn register_setup_beat() {
    registry()
        .register(
            "setup_beat",
            "onboarding",
            SETUP_BEAT_SCHEMA.clone(),
            Arc::new(SetupBeatHandler),
            None,
            None,
            vec![],
            None,
            Some("🎛".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register setup_beat");
}
