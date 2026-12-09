//! Plugin-contributed Automation Blueprints (`cron/blueprint_plugins.py`
//! @ a6d60ed). Upstream behavior test:
//! `tests/plugins/test_plugin_automation_blueprints.py`.
//!
//! A plugin supplies the same fields as an in-repo `AutomationBlueprint`.
//! [`build_plugin_blueprint`] validates them and namespaces the key as
//! `<plugin>:<key>`, so a plugin cannot shadow a built-in. Registration-time
//! validation fails with a `CronError` the plugin registrar logs and ignores.
//!
//! Divergences (RULES §2, documented because the contracts are not ported):
//! - `BlueprintSlot` / `AutomationBlueprint` are typed here; the upstream
//!   wire form is a mapping and is accepted through [`SlotInput::Map`].
//! - The active profile's plugin manager lives outside this crate.
//!   [`plugin_blueprints`] takes a resolver called on every invocation, so
//!   nothing is cached across profiles; an error fails open with a warning.
//! - Registration-time schedule validation uses UTC `now` and `ParseContext`
//!   defaults, matching this crate's other pure schedule helpers.

use std::collections::HashSet;

use chrono::Utc;
use serde_json::{Map, Value};

use crate::error::CronError;

const NAMESPACE_MAX: usize = 64;
const KEY_MAX: usize = 64;
const SLOT_NAME_MAX: usize = 64;

const SLOT_FIELDS: [&str; 8] = [
    "name", "type", "label", "default", "options", "optional", "help", "strict",
];
const SLOT_TYPES: [&str; 4] = ["time", "enum", "text", "weekdays"];

/// One fillable field, including the wire fields
/// (`cron/blueprint_catalog.py:46-64`).
#[derive(Debug, Clone, PartialEq)]
pub struct BlueprintSlot {
    pub name: String,
    pub slot_type: String,
    pub label: String,
    pub default: Option<Value>,
    pub options: Vec<Value>,
    pub optional: bool,
    pub help: String,
    pub strict: bool,
}

/// The two upstream slot inputs: an in-process slot or its field mapping.
#[derive(Debug, Clone, PartialEq)]
pub enum SlotInput {
    Slot(BlueprintSlot),
    Map(Map<String, Value>),
}

impl From<BlueprintSlot> for SlotInput {
    fn from(slot: BlueprintSlot) -> Self {
        Self::Slot(slot)
    }
}

impl From<Map<String, Value>> for SlotInput {
    fn from(fields: Map<String, Value>) -> Self {
        Self::Map(fields)
    }
}

/// A validated plugin blueprint; `key` always carries the plugin namespace.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomationBlueprint {
    pub key: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub schedule_template: String,
    pub prompt_template: String,
    pub slots: Vec<BlueprintSlot>,
    pub deliver_default: String,
    pub skills: Vec<String>,
    pub tags: Vec<String>,
    pub plugin: String,
}

/// Registration fields mirroring `build_plugin_blueprint`'s keyword arguments.
#[derive(Debug, Clone)]
pub struct BlueprintInput<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub schedule_template: &'a str,
    pub prompt_template: &'a str,
    pub category: &'a str,
    pub slots: Vec<SlotInput>,
    pub deliver_default: &'a str,
    pub skills: Vec<String>,
    pub tags: Vec<String>,
}

impl<'a> Default for BlueprintInput<'a> {
    fn default() -> Self {
        Self {
            title: "",
            description: "",
            schedule_template: "",
            prompt_template: "",
            category: "general",
            slots: Vec::new(),
            deliver_default: "origin",
            skills: Vec::new(),
            tags: Vec::new(),
        }
    }
}

fn invalid(message: impl Into<String>) -> CronError {
    CronError::InvalidJob(message.into())
}

