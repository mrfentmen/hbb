//! Pipeline-facing Teams outbound delivery: meeting-summary writer (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/teams/summary_writer.py` — resolves delivery config, skips a
//! duplicate delivery unless forced, and writes the summary through an incoming webhook (Markdown)
//! or Microsoft Graph (HTML). The message id / web URL and the delivery receipt come back to the
//! caller.
//!
//! Divergences: upstream is async; here the bot transport is blocking. Env fallbacks are passed in
//! by the caller (this crate reads no environment), Graph auth is supplied through [`GraphClient`]
//! / a client factory, and the English strings from `locales/en.yaml` are pinned as constants.
//! The real webhook transport uses reqwest; tests inject a transport double.

use serde_json::{json, Map, Value};
use std::time::Duration;

/// JSON object used for delivery config and receipts.
pub type ConfigMap = Map<String, Value>;

/// Upstream `PlatformConfig` fields the resolver reads. Extra keys come from the platform config;
/// token and home-channel chat id fill `access_token` / `channel_id` only when absent.
#[derive(Debug, Default, Clone)]
pub struct PlatformConfig {
    pub extra: ConfigMap,
    pub token: String,
    pub home_channel_chat_id: Option<String>,
}

/// The Bot API Graph surface this writer needs: post a JSON body to a Graph path.
/// Errors must carry already-redacted text.
pub trait GraphClient {
    fn post_json(&self, path: &str, json_body: &Value) -> Result<Value, String>;
}

/// The webhook POST surface. Returns the HTTP status code; non-2xx is an error.
pub trait WebhookTransport {
    fn post_json(&self, url: &str, body: &Value) -> Result<u16, String>;
}

/// Real incoming-webhook transport, with upstream's 20-second timeout.
pub struct SystemWebhookTransport;

impl WebhookTransport for SystemWebhookTransport {
    fn post_json(&self, url: &str, body: &Value) -> Result<u16, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|error| error.to_string())?;
        let payload = serde_json::to_string(body).map_err(|error| error.to_string())?;
        let response = client
            .post(url)
            .header("Content-Type", "application/json")
            .body(payload)
            .send()
            .map_err(|error| error.to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("Teams webhook returned {}", status.as_u16()));
        }
        Ok(status.as_u16())
    }
}

/// Attribute-shaped summary payload; the teams-pipeline plugin owns the real model.
#[derive(Debug, Default, Clone)]
pub struct SummaryPayload {
    pub meeting_ref: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub key_decisions: Vec<String>,
    pub action_items: Vec<String>,
    pub risks: Vec<String>,
}

/// Factory seam for a caller-supplied Graph client (e.g. the teams-pipeline plugin).
pub type GraphFactory = Box<dyn Fn(&str) -> Result<Box<dyn GraphClient>, String>>;

/// Delivers a meeting summary to Teams via incoming webhook or Graph.
pub struct TeamsSummaryWriter {
    platform_config: Option<PlatformConfig>,
    graph_client: Option<Box<dyn GraphClient>>,
    graph_client_factory: Option<GraphFactory>,
    webhook_transport: Option<Box<dyn WebhookTransport>>,
}

impl Default for TeamsSummaryWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl TeamsSummaryWriter {
    /// No Graph client by default: Graph mode fails with the install hint until a caller supplies
    /// one. Webhook mode uses [`SystemWebhookTransport`].
    pub fn new() -> Self {
        Self {
            platform_config: None,
            graph_client: None,
            graph_client_factory: None,
            webhook_transport: None,
        }
    }

    pub fn with_platform_config(mut self, config: PlatformConfig) -> Self {
        self.platform_config = Some(config);
        self
    }

    pub fn with_graph_client(mut self, client: Box<dyn GraphClient>) -> Self {
        self.graph_client = Some(client);
        self
    }

    pub fn with_graph_client_factory(mut self, factory: GraphFactory) -> Self {
        self.graph_client_factory = Some(factory);
        self
    }

    pub fn with_webhook_transport(mut self, transport: Box<dyn WebhookTransport>) -> Self {
        self.webhook_transport = Some(transport);
        self
    }

