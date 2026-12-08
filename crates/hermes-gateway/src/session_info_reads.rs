//! Owner-local `slash.exec` reports (`/toolsets`, `/platforms`).
//!
//! PARITY: `gateway/session_info_reads.py` @ a6d60ed (whole module).
//!
//! The module has three jobs: pick the report by `READS` key, build its lines
//! inside the session owner's profile scope on an executor hop, and return an
//! `exec` reply whose output is the joined lines with outer newlines stripped.
//!
//! Boundary: `owner_scope` and `policy_for_source` live in
//! `session_authorities` / `session_policy`; the report text lives in
//! `hermes_cli.cli_info_lines`. Those modules are not ported here, so callers
//! pass an already-scoped builder and the two real line builders. Nothing is
//! defaulted or faked when a caller omits one.

use serde_json::{json, Value};

type LineBuilder = Box<dyn FnOnce() -> Vec<String> + Send>;

/// Keys of upstream `READS`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InfoRead {
    Toolsets,
    Platforms,
}

impl InfoRead {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "toolsets" => Some(Self::Toolsets),
            "platforms" => Some(Self::Platforms),
            _ => None,
        }
    }
}

/// `owner_lines`' reply: `'\n'.join(lines()).strip('\n')`. Only newline
/// characters at the two ends are removed; inner blanks and spaces stay.
pub fn exec_reply(lines: &[String]) -> Value {
    json!({
        "type": "exec",
        "output": lines.join("\n").trim_matches('\n'),
    })
}

/// Run an owner line builder on the executor hop (`offload = true`) or on the
/// calling thread when no hop was supplied, as upstream's `offload or
/// asyncio.to_thread` does.
pub fn owner_lines(build: LineBuilder, offload: bool) -> Value {
    let lines = if offload {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            tx.send(build()).expect("owner line builder receiver dropped");
        });
        rx.recv().expect("owner line builder panicked")
    } else {
        build()
    };
    exec_reply(&lines)
}

/// `run_info_read`: resolve the report by `name` with the session policy's
/// current toolsets (`None` = no frozen route, so `_toolsets` renders an empty
/// enabled set), then render it on the owner hop. Unknown names return `None`.
pub fn run_info_read<F, G>(
    name: &str,
    current_toolsets: Option<Vec<String>>,
    toolsets_lines: F,
    platforms_lines: G,
    offload: bool,
) -> Option<Value>
where
    F: FnOnce(&[String]) -> Vec<String> + Send + 'static,
    G: FnOnce() -> Vec<String> + Send + 'static,
{
    let build: LineBuilder = match InfoRead::from_name(name)? {
        InfoRead::Toolsets => {
            let enabled = current_toolsets.unwrap_or_default();
            Box::new(move || toolsets_lines(&enabled))
        }
        InfoRead::Platforms => Box::new(move || platforms_lines()),
    };
    Some(owner_lines(build, offload))
}
