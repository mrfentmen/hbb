//! Pure parsing helpers for the cua-driver backend: MCP result flattening,
//! `list_windows` / `get_window_state` payload normalisation, key combos.
//!
//! PARITY: tools/computer_use/cua_backend_parse.py @ a6d60ed (whole module,
//! 272 LOC, ported 1:1). No I/O, no module state — every function depends
//! only on its inputs, so the MCP and CLI transports share them safely.
//!
//! DOCUMENTED DIVERGENCES (same names as in the module docs):
//! - `backend.ActionResult` / `backend.UIElement` — [`ActionResult`] and
//!   [`UiElement`] mirror their fields except `ActionResult.capture` (a
//!   `CaptureResult` this module never sets); they become re-exports when
//!   `tools.computer_use.backend` is ported. (`cua_backend_input` carries the
//!   same local `ActionResult` mirror until then.)
//! - `agent.image_eviction_policy.image_dimensions_from_bytes` —
//!   [`image_dimensions_from_bytes`] re-implements its PNG/JPEG header sniff
//!   (the only part this module needs) so computer_use never loads the
//!   eviction-policy module.
//! - Dict-in/dict-out helpers (`ingest_windows`, `apps_from_windows`,
//!   envelopes) use `serde_json` maps/values, mirroring the upstream dicts.
//! - `int()` overflow beyond `i64::MAX` yields `None` (Python ints are
//!   unbounded), and JSON bools never count as ints (Python
//!   `isinstance(True, int)` would admit them); driver pids/window ids
//!   never approach either range.

use fancy_regex::Regex;
use once_cell::sync::Lazy;
use serde_json::{Map, Value};

/// Windows the default capture skips: GNOME Shell / desktop backdrops that
/// capture as empty. `"@!"` marks GNOME helper windows.
pub const NON_APP_WINDOW_TITLE_PREFIXES: &[&str] =
    &["@!", "Desktop", "gnome-shell", "GNOME Shell"];

/// One interactable element on the current screen.
/// Mirrors `tools.computer_use.backend.UIElement` (defaults match).
#[derive(Debug, Clone, PartialEq)]
pub struct UiElement {
    /// 1-based SOM index.
    pub index: i64,
    /// AX role (AXButton, AXTextField, …).
    pub role: String,
    /// AXTitle / AXDescription / AXValue snippet.
    pub label: String,
    /// x, y, w, h (logical px). The markdown path carries none, so it is
    /// always `(0, 0, 0, 0)` there; the driver resolves the frame.
    pub bounds: (i64, i64, i64, i64),
    /// Owning bundle ID or app name.
    pub app: String,
    /// Owning process PID.
    pub pid: i64,
    /// SkyLight / CG window ID.
    pub window_id: i64,
    pub attributes: Map<String, Value>,
    /// Opaque `s{snapshot_hex}:{index}` handle for explicit stale-detection.
    /// None on older drivers.
    pub element_token: Option<String>,
}

impl UiElement {
    fn indexed(index: i64, role: &str, label: &str, bounds: (i64, i64, i64, i64)) -> Self {
        UiElement {
            index,
            role: role.to_string(),
            label: label.to_string(),
            bounds,
            app: String::new(),
            pid: 0,
            window_id: 0,
            attributes: Map::new(),
            element_token: None,
        }
    }
}

/// Result of any action (click / type / scroll / drag / key / wait).
/// Mirrors `tools.computer_use.backend.ActionResult` except `capture`
/// (input actions never set it). `ok` is tool/transport success only —
/// NOT the semantic verdict; read `effect` / `escalation`.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionResult {
    pub ok: bool,
    pub action: String,
    /// Human-readable summary.
    pub message: String,
    /// Debugging / telemetry extras.
    pub meta: Map<String, Value>,
    /// AX read-back: Some(true) confirmed, Some(false) unconfirmed, None n/a.
    pub verified: Option<bool>,
    /// "confirmed" | "unverifiable" | "suspected_noop".
    pub effect: Option<String>,
    /// `{"recommended": ..., "reason": ...}` when the driver recommends
    /// climbing the ladder.
    pub escalation: Option<Value>,
    /// Delivery rung that ran (e.g. "ax", "x11_pixel", "cgevent_fg").
    pub path: Option<String>,
    /// AX walk found no actionable elements (act by px instead).
    pub degraded: Option<bool>,
    /// The delivery_mode the caller requested, echoed back.
    pub delivery_mode: Option<String>,
    /// Refusal code, e.g. "background_unavailable".
    pub code: Option<String>,
}

