//! Google Chat platform package entry (P4).
//!
//! PARITY: `plugins/platforms/google_chat/__init__.py` @ 5d59366 (whole module):
//! `from .adapter import register` + `__all__ = ["register"]`. Values are
//! independent literals from the adapter's `register()`.
//! Adapter body is a separate missing row; `register` records the entry
//! contract only.

use crate::{PlatformRegistration, PluginCtx};

/// Upstream `register_platform(name="google_chat", …)`.
pub const PLATFORM_NAME: &str = "google_chat";

// PARITY: `register(ctx)` entry point.
/// Package entry point — registers Google Chat with the plugin system.
pub fn register(ctx: &dyn PluginCtx) {
    ctx.register_platform(PlatformRegistration {
        name: PLATFORM_NAME.to_string(),
        label: "Google Chat".to_string(),
        required_env: vec!["GOOGLE_CHAT_SERVICE_ACCOUNT_JSON".to_string()],
        install_hint: "Run `hermes setup` to install Google Chat support.".to_string(),
    });
}

// PARITY: `plugins/platforms/google_chat/cards.py` @ a6d60ed (190 LOC).
// The card dict shapes and key order are the Cards v2 wire format. Rust has
// no `re` crate here, so the six substitutions in `format_message` are done
// with byte-boundary scans over the same patterns; serde_json's preserve_order
// Map keeps the same insertion order as Python dicts. No native deps.
pub mod cards {
    use serde_json::{json, Map, Value};

    // PARITY: `_INVISIBLE_RE` — codepoints Chat renders as tofu.
    fn is_invisible(c: char) -> bool {
        matches!(c,
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{200e}' | '\u{200f}'
            | '\u{2060}' | '\u{feff}'
        ) || ('\u{fe00}'..='\u{fe0f}').contains(&c)
            || ('\u{e0100}'..='\u{e01ef}').contains(&c)
    }

    fn placeholder(placeholders: &mut Vec<String>, value: String) -> String {
        let key = format!("\x00GC{}\x00", placeholders.len());
        placeholders.push(value);
        key
    }

    // PARITY: ``(```(?:[^\n]*\n)?[\s\S]*?```)``. The whole span (including an
    // optional language line) is protected before inline code.
    fn protect_fenced(text: &str, placeholders: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        loop {
            let Some(start) = rest.find("```") else {
                out.push_str(rest);
                return out;
            };
            let Some(end) = rest[start + 3..].find("```") else {
                out.push_str(rest);
                return out;
            };
            let end = start + 3 + end + 3;
            out.push_str(&rest[..start]);
            out.push_str(&placeholder(placeholders, rest[start..end].to_string()));
            rest = &rest[end..];
        }
    }

    // PARITY: ``(`[^`]+`)`` — at least one non-backtick char between ticks.
    fn protect_inline(text: &str, placeholders: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        loop {
            let Some(start) = rest.find('`') else {
                out.push_str(rest);
                return out;
            };
            let after = &rest[start + 1..];
            let Some(end) = after.find('`') else {
                out.push_str(rest);
                return out;
            };
            if end == 0 {
                // `[^`]+` needs a char; retry from the second tick.
                out.push_str(&rest[..=start]);
                rest = after;
                continue;
            }
            let end = start + 1 + end + 1;
            out.push_str(&rest[..start]);
            out.push_str(&placeholder(placeholders, rest[start..end].to_string()));
            rest = &rest[end..];
        }
    }

    // PARITY: ``^#{1,6}\s+(.+)$`` with MULTILINE, then `*stripped*`.
    fn convert_headers(text: &str, placeholders: &mut Vec<String>) -> String {
        let mut out = String::new();
        for line in text.split_inclusive('\n') {
            let (body, ending) = match line.strip_suffix('\n') {
                Some(body) => (body, "\n"),
                None => (line, ""),
            };
            let hashes = body.bytes().take_while(|b| *b == b'#').count();
            let after = body.get(hashes..).unwrap_or("");
            let converted = if (1..=6).contains(&hashes)
                && after.chars().next().is_some_and(char::is_whitespace)
            {
                let rest = after.trim_start();
                (!rest.is_empty()).then(|| format!("*{}*", rest.trim()))
            } else {
                None
            };
            match converted {
                Some(value) => out.push_str(&placeholder(placeholders, value)),
                None => out.push_str(body),
            }
            out.push_str(ending);
        }
        out
    }

