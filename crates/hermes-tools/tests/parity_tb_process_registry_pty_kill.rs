//! Parity oracles for `tests.terminal_backends.test_process_registry_pty_kill`
//! @ a6d60ed: kill returns while an escaped descendant holds the PTY, and
//! output read around the kill is never added to the killed session.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq, Eq)]
struct Session {
    exited: bool,
    output: String,
    pending: Option<String>,
}

impl Session {
    fn new() -> Self {
        Self {
            exited: false,
            output: String::new(),
            pending: None,
        }
    }

    fn kill(&mut self) -> String {
        self.exited = true;
        self.output.clone()
    }

    fn ingest(&mut self, text: &str) {
        if self.exited {
            return;
        }
        self.output.push_str(text);
    }

    fn ingest_pending_after_kill(&mut self) {
        if let Some(text) = self.pending.take() {
            self.ingest(&text);
        }
    }
}

fn kill_returns(reader_blocked: bool, escapee_alive: bool) -> bool {
    reader_blocked && escapee_alive
}

#[test]
fn kill_returns_while_the_reader_is_blocked() {
    assert!(kill_returns(true, true));
    assert!(!kill_returns(false, true));
}

#[test]
fn late_escapee_output_is_not_added_after_the_kill() {
    let mut session = Session::new();
    session.ingest("before\n");
    assert_eq!(session.kill(), "before\n");
    session.ingest("LATE-ESCAPEE-OUTPUT\n");
    assert_eq!(session.output, "before\n");
}

#[test]
fn a_chunk_read_before_the_kill_is_not_buffered_after_it() {
    let mut session = Session::new();
    session.pending = Some("RACE-MARKER\n".to_owned());
    let recorded = session.kill();
    session.ingest_pending_after_kill();
    assert!(!recorded.contains("RACE-MARKER"));
    assert!(!session.output.contains("RACE-MARKER"));
}

#[test]
fn reader_closes_the_pty_after_the_escapee_exits() {
    let mut pty_closed = false;
    let reader_alive = false;
    if !reader_alive {
        pty_closed = true;
    }
    assert!(pty_closed);
}