/// Read an MCP model field across the 1.x -> 2.x rename: 2.0 exposes
/// snake_case and keeps camelCase only as a serialization alias, so reading
/// `isError` on a 2.x result is always a miss. Snake wins when present.
pub fn mcp_field<'a>(value: &'a Value, snake: &str, camel: &str) -> Option<&'a Value> {
    let obj = value.as_object()?;
    if let Some(hit) = obj.get(snake) {
        return Some(hit);
    }
    obj.get(camel)
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(hit) => *hit,
        Value::Number(hit) => hit.as_i64().is_none_or(|n| n != 0)
            && hit.as_u64().is_none_or(|n| n != 0)
            && hit.as_f64().is_none_or(|n| n != 0.0),
        Value::String(hit) => !hit.is_empty(),
        Value::Array(hit) => !hit.is_empty(),
        Value::Object(hit) => !hit.is_empty(),
    }
}

fn typed_str(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(hit)) => Some(hit.clone()),
        _ => None,
    }
}

fn typed_bool(value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(hit)) => Some(*hit),
        _ => None,
    }
}

/// Build an ActionResult, lifting cua-driver's structured verdict.
/// structuredContent is canonical, the flattened `meta` copy the fallback.
/// Every structured field is additive: a driver that omits one leaves the
/// attribute `None` so old drivers see unchanged behavior.
pub fn action_result_from(
    name: &str,
    ok: bool,
    message: &str,
    meta: Map<String, Value>,
    structured: Option<&Value>,
    requested_delivery: Option<&str>,
) -> ActionResult {
    let empty = Map::new();
    let sc = structured.and_then(Value::as_object).unwrap_or(&empty);
    let raw = |key: &str| sc.get(key).or_else(|| meta.get(key));
    let code_raw = match raw("code") {
        Some(hit) if json_truthy(hit) => Some(hit),
        _ => raw("reason_code"),
    };
    ActionResult {
        ok,
        action: name.to_string(),
        message: message.to_string(),
        meta,
        verified: typed_bool(raw("verified")),
        effect: typed_str(raw("effect")),
        escalation: raw("escalation").filter(|hit| hit.is_object()).cloned(),
        path: typed_str(raw("path")),
        degraded: typed_bool(raw("degraded")),
        // What was asked for; the driver's `path` records the rung that ran.
        delivery_mode: requested_delivery.map(str::to_string),
        // Drivers spell refusal/limitation "code" or "reason_code".
        code: typed_str(code_raw),
    }
}

/// True when every window shares the same z_index (common on Linux/X11).
pub fn z_index_uninformative(windows: &[Value]) -> bool {
    fn key(window: &Value) -> String {
        match window.get("z_index") {
            Some(Value::Number(hit)) => {
                if let Some(n) = hit.as_i64() {
                    return format!("i{n}");
                }
                if let Some(n) = hit.as_u64() {
                    return format!("i{n}");
                }
                if let Some(n) = hit.as_f64() {
                    if n.fract() == 0.0 {
                        return format!("i{}", n.trunc() as i64);
                    }
                    return format!("f{n}");
                }
                "f?".to_string()
            }
            // Python bools are ints (True == 1).
            Some(Value::Bool(hit)) => format!("i{}", i64::from(*hit)),
            // Missing (upstream default 0); other types stay distinct, as in
            // the upstream set.
            None => "i0".to_string(),
            Some(other) => format!("x{other}"),
        }
    }
    let mut keys = windows.iter().map(key);
    match keys.next() {
        None => true,
        Some(first) => keys.all(|hit| hit == first),
    }
}

static XPROP_ACTIVE_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r"window id # (0x[0-9a-fA-F]+)").expect("xprop active re")
});
static XPROP_HEX_RE: Lazy<regex::Regex> =
    Lazy::new(|| regex::Regex::new(r"(0x[0-9a-fA-F]+)").expect("xprop hex re"));

