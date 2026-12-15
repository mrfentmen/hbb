# H12 task 126 — ACP transcript credential-leakage audit

Date: 2026-12-06. Branch: `agent/hermes/acp-hardening`. Static audit, no
process run (RULES §0.1). Targets: Rust `crates/hermes-acp` at this branch
(production surface after PR #145) and upstream adapter `acp_adapter/**`
at pin `a6d60ed` (`.upstream-pin/a6d60ed`, gitignored) for the persistence
behavior the Rust crate will grow into.

## Question

Task 126: do ACP transcripts (session history on the wire, in memory, or
persisted) leak credentials — API keys, bearer tokens, cookies, query
credentials?

## Rust surface (`crates/hermes-acp`, this branch)

| Site | Carries | Risk | Verdict |
|---|---|---|---|
| `Session` (`server/mod.rs:112-115`) | `session_id`, `cwd` only | none | CLEAN |
| `session/update` notification payloads (`turn.rs` `message_chunk`/`tool_call`/`tool_call_update`) | prompt-derived text chunks, tool ids/titles/kinds/status | prompt content in memory; not credentials | CLEAN with caveat 1 |
| Registry lifetime | `HashMap` inside `Server`; dropped with the connection (`close_session` frees early; EOF drops the rest, task-128 test) | no persistence, no cross-connection reuse | CLEAN |
| Logging | zero `println!`/`eprintln!`/`log`/`tracing` calls in `crates/hermes-acp/src/**` (grep, this branch) | nothing reaches stderr | CLEAN |
| Credential fields | grep for `api_key`/`token`/`credential`/`secret` matches only `Usage` token *counts* (`types.rs:357-361`) | no credential type exists in the crate | CLEAN |
| `authenticate` path | fails closed with app error `-32001`, no method values echoed beyond the request's own | none | CLEAN |

Caveat 1: prompt text and tool titles ride `session/update` payloads in
memory. That is the protocol's purpose (the client sent them); the
exposure ends at the connection. The upstream logging risk
(`h8-acp-log-audit.md`, `server.py:903` prompt snippet at INFO) has no Rust
counterpart today — the Rust crate logs nothing. If logging is added, that
audit's recommendation applies: log length + block count, not content,
behind a redacting formatter.

## Upstream pin (`acp_adapter/**` at `a6d60ed`)

| Site | Behavior | Verdict |
|---|---|---|
| `session.py:_persist` (~:422-490) | persists `session_meta` = `cwd`, `provider`, `base_url`, `api_mode`; **no key material** — `api_key` appears only in `_make_agent` runtime kwargs (`session.py:655`), never in `model_config`/history rows | CLEAN |
| `session.py` `SessionState.history` | message dicts (roles/content); transcript rows go to `state.db` via `replace_transcript`; content is conversation text, not credentials | CLEAN |
| Credential values in history | tool *outputs* could theoretically embed secrets copied by a model; that is a provider-content risk shared with every surface (H1 redaction fixtures own the shape) — no ACP-specific leak | CLEAN with shared caveat |
| `h8-acp-log-audit.md` | logging side audited 2026-12-05: one accepted prompt-snippet site, masked by `RedactingFormatter` | unchanged, still the only upstream finding |

## Verdict

Task 126: **CLEAN for credentials** — no credential value exists in the
Rust ACP surface, nothing is persisted or logged, and the upstream
persistence path stores route metadata (`provider`/`base_url`/`api_mode`),
never keys. The standing prompt-content caveats are the ones already
recorded in `h8-acp-log-audit.md`; no new finding.

## Provenance

- Rust: grep over `crates/hermes-acp/src/**` at this branch; manual read of
  `server/mod.rs`, `server/turn.rs`, `server/permission.rs`, `types.rs`.
- Upstream: pin `a6d60ed`, `session.py` (`SessionState`, `_persist`,
  `_make_agent`), cross-checked against `h8-acp-log-audit.md`.
- No secrets present in audited source; nothing redacted.

## H126 addendum (2026-12-08, branch `agent/hermes/acp-124-126`)

Static audit, no process run (RULES §0.1). New executable half:
`crates/hermes-acp/tests/h12b_hardening.rs`
(`transcripts_and_fixtures_carry_no_credentials`) scans the committed
fixtures plus one live benign-turn transcript for the secret shapes the
permission redactor covers (`permission.rs:162-185`).

Files scanned, all CLEAN:

- `verification/fixtures/acp/ide-client-session.json`
- `verification/fixtures/acp/permission-denied.json`
- `verification/fixtures/acp/h27_cancel_close.json`
- `verification/fixtures/acp/h27_permission_matrix.json`
- `verification/fixtures/acp/h27_tool_notifications.json`
- live transcript: `prompt_turn` notifications + response for a benign
  `ping` turn (in-memory only, nothing persisted)

Patterns asserted absent (same shapes as `redact_secrets`):

- kv assignments (`api_key|secret|token|passwd|password|auth_token|access_key`
  with `=`/`:` plus a value);
- `Bearer <token>`;
- token formats (`AKIA…`, `ghp_|gho_…`, `xox…`, `sk-…`).

Only `token`-count words matched (`usage` counts in
`ide-client-session.json` provenance, `PROVENANCE.md`); no credential
values. Permission wire stays redacted (H125 test asserts the timeout
bubble ends `failed`). Verdict: **CLEAN, no new finding**; standing
prompt-content caveats above unchanged.

Deferred: `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test` —
agent execution disabled; CI runs the gate.
