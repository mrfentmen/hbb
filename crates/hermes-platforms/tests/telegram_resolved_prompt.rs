//! Parity tests for `plugins.platforms.telegram.telegram_resolved_prompt.py`
//! @ a6d60ed. Mirrors `tests/gateway/test_telegram_approval_buttons.py`:
//! keep the rendered prompt minus the deadline, fall back on a rejected edit,
//! and leave the prompt alone on a network error. The HTTP cases below drive
//! the real `TelegramAdapter` through a local scripted listener.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};

use hermes_platforms::adapter::{MessageRef, PlatformError};
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::telegram_resolved_prompt::{
    edit_keeping_prompt, escape_html, escape_markdown_v2, PromptEditor, ResolvedPromptOutcome,
};

const PROMPT: &str =
    "<b>Dangerous command</b>\n<pre>rm -rf ./build &amp;&amp; ls</pre>\nReason: delete";
const DEADLINE: &str = "\n<i>doing nothing means it will not run</i>";
const DECISION: &str = "✅ Approved once by Ana & Bo (once)";

fn target() -> MessageRef {
    MessageRef {
        platform: "telegram".into(),
        chat: "12345".into(),
        message_id: "99".into(),
    }
}

#[derive(Clone, Copy)]
enum ScriptedFailure {
    None,
    BadRequest,
    Network,
}

struct RecordingEditor {
    failure: ScriptedFailure,
    html: RefCell<Vec<String>>,
    markdown: RefCell<Vec<String>>,
}

impl RecordingEditor {
    fn new(failure: ScriptedFailure) -> Self {
        Self {
            failure,
            html: RefCell::new(Vec::new()),
            markdown: RefCell::new(Vec::new()),
        }
    }
}

impl PromptEditor for RecordingEditor {
    fn edit_html(&self, _target: &MessageRef, text: &str) -> Result<(), PlatformError> {
        self.html.borrow_mut().push(text.to_owned());
        match self.failure {
            ScriptedFailure::None => Ok(()),
            ScriptedFailure::BadRequest => {
                Err(PlatformError::InvalidInput("Message is too long".into()))
            }
            ScriptedFailure::Network => Err(PlatformError::Transport("timed out".into())),
        }
    }

    fn edit_markdown_quiet(&self, _target: &MessageRef, text: &str) {
        self.markdown.borrow_mut().push(text.to_owned());
    }
}

#[test]
fn keeps_prompt_drops_deadline_and_appends_escaped_decision() {
    let editor = RecordingEditor::new(ScriptedFailure::None);
    let body = format!("{PROMPT}{DEADLINE}");
    let outcome =
        edit_keeping_prompt(&editor, &target(), Some(&body), DEADLINE, DECISION).unwrap();

    assert_eq!(outcome, ResolvedPromptOutcome::PromptKept);
    let html = editor.html.borrow();
    assert_eq!(html.len(), 1);
    assert!(html[0].starts_with(&format!("{PROMPT}\n\n— ")));
    assert!(!html[0].contains(DEADLINE));
    assert!(html[0].ends_with("✅ Approved once by Ana &amp; Bo (once)"));
    assert!(editor.markdown.borrow().is_empty());
}

#[test]
fn bad_request_falls_back_to_decision_only() {
    let editor = RecordingEditor::new(ScriptedFailure::BadRequest);
    let outcome = edit_keeping_prompt(&editor, &target(), Some(PROMPT), DEADLINE, DECISION).unwrap();

    assert_eq!(outcome, ResolvedPromptOutcome::DecisionOnly);
    assert_eq!(editor.html.borrow().len(), 1);
    assert_eq!(
        editor.markdown.borrow()[0],
        "✅ Approved once by Ana & Bo \\(once\\)"
    );
}

