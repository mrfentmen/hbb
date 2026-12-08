//! TCP transport for the gateway server core (task 51): a real accept
//! loop over newline-delimited JSON-RPC frames, bearer-token handshake
//! from `GATEWAY_TOKEN` (fail-closed), one thread per connection driving
//! [`ServerCore`]. `close_on_disconnect` sessions are torn down with
//! fail-closed denial of any pending approval/clarify (tasks 55/56).

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use super::{Outbound, ServerCore};

/// A running listener. Dropping it is best-effort (the accept thread ends
/// when the listener fd closes on process exit; tests use short-lived
/// servers on ephemeral ports).
pub struct Listener {
    pub local_addr: std::net::SocketAddr,
}

/// Bind `addr`, spawn the accept loop, return the bound address.
///
/// # Errors
/// Propagates the OS bind error (port taken, permissions).
pub fn serve(server: &Arc<Mutex<ServerCore>>, addr: &str) -> std::io::Result<Listener> {
    let listener = TcpListener::bind(addr)?;
    let local_addr = listener.local_addr()?;
    let server = Arc::clone(server);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let server = Arc::clone(&server);
            std::thread::spawn(move || {
                if let Err(error) = handle_connection(&server, stream) {
                    log::debug!("gateway connection ended: {error}");
                }
            });
        }
    });
    Ok(Listener { local_addr })
}

/// One connection: bearer handshake, then the request loop.
fn handle_connection(
    server: &Arc<Mutex<ServerCore>>,
    stream: TcpStream,
) -> Result<(), std::io::Error> {
    let mut writer = stream.try_clone()?;
    let mut lines = BufReader::new(stream).lines();
    // Handshake: the first line is `Bearer <token>` (or the bare token).
    // Fail-closed on EOF, malformed input, or any mismatch.
    let auth_header = match lines.next() {
        Some(Ok(first)) => {
            let header = first.trim();
            if header.starts_with("Bearer ") || header.starts_with("bearer ") {
                header.to_string()
            } else {
                format!("Bearer {header}")
            }
        }
        _ => String::new(),
    };
    let authorized = lock(server).authorize_bearer(Some(&auth_header));
    if !authorized {
        writeln!(
            writer,
            r#"{{"jsonrpc":"2.0","error":{{"code":-32001,"message":"unauthorized"}},"id":null}}"#
        )?;
        return Ok(());
    }
    writeln!(
        writer,
        r#"{{"jsonrpc":"2.0","method":"event","params":{{"type":"gateway.ready","session_id":"","payload":{{"replay_epoch":{}}}}}}}"#,
        serde_json::to_string(&lock(server).replay_epoch().to_string())
            .unwrap_or_else(|_| "\"\"".into())
    )?;
    let mut session_ids: Vec<String> = Vec::new();
    let write_result: std::io::Result<()> = (|| {
        for line in lines.by_ref() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            // Revalidate the handshake bearer on every frame: a rotated
            // or expired token denies the next frame mid-session (task
            // 107), fail-closed, before any dispatch or state change.
            if !lock(server).authorize_bearer(Some(&auth_header)) {
                writeln!(
                    writer,
                    r#"{{"jsonrpc":"2.0","error":{{"code":-32001,"message":"unauthorized"}},"id":null}}"#
                )?;
                break;
            }
            // Release the server lock before socket writes: a slow
            // consumer must not stall every other connection (task 60).
            let outbounds = lock(server).handle_line(&line);
            for out in outbounds {
                if let Outbound::Event { session_id, .. } = &out {
                    if !session_ids.contains(session_id) {
                        session_ids.push(session_id.clone());
                    }
                }
                writeln!(writer, "{}", out.to_line())?;
            }
        }
        Ok(())
    })();
    // Disconnect or write failure: deny pending approvals/clarify
    // (fail-closed) and reap close_on_disconnect sessions — no leaked
    // state (tasks 55/56/60). A slow consumer can break the socket while
    // a frame is being written; cleanup must still run.
    lock(server).drop_client(&session_ids);
    write_result
}

fn lock(server: &Arc<Mutex<ServerCore>>) -> std::sync::MutexGuard<'_, ServerCore> {
    server
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