    /// Upstream `_resolve_delivery_config`, minus the env fallbacks: those are caller input.
    fn resolve_delivery_config(&self, config: Option<&ConfigMap>) -> ConfigMap {
        let mut merged = ConfigMap::new();
        if let Some(platform) = &self.platform_config {
            for (key, value) in &platform.extra {
                merged.insert(key.clone(), value.clone());
            }
            if !platform.token.is_empty() && !merged.contains_key("access_token") {
                merged.insert(
                    "access_token".to_string(),
                    Value::String(platform.token.clone()),
                );
            }
            if let Some(chat_id) = &platform.home_channel_chat_id {
                merged
                    .entry("channel_id".to_string())
                    .or_insert_with(|| Value::String(chat_id.clone()));
            }
        }
        if let Some(config) = config {
            for (key, value) in config {
                merged.insert(key.clone(), value.clone());
            }
        }
        merged
    }

    /// Upstream `write_summary`: existing records short-circuit unless forced, then the mode is
    /// picked from `delivery_mode`/`mode` or inferred from the target fields.
    pub fn write_summary(
        &self,
        payload: &SummaryPayload,
        config: Option<&ConfigMap>,
        existing_record: Option<&ConfigMap>,
    ) -> Result<ConfigMap, String> {
        let merged = self.resolve_delivery_config(config);
        if let Some(record) = existing_record {
            if !parse_bool(merged.get("force_resend"), false) {
                return Ok(record.clone());
            }
        }
        match delivery_mode(&merged).as_str() {
            "incoming_webhook" => self.write_via_webhook(payload, &merged),
            "graph" => self.write_via_graph(payload, &merged),
            _ => Err("Teams delivery_mode must be 'incoming_webhook' or 'graph'.".to_string()),
        }
    }

    fn write_via_webhook(
        &self,
        payload: &SummaryPayload,
        config: &ConfigMap,
    ) -> Result<ConfigMap, String> {
        let url = string_field(config, "incoming_webhook_url");
        if url.is_empty() {
            return Err(
                "TEAMS_INCOMING_WEBHOOK_URL is required for incoming_webhook mode.".to_string(),
            );
        }
        let body = json!({"text": render_markdown(payload)});
        let status = match &self.webhook_transport {
            Some(transport) => transport.post_json(&url, &body)?,
            None => SystemWebhookTransport.post_json(&url, &body)?,
        };
        Ok(json!({
            "delivery_mode": "incoming_webhook",
            "webhook_url": url,
            "status_code": status,
            "delivered": true,
        })
        .as_object()
        .expect("an object literal")
        .clone())
    }

    fn write_via_graph(
        &self,
        payload: &SummaryPayload,
        config: &ConfigMap,
    ) -> Result<ConfigMap, String> {
        let token = string_field(config, "access_token");
        let owned;
        let client: &dyn GraphClient = if let Some(client) = &self.graph_client {
            client.as_ref()
        } else if let Some(factory) = &self.graph_client_factory {
            owned = factory(&token)?;
            owned.as_ref()
        } else {
            return Err(
                "Graph delivery mode needs a Microsoft Graph client: install the teams-pipeline \
                 plugin, or use delivery_mode: incoming_webhook."
                    .to_string(),
            );
        };

        let chat_id = string_field(config, "chat_id");
        let (path, target) = if !chat_id.is_empty() {
            (
                format!("/chats/{}/messages", quote(&chat_id)),
                json!({"target_type": "chat", "chat_id": chat_id}),
            )
        } else {
            let team_id = string_field(config, "team_id");
            let channel_id = string_field(config, "channel_id");
            if team_id.is_empty() || channel_id.is_empty() {
                return Err(
                    "Graph delivery mode requires chat_id, or both team_id and channel_id."
                        .to_string(),
                );
            }
            (
                format!(
                    "/teams/{}/channels/{}/messages",
                    quote(&team_id),
                    quote(&channel_id)
                ),
                json!({
                    "target_type": "channel",
                    "team_id": team_id,
                    "channel_id": channel_id,
                }),
            )
        };

        let body = json!({"body": {"contentType": "html", "content": render_html(payload)}});
        let response = client.post_json(&path, &body)?;
        let mut result = json!({"delivery_mode": "graph"})
            .as_object()
            .expect("an object literal")
            .clone();
        result.extend(target.as_object().expect("an object literal").clone());
        result.insert(
            "message_id".to_string(),
            response.get("id").cloned().unwrap_or(Value::Null),
        );
        result.insert(
            "web_url".to_string(),
            response.get("webUrl").cloned().unwrap_or(Value::Null),
        );
        Ok(result)
    }
}

