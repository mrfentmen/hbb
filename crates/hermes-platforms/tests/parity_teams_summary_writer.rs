//! Parity for `plugins/platforms/teams/summary_writer.py` @ `a6d60ed`.
//! Mirrors `TestTeamsSummaryWriter` in `tests/gateway/test_teams.py`. Transport seams are test doubles.

use std::cell::RefCell;
use std::rc::Rc;

use hermes_platforms::teams_summary_writer::{
    ConfigMap, GraphClient, PlatformConfig, SummaryPayload, TeamsSummaryWriter, WebhookTransport,
};
use serde_json::{json, Value};

#[derive(Clone)]
struct FakeGraph {
    response: Value,
    calls: Rc<RefCell<Vec<(String, Value)>>>,
}

impl FakeGraph {
    fn new(response: Value) -> Self {
        Self {
            response,
            calls: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl GraphClient for FakeGraph {
    fn post_json(&self, path: &str, json_body: &Value) -> Result<Value, String> {
        self.calls
            .borrow_mut()
            .push((path.to_string(), json_body.clone()));
        Ok(self.response.clone())
    }
}

#[derive(Clone)]
struct FakeWebhook {
    status: u16,
    calls: Rc<RefCell<Vec<(String, Value)>>>,
}

impl FakeWebhook {
    fn new(status: u16) -> Self {
        Self {
            status,
            calls: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl WebhookTransport for FakeWebhook {
    fn post_json(&self, url: &str, body: &Value) -> Result<u16, String> {
        self.calls
            .borrow_mut()
            .push((url.to_string(), body.clone()));
        Ok(self.status)
    }
}

fn payload() -> SummaryPayload {
    SummaryPayload {
        meeting_ref: Some("meeting-123".to_string()),
        title: Some("Weekly Sync".to_string()),
        summary: Some("Discussed launch readiness.".to_string()),
        key_decisions: vec!["Proceed with staged rollout.".to_string()],
        action_items: vec!["Send launch checklist.".to_string()],
        risks: vec!["QA sign-off still pending.".to_string()],
    }
}

fn config(value: Value) -> ConfigMap {
    value.as_object().expect("a JSON object").clone()
}

#[test]
fn graph_mode_without_a_client_names_the_teams_pipeline_plugin() {
    let writer = TeamsSummaryWriter::new();
    let cfg = config(json!({
        "delivery_mode": "graph",
        "team_id": "t",
        "channel_id": "c"
    }));

    let error = writer
        .write_summary(&payload(), Some(&cfg), None)
        .expect_err("Graph mode needs a client");

    assert!(error.contains("teams-pipeline"), "{error}");
}

#[test]
fn graph_client_factory_receives_the_resolved_access_token() {
    let tokens = Rc::new(RefCell::new(Vec::new()));
    let seen = tokens.clone();
    let client = FakeGraph::new(json!({"id": "m1"}));
    let writer = TeamsSummaryWriter::new().with_graph_client_factory(Box::new(move |token| {
        seen.borrow_mut().push(token.to_string());
        Ok(Box::new(client.clone()) as Box<dyn GraphClient>)
    }));
    let cfg = config(json!({
        "delivery_mode": "graph",
        "chat_id": "chat-1",
        "access_token": "tok"
    }));

    let result = writer
        .write_summary(&payload(), Some(&cfg), None)
        .expect("the factory supplies a Graph client");

    assert_eq!(*tokens.borrow(), vec!["tok".to_string()]);
    assert_eq!(result["message_id"], "m1");
    assert_eq!(result["target_type"], "chat");
}

#[test]
fn graph_delivery_posts_html_to_the_quoted_channel_path() {
    let client = FakeGraph::new(json!({
        "id": "msg-123",
        "webUrl": "http://127.0.0.1:8081/messages/123"
    }));
    let writer = TeamsSummaryWriter::new().with_graph_client(Box::new(client.clone()));
    let cfg = config(json!({
        "delivery_mode": "graph",
        "team_id": "team-1",
        "channel_id": "channel-1"
    }));

    let result = writer
        .write_summary(&payload(), Some(&cfg), None)
        .expect("Graph delivery succeeds");

    assert_eq!(result["target_type"], "channel");
    assert_eq!(result["message_id"], "msg-123");
    assert_eq!(result["web_url"], "http://127.0.0.1:8081/messages/123");
    let calls = client.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "/teams/team-1/channels/channel-1/messages");
    assert_eq!(calls[0].1["body"]["contentType"], "html");
    let content = calls[0].1["body"]["content"].as_str().unwrap();
    assert!(content.contains("Weekly Sync"), "{content}");
    assert!(content.contains("<h2>Weekly Sync</h2>"), "{content}");
    assert!(
        content.contains("<li>Proceed with staged rollout.</li>"),
        "{content}"
    );
    drop(calls);

    let mut special = payload();
    special.title = Some("A & B".to_string());
    special.summary = Some("<script>\"x\" & 'y'</script>".to_string());
    special.key_decisions.clear();
    writer.write_summary(&special, Some(&cfg), None).unwrap();
    let calls = client.calls.borrow();
    let escaped = calls[1].1["body"]["content"].as_str().unwrap();
    assert!(escaped.contains("<h2>A &amp; B</h2>"), "{escaped}");
    assert!(
        escaped.contains("&lt;script&gt;&quot;x&quot; &amp; &#x27;y&#x27;&lt;/script&gt;"),
        "{escaped}"
    );
    assert!(escaped.contains("Key decisions"), "{escaped}");
    assert!(escaped.contains("<p>None</p>"), "{escaped}");
}

#[test]
fn webhook_delivery_posts_rendered_markdown() {
    let transport = FakeWebhook::new(200);
    let writer = TeamsSummaryWriter::new().with_webhook_transport(Box::new(transport.clone()));
    let cfg = config(json!({
        "delivery_mode": "incoming_webhook",
        "incoming_webhook_url": "http://127.0.0.1:8081/hook"
    }));

    let result = writer
        .write_summary(&payload(), Some(&cfg), None)
        .expect("webhook delivery succeeds");

    assert_eq!(result["delivery_mode"], "incoming_webhook");
    assert_eq!(result["status_code"], 200);
    assert_eq!(result["delivered"], true);
    let calls = transport.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "http://127.0.0.1:8081/hook");
    let text = calls[0].1["text"].as_str().unwrap();
    assert!(
        text.starts_with("**Weekly Sync**\n\nSummary: Discussed launch readiness."),
        "{text}"
    );
    assert!(
        text.contains("Key decisions:\n- Proceed with staged rollout."),
        "{text}"
    );
    assert!(
        text.contains("Action items:\n- Send launch checklist."),
        "{text}"
    );
    assert!(
        text.contains("Risks:\n- QA sign-off still pending."),
        "{text}"
    );
}

#[test]
fn webhook_mode_without_a_url_is_rejected() {
    let writer = TeamsSummaryWriter::new().with_webhook_transport(Box::new(FakeWebhook::new(200)));
    let cfg = config(json!({"delivery_mode": "incoming_webhook"}));

    let error = writer
        .write_summary(&payload(), Some(&cfg), None)
        .expect_err("a webhook URL is required");

    assert!(error.contains("TEAMS_INCOMING_WEBHOOK_URL"), "{error}");
}

#[test]
fn an_existing_record_short_circuits_unless_force_resend_is_true() {
    let writer = TeamsSummaryWriter::new();
    let existing = config(json!({"id": "already-delivered", "delivery_mode": "graph"}));
    let base = json!({"delivery_mode": "graph"});
    let cfg = config(base);

    for value in [json!(true), json!("yes"), json!("ON"), json!("1")] {
        let mut forced = cfg.clone();
        forced.insert("force_resend".to_string(), value);
        let result = writer
            .write_summary(&payload(), Some(&forced), Some(&existing))
            .expect_err("forced resend needs a Graph client");
        assert!(result.contains("teams-pipeline"), "{result}");
    }
    for value in [json!(false), json!("off"), json!("bogus"), Value::Null] {
        let mut retained = cfg.clone();
        retained.insert("force_resend".to_string(), value);
        let result = writer
            .write_summary(&payload(), Some(&retained), Some(&existing))
            .expect("the existing record is returned unchanged");
        assert_eq!(result, existing);
    }
}

#[test]
fn delivery_mode_is_inferred_and_graph_ids_are_url_quoted() {
    let transport = FakeWebhook::new(204);
    let graph = FakeGraph::new(json!({"id": "g"}));
    let writer = TeamsSummaryWriter::new()
        .with_webhook_transport(Box::new(transport.clone()))
        .with_graph_client(Box::new(graph.clone()));

    let webhook = config(json!({"incoming_webhook_url": "http://127.0.0.1:8081/hook"}));
    let result = writer
        .write_summary(&payload(), Some(&webhook), None)
        .unwrap();
    assert_eq!(result["delivery_mode"], "incoming_webhook");

    let chat = config(json!({"chat_id": "c/1"}));
    let result = writer.write_summary(&payload(), Some(&chat), None).unwrap();
    assert_eq!(result["target_type"], "chat");

    let team = config(json!({"team_id": "t 1", "channel_id": "ch/2"}));
    writer.write_summary(&payload(), Some(&team), None).unwrap();

    let calls = graph.calls.borrow();
    assert_eq!(calls[0].0, "/chats/c%2F1/messages");
    assert_eq!(calls[1].0, "/teams/t%201/channels/ch%2F2/messages");

    let no_mode = config(json!({}));
    let error = writer
        .write_summary(&payload(), Some(&no_mode), None)
        .unwrap_err();
    assert!(error.contains("delivery_mode"), "{error}");
}

#[test]
fn explicit_config_wins_over_platform_config_and_env_fallback_keys_are_callers_job() {
    let platform = PlatformConfig {
        extra: config(json!({
            "delivery_mode": "incoming_webhook",
            "incoming_webhook_url": "http://127.0.0.1:8081/extra"
        })),
        token: "platform-token".to_string(),
        home_channel_chat_id: Some("home-channel".to_string()),
    };
    let tokens = Rc::new(RefCell::new(Vec::new()));
    let seen = tokens.clone();
    let client = FakeGraph::new(json!({"id": "g"}));
    let webhook = FakeWebhook::new(200);
    let writer = TeamsSummaryWriter::new()
        .with_platform_config(platform)
        .with_webhook_transport(Box::new(webhook.clone()))
        .with_graph_client_factory(Box::new(move |token| {
            seen.borrow_mut().push(token.to_string());
            Ok(Box::new(client.clone()) as Box<dyn GraphClient>)
        }));

    let extra_only = writer.write_summary(&payload(), None, None).unwrap();
    assert_eq!(extra_only["delivery_mode"], "incoming_webhook");
    assert_eq!(webhook.calls.borrow()[0].0, "http://127.0.0.1:8081/extra");

    let explicit = config(json!({
        "delivery_mode": "graph",
        "chat_id": "chat-1",
        "access_token": "override"
    }));
    writer
        .write_summary(&payload(), Some(&explicit), None)
        .unwrap();
    let inherited = config(json!({"delivery_mode": "graph", "chat_id": "chat-1"}));
    writer
        .write_summary(&payload(), Some(&inherited), None)
        .unwrap();
    assert_eq!(
        *tokens.borrow(),
        vec!["override".to_string(), "platform-token".to_string()]
    );
}