fn is_namespace(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    value.len() <= NAMESPACE_MAX
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn is_key(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    value.len() <= KEY_MAX
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

fn is_slot_name(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    value.chars().count() <= SLOT_NAME_MAX
        && (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

fn text(name: &str, value: &str) -> Result<String, CronError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(invalid(format!("{name} must be a non-empty string")));
    }
    Ok(trimmed.to_owned())
}

fn strings(name: &str, values: &[String]) -> Result<Vec<String>, CronError> {
    if values.iter().any(|value| value.trim().is_empty()) {
        return Err(invalid(format!(
            "{name} must be a list of non-empty strings"
        )));
    }
    Ok(values.to_vec())
}

fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn is_blank_default(value: &Option<Value>) -> bool {
    match value {
        None => true,
        Some(Value::Null) => true,
        Some(Value::String(text)) => text.is_empty(),
        Some(_) => false,
    }
}

fn validate_slot(mut slot: BlueprintSlot) -> Result<BlueprintSlot, CronError> {
    if !is_slot_name(&slot.name) {
        return Err(invalid(format!("invalid slot name {:?}", slot.name)));
    }
    slot.label = text(&format!("slot {} label", slot.name), &slot.label)?;
    if !SLOT_TYPES.contains(&slot.slot_type.as_str()) {
        return Err(invalid(format!(
            "unknown slot type {:?} (slot {})",
            slot.slot_type, slot.name
        )));
    }
    Ok(slot)
}

fn slot_from_map(raw: &Map<String, Value>) -> Result<BlueprintSlot, CronError> {
    let mut unknown: Vec<&str> = raw
        .keys()
        .map(String::as_str)
        .filter(|key| !SLOT_FIELDS.contains(key))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(invalid(format!(
            "unknown slot field(s): {}",
            unknown.join(", ")
        )));
    }
    let name = raw.get("name").and_then(Value::as_str).unwrap_or_default();
    let slot_type = raw.get("type").and_then(Value::as_str).unwrap_or_default();
    let label = raw.get("label").and_then(Value::as_str).unwrap_or_default();
    if name.is_empty() || slot_type.is_empty() || label.is_empty() {
        return Err(invalid(format!(
            "slot {name:?}: missing name, type, or label"
        )));
    }
    let options = match raw.get("options") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(Value::String(value)) => value
            .chars()
            .map(|c| Value::String(c.to_string()))
            .collect(),
        Some(_) => return Err(invalid(format!("slot {name:?}: options must be a list"))),
    };
    validate_slot(BlueprintSlot {
        name: name.to_owned(),
        slot_type: slot_type.to_owned(),
        label: label.to_owned(),
        default: raw.get("default").cloned(),
        options,
        optional: raw
            .get("optional")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        help: raw
            .get("help")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        strict: raw.get("strict").and_then(Value::as_bool).unwrap_or(true),
    })
}

fn slot(raw: &SlotInput) -> Result<BlueprintSlot, CronError> {
    match raw {
        SlotInput::Slot(value) => validate_slot(value.clone()),
        SlotInput::Map(fields) => slot_from_map(fields),
    }
}

/// `string.Formatter().parse` field names, rejecting attribute/index access.
fn placeholders(template: &str, what: &str) -> Result<Vec<String>, CronError> {
    let chars: Vec<char> = template.chars().collect();
    let mut names = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' {
            if chars.get(index + 1) == Some(&'{') {
                index += 2;
                continue;
            }
            let start = index + 1;
            let mut end = start;
            while end < chars.len() && chars[end] != '}' {
                end += 1;
            }
            if end == chars.len() {
                return Err(invalid(format!("{what} has an unclosed placeholder")));
            }
            let inner: String = chars[start..end].iter().collect();
            let field: String = inner
                .split(|c| c == '!' || c == ':')
                .next()
                .unwrap_or_default()
                .to_owned();
            if !is_slot_name(&field) {
                return Err(invalid(format!(
                    "{what} placeholder {{{field}}} must be a plain slot name"
                )));
            }
            names.push(field);
            index = end + 1;
        } else {
            index += 1;
        }
    }
    Ok(names)
}

fn default_string(slot: &BlueprintSlot) -> Result<String, CronError> {
    match &slot.default {
        Some(Value::String(value)) if value.is_empty() => {
            Err(invalid(format!("slot {:?} has no default", slot.name)))
        }
        Some(Value::Null) | None => Err(invalid(format!("slot {:?} has no default", slot.name))),
        Some(value) => Ok(py_string(value)),
    }
}

fn time_default(slots: &[BlueprintSlot]) -> Result<(String, String), CronError> {
    let slot = slots
        .iter()
        .find(|slot| slot.name == "time")
        .ok_or_else(|| invalid("time slot is required"))?;
    let value = default_string(slot)?;
    let (hours, minutes) = value
        .split_once(':')
        .ok_or_else(|| invalid(format!("invalid time {value:?} — use HH:MM (24h)")))?;
    if !(hours.parse::<u32>().is_ok_and(|h| h <= 23)
        && minutes.parse::<u32>().is_ok_and(|m| m <= 59)
        && hours.len() <= 2
        && minutes.len() == 2)
    {
        return Err(invalid(format!("invalid time {value:?} — use HH:MM (24h)")));
    }
    Ok((
        hours.parse::<u32>().unwrap_or(0).to_string(),
        minutes.parse::<u32>().unwrap_or(0).to_string(),
    ))
}

fn dow_default(slots: &[BlueprintSlot]) -> String {
    if let Some(slot) = slots.iter().find(|slot| slot.name == "recurrence") {
        let preset = slot
            .default
            .as_ref()
            .map(py_string)
            .unwrap_or_else(|| "everyday".to_owned())
            .to_lowercase();
        return match preset.as_str() {
            "everyday" => "*",
            "weekdays" => "1-5",
            "weekends" => "0,6",
            _ => return preset,
        }
        .to_owned();
    }
    if let Some(slot) = slots.iter().find(|slot| slot.name == "day") {
        let day = slot
            .default
            .as_ref()
            .map(py_string)
            .unwrap_or_default()
            .to_lowercase();
        let dow = match day.as_str() {
            "sunday" => "0",
            "monday" => "1",
            "tuesday" => "2",
            "wednesday" => "3",
            "thursday" => "4",
            "friday" => "5",
            "saturday" => "6",
            _ => return day,
        };
        return dow.to_owned();
    }
    "*".to_owned()
}

