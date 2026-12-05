# Live-evidence rerun checklist (task 40)

Date: 2026-12-05. Lane: Hermes. Branch: `agent/hermes/h3-rerun-checklist`.
Package: H3 (tasks 31–40). Status: the live tasks are BLOCKED, not passed —
they need the M1 runtime (`hbb -z`, approval turns, session write path) plus
a configured provider. This file is the checklist a runner (CI, Buffy, or a
person) follows when that runtime exists; nothing here has been executed
(agent execution disabled, RULES §0.1).

## Preconditions (check in order, stop at first failure)

- [ ] Rust runtime merged and built: `cargo build -p hermes-cli` succeeds on
      the release commit; `./target/debug/hbb --version` prints a version.
- [ ] Provider configured: `hbb config path` resolves; provider/model/key
      come from the existing Hermes config; key present in env or `.env`,
      never in a file that gets committed.
- [ ] Scratch venv for oracle-side captures exists (see the recipe in the
      `hbb-verification` skill, `references/oracle-env.md`).
- [ ] `HERMES_HOME` overridden to a disposable home for every run below;
      live `state.db` never opened for write.

## Rerun sequence (each step records: command, raw output, date, machine)

1. One-shot turn (#31):
   `./target/debug/hbb -z "Reply with exactly: ok" >live-oneshot.out 2>live-oneshot.err; echo $?`
2. Redact before storing (#32): run the redaction pass over the captured
   files (`cargo run -q -p xtask -- redact` for fixtures, or
   `redact_sensitive_text` on ad-hoc captures), then `oracle-scan`.
3. Approval-denied turn (#33): prompt that triggers a dangerous command;
   send EOF/deny at the approval prompt; record the denial + exit code.
4. Approval-allowed terminal turn (#34): same prompt, answer allow;
   record the command actually run and its output.
5. Session lifecycle on a disposable DB (#35): create, list, resume; the
   live DB stays untouched (diff before/after checksums).
6. Transcript shape + usage counts (#36): dump the session record; record
   the message array shape and usage fields.
7. Error mapping (#37): repeat #31 with a bad key (401), then rate-limit
   (429), then an unreachable base URL (timeout), then Ctrl-C mid-stream
   (cancel); record the typed error + exit code for each.
8. Publish `verification/week-one.md` with pass/blocked/fail per task
   (#38); missing credentials are recorded **blocked**, never passed (#39).
9. Byte-identical rerun: repeat steps 1–7 with `HBB_FROZEN_CLOCK=<iso>`
   set and diff the stored outputs — identical is the pass bar (mirrors
   the oracle rerun rule, `verification/oracle/README.md`).

## Blocked status (2026-12-05)

Tasks 31–39 stay open in `agents/hermes.md`. Blockers, in dependency
order: one-shot/chat CLI path not implemented (Rowan R2), approval prompt
surface not implemented (Codex C-package), session write path behind the
compatibility gate not merged (Lyra L-package), no live provider
credentials provisioned for evidence runs. Every blocker is a lane's
merged work, not something this lane stubs.
