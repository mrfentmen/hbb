//! ``/cron`` on the shared gateway: read forms stay reads; writes run in the
//! owning profile on the gateway.
//!
//! PARITY: `gateway/session_cron_commands.py` @ a6d60ed (whole module).
//!
//! Upstream has two jobs here: `cron_read` classifies the shlex-split
//! argument, and `run_cron` asks `owner_lines` to build the classic CLI's
//! cron lines inside the owner's profile scope on an executor hop. The line
//! builder (`hermes_cli.cli_cron_lines.cron_command_lines`) and the owner
//! scope/hop (`session_info_reads`, `session_authorities`) are separate
//! modules, not ported here: callers pass a real builder, bound to their owner
//! scope. Nothing is defaulted or faked.
//!
//! Upstream awaits `asyncio.to_thread` (or the runner's executor hook); this
//! crate has no async runtime, so the hop is a thread and the caller's already
//! scoped builder carries the owner context across it.

use serde_json::{json, Value};

/// Owner-scoped line builder passed by the caller (never defaulted here).
pub type LineBuilder = Box<dyn FnOnce() -> Vec<String> + Send>;

/// The three read forms of `cron_read`, which keep the answer deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CronRead {
    Overview,
    List,
    ListAll,
}

impl CronRead {
    /// Upstream return strings, kept for callers that compare against them.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::List => "list",
            Self::ListAll => "list-all",
        }
    }

    /// `cron_read(tokens)`: shlex-split `/cron` argument -> read form.
    /// `None` is a write; such a form runs on the owner with no answer deadline.
    pub fn from_tokens(tokens: &[&str]) -> Option<Self> {
        if tokens.is_empty() {
            return Some(Self::Overview);
        }
        if tokens[0].to_lowercase() == "list"
            && tokens[1..]
                .iter()
                .all(|token| *token == "--all" || *token == "-a")
        {
            return Some(if tokens.len() > 1 {
                Self::ListAll
            } else {
                Self::List
            });
        }
        None
    }
}

/// `cron_read(tokens)` under its upstream name.
pub fn cron_read(tokens: &[&str]) -> Option<CronRead> {
    CronRead::from_tokens(tokens)
}

/// `'\n'.join(lines()).strip('\n')` as an `exec` reply. Only outer newlines
/// are stripped; inner blank lines and spaces stay.
fn exec_reply(lines: &[String]) -> Value {
    json!({
        "type": "exec",
        "output": lines.join("\n").trim_matches('\n').to_string(),
    })
}

/// `run_cron(authority, arg)`: render `/cron <arg>` on an executor hop, as
/// upstream's `await (offload or asyncio.to_thread)(build)` does. The runner's
/// context-aware hook is not ported; the caller's `cron_command_lines` must be
/// bound to `arg` and already scoped to the owner. No fallback builder here.
pub fn run_cron<F>(arg: String, cron_command_lines: F) -> Value
where
    F: FnOnce(&str) -> Vec<String> + Send + 'static,
{
    let build: LineBuilder = Box::new(move || cron_command_lines(&arg));
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        tx.send(build())
            .expect("cron line builder receiver dropped");
    });
    exec_reply(&rx.recv().expect("cron line builder panicked"))
}
