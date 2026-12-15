# M1 kickoff — no-Python vertical slice

> Superseded in part: Lyra, Rowan, and Lapis are cut from the active roster.
> Use `TASK-INDEX.md` and `ASSIGNMENTS.md` for the active six-lane plan.
>
> Runtime status 2026-12-06 (`main` `5ec601e`): cron core (#138), ACP server
> (#145), gateway server core (#160), and the real turn-handler seam (#164)
> are merged. The M1 slice itself is still open: config -> state -> provider ->
> prompt -> loop -> tool + approval -> CLI, then one disposable-DB session.

Date: 2026-12-05. Branch owner: Buffy for coordination only.
Tracking issue: [#23](https://github.com/mrfentmen/hbb/issues/23).

M1 is one real Rust turn: config → state read → provider → prompt → loop →
tool + approval → CLI, then one disposable-DB session. It is not command parity.

> **Execution disabled:** re-read `RULES.md` §0.1 before every task. Do not run
> the acceptance commands below. CI or Buffy runs them; agents write code,
> tests, fixtures, and evidence only.

## Entry criteria

| Lane | Must land first | Branch | Current state |
|---|---|---|---|
| Lyra | `HermesHome`/`Profile`/`Config`, read-only state open, `SessionStore`, session list/get/create/append on a disposable DB | `agent/lyra/l1-config-state` | Types absent; branch empty |
| Lapis | provider request/stream/error, real transport, prompt slots and history pairing | `agent/lapis/la0-provider-contract`, `agent/lapis/la5-prompt-slots` | Branches empty; only `ProviderProfile` exists |
| OpenCode-2 | `Tool` trait, schema validation, registry, deny-by-default enablement | `agent/opencode-2/o20-registry` | PR #11 closed; re-cut after rebase |
| OpenCode-1 | terminal argv, read/write/edit, guards, approval metadata | `agent/opencode-1/o10-terminal` | PR #12 open; rebase onto `main` |
| Codex | turn lifecycle, `AgentEvent`, tool dispatch, interrupt, approval handoff | `agent/codex/c1-loop` | Types absent; branch empty |
| Rowan | thin `hbb`, offline commands, `-z`, line chat, exit codes | `agent/rowan/r0-cli-shell` | PR #21 closed; re-cut under `crates/hermes-cli` |
| Hermes | oracle extraction and redacted fixtures for the M1 modules | `agent/hermes/h1-oracle` | Branch empty |

## Blockers to clear

1. **Merge train.** M0 is closed; `main` is at `f19485c`. Open PRs #12, #13,
   #15, #16, #17, and #18 target the old `7b66c28` tree and add a detached
   `hermes-tools` crate that already exists on `main`. Every lane must rebase.
   #11, #14, #19, and #20 are closed; #21 must be re-cut under `hermes-cli`.
2. **Contract compile tests (post-M0, B1-12).** No real `HermesHome`, `Profile`, `Config`,
   `SessionStore`, `AgentEvent`, `ApprovalDecision`, `Tool`, `ToolCall`,
   `ToolError`, `Provider`, `ChatRequest`, `ChatEvent`, or provider
   `ProviderError` exists. Adding placeholders to make the tests compile would
   be mock code. The existing `ToolHandler`/`ToolResult`/`ToolRegistry` and
   `ProviderProfile` do not satisfy the frozen shapes. See
   [`research/option-b/contracts.md`](../research/option-b/contracts.md).
3. **Oracle logging failure.** Reproduced under Python 3.14.8 as well as
   3.15.2: `test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-opt-out]`
   still logs the raw routed credential. 119 passed, 1 failed, 10 skipped. This
   is a red upstream test, not a Python-version artifact; `hermes_logging`
   stays partial.
4. **No `hbb` binary.** Rowan's R0 PR cannot land as written; it must be re-cut
   onto the imported tree and add the binary under `crates/hermes-cli`.

## M1 acceptance

Run by CI or Buffy; agents do not execute these commands.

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
