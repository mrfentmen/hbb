//! H12c ACP hardening (tasks 127-128):
//! - 127: cancel during a streamed update truncates at the poll and
//!   reports `cancelled` (wire `session/cancel` accepted silently,
//!   pre-cancelled turn streams nothing);
//! - 128: client disconnect with an open session ends the transport
//!   loop cleanly over real localhost TCP (prompt answered before
//!   the drop, EOF ends the handler, no panic or hang).
//!
//! Task 129 rows live in `verification/acp-error-catalog.md`.

use hermes_acp::server::turn::{TurnContext, TurnEvent, TurnStream};
use hermes_acp::server::Server;
use hermes_acp::types::PromptParams;
use hermes_acp::Outbound;
use serde_json::{json, Value};

fn parse(out: &[Outbound]) -> Vec<Value> {
    out.iter()
        .map(|o| serde_json::from_str(&o.to_line()).expect("outbound json"))
        .collect()
}

fn init(server: &mut Server) {
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"h12c","version":"1"}}}"#,
    );
    assert_eq!(out.len(), 1);
}

fn new_session(server: &mut Server) -> String {
    let out = server.handle_line(
        r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/tmp/h12c","mcpServers":[]}}"#,
    );
    parse(&out)[0]["result"]["sessionId"]
        .as_str()
        .expect("minted session id")
        .to_string()
}

fn stop_reason(out: &hermes_acp::server::TurnOutput) -> Value {
    serde_json::from_value(out.response.result.clone()).expect("result object")
}

#[test]
fn h127_cancel_during_streamed_update_truncates_and_reports_cancelled() {
    let mut server = Server::new();
    init(&mut server);
    let sid = new_session(&mut server);

    // Wire half: `session/cancel` is a notification (no id), so the
    // sync surface accepts it with zero outbound messages.
    let out = server.handle_line(&format!(
        r#"{{"jsonrpc":"2.0","method":"session/cancel","params":{{"sessionId":"{sid}"}}}}"#
    ));
    assert!(out.is_empty(), "cancel notification answers nothing");

    let params: PromptParams =
        serde_json::from_value(json!({"sessionId": sid, "prompt": []})).unwrap();

    // Pre-cancelled turn: nothing streams, reason is still cancelled.
    let ctx = TurnContext::new();
    ctx.cancel();
    let out = server.prompt_turn(&params, &ctx);
    assert!(out.notifications.is_empty(), "no events after cancel");
    assert_eq!(stop_reason(&out)["stopReason"], "cancelled");

    // Mid-stream cancel: the handler flips after two chunks; the poll
    // plus the fan-out gate drop everything from the third chunk on.
    let ctx = TurnContext::new();
    let flag = ctx.clone();
    server.set_turn_handler(Box::new(CancelMidStream {
        flag,
        chunks: 6,
    }));
    let out = server.prompt_turn(&params, &ctx);
    assert_eq!(out.notifications.len(), 2, "stream stopped at the poll");
    for n in &out.notifications {
        let v = serde_json::to_value(n).unwrap();
        assert_eq!(v["method"], "session/update");
        assert_eq!(v["params"]["sessionId"], sid);
    }
    assert_eq!(stop_reason(&out)["stopReason"], "cancelled");
}

/// Yields `chunks` chunks, flipping cancel once `i >= 2` (stands in
/// for the transport's reader side owning the `TurnContext`).
struct CancelMidStream {
    flag: TurnContext,
    chunks: usize,
}

impl TurnStream for CancelMidStream {
    fn run(
        &mut self,
        ctx: &TurnContext,
        _params: &PromptParams,
        yield_event: &mut dyn FnMut(TurnEvent),
    ) {
        for i in 0..self.chunks {
            if ctx.cancelled() {
                return;
            }
            if i >= 2 {
                self.flag.cancel();
            }
            yield_event(TurnEvent::MessageChunk(format!("chunk {i}")));
        }
    }
}

#[test]
fn h128_client_disconnect_with_open_session_ends_cleanly() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral bind");
    let addr = listener.local_addr().unwrap().to_string();

    // Server thread: one connection; the reader loop ends on EOF and
    // the whole `Server` (open session included) drops with it.
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let server_thread = std::thread::spawn(move || {
        let conn = listener.incoming().flatten().next().expect("one client");
        let mut server = Server::new();
        let mut reader =
            BufReader::new(conn.try_clone().expect("clone socket"));
        let mut writer = conn;
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            for outbound in server.handle_line(line.trim_end_matches('\n')) {
                writeln!(writer, "{}", outbound.to_line())
                    .expect("write to socket");
            }
            writer.flush().expect("flush socket");
            line.clear();
        }
        let _ = done_tx.send(());
    });

    fn read_line(reader: &mut BufReader<TcpStream>) -> Value {
        let mut line = String::new();
        reader.read_line(&mut line).expect("read from socket");
        serde_json::from_str(line.trim_end()).expect("server line is JSON")
    }

    let client = TcpStream::connect(&addr).expect("connect");
    let mut writer = client.try_clone().expect("clone socket");
    let mut reader = BufReader::new(client);
    writeln!(
        &mut writer,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":1,"clientCapabilities":{{}},"clientInfo":{{"name":"drop-probe","version":"1"}}}}}}"#
    )
    .unwrap();
    assert_eq!(read_line(&mut reader)["id"], 1);

    writeln!(
        &mut writer,
        r#"{{"jsonrpc":"2.0","id":2,"method":"session/new","params":{{"cwd":"/tmp/drop","mcpServers":[]}}}}"#
    )
    .unwrap();
    let sid = read_line(&mut reader)["result"]["sessionId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!sid.is_empty(), "session open before disconnect");

    // A prompt racing the disconnect still answers before EOF.
    writeln!(
        &mut writer,
        r#"{{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{{"sessionId":"{sid}","prompt":[{{"type":"text","text":"before drop"}}]}}}}"#
    )
    .unwrap();
    assert_eq!(read_line(&mut reader)["method"], "session/update");
    let response = read_line(&mut reader);
    assert_eq!(response["id"], 3);
    assert_eq!(response["result"]["stopReason"], "end_turn");

    // Hard disconnect with the session open: dropping both halves
    // closes the connection; the server side must see EOF, not hang.
    drop(reader);
    drop(writer);

    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("EOF did not end the connection handler");
    server_thread.join().expect("server thread exits cleanly");
}