#[test]
fn network_error_keeps_prompt_without_a_second_edit() {
    let editor = RecordingEditor::new(ScriptedFailure::Network);
    let outcome = edit_keeping_prompt(&editor, &target(), Some(PROMPT), DEADLINE, DECISION).unwrap();

    assert_eq!(outcome, ResolvedPromptOutcome::NetworkKept);
    assert_eq!(editor.html.borrow().len(), 1);
    assert!(editor.markdown.borrow().is_empty());
}

#[test]
fn missing_or_empty_body_goes_straight_to_decision_only() {
    for body in [None, Some("")] {
        let editor = RecordingEditor::new(ScriptedFailure::None);
        let outcome =
            edit_keeping_prompt(&editor, &target(), body, DEADLINE, DECISION).unwrap();
        assert_eq!(outcome, ResolvedPromptOutcome::DecisionOnly);
        assert!(editor.html.borrow().is_empty());
        assert_eq!(editor.markdown.borrow().len(), 1);
    }
}

#[test]
fn other_edit_errors_propagate() {
    let editor = OtherErrorEditor;
    let err = edit_keeping_prompt(&editor, &target(), Some(PROMPT), DEADLINE, DECISION).unwrap_err();
    assert!(matches!(err, PlatformError::Auth(_)));
    assert!(editor.markdown.borrow().is_empty());
}

struct OtherErrorEditor {
    markdown: RefCell<Vec<String>>,
}

impl PromptEditor for OtherErrorEditor {
    fn edit_html(&self, _target: &MessageRef, _text: &str) -> Result<(), PlatformError> {
        Err(PlatformError::Auth("Unauthorized".into()))
    }

    fn edit_markdown_quiet(&self, _target: &MessageRef, text: &str) {
        self.markdown.borrow_mut().push(text.to_owned());
    }
}

#[test]
fn escaping_matches_html_escape_and_markdown_v2_reserved_chars() {
    assert_eq!(
        escape_html(r#"Ana & <Bo> "Bee" 'Cy'"#),
        "Ana &amp; &lt;Bo&gt; &quot;Bee&quot; &#x27;Cy&#x27;"
    );
    assert_eq!(escape_markdown_v2("a.b-c!d"), "a\\.b\\-c\\!d");
    assert_eq!(escape_markdown_v2("✅ Approved once"), "✅ Approved once");
}

type Requests = Vec<Vec<u8>>;

fn spawn_server(responses: Vec<(u16, &'static str)>) -> (String, JoinHandle<Requests>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            requests.push(read_request(&mut stream));
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{addr}"), handle)
}

fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let len = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body).unwrap();
    body
}

#[test]
fn real_adapter_sends_html_edit_then_markdown_fallback_on_bad_request() {
    let (base, server) = spawn_server(vec![
        (400, r#"{"ok":false,"description":"Message is too long"}"#),
        (200, r#"{"ok":true,"result":true}"#),
    ]);
    let adapter = TelegramAdapter::with_base_url("tok", base);
    let body = format!("{PROMPT}{DEADLINE}");
    let outcome =
        edit_keeping_prompt(&adapter, &target(), Some(&body), DEADLINE, DECISION).unwrap();
    assert_eq!(outcome, ResolvedPromptOutcome::DecisionOnly);

    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    let first: serde_json::Value = serde_json::from_slice(&requests[0]).unwrap();
    let expected_html = format!("{PROMPT}\n\n— {}", escape_html(DECISION));
    assert_eq!(first["parse_mode"].as_str(), Some("HTML"));
    assert_eq!(first["text"].as_str(), Some(expected_html.as_str()));
    assert_eq!(first["reply_markup"]["inline_keyboard"], serde_json::json!([]));
    let second: serde_json::Value = serde_json::from_slice(&requests[1]).unwrap();
    let expected_md = escape_markdown_v2(DECISION);
    assert_eq!(second["parse_mode"].as_str(), Some("MarkdownV2"));
    assert_eq!(second["text"].as_str(), Some(expected_md.as_str()));
    assert_eq!(second["reply_markup"]["inline_keyboard"], serde_json::json!([]));
}
