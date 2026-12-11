//! ElevenLabs voice search behind `text_to_speech`'s `find_voices` argument.
//!
//! PARITY: tools/tts_elevenlabs_voices.py @ a6d60ed (158 LOC, ported 1:1).
//!
//! The `find_voices` (and `voice_id`) argument only exists in the ElevenLabs
//! variant of the `text_to_speech` schema; other providers never see voice
//! search. Two sources share one paginated shape: `library`
//! (`GET /v1/shared-voices`, the public Voice Library, the default) and
//! `account` (`GET /v2/voices`: premade plus the user's saved, cloned and
//! designed voices). `next_page` is opaque to the model: a page number for
//! the library and a cursor token for the account.

use std::time::Duration;

use serde_json::{Map, Value};

use crate::registry::tool_error;

/// Default API origin (overridable via `tts.elevenlabs.base_url`).
pub const DEFAULT_ELEVENLABS_BASE_URL: &str = "https://api.elevenlabs.io";
/// Voice sources in schema order (`library` first: it is the default).
pub const SOURCES: [&str; 2] = ["library", "account"];
/// `GET /v1/shared-voices` sort keys; the first ranks by a year of real use.
pub const LIBRARY_SORTS: [&str; 4] = [
    "usage_character_count_1y",
    "trending",
    "cloned_by_count",
    "created_date",
];
/// Default page size when `page_size` is absent or unparseable.
pub const DEFAULT_PAGE_SIZE: i64 = 20;
/// Upper clamp for `page_size`.
pub const MAX_PAGE_SIZE: i64 = 100;
/// Display cap for voice descriptions (the trailing ellipsis counts as one).
pub const DESCRIPTION_MAX_CHARS: usize = 240;
/// Per-request timeout, mirroring the httpx `timeout=20.0`.
pub const TIMEOUT_SECONDS: f64 = 20.0;
/// Filter argument names, in schema order.
pub const FILTERS: [&str; 4] = ["gender", "age", "accent", "language"];

fn success_false() -> Vec<(String, Value)> {
    vec![("success".to_string(), Value::Bool(false))]
}

/// Upstream `FIND_VOICES_SCHEMA` (verbatim description and property texts).
pub fn find_voices_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "description": (
            "Search voices instead of speaking (text is then not needed). Returns a page of voices "
            "with voice_id, labels, description and preview_url; pass next_page back as page. "
            "source 'library' (default) = the public Voice Library, thousands of community voices, "
            "most-used first, usable directly by voice_id; 'account' = the user's own voices. The "
            "library search matches words in names and descriptions literally: when a role word "
            "('dwarf', 'blacksmith') finds nothing, describe the sound instead ('gravelly old', "
            "'deep growl') with gender/age and use_case 'characters_animation'. You can't hear "
            "voices: choose from labels and description, and give the user preview_url links when "
            "the pick matters."),
        "properties": {
            "query": {"type": "string", "description": "Free-text search, e.g. 'orc' or 'gravelly old'."},
            "source": {"type": "string", "enum": ["library", "account"]},
            "gender": {"type": "string", "description": "e.g. male, female, neutral."},
            "age": {"type": "string", "description": "e.g. young, middle_aged, old."},
            "accent": {"type": "string", "description": "e.g. british, american, scottish."},
            "language": {"type": "string", "description": "ISO 639-1 code, e.g. en."},
            "use_case": {"type": "string", "description": (
                "Library only, e.g. characters_animation, narrative_story, conversational.")},
            "sort": {"type": "string", "enum": ["usage_character_count_1y", "trending", "cloned_by_count", "created_date"],
                     "description": "Library only; default usage_character_count_1y (most used)."},
            "page": {"type": "string", "description": "next_page from the previous result."},
            "page_size": {"type": "integer", "description": "1-100, default 20."},
        },
    })
}

/// Python truthiness for JSON values (upstream `or` chains skip falsy picks).
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return i != 0;
            }
            if let Some(u) = n.as_u64() {
                return u != 0;
            }
            n.as_f64().map(|f| f != 0.0).unwrap_or(false)
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Upstream `str(value or "")` for argument and description rendering.
fn value_as_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

