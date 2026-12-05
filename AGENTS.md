# hbb agent entry

Before any work:

1. Load and use the `ponytail` and `caveman` skills. See
   [`RULES.md`](RULES.md) § 0. Do this before reading or changing code.
2. Attach and use the tool-capable `gateway` MCP. See [`RULES.md`](RULES.md) § 0.
3. Read [`RULES.md`](RULES.md).
4. Read [`agents/README.md`](agents/README.md).
5. Read [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).
6. Read [`agents/TASK-INDEX.md`](agents/TASK-INDEX.md).
7. Read your lane's task file in `agents/`.
8. Create your own branch from `origin/main`. Never commit to `main`.

This repository is a full Rust reimplementation of Hermes Agent. The Python
agent is a test oracle, not a runtime dependency. CLI first; TUI and gateway
later.

The old `agents/buffy.md`, `agents/lyra.md`, and `agents/rowan.md` work orders
are historical client-plan documents. Use `ASSIGNMENTS.md` instead.

No mock code. The full rule is [`RULES.md`](RULES.md) § “No mock code”. Real
provider, real config, real filesystem, real terminal. Frontend patterns are
clean-room. Push your branch when the package is done,
then open a pull request. Only Buffy merges.
