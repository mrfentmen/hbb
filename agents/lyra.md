# Lyra lane — 30 tasks — ADOPTED by Buffy

**Status: ACTIVE under Buffy.** Adopted 2026-12-06; the former Lyra lane is
closed and all 30 boxes below are Buffy-owned. Branch prefix: `agent/buffy/`.
The paths below are Buffy-owned from adoption; no other lane edits them.

Former owner: Lyra. Former branch prefix: `agent/lyra/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-constants/**`, `crates/hermes-time/**`,
`crates/hermes-utils/**`, `crates/hermes-logging/**`,
`crates/hermes-state/**`, `crates/hermes-config/**`.

No provider, prompt, loop, tool, or CLI code. No live-DB writes in M1.

> **Execution disabled:** re-read `RULES.md` §0.1 before every task. Do not run
> `cargo`, tests, scripts, binaries, package managers, or project code. Write
> code and tests; CI or Buffy runs verification.

## L0 — Foundation retarget (1–6)

Branch: `agent/lyra/l0-foundation`

- [ ] 1. Re-certify `hermes-constants` against upstream `a6d60ed`.
- [ ] 2. Re-certify `hermes-time`; cover timezone and epoch edge cases.
- [ ] 3. Re-certify `hermes-utils`; keep atomic write and YAML behavior.
- [ ] 4. Re-certify `hermes-logging`; keep rotation and redaction behavior.
- [ ] 5. Run the four crates' oracle tests and record exact pass/fail.
- [ ] 6. Document every reopened or intentionally diverged row.

Acceptance: four crates green; no silent status promotion.

## L1 — Config and profile core (7–12)

Branch: `agent/lyra/l1-config-core`

- [ ] 7. Create `hermes-config` with `HermesHome`, `Profile`, and `Config`.
- [ ] 8. Resolve `HERMES_HOME`, default root, named profiles, and sticky `active_profile`.
- [ ] 9. Parse `config.yaml`; tolerate unknown keys and preserve them on write.
- [ ] 10. Apply defaults for the keys the runtime needs; do not invent schema.
- [ ] 11. Load `.env` and auth presence with correct precedence.
- [ ] 12. Implement masked display and secret redaction for every config path.

Acceptance: precedence matrix passes; no secret appears in debug output.

## L2 — Config writes (13–16)

Branch: `agent/lyra/l2-config-write`

- [ ] 13. Add timestamped backup before any config write.
- [ ] 14. Add atomic replace with fsync and mode preservation.
- [ ] 15. Require confirmation for destructive config changes.
- [ ] 16. Test malformed YAML, read-only files, interrupted writes, and rollback.

Acceptance: a failed write leaves the original file intact.

## L3 — State read and schema gate (17–22)

Branch: `agent/lyra/l3-state-read`

- [ ] 17. Read the local schema version and required table list.
- [ ] 18. Open the live DB read-only; refuse writable mode on a newer schema.
- [ ] 19. Validate required columns for sessions and messages.
- [ ] 20. Implement `sessions list` with id, title, model, updated time, count.
- [ ] 21. Implement `sessions show <id>` with message decoding.
- [ ] 22. Add corruption, missing-table, and newer-schema tests.

Acceptance: a copy of the local DB lists sessions without writes.

## L4 — Session writes on disposable DB (23–30)

Branch: `agent/lyra/l4-session-write`

- [ ] 23. Create a session on a disposable DB using the compatible schema.
- [ ] 24. Append user, assistant, and tool messages with correct roles.
- [ ] 25. Preserve tool calls, tool results, reasoning, and display metadata.
- [ ] 26. Resume by id and reconstruct the model conversation.
- [ ] 27. Record usage and token counts.
- [ ] 28. Implement FTS read/search for M1 session lookup.
- [ ] 29. Add a fixture DB and compatibility test; no live DB writes.
- [ ] 30. Record config/state integration evidence and exact commands.

Acceptance: create, append, list, resume passes on a disposable DB; live DB untouched.
