# ACP contract — frozen method surface from the installed adapter

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h7-acp-surface`.

Pin: upstream `a6d60ed` (`.upstream-pin/a6d60ed`, gitignored; all citations
below are `acp_adapter/**` paths inside that pin). The ACP contract is
`agent-client-protocol==0.9.0` (pin `pyproject.toml:468`); the SDK is not
vendored in the pin tree, so response field lists below are extracted from
the adapter's own construction sites, not from the SDK schema.

Rust status: `crates/hermes-acp` does not exist on `main`
(`git ls-tree origin/main crates/`, 2026-12-05). Task 71 freezes the
surface; tasks 72–77 need production Rust that M1 lane rules forbid
("No production code in the M1 lanes", `agents/hermes.md`), so they stay
open with the blocker named. Tasks 78–80 need a real client session
against that runtime: blocked on the same runtime.

## Method surface (task 71)

Transport: JSON-RPC 2.0 over stdio, one object per newline; all logging to
stderr (`acp_adapter/entry.py:1-13`, `_setup_logging` at
`entry.py:131-145`). Entry point `hermes-acp = "acp_adapter.entry:main"`
(`pyproject.toml:609`). Server class `HermesACPAgent(SlashCommandsMixin,
acp.Agent)` (`server.py` class def).

Observed on the wire by the upstream probe
(`evals/acp_empty_session_wire.py`, `rpc()` calls at its lines 74-115):
`initialize`, `session/new`, `session/prompt`, `session/fork`,
`session/load`.

Handled in `acp_adapter/server.py` (method -> def line):

| JSON-RPC method | Handler | Response shape (observed fields) |
|---|---|---|
| `initialize` | `server.py:573` | `InitializeResponse` with `protocol_version` (`server.py:586`), `agent_info` name `"hermes-agent"` + version (`:587`), `agent_capabilities` `{load_session: true, prompt_capabilities: {image: true}, session_capabilities: {fork, list, resume}}` (`:588-594`), `auth_methods` (`:579,595`) |
| `authenticate` | `server.py:598` | acknowledges only a method id advertised in initialize (`:599-610`); terminal-setup succeeds only once credentials exist |
| `session/new` | `server.py:671` | `NewSessionResponse(session_id, models, modes, field_meta)` (`:676` + `_session_response_fields` `:660-664`) |
| `session/load` | `server.py:678` | `LoadSessionResponse | None`; unknown id -> `None` (logged, `:682-684`); must stream history via `session/update` BEFORE responding (`:638-651`) |
| `session/resume` | `server.py:688` | `ResumeSessionResponse(models, modes, field_meta)`; unknown id falls back to a new session (`:691-696`) |
| `session/fork` | `server.py:717` | `ForkSessionResponse(session_id)`; failed fork returns `session_id: ""` (`:721-723`) |
| `session/list` | `server.py:731` | `ListSessionsResponse`; `cursor` is a session id, unknown cursor -> empty page, fixed page size (`:734-739`) |
| `session/prompt` | `server.py:869` | `PromptResponse(stop_reason)`; stop reasons in code: `end_turn`, `refusal`, `cancelled` (`:874,880` + events path); unknown session -> `stop_reason: "refusal"` (`:874`) |
| `session/cancel` | `server.py:698` | notification; sets cancel event + hard interrupt, this turn only (`:704-715`) |
| `session/set_model` | `server.py` `set_session_model` (session settings block, `:1091`) | session settings method |
| `session/set_mode` | `server.py` `set_session_mode` (session settings block, `:1091`) | session settings method |
| `set_config_option` | `server.py` (session settings block, `:1091`) | extension method on the same block |

Outgoing notifications: `session/update` via `self._conn.session_update`
(`server.py:303-310`); update payloads include agent message/thinking
deltas, tool-call open/update/close (`events.py:78-133`), plan updates
rendered from todo state (`events.py:30-33`), session info, and usage
updates (`server.py:658-659`).

Liveness probes `ping` / `health` / `healthcheck` are not ACP methods; the
router answers JSON-RPC `-32601` and the adapter only silences the
traceback noise for those three (`entry.py:57-62`).

## Verdicts

| Task | Surface | Verdict |
|---|---|---|
| 71 | ACP method surface | FROZEN — table above, every field cited from pin source |
| 72-77 | initialize/session/prompt/cancel/permission Rust implementation | BLOCKED — `crates/hermes-acp` absent on main; production Rust not in M1 lane rules |
| 78-80 | real-client fixture test / permission-denied test / evidence with a real session | BLOCKED — needs the H7 runtime plus a live ACP client process; execution also disabled (§0.1) |

## Detail

- 71: permission bridging maps ACP option ids to Hermes approvals:
  `allow_once|allow_session|allow_always -> once|session|always`,
  `deny|deny_always -> deny` (`acp_adapter/permissions.py:12-16`); deny
  stays the default (options are only offered, never assumed). ACP has no
  session-scoped kind; `allow_session` uses kind `allow_always`
  (`permissions.py:40-44`).
- 72-77: per `agents/ASSIGNMENTS.md` the lane owns
  `crates/hermes-acp/**`, but `agents/hermes.md` header says "No
  production code in the M1 lanes". The freeze in this file is the M1
  deliverable; implementation tasks remain open.
- 78-80: the upstream probe (`evals/acp_empty_session_wire.py`) is the
  model for the later Rust client test: local HTTP model fixture, no paid
  inference, wire transcript + DB assertions. Adaptation is deferred —
  agent execution disabled, and the Rust runtime does not exist.

## Provenance

- Pin: upstream `a6d60ed`, `.upstream-pin/a6d60ed` (gitignored; exists in
  this worktree only — re-create via the Buffy pin flow if absent).
- Method: static read of `acp_adapter/server.py`, `events.py`,
  `permissions.py`, `entry.py`, `pyproject.toml`, and
  `evals/acp_empty_session_wire.py`. No process started, no oracle run
  (RULES §0.1).
- No secrets encountered; nothing to redact.