    // PARITY: the ``***…***`` and ``**…**`` passes. `.+?` never crosses a
    // newline, so an inner newline makes this opening delimiter not a match.
    fn convert_pair(text: &str, delim: &str, wrap: fn(&str) -> String, placeholders: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        loop {
            let Some(start) = rest.find(delim) else {
                out.push_str(rest);
                return out;
            };
            let after = &rest[start + delim.len()..];
            let Some(end) = after.find(delim) else {
                out.push_str(rest);
                return out;
            };
            let inner = &after[..end];
            if inner.is_empty() || inner.contains('\n') {
                out.push_str(&rest[..start + delim.len()]);
                rest = after;
                continue;
            }
            let end = start + delim.len() + end + delim.len();
            out.push_str(&rest[..start]);
            out.push_str(&placeholder(placeholders, wrap(inner)));
            rest = &rest[end..];
        }
    }

    // PARITY: ``\[([^\]]+)\]\(([^)]+)\)`` -> `<url|text>`.
    fn convert_links(text: &str, placeholders: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        loop {
            let Some(start) = rest.find('[') else {
                out.push_str(rest);
                return out;
            };
            let after_open = &rest[start + 1..];
            let Some(bracket) = after_open.find(']') else {
                out.push_str(rest);
                return out;
            };
            let label = &after_open[..bracket];
            let after_bracket = &after_open[bracket + 1..];
            let Some(url_part) = after_bracket.strip_prefix('(') else {
                out.push_str(&rest[..=start]);
                rest = after_open;
                continue;
            };
            let Some(paren) = url_part.find(')') else {
                out.push_str(&rest[..=start]);
                rest = after_open;
                continue;
            };
            let url = &url_part[..paren];
            if label.is_empty() || url.is_empty() {
                out.push_str(&rest[..=start]);
                rest = after_open;
                continue;
            }
            let end = start + 1 + bracket + 1 + 1 + paren + 1;
            out.push_str(&rest[..start]);
            out.push_str(&placeholder(placeholders, format!("<{url}|{label}>")));
            rest = &rest[end..];
        }
    }

    // PARITY: `format_message` (lines 30-63). Code stays literal, Markdown
    // becomes Chat's dialect, tofu codepoints go, placeholder values come back.
    pub fn format_message(content: &str) -> String {
        if content.is_empty() {
            return String::new();
        }
        let mut placeholders = Vec::new();
        let mut text = protect_fenced(content, &mut placeholders);
        text = protect_inline(&text, &mut placeholders);
        text = convert_headers(&text, &mut placeholders);
        text = convert_pair(&text, "***", |s| format!("*_{s}_*"), &mut placeholders);
        text = convert_pair(&text, "**", |s| format!("*{s}*"), &mut placeholders);
        text = convert_links(&text, &mut placeholders);
        text = text.chars().filter(|c| !is_invisible(*c)).collect();
        // PARITY: `re.sub(r"  +", " ", text)` — ASCII spaces only.
        let mut collapsed = String::new();
        let mut previous_space = false;
        for c in text.chars() {
            if c == ' ' && previous_space {
                continue;
            }
            previous_space = c == ' ';
            collapsed.push(c);
        }
        for (i, value) in placeholders.iter().enumerate() {
            collapsed = collapsed.replace(&format!("\x00GC{i}\x00"), value);
        }
        collapsed
    }

