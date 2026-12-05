# hbb agent entry

Before any work:

1. Read [`RULES.md`](RULES.md).
2. Read [`agents/README.md`](agents/README.md).
3. Read [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).
4. Read [`agents/TASK-INDEX.md`](agents/TASK-INDEX.md).
5. Read your lane's 30-task file in `agents/`.
6. Create your own branch from `origin/main`. Never commit to `main`.

This repository is a full Rust reimplementation of Hermes Agent. The Python
agent is a test oracle, not a runtime dependency. CLI first; TUI and gateway
later.

The old `agents/buffy.md`, `agents/lyra.md`, and `agents/rowan.md` work orders
are historical client-plan documents. Use `ASSIGNMENTS.md` instead.

No mock code. The full rule is [`RULES.md`](RULES.md) § “No mock code”. Real
provider, real config, real filesystem, real terminal. Frontend patterns are
clean-room. Push your branch when the package is done,
then open a pull request. Only Buffy merges.