fn render(template: &str, slots: &[BlueprintSlot]) -> Result<String, CronError> {
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' {
            if chars.get(index + 1) == Some(&'{') {
                out.push('{');
                index += 2;
                continue;
            }
            let start = index + 1;
            let mut end = start;
            while end < chars.len() && chars[end] != '}' {
                end += 1;
            }
            if end == chars.len() {
                return Err(invalid("schedule_template has an unclosed placeholder"));
            }
            let inner: String = chars[start..end].iter().collect();
            let field: String = inner
                .split(|c| c == '!' || c == ':')
                .next()
                .unwrap_or_default()
                .to_owned();
            let value = match field.as_str() {
                "minute" | "hour" => {
                    let (hour, minute) = time_default(slots)?;
                    if field == "hour" {
                        hour
                    } else {
                        minute
                    }
                }
                "dow" => dow_default(slots),
                _ => {
                    let slot = slots
                        .iter()
                        .find(|slot| slot.name == field)
                        .ok_or_else(|| {
                            invalid(format!("schedule template missing value for {field}"))
                        })?;
                    default_string(slot)?
                }
            };
            out.push_str(&value);
            index = end + 1;
        } else if chars[index] == '}' && chars.get(index + 1) == Some(&'}') {
            out.push('}');
            index += 2;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    Ok(out)
}

fn validate(blueprint: &AutomationBlueprint) -> Result<(), CronError> {
    let mut seen = HashSet::new();
    for slot in &blueprint.slots {
        if !seen.insert(slot.name.as_str()) {
            return Err(invalid("slot names must be unique"));
        }
    }
    for name in placeholders(&blueprint.prompt_template, "prompt_template")? {
        let slot = blueprint
            .slots
            .iter()
            .find(|slot| slot.name == name)
            .ok_or_else(|| {
                invalid(format!(
                    "prompt_template uses {{{name}}} but there is no slot named {name:?}"
                ))
            })?;
        if slot.optional && is_blank_default(&slot.default) {
            return Err(invalid(format!(
                "prompt_template uses optional slot {name:?} that has no default"
            )));
        }
    }
    for name in placeholders(&blueprint.schedule_template, "schedule_template")? {
        match name.as_str() {
            "minute" | "hour" => {
                if !blueprint.slots.iter().any(|slot| slot.name == "time") {
                    return Err(invalid(format!(
                        "schedule_template uses {{{name}}}, which needs a slot named \"time\""
                    )));
                }
            }
            "dow" => {}
            _ => {
                if !blueprint.slots.iter().any(|slot| slot.name == name) {
                    return Err(invalid(format!(
                        "schedule_template uses {{{name}}} but there is no slot named {name:?}"
                    )));
                }
            }
        }
    }
    if blueprint
        .slots
        .iter()
        .all(|slot| slot.optional || !is_blank_default(&slot.default))
    {
        let schedule = render(&blueprint.schedule_template, &blueprint.slots)?;
        crate::parse::parse_schedule(&schedule, Utc::now(), &Default::default())?;
    }
    Ok(())
}

/// `build_plugin_blueprint` (`blueprint_plugins.py:107-136`).
pub fn build_plugin_blueprint(
    plugin: &str,
    key: &str,
    input: BlueprintInput<'_>,
) -> Result<AutomationBlueprint, CronError> {
    if !is_namespace(plugin) {
        return Err(invalid(format!(
            "plugin name {plugin:?} cannot namespace a blueprint key"
        )));
    }
    if !is_key(key) {
        return Err(invalid(format!(
            "invalid key {key:?}: use lowercase letters, digits, '-' or '_' \
             (the '{plugin}:' namespace is added automatically)"
        )));
    }
    let slots = input
        .slots
        .iter()
        .map(slot)
        .collect::<Result<Vec<_>, _>>()?;
    let blueprint = AutomationBlueprint {
        key: format!("{plugin}:{key}"),
        title: text("title", input.title)?,
        description: text("description", input.description)?,
        category: text("category", input.category)?,
        schedule_template: text("schedule_template", input.schedule_template)?,
        prompt_template: text("prompt_template", input.prompt_template)?,
        slots,
        deliver_default: text("deliver_default", input.deliver_default)?,
        skills: strings("skills", &input.skills)?,
        tags: strings("tags", &input.tags)?,
        plugin: plugin.to_owned(),
    };
    validate(&blueprint)?;
    Ok(blueprint)
}

/// `plugin_blueprints` (`blueprint_plugins.py:139-148`): resolve the active
/// profile's registrations on each call; a resolver error fails open.
pub fn plugin_blueprints(
    resolve: impl FnOnce() -> Option<Vec<AutomationBlueprint>>,
) -> Vec<AutomationBlueprint> {
    match resolve() {
        Some(blueprints) => blueprints,
        None => {
            log::warn!("plugin automation blueprints unavailable");
            Vec::new()
        }
    }
}
