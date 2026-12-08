//! Parity tests for `gateway/session_bot_state.py` @ a6d60ed, mirroring
//! upstream `tests/gateway/test_session_bot_state.py`. The real owner pieces
//! (admissions, approvals, clarify cards) are represented by the owned
//! authority projection in the module; no Python or fixture is involved.

use hermes_gateway::session_bot_state::{
    bot_chat_state, BotChatAuthority, ExecutionState, LiveSession, PendingPrompt,
};

fn running(generation: u64) -> LiveSession {
    LiveSession {
        execution_state: ExecutionState::Running,
        execution_generation: generation,
        pending: Vec::new(),
    }
}

fn prompt(kind: &'static str, generation: u64) -> PendingPrompt {
    PendingPrompt {
        kind,
        generation,
        active: true,
    }
}

fn authority_with(session: LiveSession) -> BotChatAuthority {
    let mut authority = BotChatAuthority::default();
    authority.sessions.insert("s".into(), session);
    authority
}

#[test]
fn idle_until_a_turn_runs_then_working() {
    let mut authority = BotChatAuthority::default();
    assert_eq!(bot_chat_state(&authority, "s"), "idle");

    // An open session with a queued admission is still idle: the handle's
    // execution state only turns running once the FIFO claims it.
    authority.sessions.insert(
        "s".into(),
        LiveSession {
            execution_state: ExecutionState::Idle,
            execution_generation: 1,
            pending: Vec::new(),
        },
    );
    assert_eq!(bot_chat_state(&authority, "s"), "idle");

    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.execution_state = ExecutionState::Running;
    }
    assert_eq!(bot_chat_state(&authority, "s"), "working");
}

#[test]
fn waiting_on_clarify_then_back_to_working_once_answered() {
    let mut authority = authority_with(running(7));
    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending.push(prompt("clarify", 7));
    }
    assert_eq!(bot_chat_state(&authority, "s"), "waiting_clarify");

    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending[0].active = false;
    }
    assert_eq!(bot_chat_state(&authority, "s"), "working");
}

#[test]
fn waiting_on_approval_wins_over_clarify_and_clears_on_resolve() {
    let mut authority = authority_with(running(7));
    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending.push(prompt("clarify", 7));
        live.pending.push(prompt("approval", 7));
    }
    assert_eq!(bot_chat_state(&authority, "s"), "waiting_approval");

    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending[1].active = false;
    }
    assert_eq!(bot_chat_state(&authority, "s"), "waiting_clarify");

    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending[0].active = false;
    }
    assert_eq!(bot_chat_state(&authority, "s"), "working");
}

#[test]
fn paused_while_the_owner_admits_nothing_new() {
    let mut authority = authority_with(running(7));
    authority.draining = true;
    assert_eq!(bot_chat_state(&authority, "s"), "paused");

    authority.draining = false;
    authority.retiring = true;
    assert_eq!(bot_chat_state(&authority, "s"), "paused");

    authority.sessions.clear();
    assert_eq!(bot_chat_state(&authority, "s"), "paused");
}

#[test]
fn stale_generation_and_non_running_turn() {
    let mut authority = authority_with(running(9));
    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending.push(prompt("approval", 8));
    }
    assert_eq!(bot_chat_state(&authority, "s"), "working");

    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.pending[0].generation = 9;
    }
    assert_eq!(bot_chat_state(&authority, "s"), "waiting_approval");

    {
        let live = authority.sessions.get_mut("s").unwrap();
        live.execution_state = ExecutionState::Terminal;
    }
    assert_eq!(bot_chat_state(&authority, "s"), "idle");
}