/// Parse `xprop -root _NET_ACTIVE_WINDOW` stdout into a window id: the
/// `window id # 0x...` form first, falling back to the first hex token.
pub fn parse_xprop_net_active_window(stdout: &str) -> Option<i64> {
    fn parse_id(token: &str) -> Option<i64> {
        u32::from_str_radix(token.trim_start_matches("0x"), 16)
            .ok()
            .map(i64::from)
    }
    if let Some(caps) = XPROP_ACTIVE_RE.captures(stdout) {
        if let Some(hex) = caps.get(1) {
            return parse_id(hex.as_str());
        }
    }
    XPROP_HEX_RE.find(stdout).and_then(|hit| parse_id(hit.as_str()))
}

/// False for desktop/shell helper windows that capture as empty.
pub fn is_real_app_window(window: &Value) -> bool {
    let title = window
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let lower = title.to_lowercase();
    !NON_APP_WINDOW_TITLE_PREFIXES.iter().any(|prefix| {
        title.starts_with(prefix) || lower.starts_with(&prefix.to_lowercase())
    })
}

static ELEMENT_LINE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?m)^\s*(?:-\s+)?\[(\d+)\]\s+(\w+)(?:\s*=\s*"([^"]*)"|\s+"([^"]*)"|\s+\((?!\d+\))([^)]*)\))?(?:\s+(?:\(\d+\)\s+)?id=([^\s\[\]]+))?"#,
    )
    .expect("element line re")
});