    // PARITY: `str(value)` for JSON scalars, with Python's bool/None spellings.
    // Objects/arrays use Python repr quoting so non-string required fields
    // follow upstream's `str()` rather than JSON serialization.
    fn py_str(value: &Value) -> String {
        match value {
            Value::Null => "None".to_string(),
            Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            Value::Array(items) => format!(
                "[{}]",
                items.iter().map(py_repr).collect::<Vec<_>>().join(", ")
            ),
            Value::Object(map) => format!(
                "{{{}}}",
                map.iter()
                    .map(|(k, v)| format!("'{}': {}", k, py_repr(v)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    fn py_repr(value: &Value) -> String {
        match value {
            Value::String(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
            _ => py_str(value),
        }
    }

    fn truthy(value: Option<&Value>) -> bool {
        match value {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Number(n)) => n.as_f64().is_none_or(|f| f != 0.0),
            Some(Value::Array(items)) => !items.is_empty(),
            Some(Value::Object(map)) => !map.is_empty(),
        }
    }

    // PARITY: `_required_str` (lines 66-71).
    fn required_str(mapping: &Map<String, Value>, key: &str, context: &str) -> Result<String, String> {
        let text = mapping
            .get(key)
            .filter(|v| !v.is_null())
            .map(|v| py_str(v).trim().to_string())
            .unwrap_or_default();
        if text.is_empty() {
            Err(format!("{context}.{key} is required"))
        } else {
            Ok(text)
        }
    }

    // PARITY: `_copy_opt` (lines 74-79) — truthy source values only, in order.
    fn copy_opt(dst: &mut Map<String, Value>, src: &Map<String, Value>, keys: &[(&str, &str)]) {
        for (src_key, dst_key) in keys {
            if let Some(value) = src.get(*src_key).filter(|v| truthy(Some(*v))) {
                dst.insert((*dst_key).to_string(), Value::String(py_str(value)));
            }
        }
    }

    // PARITY: `_required_list` (lines 82-87).
    fn required_list<'a>(
        mapping: &'a Map<String, Value>,
        key: &str,
        error: &str,
    ) -> Result<&'a Vec<Value>, String> {
        match mapping.get(key).filter(|v| truthy(Some(*v))) {
            Some(Value::Array(items)) if !items.is_empty() => Ok(items),
            _ => Err(error.to_string()),
        }
    }

    // PARITY: `_button_to_chat` (lines 89-96) — parameters sorted by key.
    fn button_to_chat(button: &Value) -> Result<Value, String> {
        let m = button.as_object().ok_or("button must be an object")?;
        let text = required_str(m, "text", "button")?;
        let action = required_str(m, "action", "button")?;
        let empty = Map::new();
        let params = match m.get("parameters").filter(|v| truthy(Some(*v))) {
            None => &empty,
            Some(Value::Object(map)) => map,
            Some(_) => return Err("button.parameters must be an object".to_string()),
        };
        let mut sorted: Vec<_> = params.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        let parameters: Vec<Value> = sorted
            .into_iter()
            .map(|(key, value)| json!({"key": key.as_str(), "value": py_str(value)}))
            .collect();
        Ok(json!({
            "text": text,
            "onClick": {"action": {"function": action, "parameters": parameters}}
        }))
    }

    // PARITY: `_text_widget` / `_decorated_text_widget` (lines 99-107).
    fn text_widget(widget: &Map<String, Value>) -> Result<Value, String> {
        Ok(json!({
            "textParagraph": {"text": format_message(&required_str(widget, "text", "widget")?)}
        }))
    }

    fn decorated_text_widget(widget: &Map<String, Value>) -> Result<Value, String> {
        let mut decorated = Map::new();
        decorated.insert(
            "text".to_string(),
            Value::String(format_message(&required_str(widget, "text", "widget")?)),
        );
        decorated.insert(
            "wrapText".to_string(),
            Value::Bool(truthy(Some(
                widget.get("wrap_text").unwrap_or(&Value::Bool(true)),
            ))),
        );
        copy_opt(
            &mut decorated,
            widget,
            &[("top_label", "topLabel"), ("bottom_label", "bottomLabel")],
        );
        Ok(json!({"decoratedText": decorated}))
    }

    // PARITY: `_image_widget` (lines 110-112).
    fn image_widget(widget: &Map<String, Value>) -> Result<Value, String> {
        let mut image = Map::new();
        image.insert(
            "imageUrl".to_string(),
            Value::String(required_str(widget, "image_url", "widget")?),
        );
        copy_opt(&mut image, widget, &[("alt_text", "altText")]);
        Ok(json!({"image": image}))
    }

    // PARITY: `_buttons_widget` (lines 115-117).
    fn buttons_widget(widget: &Map<String, Value>) -> Result<Value, String> {
        let buttons = required_list(
            widget,
            "buttons",
            "button widgets require at least one button",
        )?;
        let rendered: Result<Vec<Value>, String> = buttons.iter().map(button_to_chat).collect();
        Ok(json!({"buttonList": {"buttons": rendered?}}))
    }

    // PARITY: `_selection_item` / `_selection_widget` (lines 120-137).
    fn selection_item(item: &Value) -> Result<Value, String> {
        let m = item.as_object().ok_or("selection items must be objects")?;
        Ok(json!({
            "text": required_str(m, "text", "selection item")?,
            "value": required_str(m, "value", "selection item")?,
            "selected": truthy(Some(m.get("selected").unwrap_or(&Value::Bool(false)))),
        }))
    }

    fn selection_widget(widget: &Map<String, Value>) -> Result<Value, String> {
        let name = required_str(widget, "name", "widget")?;
        let items = required_list(
            widget,
            "items",
            "selection widgets require at least one item",
        )?;
        let rendered: Result<Vec<Value>, String> = items.iter().map(selection_item).collect();
        let label = widget
            .get("label")
            .filter(|v| truthy(Some(*v)))
            .map(py_str)
            .unwrap_or_else(|| name.clone());
        let kind = widget
            .get("selection_type")
            .filter(|v| truthy(Some(*v)))
            .map(py_str)
            .unwrap_or_else(|| "CHECK_BOX".to_string());
        Ok(json!({
            "selectionInput": {"name": name, "label": label, "type": kind, "items": rendered?}
        }))
    }

    // PARITY: `_WIDGET_RENDERERS` + `_widget_to_chat` (lines 140-160).
    fn widget_to_chat(widget: &Value) -> Result<Value, String> {
        let m = widget.as_object().ok_or("card widgets must be objects")?;
        let widget_type = m
            .get("type")
            .filter(|v| truthy(Some(*v)))
            .map(py_str)
            .unwrap_or_default();
        let widget_type = widget_type.trim();
        match widget_type {
            "text" | "text_paragraph" => text_widget(m),
            "decorated_text" => decorated_text_widget(m),
            "buttons" | "button_list" => buttons_widget(m),
            "selection" | "selection_input" => selection_widget(m),
            "image" => image_widget(m),
            "divider" => Ok(json!({"divider": {}})),
            "" => Err("unsupported widget type: <missing>".to_string()),
            other => Err(format!("unsupported widget type: {other}")),
        }
    }

    // PARITY: `_section_to_chat` (lines 163-168).
    fn section_to_chat(section: &Value) -> Result<Value, String> {
        let m = section.as_object().ok_or("card sections must be objects")?;
        let widgets = required_list(
            m,
            "widgets",
            "card section widgets must contain at least one widget",
        )?;
        let rendered: Result<Vec<Value>, String> = widgets.iter().map(widget_to_chat).collect();
        let mut rendered_section = Map::new();
        rendered_section.insert("widgets".to_string(), Value::Array(rendered?));
        copy_opt(&mut rendered_section, m, &[("header", "header")]);
        Ok(Value::Object(rendered_section))
    }

    // PARITY: `_header_to_chat` (lines 171-179).
    fn header_to_chat(header: &Value) -> Result<Value, String> {
        let m = header.as_object().ok_or("card.header must be an object")?;
        let mut rendered = Map::new();
        rendered.insert(
            "title".to_string(),
            Value::String(required_str(m, "title", "card.header")?),
        );
        copy_opt(&mut rendered, m, &[("subtitle", "subtitle")]);
        if let Some(url) = m.get("image_url").filter(|v| truthy(Some(*v))) {
            rendered.insert("imageUrl".to_string(), Value::String(py_str(url)));
            let kind = m
                .get("image_type")
                .filter(|v| truthy(Some(*v)))
                .map(py_str)
                .unwrap_or_else(|| "SQUARE".to_string());
            rendered.insert("imageType".to_string(), Value::String(kind));
        }
        copy_opt(
            &mut rendered,
            m,
            &[("image_alt_text", "imageAltText")],
        );
        Ok(Value::Object(rendered))
    }

    // PARITY: `card_spec_to_cards_v2` (lines 182-190).
    pub fn card_spec_to_cards_v2(card_spec: &Value) -> Result<Value, String> {
        let m = card_spec.as_object().ok_or("card must be an object")?;
        let sections = required_list(
            m,
            "sections",
            "card.sections must contain at least one section",
        )?;
        let rendered: Result<Vec<Value>, String> = sections.iter().map(section_to_chat).collect();
        let mut card = Map::new();
        card.insert("sections".to_string(), Value::Array(rendered?));
        if let Some(header) = m.get("header").filter(|v| truthy(Some(*v))) {
            card.insert("header".to_string(), header_to_chat(header)?);
        }
        let card_id = m
            .get("card_id")
            .filter(|v| truthy(Some(*v)))
            .map(py_str)
            .unwrap_or_else(|| "hermes-card".to_string());
        let mut top = Map::new();
        top.insert("cardId".to_string(), Value::String(card_id));
        top.insert("card".to_string(), Value::Object(card));
        Ok(Value::Object(top))
    }
}
