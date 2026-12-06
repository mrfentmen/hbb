# Harness gap analysis — survey only, implementation deferred

Date: 2026-12-05. Refreshed 2026-12-06 against `main` `383ed62` + this
branch. Owner: Buffy (survey only).
Status: **research document, not a work order.** Nothing in this file authorizes
implementation. Candidate follow-ups belong at the end of the backlog (post-M5
or a later milestone), one per lane, after the active 1150-task roster clears.

Sources: public docs and comparisons for Claude Code, Codex CLI, OpenCode,
Cursor, Aider, Gemini CLI, Cline, and GitHub Copilot (December 2026).
Hermes status is judged against this repo: `SPEC.md`, the `crates/` tree, and
the active lane files. Items marked `unverified` need a code check before any
work order is written.

## One-line harness profiles

- **Claude Code** (proprietary): deepest extensibility — skills, subagents,
  hooks, plugins/marketplaces, checkpoints/undo, sandbox mode, cloud sessions,
  scheduled tasks, desktop/mobile/IDE surfaces. Single-vendor models.
- **Codex CLI** (Apache-2.0): one Rust/TypeScript runtime for CLI, IDE, and
  cloud; OS-enforced sandbox on by default; AGENTS.md instruction format.
- **OpenCode** (MIT): 75+ providers via Models.dev, plan/build agents,
  subagents, LSP diagnostics appended to edit output, undo/redo snapshots,
  web UI, ACP server, local models.
- **Cursor** (proprietary): full-repo indexing, 40+ models, IDE + CLI + cloud
  agents, Slack/Linear/GitHub surfaces.
- **Aider** (Apache-2.0): tree-sitter repo map with graph-ranked context,
  git-as-safety-net (auto-commit, `/undo`, `/diff`), lint/test after every
  change, voice-to-code, IDE watch mode.
- **Gemini CLI / Cline / Copilot**: terminal-first or IDE-first variants;
  notable for cloud agents (Copilot), OS sandbox flags, and broad model
  routing. No unique capabilities beyond the rows below that Hermes needs
  first.

## Capability gaps