/// Upstream `_clip`: collapse whitespace, cap at 240 chars with an ellipsis.
pub fn clip_description(value: &Value) -> String {
    let text = value_as_text(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= DESCRIPTION_MAX_CHARS {
        return text;
    }
    let mut clipped: String = text.chars().take(DESCRIPTION_MAX_CHARS - 1).collect();
    clipped.push('…');
    clipped
}

/// Upstream `_voice_row`: one compact voice. Library rows carry the traits at
/// top level, account rows under `labels` (including the `"use case"` spaced
/// variant).
pub fn voice_row(voice: &Map<String, Value>) -> Map<String, Value> {
    let labels = voice
        .get("labels")
        .and_then(|v| v.as_object());
    let mut row = Map::new();
    row.insert(
        "voice_id".to_string(),
        voice.get("voice_id").cloned().unwrap_or(Value::Null),
    );
    row.insert(
        "name".to_string(),
        voice.get("name").cloned().unwrap_or(Value::Null),
    );
    for key in ["gender", "age", "accent", "language", "descriptive", "use_case"] {
        let spaced = key.replace('_', " ");
        let picked = [
            voice.get(key),
            labels.and_then(|l| l.get(key)),
            labels.and_then(|l| l.get(spaced.as_str())),
        ]
        .into_iter()
        .flatten()
        .find(|v| is_truthy(v))
        .cloned();
        if let Some(value) = picked {
            row.insert(key.to_string(), value);
        }
    }
    if voice.get("category").map(is_truthy).unwrap_or(false) {
        row.insert(
            "category".to_string(),
            voice.get("category").cloned().unwrap_or(Value::Null),
        );
    }
    if voice.get("description").map(is_truthy).unwrap_or(false) {
        let description = clip_description(
            voice.get("description").unwrap_or(&Value::Null),
        );
        row.insert("description".to_string(), Value::String(description));
    }
    // A library voice billed at a custom credit multiplier (1 and 1.0 are the
    // standard rate, as is Python-True which compares equal to 1).
    if let Some(rate) = voice.get("rate") {
        let standard = rate.is_null()
            || matches!(rate, Value::Bool(true))
            || matches!(rate, Value::Number(n) if n.as_i64() == Some(1) || n.as_u64() == Some(1) || n.as_f64() == Some(1.0));
        if !standard {
            row.insert("credit_rate".to_string(), rate.clone());
        }
    }
    if voice.get("preview_url").map(is_truthy).unwrap_or(false) {
        row.insert(
            "preview_url".to_string(),
            voice.get("preview_url").cloned().unwrap_or(Value::Null),
        );
    }
    row
}

/// Upstream `_request_params`: `(path, params)` for one source; `Err` carries
/// the `ValueError` text for a bad cursor or sort.
pub fn request_params(
    source: &str,
    query: &str,
    filters: &[(String, String)],
    use_case: &str,
    sort: &str,
    page: &str,
    page_size: i64,
) -> Result<(String, Vec<(String, String)>), String> {
    let mut params: Vec<(String, String)> = Vec::new();
    params.push(("page_size".to_string(), page_size.to_string()));
    params.extend(filters.iter().cloned());
    if !query.is_empty() {
        params.push(("search".to_string(), query.to_string()));
    }
    if source == "account" {
        params.push(("include_total_count".to_string(), "false".to_string()));
        if !page.is_empty() {
            params.push(("next_page_token".to_string(), page.to_string()));
        }
        return Ok(("/v2/voices".to_string(), params));
    }
    if !page.is_empty() && !page.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Invalid library page '{page}': pass next_page from the previous result."
        ));
    }
    if !sort.is_empty() && !LIBRARY_SORTS.contains(&sort) {
        return Err(format!(
            "find_voices.sort must be one of {}",
            LIBRARY_SORTS.join(", ")
        ));
    }
    params.push((
        "sort".to_string(),
        if sort.is_empty() {
            LIBRARY_SORTS[0].to_string()
        } else {
            sort.to_string()
        },
    ));
    if !use_case.is_empty() {
        params.push(("use_cases".to_string(), use_case.to_string()));
    }
    params.push((
        "page".to_string(),
        if page.is_empty() {
            "0".to_string()
        } else {
            page.to_string()
        },
    ));
    Ok(("/v1/shared-voices".to_string(), params))
}

/// Upstream `_next_page`: the following page number (library) or cursor token
/// (account), or `None` when the body reports no more pages.
pub fn next_page(source: &str, body: &Map<String, Value>, page: &str) -> Option<String> {
    if body.get("has_more").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    if source == "account" {
        return body
            .get("next_page_token")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    let current = if page.is_empty() {
        0
    } else {
        page.parse::<i64>().unwrap_or(0)
    };
    Some((current + 1).to_string())
}

fn find_arg(find: Option<&Map<String, Value>>, name: &str) -> String {
    // Upstream `str(find.get(name) or "")`: falsy values render as "".
    let value = find.and_then(|m| m.get(name)).unwrap_or(&Value::Null);
    if !is_truthy(value) {
        return String::new();
    }
    value_as_text(value).trim().to_string()
}

/// Upstream `int(find.get("page_size") or _DEFAULT_PAGE_SIZE)` with the
/// `try/except` fallback: falsy values take the default, unparseable strings
/// take the default, then the result clamps to 1–100.
fn parse_page_size(find: Option<&Map<String, Value>>) -> i64 {
    let raw = find.and_then(|m| m.get("page_size")).unwrap_or(&Value::Null);
    if !is_truthy(raw) {
        return DEFAULT_PAGE_SIZE;
    }
    let parsed = match raw {
        Value::Bool(true) => 1,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                u as i64
            } else if let Some(f) = n.as_f64() {
                f.trunc() as i64
            } else {
                DEFAULT_PAGE_SIZE
            }
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                DEFAULT_PAGE_SIZE
            } else {
                trimmed.parse::<i64>().unwrap_or(DEFAULT_PAGE_SIZE)
            }
        }
        _ => DEFAULT_PAGE_SIZE,
    };
    parsed.max(1).min(MAX_PAGE_SIZE)
}

