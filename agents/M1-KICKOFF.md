# M1 kickoff — no-Python vertical slice

Date: 2026-12-05. Branch owner: Buffy for coordination only.

M1 is one real Rust turn: config → state read → provider → prompt → loop →
tool + approval → CLI, then one disposable-DB session. It is not command parity.

## Entry criteria

| Lane | Must land first | Branch |
|---|---|---|
| Lyra | `HermesHome`/`Profile`/`Config`, read-only state open, `SessionStore`, session list/get/create/append on a disposable DB | `agent/lyra/l1-config-state` |
| Lapis | provider request/stream/error, real transport, prompt slots and history pairing | `agent/lapis/la0-provider-contract`, `agent/lapis/la5-prompt-slots` |
| OpenCode-2 | `Tool` trait, schema validation, registry, deny-by-default enablement | `agent/opencode-2/o20-registry` |
| OpenCode-1 | terminal argv, read/write/edit, guards, approval metadata | `agent/opencode-1/o10-terminal` |
| Codex | turn lifecycle, `AgentEvent`, tool dispatch, interrupt, approval handoff | `agent/codex/c1-loop` |
| Rowan | thin `hbb`, offline commands, `-z`, line chat, exit codes | `agent/rowan/r1-cli-slice` |
| Hermes | oracle extraction and redacted fixtures for the M1 modules | `agent/hermes/h1-oracle` |

## Blockers to clear

1. Clippy `-D warnings` — 47 unique base lint sites in lane-owned crates. Each
   owner clears their crate; Buffy restores the CI step after.
2. Contract compile tests — need the real config/state/event/approval types.
3. Oracle logging failure — `routed-env-opt-out` fails at the pin under Python
   3.15.2. Re-run under 3.14.9 before deciding whether the pin or the port is
   wrong.
4. No `hbb` binary exists yet. Rowan's package creates it; the current
   `hermes-cli` crate is a library of ported leaf modules.

## M1 acceptance

```bash
cargo test -p hermes-config -p hermes-state
cargo test -p hermes-providers -p hermes-agent -p hermes-tools -p hermes-cli
./target/debug/hbb --version
./target/debug/hbb doctor
./target/debug/hbb config path
./target/debug/hbb sessions list
./target/debug/hbb -z "Reply with exactly: ok"
```

A live provider turn is **blocked**, not passed, if no configured provider is
available. A local HTTP double proves transport, not the service.

## Rules

- One owner per path; no cross-lane edits without a contract PR.
- No mock code; no stub that makes the loop look integrated.
- Do not write the live `~/.hermes/state.db`. Use a disposable DB until the
  backup and compatibility gate is real.
- Evidence goes to `verification/week-one.md`; missing evidence stays TBD.
