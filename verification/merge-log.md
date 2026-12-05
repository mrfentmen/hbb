# Merge log

Date: 2026-12-05. Integrator: Buffy.

## Open pull requests

None at session start. PRs #1–#10 are merged; `main` is `7b66c28`.

## Branch audit

Nine lane branches exist on `origin`; at session start every lane branch was
0 commits ahead of `main`:

- `agent/codex/c0-events`
- `agent/hermes/h0-oracle`
- `agent/lapis/la0-provider-contract`
- `agent/lapis/la5-prompt-slots`
- `agent/lyra/l0-foundation`
- `agent/opencode-1/o10-terminal`
- `agent/opencode-2/o20-registry`
- `agent/rowan/r0-cli-shell`
- `agent/vibe/v0-batch`

The Buffy branch `agent/buffy/b0-base-retarget` was also empty and one commit
behind `main`; it was refreshed for this package. Old merged Buffy branches are
left untouched.

## This package

- Branch: `agent/buffy/b0-base-retarget`.
- Paths: root manifests, `LICENSE`/`NOTICE`, `crates/**` (import replacement),
  `tools/**`, `upstream/**`, `.github/**`, `spec`/plan/backlog docs, evidence.
- Exception: the import replaces the old `hb-*` scaffold with the base's crates,
  so it necessarily touches crates owned by all lanes. That exception ends with
  this PR; later PRs must stay in their lane.

## Merge order from here

1. Contract freeze (`research/option-b/contracts.md`) — this PR.
2. Config/profile and state/session (Lyra).
3. Provider and prompt (Lapis).
4. Tool registry (OpenCode-2), then local tools (OpenCode-1).
5. Loop, events, approvals (Codex).
6. CLI slice (Rowan).
7. Oracle verification (Hermes).

No lane waits by stubbing another lane's API.

## Gate status

- fmt: pass.
- tests: pass, 2,398.
- secret/no-mock/docs gates: pass.
- clippy `-D warnings`: blocked, 47 unique base lint sites in lane-owned code.
- Linux CI: configured, not yet run.