| # | Capability | Who has it | Hermes status | Notes |
|---|---|---|---|---|
| 1 | OS-level sandbox (bubblewrap, seatbelt) | Codex (default on), Claude (`/sandbox`), Cursor (`--sandbox`) | **Gap** | Hermes has path/symlink/device guards only. No process sandbox. |
| 2 | Permission modes incl. auto-approve | Claude (Auto/Manual), OpenCode (`--auto`) | **Partial** | Hermes approvals deny by default; no auto mode, no per-pattern allowlist. |
| 3 | Undo / checkpoints / snapshots | Claude (checkpoints), Aider (git commits + `/undo`), OpenCode (`/undo`) | **Gap** | No session checkpoint or file-rollback mechanism. |
| 4 | Repo map (tree-sitter symbol index, graph-ranked) | Aider | **Gap** | Hermes assembles context from files; no whole-repo symbol map. |
| 5 | LSP diagnostics fed back into edit results | OpenCode, Cursor | **Gap** | Edits do not pull compiler/type errors. |
| 6 | Subagents (isolated workers, summary returns) | Claude, OpenCode | **Partial** | Delegation output schema exists in tests; no loop subagent runtime. |
| 7 | Plan mode (read-only analysis agent) | OpenCode, Claude | **Gap** | No read-only planning pass before builds. |
| 8 | Skills (reusable `SKILL.md` workflows, `/` invocation) | Claude (open standard), OpenCode | **Planned** | SPEC §15.5; skill schemas exist, no skill runtime. |
| 9 | Lifecycle hooks (Pre/PostToolUse, SessionStart, etc.) | Claude | **Gap** | No deterministic hook points in the loop. |
| 10 | Custom slash commands | Claude, OpenCode, Aider | **Partial** | CLI has a fixed command tree; no user-defined commands. |
| 11 | Git integration (auto-commit, `/diff`, branch Ops) | Aider | **Gap** | Hermes tools have no git operations at all. |
| 12 | Lint/test loop after every edit | Aider | **Gap** | No post-edit verification hook; CI is the only gate. |
| 13 | Background tasks | OpenCode, Claude | **Gap** | Terminal tool has timeouts; no detached background runs. |
| 14 | Compaction / context summarization | Claude, OpenCode | **Partial** | `context*`/`compression*` are Buffy B41 paths; truncation exists, summary runtime does not. |
| 15 | Cost and token tracking per session | Claude, OpenCode | **Partial** | Usage events exist; no cost rollup or budget UI. |
| 16 | Cloud-hosted sessions | Claude, Codex, Cursor, Copilot | **Gap** | Local-only by design; needs auth, infra, and a funding decision first. |
| 17 | IDE extensions | Claude, Cursor, Copilot, Cline | **Gap** | `hermes-desktop` exists; no editor extension. |
| 18 | Mobile / web client | Claude, Codex, Cursor | **Gap** | Gateway and ACP crates exist; live client/protocol evidence is incomplete (#186–#187 open). |
| 19 | Multi-session / cross-session messaging | Claude | **Gap** | Sessions are isolated; no message passing. |
| 20 | Scheduled tasks / routines | Claude (`/schedule`), Hermes-cron | **Partial** | `hermes-cron` core exists (#138/#152); no enabled live firing, evidence #188 open. |
| 21 | Messaging platform adapters | Cursor (Slack), Hermes-platforms (planned) | **Planned** | Blocked until the gateway contract freezes; untested adapters stay blocked. |
| 22 | Browser tool | OpenCode-2 later-tools (planned) | **Planned** | Schema-only until a backend exists. |
| 23 | Web search / fetch tools | OpenCode-2 later-tools (planned) | **Planned** | Same gating as browser. |
| 24 | Voice input | Aider | **Gap (likely never)** | Candidate explicit non-goal; record the decision before anyone asks. |
| 25 | Image / screenshot input | Claude, Aider | **Unverified** | Provider multimodal support not surveyed; check before writing a task. |
| 26 | Plugin marketplace / distribution | Claude | **Planned** | Parity decision: gap through M4, opt-in sidecar at M5. |
| 27 | 75+ provider catalog via Models.dev | OpenCode | **Partial** | Registry is multi-provider; catalog depth is smaller and static. |
| 28 | Local-model first-class support | OpenCode, Codex (`--oss`) | **Partial** | Base URL + key are configurable; no local-model presets or docs. |

## Hermes deltas (2026-12-06)

- `hermes-cron` and `hermes-acp` are real crates, not planned placeholders;
  the remaining gate is a live run, not a missing module.
- Gateway replay is bounded at 1024 frames against the contract's 512 plus
  byte caps; #186 is open and no adapter may assume the upstream watermark.
- H17 ACP (#187) and H16 cron (#188) carry fixture/probe evidence only. Live
  claims stay blocked under RULES §0.1.
- `context*`/`compression*` moved from the cut Lapis lane to Buffy B41; they
  are not frozen.

## Suggested end-of-backlog order (not work orders)

1. Safety: sandbox (1), undo/checkpoints (3), permission modes (2).
2. Context quality: repo map (4), LSP feedback (5), compaction (14).
3. Agentic power: subagents (6), plan mode (7), hooks (9), background tasks (13).
4. Extension ecosystem: skills (8), slash commands (10), git Ops (11),
   lint/test loop (12), marketplace (26).
5. Reach: IDE extension (17), cloud (16), mobile/web (18), cross-session (19).
6. Breadth: scheduled tasks (20), platforms (21), browser/search (22, 23),
   provider catalog depth (27), local presets (28).
7. Explicit non-goals to record: voice (24); image input (25) pending survey.

Each item above needs its own scoped task with acceptance evidence before any
code is written, and each lands in exactly one lane's paths.
