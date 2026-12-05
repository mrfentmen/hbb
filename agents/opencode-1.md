# OpenCode-1 — 30 tasks

Owner: OpenCode-1. Branch prefix: `agent/opencode-1/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-tools/src/terminal.rs`, `read.rs`, `write.rs`,
`edit.rs`, `search.rs`, `todo.rs`, `guard.rs`; local tool tests.

OpenCode-2 owns `hermes-tools/src/lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`,
`web.rs`, `browser.rs`, `skill.rs`, and all of `hermes-toolsets`. Do not edit
those paths.

No shell strings. No path escape. No unbounded output.

## O10 — Terminal tool (1–6)

Branch: `agent/opencode-1/o10-terminal`

- [ ] 1. Execute argv directly; never pass model text through a shell.
- [ ] 2. Resolve cwd inside the workspace or an approved backend.
- [ ] 3. Apply an environment allowlist; do not inherit secrets.
- [ ] 4. Enforce a wall-clock timeout and kill the process group.
- [ ] 5. Cap stdout/stderr and report truncation.
- [ ] 6. Return typed errors for spawn, timeout, signal, and non-zero exit.

Acceptance: a command runs without a shell; timeout kills the whole process tree.

## O11 — Read and write (7–12)

Branch: `agent/opencode-1/o11-files`

- [ ] 7. Read text files with line numbers and a configurable range.
- [ ] 8. Reject ranges that exceed the file or the output cap.
- [ ] 9. Detect binary files and return a safe summary, not garbage.
- [ ] 10. Cap total bytes read and report truncation.
- [ ] 11. Write atomically: temp file, fsync, rename, preserve mode.
- [ ] 12. Create parents only within the approved workspace.

Acceptance: no partial file on failure; no read outside the sandbox.

## O12 — Edit and search (13–18)

Branch: `agent/opencode-1/o12-edit-search`

- [ ] 13. Implement exact-match edit with a single replacement.
- [ ] 14. Reject ambiguous or missing matches with a typed error.
- [ ] 15. Re-read the file before write; detect concurrent changes.
- [ ] 16. Search file names with glob and result caps.
- [ ] 17. Search file contents with literal and regex modes.
- [ ] 18. Cap results and skip binary, ignored, and secret files.

Acceptance: edit never corrupts a file; search returns deterministic ordering.

## O13 — Todo and guards (19–24)

Branch: `agent/opencode-1/o13-todo-guards`

- [ ] 19. Implement session-scoped todo create.
- [ ] 20. Implement todo update, complete, and delete.
- [ ] 21. Implement todo list with stable ids and ordering.
- [ ] 22. Block path traversal and symlink escape.
- [ ] 23. Block device files, FIFOs, sockets, and secret-store paths.
- [ ] 24. Attach approval metadata: redacted command, risk, choices.

Acceptance: traversal and symlink tests fail closed; todo survives a session reload.

## O14 — Tests and evidence (25–30)

Branch: `agent/opencode-1/o14-tests`

- [ ] 25. Add terminal tests for argv, cwd, timeout, cap, and secrets.
- [ ] 26. Add read/write/edit tests for binary, range, atomicity, conflict.
- [ ] 27. Add search tests for glob, regex, caps, and ignored files.
- [ ] 28. Add todo tests for create/update/list/reload.
- [ ] 29. Add guard tests for traversal, symlink, device, and secret paths.
- [ ] 30. Publish local-tool evidence with exact commands and known gaps.

Acceptance: all local tool tests pass; every denial is tested.