/// Parse UIElements from get_window_state AX-tree markdown — last-resort
/// fallback for drivers without `structuredContent.elements`. Bounds are
/// always `(0, 0, 0, 0)` (the markdown carries none); the driver resolves
/// the frame for element-index clicks.
pub fn parse_elements_from_tree(markdown: &str) -> Vec<UiElement> {
    let mut out = Vec::new();
    let mut iter = ELEMENT_LINE_RE.captures_iter(markdown);
    while let Some(next) = iter.next() {
        let Ok(caps) = next else { continue };
        let (Some(index_m), Some(role_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let Ok(index) = index_m.as_str().parse::<i64>() else {
            continue;
        };
        // Groups 3-6: `= "value"` / `"quoted"` / `(paren)` / `id=` label
        // (first non-None wins).
        let label = caps
            .get(3)
            .or_else(|| caps.get(4))
            .or_else(|| caps.get(5))
            .or_else(|| caps.get(6))
            .map(|hit| hit.as_str().to_string())
            .unwrap_or_default();
        out.push(UiElement::indexed(
            index,
            role_m.as_str(),
            &label,
            (0, 0, 0, 0),
        ));
    }
    out
}

fn frame_int(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(hit)) => {
            if let Some(n) = hit.as_i64() {
                return Some(n);
            }
            if let Some(n) = hit.as_u64() {
                return i64::try_from(n).ok();
            }
            hit.as_f64().filter(|n| n.is_finite()).map(|n| n.trunc() as i64)
        }
        Some(Value::Bool(hit)) => Some(i64::from(*hit)),
        Some(Value::String(hit)) => hit.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Read the canonical `structuredContent.elements` array: `element_index`,
/// `role`, `label` and, when AT-SPI / AXFrame returned usable bounds,
/// `frame` `{x, y, w, h}` — so real pixel bounds survive (the markdown path
/// loses them). Malformed entries are skipped.
pub fn parse_elements_from_structured(raw_elements: &[Value]) -> Vec<UiElement> {
    let mut out = Vec::new();
    for raw in raw_elements {
        let Some(obj) = raw.as_object() else { continue };
        let Some(index) = obj.get("element_index").and_then(|hit| hit.as_i64()) else {
            continue;
        };
        let role = obj
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let label = obj
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut bounds = (0, 0, 0, 0);
        if let Some(frame) = obj.get("frame").and_then(Value::as_object) {
            if !frame.is_empty() {
                let parts = ["x", "y", "w", "h"].map(|key| frame_int(frame.get(key)));
                if let [Some(x), Some(y), Some(w), Some(h)] = parts {
                    bounds = (x, y, w, h);
                }
            }
        }
        // Opaque `s{snapshot_hex}:{index}` token — the driver owns parse +
        // LRU semantics.
        let token = obj
            .get("element_token")
            .and_then(Value::as_str)
            .filter(|hit| !hit.is_empty())
            .map(str::to_string);
        let mut element = UiElement::indexed(index, role, label, bounds);
        element.element_token = token;
        out.push(element);
    }
    out
}

const JPEG_SOF_MARKERS: [u8; 13] = [
    0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF,
];

fn png_dimensions(raw: &[u8]) -> Option<(i64, i64)> {
    if raw.len() < 24 || &raw[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes([raw[16], raw[17], raw[18], raw[19]]);
    let height = u32::from_be_bytes([raw[20], raw[21], raw[22], raw[23]]);
    Some((i64::from(width), i64::from(height)))
}

fn jpeg_dimensions(raw: &[u8]) -> Option<(i64, i64)> {
    if raw.len() <= 4 || &raw[..2] != b"\xff\xd8" {
        return None;
    }
    let mut i = 2;
    while i + 9 < raw.len() {
        if raw[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut marker = raw[i + 1];
        i += 2;
        while marker == 0xFF && i < raw.len() {
            marker = raw[i];
            i += 1;
        }
        if marker == 0xD8 || marker == 0xD9 {
            continue;
        }
        if marker == 0xDA || i + 2 > raw.len() {
            break;
        }
        let segment_len = u16::from_be_bytes([raw[i], raw[i + 1]]) as usize;
        if segment_len < 2 || i + segment_len > raw.len() {
            break;
        }
        if JPEG_SOF_MARKERS.contains(&marker) && segment_len >= 7 {
            let height = u16::from_be_bytes([raw[i + 3], raw[i + 4]]);
            let width = u16::from_be_bytes([raw[i + 5], raw[i + 6]]);
            return Some((i64::from(width), i64::from(height)));
        }
        i += segment_len;
    }
    None
}

/// Best-effort PNG/JPEG dimension sniff; `(0, 0)` when unreadable or
/// non-positive. Lives on the header bytes only, never a full decode.
pub fn image_dimensions_from_bytes(raw: &[u8]) -> (i64, i64) {
    let dims = png_dimensions(raw).or_else(|| jpeg_dimensions(raw));
    match dims {
        Some((width, height)) if width > 0 && height > 0 => (width, height),
        _ => (0, 0),
    }
}

/// Split get_window_state text into (summary_line, tree_markdown).
pub fn split_tree_text(full_text: &str) -> (String, String) {
    match full_text.find('\n') {
        Some(at) => (
            full_text[..at].to_string(),
            full_text[at + 1..].to_string(),
        ),
        None => (full_text.to_string(), String::new()),
    }
}

/// Parse 'cmd+s' / 'ctrl-alt-t' into (key, modifiers); last non-modifier
/// wins. Canonical home (also used by the input mixin): `command` -> `cmd`,
/// `alt` -> `option`, `control` -> `ctrl`.
pub fn parse_key_combo(keys: &str) -> (Option<String>, Vec<String>) {
    const MODIFIER_NAMES: [&str; 8] = [
        "cmd", "command", "shift", "option", "alt", "ctrl", "control", "fn",
    ];
    fn alias(part: &str) -> &str {
        match part {
            "command" => "cmd",
            "alt" => "option",
            "control" => "ctrl",
            other => other,
        }
    }
    let mut modifiers = Vec::new();
    let mut key = None;
    for part in keys
        .split(|hit| hit == '+' || hit == '-')
        .map(|piece| piece.trim().to_lowercase())
        .filter(|piece| !piece.is_empty())
    {
        let normalized = alias(&part);
        if MODIFIER_NAMES.contains(&normalized) {
            modifiers.push(normalized.to_string());
        } else {
            key = Some(part);
        }
    }
    (key, modifiers)
}

/// The normalised tool-result dict every transport emits:
/// `{data, images, [image_mime_types,] structuredContent, isError}`.
/// `image_mime_types` is only present when the transport can report it
/// (MCP image parts).
pub fn tool_envelope(
    data: Value,
    images: Vec<String>,
    structured: Option<Value>,
    is_error: bool,
    image_mime_types: Option<Vec<String>>,
) -> Value {
    let mut out = Map::new();
    out.insert("data".to_string(), data);
    out.insert(
        "images".to_string(),
        Value::Array(images.into_iter().map(Value::String).collect()),
    );
    if let Some(mimes) = image_mime_types {
        out.insert(
            "image_mime_types".to_string(),
            Value::Array(mimes.into_iter().map(Value::String).collect()),
        );
    }
    out.insert(
        "structuredContent".to_string(),
        structured.unwrap_or(Value::Null),
    );
    out.insert("isError".to_string(), Value::Bool(is_error));
    Value::Object(out)
}

/// Flatten an MCP CallToolResult into
/// `{data, images, image_mime_types, structuredContent, isError}`. `data`
/// is the joined text parts (parsed as JSON when it looks like JSON);
/// `image_mime_types` is parallel to `images` with `""` where the part
/// carried no mimeType (older drivers — callers then sniff the base64
/// prefix). Error is identity (`is_error is True`): mocks synthesising
/// truthy attributes must not read as failure.
pub fn extract_tool_result(mcp_result: &Value) -> Value {
    let mut data = Value::Null;
    let mut images: Vec<String> = Vec::new();
    let mut image_mime_types: Vec<String> = Vec::new();
    let mut text_chunks: Vec<&str> = Vec::new();
    if let Some(parts) = mcp_result.get("content").and_then(Value::as_array) {
        for part in parts {
            match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = part.get("text").and_then(Value::as_str).unwrap_or("");
                    text_chunks.push(text);
                }
                Some("image") => {
                    match part.get("data").and_then(Value::as_str) {
                        Some(hit) if !hit.is_empty() => {
                            images.push(hit.to_string());
                            let mime = mcp_field(part, "mime_type", "mimeType")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            image_mime_types.push(mime.to_string());
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    if !text_chunks.is_empty() {
        let joined = text_chunks
            .iter()
            .filter(|hit| !hit.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        let trimmed = joined.trim_start();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            data = serde_json::from_str(&joined).unwrap_or(Value::String(joined));
        } else {
            data = Value::String(joined);
        }
    }
    let structured = mcp_field(mcp_result, "structured_content", "structuredContent")
        .filter(|hit| json_truthy(hit))
        .cloned();
    // Identity, not truthiness: mocks/proxies synthesize truthy attributes.
    let is_error =
        mcp_field(mcp_result, "is_error", "isError") == Some(&Value::Bool(true));
    tool_envelope(data, images, structured, is_error, Some(image_mime_types))
}

/// Pull `(b64, mime_type)` out of a flattened tool result. cua-driver
/// delivers screenshots as an MCP `image` part (`images`) or as
/// `screenshot_png_b64` in structuredContent (newer builds, CLI transport);
/// checking both keeps capture() robust to the driver moving it.
pub fn image_from_tool_result(out: &Value) -> (Option<String>, Option<String>) {
    if let Some(images) = out.get("images").and_then(Value::as_array) {
        if let Some(Value::String(first)) = images.first() {
            if !first.is_empty() {
                let mime = out
                    .get("image_mime_types")
                    .and_then(Value::as_array)
                    .and_then(|hits| hits.first())
                    .and_then(Value::as_str)
                    .filter(|hit| !hit.is_empty())
                    .map(str::to_string);
                return (Some(first.clone()), mime);
            }
        }
    }
    let structured = out.get("structuredContent");
    let b64 = structured
        .and_then(|hit| hit.get("screenshot_png_b64"))
        .or_else(|| structured.and_then(|hit| hit.get("png_b64")))
        .and_then(Value::as_str)
        .filter(|hit| !hit.is_empty())
        .map(str::to_string);
    if let Some(b64) = b64 {
        let mime = structured
            .and_then(|hit| hit.get("screenshot_mime_type"))
            .or_else(|| structured.and_then(|hit| hit.get("mime_type")))
            .and_then(Value::as_str)
            .filter(|hit| !hit.is_empty())
            .map(str::to_string);
        return (Some(b64), mime);
    }
    (None, None)
}

/// `int(value)` for int/numeric-str inputs; None for bools, other types
/// and malformed strings.
pub fn int_or_none(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(_) => None,
        Value::Number(hit) => {
            if let Some(n) = hit.as_i64() {
                return Some(n);
            }
            if let Some(n) = hit.as_u64() {
                return i64::try_from(n).ok();
            }
            None
        }
        Value::String(hit) => hit.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// A positive integer, rejecting booleans and malformed values.
pub fn positive_int(value: &Value) -> Option<i64> {
    int_or_none(value).filter(|hit| *hit > 0)
}

/// True when `value` is a schema-filler id (`0` / negative) rather than a
/// target: some providers zero-fill every optional integer, and treating
/// that as targeting would drop the caller's `app=`. Non-numeric values
/// are NOT placeholders — they still reach validation.
pub fn is_placeholder_id(value: &Value) -> bool {
    int_or_none(value).is_some_and(|hit| hit <= 0)
}

/// Normalise cua-driver `list_windows` entries, dropping unusable ones.
/// Every downstream call needs integer `pid` and `window_id`; on X11 the
/// PID comes from the optional `_NET_WM_PID` property, so root/panel/popup
/// windows report `pid: null` — skip those instead of aborting the
/// enumeration. `z_index`: higher = closer to front; Wayland's null
/// (undefined stacking) sorts lowest so real windows stay above the
/// desktop.
pub fn ingest_windows(raw_windows: &[Value]) -> Vec<Map<String, Value>> {
    let mut windows = Vec::new();
    for raw in raw_windows {
        // Untrusted compatibility envelopes.
        let Some(obj) = raw.as_object() else { continue };
        let (Some(pid), Some(window_id)) = (
            obj.get("pid").and_then(positive_int),
            obj.get("window_id").and_then(positive_int),
        ) else {
            continue;
        };
        let z_index = match obj.get("z_index") {
            Some(Value::Number(_)) => obj.get("z_index").cloned().unwrap_or(Value::Null),
            _ => Value::from(0),
        };
        let mut window = Map::new();
        window.insert(
            "app_name".to_string(),
            obj.get("app_name")
                .and_then(Value::as_str)
                .map(Value::from)
                .unwrap_or(Value::from("")),
        );
        window.insert("pid".to_string(), Value::from(pid));
        window.insert("window_id".to_string(), Value::from(window_id));
        // Only explicit False means off-screen; null (Linux 0.6.x) means
        // unknown.
        window.insert(
            "off_screen".to_string(),
            Value::Bool(obj.get("is_on_screen") == Some(&Value::Bool(false))),
        );
        window.insert(
            "title".to_string(),
            obj.get("title")
                .and_then(Value::as_str)
                .map(Value::from)
                .unwrap_or(Value::from("")),
        );
        window.insert("z_index".to_string(), z_index);
        windows.push(window);
    }
    windows
}

/// list_windows payloads across cua-driver result shapes:
/// structuredContent.windows, then `windows` / `_legacy_windows` in the
/// text payload, then on the envelope itself.
pub fn windows_from_tool_result(out: &Value) -> Vec<Value> {
    let structured = out.get("structuredContent");
    let data = out.get("data");
    let candidates: [Option<&Value>; 3] = [structured, data, Some(out)];
    let keys: [&[&str]; 3] = [&["windows"], &["windows", "_legacy_windows"], &[
        "windows",
        "_legacy_windows",
    ]];
    for (container, names) in candidates.iter().zip(keys.iter()) {
        if let Some(obj) = container.and_then(|hit| hit.as_object()) {
            for key in names.iter() {
                if let Some(hit) = obj.get(*key) {
                    if let Some(list) = hit.as_array() {
                        if !list.is_empty() {
                            return list.clone();
                        }
                    }
                }
            }
        }
    }
    Vec::new()
}

/// `[{name, pid}]` apps derived from raw `list_windows` payloads.
pub fn apps_from_windows(windows: &[Value]) -> Vec<Map<String, Value>> {
    let mut apps = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for summary in ingest_windows(windows) {
        let name = summary
            .get("app_name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let pid = summary
            .get("pid")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        if seen.insert((name.to_string(), pid)) {
            let mut app = Map::new();
            app.insert("name".to_string(), Value::from(name));
            app.insert("pid".to_string(), Value::from(pid));
            apps.push(app);
        }
    }
    apps
}