/// Upstream `_parse_bool`: booleans pass through; a few trimmed lowercase strings are recognised.
fn parse_bool(value: Option<&Value>, default: bool) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::String(value)) => match value.trim().to_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => default,
        },
        _ => default,
    }
}

fn string_field(config: &ConfigMap, key: &str) -> String {
    config
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn delivery_mode(config: &ConfigMap) -> String {
    let mode = config
        .get("delivery_mode")
        .or_else(|| config.get("mode"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if !mode.is_empty() {
        return mode;
    }
    if !string_field(config, "incoming_webhook_url").is_empty() {
        return "incoming_webhook".to_string();
    }
    if !string_field(config, "chat_id").is_empty()
        || (!string_field(config, "team_id").is_empty()
            && !string_field(config, "channel_id").is_empty())
    {
        return "graph".to_string();
    }
    String::new()
}

/// Python `urllib.parse.quote(value, safe="")`: percent-encode every non-unreserved UTF-8 byte.
fn quote(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Python `html.escape(..., quote=True)`.
fn html_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(character),
        }
    }
    out
}

const EMPTY_SUMMARY: &str = "No summary available.";
const NONE_ITEM: &str = "None";

fn text(value: Option<&str>, default: &str) -> String {
    let trimmed = value.unwrap_or("").trim();
    if trimmed.is_empty() {
        default.to_string()
    } else {
        trimmed.to_string()
    }
}

fn title(payload: &SummaryPayload) -> String {
    if let Some(title) = payload.title.as_ref().filter(|title| !title.is_empty()) {
        return title.clone();
    }
    let meeting_id = payload
        .meeting_ref
        .as_deref()
        .filter(|id| !id.is_empty())
        .unwrap_or("summary");
    format!("Meeting {meeting_id}")
}

fn bullet_lines(values: &[String]) -> Vec<String> {
    let lines: Vec<String> = values
        .iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .map(|item| format!("- {item}"))
        .collect();
    if lines.is_empty() {
        vec![format!("- {NONE_ITEM}")]
    } else {
        lines
    }
}

fn render_markdown(payload: &SummaryPayload) -> String {
    let summary = text(payload.summary.as_deref(), EMPTY_SUMMARY);
    let mut lines = vec![
        format!("**{}**", title(payload)),
        String::new(),
        format!("Summary: {summary}"),
    ];
    for (heading, items) in [
        ("Key decisions", &payload.key_decisions),
        ("Action items", &payload.action_items),
        ("Risks", &payload.risks),
    ] {
        lines.push(String::new());
        lines.push(format!("{heading}:"));
        lines.extend(bullet_lines(items));
    }
    lines.join("\n")
}

fn render_html(payload: &SummaryPayload) -> String {
    let summary = html_escape(&text(payload.summary.as_deref(), EMPTY_SUMMARY));
    let mut blocks = vec![
        format!("<h2>{}</h2>", html_escape(&title(payload))),
        "<h3>Summary</h3>".to_string(),
        format!("<p>{summary}</p>"),
    ];
    for (heading, items) in [
        ("Key decisions", &payload.key_decisions),
        ("Action items", &payload.action_items),
        ("Risks", &payload.risks),
    ] {
        let rendered: String = items
            .iter()
            .filter(|item| !item.trim().is_empty())
            .map(|item| format!("<li>{}</li>", html_escape(item)))
            .collect();
        blocks.push(format!("<h3>{}</h3>", html_escape(heading)));
        if rendered.is_empty() {
            blocks.push(format!("<p>{}</p>", html_escape(NONE_ITEM)));
        } else {
            blocks.push(format!("<ul>{rendered}</ul>"));
        }
    }
    blocks.concat()
}