/// Upstream `search_voices`: search one ElevenLabs voice source and return a
/// compact, paginated JSON page.
pub fn search_voices(find: &Value, tts_config: &Value, api_key: &str) -> String {
    let find_map = find.as_object();
    let raw_source = find_arg(find_map, "source");
    let source = if raw_source.is_empty() {
        SOURCES[0].to_string()
    } else {
        raw_source.to_lowercase()
    };
    if !SOURCES.contains(&source.as_str()) {
        return tool_error(
            format!("find_voices.source must be one of {}", SOURCES.join(", ")),
            &success_false(),
        );
    }
    let size = parse_page_size(find_map);
    let filters: Vec<(String, String)> = FILTERS
        .iter()
        .filter_map(|name| {
            let value = find_arg(find_map, name);
            if value.is_empty() {
                None
            } else {
                Some((name.to_string(), value.to_lowercase()))
            }
        })
        .collect();
    let page = find_arg(find_map, "page");
    let (path, params) = match request_params(
        &source,
        &find_arg(find_map, "query"),
        &filters,
        &find_arg(find_map, "use_case").to_lowercase(),
        &find_arg(find_map, "sort").to_lowercase(),
        &page,
        size,
    ) {
        Ok(ok) => ok,
        Err(exc) => return tool_error(exc, &success_false()),
    };
    let elevenlabs = tts_config.get("elevenlabs");
    let configured_base = elevenlabs
        .and_then(|e| e.get("base_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let base_url = if configured_base.is_empty() {
        DEFAULT_ELEVENLABS_BASE_URL.to_string()
    } else {
        configured_base.to_string()
    };
    let base_url = base_url.trim_end_matches('/').to_string();
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs_f64(TIMEOUT_SECONDS))
        .build()
    {
        Ok(client) => client,
        Err(e) => {
            return tool_error(
                format!("ElevenLabs voice search failed: {e}"),
                &success_false(),
            );
        }
    };
    let response = match client
        .get(format!("{base_url}{path}"))
        .query(&params)
        .header("xi-api-key", api_key)
        .header("accept", "application/json")
        .send()
    {
        Ok(response) => response,
        Err(e) => {
            return tool_error(
                format!("ElevenLabs voice search failed: {e}"),
                &success_false(),
            );
        }
    };
    let status = response.status().as_u16();
    let text = match response.bytes() {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            return tool_error(
                format!("ElevenLabs voice search failed: {e}"),
                &success_false(),
            );
        }
    };
    if status != 200 {
        log::warn!("ElevenLabs {path} returned HTTP {status}");
        let snippet: String = text.chars().take(300).collect();
        return tool_error(
            format!("ElevenLabs voice search failed (HTTP {status}): {snippet}"),
            &success_false(),
        );
    }
    let body: Value = match serde_json::from_str(&text) {
        Ok(body) => body,
        Err(_) => {
            return tool_error(
                "ElevenLabs voice search returned a non-JSON body".to_string(),
                &success_false(),
            );
        }
    };
    let body_map = body.as_object().cloned().unwrap_or_default();
    let voices: Vec<Value> = body_map
        .get("voices")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_object)
                .map(|v| Value::Object(voice_row(v)))
                .collect()
        })
        .unwrap_or_default();
    let count = voices.len();
    let elevenlabs_obj = elevenlabs.and_then(Value::as_object);
    let configured_voice_id = elevenlabs_obj
        .and_then(|e| e.get("voice_id"))
        .map(|v| {
            if is_truthy(v) {
                v.clone()
            } else {
                Value::Null
            }
        })
        .unwrap_or(Value::Null);
    let mut result = serde_json::json!({
        "success": true,
        "source": source,
        "count": count,
        "voices": voices,
        "next_page": next_page(&source, &body_map, &page),
        "configured_voice_id": configured_voice_id,
    });
    if source == "library" {
        if body_map.get("total_count").map(is_truthy).unwrap_or(false) {
            result["total"] = body_map.get("total_count").cloned().unwrap_or(Value::Null);
        }
    }
    serde_json::to_string(&result).expect("json")
}
