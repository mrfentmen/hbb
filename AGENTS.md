# hbb agent entry

Before any work:

1. Load and use the `ponytail` and `caveman` skills. See
   [`RULES.md`](RULES.md) § 0. Do this before reading or changing code.
2. Attach and use the tool-capable `gateway` MCP. See [`RULES.md`](RULES.md) § 0.
3. Re-read [`RULES.md`](RULES.md) in full at the start of every task, especially
   §0.1 (no project execution).
4. Read [`agents/README.md`](agents/README.md).
5. Read [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).
6. Read [`agents/TASK-INDEX.md`](agents/TASK-INDEX.md).
7. Re-read your lane's task file before starting each task.
8. Create your own branch from `origin/main`. Never commit to `main`.

**Do not run project code.** Allowed: read/edit files and git operations on
your own branch. Forbidden: `cargo`, `rustc`, tests, binaries, scripts,
package managers, the oracle, MCP fixtures, benches, servers, and repo gates.
CI or Buffy runs verification. See `RULES.md` §0.1.

This repository is a full Rust reimplementation of Hermes Agent. The Python
agent is a test oracle, not a runtime dependency. CLI first; TUI and gateway
later.

`agents/buffy.md` is the active Buffy work order. `lyra.md`, `rowan.md`,
`lapis.md`, and `codex.md` are inactive history (cut lanes). Active lanes and
path ownership are in `ASSIGNMENTS.md`; counts are in `TASK-INDEX.md`.

No mock code. The full rule is [`RULES.md`](RULES.md) § “No mock code”. Real
provider, real config, real filesystem, real terminal. Frontend patterns are
clean-room. Push your branch when the package is done, then open a pull
request. The owning agent merges its own PR under
`verification/slow-merge-protocol.md` (one at a time, lock, 10-minute cooldown,
all CI checks green). If a task's acceptance says “runs” or “passes”,
write the code and tests and mark the executable check deferred to CI.
