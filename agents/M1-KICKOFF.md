# M1 kickoff — no-Python vertical slice

Date: 2026-12-05. Branch owner: Buffy for coordination only.
Tracking issue: [#23](https://github.com/mrfentmen/hbb/issues/23).

M1 is one real Rust turn: config → state read → provider → prompt → loop →
tool + approval → CLI, then one disposable-DB session. It is not command parity.

## Entry criteria

| Lane | Must land first | Branch | Current state |
|---|---|---|---|
| Lyra | `HermesHome`/`Profile`/`Config`, read-only state open, `SessionStore`, session list/get/create/append on a disposable DB | `agent/lyra/l1-config-state` | Types absent; branch empty |
| Lapis | provider request/stream/error, real transport, prompt slots and history pairing | `agent/lapis/la0-provider-contract`, `agent/lapis/la5-prompt-slots` | Branches empty; only `ProviderProfile` exists |
| OpenCode-2 | `Tool` trait, schema validation, registry, deny-by-default enablement | `agent/opencode-2/o20-registry` | PR #11 open, pre-import base |
| OpenCode-1 | terminal argv, read/write/edit, guards, approval metadata | `agent/opencode-1/o10-terminal` | PR #12 open, pre-import base |
| Codex | turn lifecycle, `AgentEvent`, tool dispatch, interrupt, approval handoff | `agent/codex/c1-loop` | Types absent; branch empty |
| Rowan | thin `hbb`, offline commands, `-z`, line chat, exit codes | `agent/rowan/r0-cli-shell` | PR #21 targets removed `hb-cli` scaffold |
| Hermes | oracle extraction and redacted fixtures for the M1 modules | `agent/hermes/h1-oracle` | Branch empty |

## Blockers to clear

1. **Merge train.** PR #22 imports the base and has green CI. PRs #11–#21 all
   target `main` at `7b66c28` and predate that import. #11–#20 add a detached
   `hermes-tools` crate that already exists in the imported tree; #21 adds the
   removed `hb-cli` scaffold. Every lane must rebase after #22.
2. **Clippy `-D warnings`.** 28 unique sites, all in lane-owned code:
   `hermes-agent` 19, `hermes-cli` 6, `hermes-state` 3. Categories are complex
   types, too-many-arguments, doc continuation, and small mechanical lints.
   Each owner clears their crate; Buffy restores the CI step after.
3. **Contract compile tests.** No real `HermesHome`, `Profile`, `Config`,
   `SessionStore`, `AgentEvent`, `ApprovalDecision`, `Tool`, `ToolCall`,
   `ToolError`, `Provider`, `ChatRequest`, `ChatEvent`, or provider
   `ProviderError` exists. Adding placeholders to make the tests compile would
   be mock code. The existing `ToolHandler`/`ToolResult`/`ToolRegistry` and
   `ProviderProfile` do not satisfy the frozen shapes. See
   [`research/option-b/contracts.md`](../research/option-b/contracts.md).
4. **Oracle logging failure.** Reproduced under Python 3.14.8 as well as
   3.15.2: `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`
   still logs the raw routed credential. 119 passed, 1 failed, 10 skipped. This
   is a red upstream test, not a Python-version artifact; `hermes_logging`
   stays partial.
5. **No `hbb` binary.** Rowan's R0 PR cannot land as written; it must be re-cut
   onto the imported tree and add the binary under `crates/hermes-cli`.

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
