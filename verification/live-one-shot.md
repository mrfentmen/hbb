# H3 live one-shot turn (task 31) + redaction before storage (task 32)

Date: 2026-12-06. Machine: `tests-MBP.lan` (macOS 27.0.1, arm64). Worktree:
`/Users/test/hbb-live`, branch `agent/hermes/live-evidence`, base
`origin/main` @ `07c0288` (PR #167 merge). Rule context: RULES.md §0.1 "No
project execution" (RULES.md:38-67) forbids agent sessions from running
`cargo`, tests, scripts, or `xtask` commands and states it "overrides every
task instruction" (RULES.md:41). Per its own protocol (RULES.md:57-59, §4
RULES.md:154-158), the runs are recorded here with the exact deferred
commands and a static verification of the path each command exercises —
no live run was performed this session, and no pass is claimed.

## Task 31 — live one-shot turn

### Blocked: agent execution disabled (RULES §0.1); the command is recorded and statically verified

The documented command (this is the deferred run; never executed here):

```
cd /Users/test/hbb-live && NOUS_API_KEY=$(python3 -c "import json,os;print(json.load(open(os.path.expanduser('~/.hermes/auth.json')))['providers']['nous']['access_token'])") \
  cargo test -p hermes-agent --test turn_handler live_nous_turn_prints_event_names_and_final_text \
  -- --ignored --nocapture 2>&1 | tee /tmp/live31.log
```

(The start prompt shortened the filter to `live_nous_one_shot`; the actual
test name on main is `live_nous_turn_prints_event_names_and_final_text` —
crates/hermes-agent/tests/turn_handler.rs:507. Cargo test filters are
substring matches, so `live_nous_one_shot` matches nothing and the run would
report `0 passed`; the full name is required.)

Static verification of what that command exercises, from the merged tree:

- Test gating: `#[ignore = "live provider call; requires an explicit
  NOUS_API_KEY; never in CI"]` — turn_handler.rs:506; `--ignored --nocapture`
  is the documented invocation (turn_handler.rs:497-501).
- Credential: read from env only, never printed, logged, or embedded in an
  error (turn_handler.rs:503-504, 508-514). `ProviderTurnHandler::new("nous",
  "Hermes-4-453B")` resolves env-first (`NOUS_API_KEY` via
  `resolve_credential_value`, turn_handler.rs:89-106) then the auth.json
  pool; `Nous` profile exists (crates/hermes-providers/src/nous.rs); the
  transport is built directly with the resolved credential because OAuth
  profiles have no transport factory (turn_handler.rs:170-195).
- Live call: `run_turn("live-smoke", "Reply with exactly: ok", …)` against
  the real Nous API (turn_handler.rs:516-523); the handler is asserted to
  not carry the key in `Debug` output (turn_handler.rs:534).
- Expected event-name sequence (verified against the identical local SSE
  double test on the same handler, turn_handler.rs:302-313):
  `turn.start`, `message.delta`*N, `usage`, `message.complete`, `turn.end`.
- Key-leak guard baked into the command: the token is passed by command
  substitution and never appears in transcript or log if the code is
  correct; the post-run check is
  `grep -F "$(…token…)" /tmp/live31.log` → must be empty (the recorded
  procedure; deferred with the run).
- No approval surface is reachable from this seam: `run_turn` maps
  `ChatEvent::ToolCall` to `tool.start` + `tool.error("tool execution not
  bound")` and fails the turn (turn_handler.rs:274-288) — see the task 33/34
  file.

Deferred items for the runner (CI / Buffy): wall time, real event sequence,
final text, usage counts, model `Hermes-4-453B`, provider `nous`, and the
SHA of the tested commit — record them under this file when the run happens.

## Task 32 — redact the live output before storing

### Blocked for execution; the redaction path is statically verified

Two layered mechanisms, both checked from source:

1. The token should never reach the log at all: `NOUS_API_KEY` is consumed
   via command substitution; the handler's `Debug` omits the credential
   (turn_handler.rs:159-168), `CredentialSource` is label-only
   (turn_handler.rs:40-49), and `ProviderError` is built from provider
   names, statuses, and fixed strings only, never response bodies
   (crates/hermes-providers/src/contract.rs:20-46, 83-89). A reqwest error
   is passed through `without_url()` so the request URL never reaches an
   error (crates/hermes-providers/src/transport.rs:652-656).
2. The storage gate, `cargo run -q -p xtask -- redact`, applies
   `redaction_rules()` — `sk-…` API keys, bearer tokens, api-key headers,
   cookies, TMPDIR paths, `/Users/<user>` — to every JSON capture under
   `verification/oracle/results/` and writes redacted copies to
   `verification/fixtures/`, reporting `"<name>: <N> lines redacted"`
   (crates/xtask/src/oracle.rs:455-541). Deferred as-is per §0.1; when the
   task-31 run is executed by the runner, capture the before/after line
   counts from that command's output into this file.

Limitations recorded per the static-audit pattern: these are the code paths
that will run, verified at `07c0288`; nothing here proves a live run
happened or that a log was produced.
