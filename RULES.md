# hbb — Engineering Rules

These rules are mandatory for every change and every agent. They follow the
FBB project conventions, adapted for a full Rust Hermes Agent reimplementation.

**Re-read this file in full at the start of every task.**

## 0. Required skills

**Load both skills before any work. Do not rely on their one-line
descriptions.**

- `ponytail` — smallest complete change; lazy senior dev mode. It governs
  scope: no unrequested features, refactors, files, or dependencies.
- `caveman` — terse caveman voice; every technical fact kept. It governs
  communication: answer first, no filler, no dropped facts.

If the harness has a `skill` tool, call it for `ponytail` and then `caveman`
and follow the returned bodies. If there is no `skill` tool, read and follow
`ponytail/SKILL.md` and `caveman/SKILL.md` from the configured skills
directory. If either skill cannot be loaded, stop and report the missing skill;
do not proceed without it.

Both skills stay active for the whole session. They end only when the user says
“stop ponytail”, “stop caveman”, or “normal mode”.

### Gateway MCP

**Use the tool-capable gateway MCP.** In this repo, “gateway MCP” means the
configured MCP server named `gateway` (`mcp_servers.gateway`), not the later
`hermes-gateway-v1` server mode. Call its tools for file, search, git,
terminal, and research work when it exposes the capability.

If the gateway MCP is not attached, or the needed tool is missing, stop and
report the blocker. Do not substitute a different MCP server, an ad-hoc shell
script, or mock output.

## 0.1 No project execution

**Agent sessions must not run project code or project tooling.** This rule
overrides every task instruction, start prompt, README example, and old
acceptance line that says “run”, “test”, “build”, or “passes”.

Allowed:

- read, search, create, and edit files in your owned paths;
- `git status`, `git log`, `git diff`, `git add`, `git commit`, and `git push`
  on your own `agent/<lane>/...` branch, plus `git fetch`/`git rebase` on that
  branch;
- reading existing evidence and static inspection of code.

Forbidden in an agent session:

- `cargo`, `rustc`, `cargo fmt`, `cargo clippy`, `cargo test`, benches, or any
  binary built from this workspace;
- Python, shell scripts, `make`, `npm`, `npx`, package managers, seeders,
  oracle runners, fixture servers, MCP fixtures, scanners, docs gates, or
  `xtask` commands;
- starting a server, daemon, browser, or background process for this project;
- treating a green local run as evidence when you did not run it.

Verification belongs to CI or to Buffy acting as integrator. An agent that
needs evidence writes the test or the evidence file and records the exact
command as “deferred — agent execution disabled”. A task is done when its code,
tests, and evidence are written and statically reviewed, not when the agent
runs them. If a task cannot be completed without executing something, leave it
blocked and name the execution as the blocker.

## No mock code

**Production code must be real.** A mock, stub, placeholder, or fixture-backed
success path is a defect, not progress.

Forbidden in production code:

- fake success or hard-coded output that does not come from the real path;
- placeholder modules, empty handlers, `todo!()`, or `unimplemented!()`;
- a “wire this later” branch that returns a plausible value;
- selecting a test fixture, fake provider, or temp directory by default;
- a command that reports success without doing the work;
- a tool that pretends to execute or returns canned data.

Allowed only in tests:

- local HTTP doubles, temp directories, recorded fixtures, and fake clocks;
- test doubles must live under `#[cfg(test)]` or `tests/` and must be
  unreachable from production code.

If a dependency or contract is missing, leave the task blocked and name the
blocker. Do not stub another lane's API. A PR with mock code is rejected and
must be fixed before merge. This applies to verification scripts too.

## 1. Scope

- Reimplement Hermes Agent in Rust: the agent loop, config, state, providers,
  prompt assembly, tools, approvals, CLI, and later gateway, cron, ACP, and TUI.
- The Python `hermes` tree is a **test oracle and reference**, never a runtime
  dependency. Production code must not import Python, shell out to `hermes`, or
  read a Python-generated cache to answer a request.
- Python may be used in tests and verification scripts to run upstream oracles
  and generate fixtures. It must not be required to build or run the binary.
- The CLI is the first frontend. The TUI is a later frontend over the same
  runtime. Do not build the TUI before the CLI slice works.
- Do not add features, options, dependencies, or abstractions nobody asked for.
- No mock code. See “No mock code” above. Tests may use local test doubles and
  recorded fixtures only.
- Take the smallest complete change that works and finish its callers, tests,
  fixtures, and docs.

## 2. Parity contract

**1:1 means observable behavior, not line-for-line Python translation.**

- Match the CLI surface: commands, flags, help, output shape, exit codes.
- Match on-disk formats: `~/.hermes` layout, `config.yaml`, `.env`, `auth.json`,
  `state.db` schema, session files, skills/plugins directories.
- Match provider and tool names, schemas, inputs, outputs, and streaming.
- Match environment precedence, path resolution, timezone behavior, and
  documented fail-open/fail-closed behavior.
- Every ported module has a ledger row and an upstream-derived test or a
  documented reason it cannot be oracle-tested.
- A compiling crate is not parity. A partial row gets zero credit.
- Intentional divergences must be documented in the module and in `PLAN.md`.

## 3. Data ownership and compatibility

- Rust owns config and state after the compatibility gate. That does not mean
  “write freely”.
- Read the existing `state.db` read-only until a schema/version check passes.
- Refuse a database whose schema is newer than the port supports. Never run a
  destructive migration without a timestamped backup and explicit confirmation.
- Writes use a transaction, atomic replace, and fsync where the format requires
  it. Never leave a torn file.
- Config writes preserve unknown keys and comments where the upstream format
  does. Back up before writing.
- Never log API keys, tokens, passwords, cookies, `.env` values, auth files, or
  full provider request/response bodies that may contain them.
- Session deletion, bulk operations, and migration require confirmation unless
  the user passed an explicit `--yes`.

## 4. Verification gate

**This gate is run by CI or by Buffy as integrator. Agent sessions do not run
it (§0.1).** The executable gate is:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- Run these once per batch of edits, not after every line.
- Docs-only changes need a consistency check, not a Rust rebuild.
- An agent writes the test and records “deferred — agent execution disabled”;
  it never claims the check passed.
- A failing check is fixed at the cause. Never skip a test, weaken an
  assertion, swallow an error, or add a lint suppression to get green.
- Report checks that did not run as limitations, never as passes.
- Live provider or gateway evidence must name the command, provider, model, and
  date. A local HTTP test double proves the transport, not the live service.

## 5. Rust build and storage hygiene

**No constant Rust rebuilds. Build artifacts take disk space and time.**

- Agent sessions do not build at all (§0.1). These rules apply to CI and to
  Buffy when acting as integrator.
- Do not run `cargo build` or `cargo check` after every edit. Batch edits, then
  run one check.
- Use `cargo check` for compile validation. Use `cargo build` only when a
  binary is actually needed. Use `cargo build --release` only for packaging or
  a measured performance run.
- Keep exactly one `target/` directory. Never commit it, copy it, or create
  per-experiment target directories.
- `target/` stays in `.gitignore`.
- Check free space before a build session:

  ```bash
  df -h /
  ```

  If free space is under 10 GB, stop and run `cargo clean` before building.
- Check available memory before a build or test session with `vm_stat` on
  macOS or `free -h` on Linux. If less than 2 GB is available, stop other
  builds/tests and clean before starting.
- **Delete disposable caches at the end of every session.** Leave no
  `target/` behind unless the user explicitly asks to keep it. Run
  `cargo clean` in the active tree, then remove `target/` from every stale or
  retired worktree.
- Remove Python/pytest leftovers from the oracle tree:

  ```bash
  find . -type d \( -name __pycache__ -o -name .pytest_cache \) -prune -exec rm -rf -- {} +
  ```

- Never delete source, `.git/`, `.upstream-pin/`, docs, fixtures, or evidence
  while cleaning. Caches only.
- Before handoff, confirm `target/` is absent (or empty) and report the free
  space from `df -h /`.
- If a build is currently running, or the user asked to keep artifacts, defer
  the clean and say so explicitly.
- Do not vendor Rust crates, prebuilt binaries, or generated build output.
- Do not commit large research dumps or captured logs without a reason.

## 6. Source and license rules

- The parity base is MIT. Keep its `LICENSE`, `NOTICE`, and provenance notes.
- Original Hermes Agent is copyright Nous Research. Preserve attribution.
- Do not copy code from a repository with an unclear or `NOASSERTION` license.
  Behavior, tests, and bug reports are fair references; code is not.
- Do not copy code from Reformed, Ultra, or Lumio into the parity tree without a
  file-level provenance review and a recorded decision.
- New files are MIT unless a dependency's license requires otherwise.
- No OpenSSL requirement; use rustls for TLS.

## 7. Interface rules

**CLI first. TUI later. Both consume the same runtime.**

- CLI: line-oriented, normal scrollback, no alternate screen, no raw mode, no
  mouse capture. Assistant text streams to stdout; prompt, status, tool
  progress, diagnostics, and approvals go to stderr.
- No ANSI when stdout is not a TTY. Honor `NO_COLOR` and `TERM=dumb`.
- `-z` prints final text only. `--format stream-json` emits one JSON object per
  line; the terminal record's exit code matches the process exit code.
- Approvals and clarify default to deny. EOF, empty input, timeout, interrupt,
  and dismissal deny.
- TUI, when it exists: alternate screen and raw mode only on a TTY; restore on
  normal exit, error, panic, and signal; disable mouse on exit.
- One binary, one runtime. The CLI and TUI must not fork session or provider
  behavior.

## 8. Security

- Secrets never appear in `Debug`, errors, logs, fixtures, or test output.
- Tool output is untrusted text. Sanitize control characters before rendering.
- Terminal tool executes argv directly, never a shell string. Use a timeout,
  output cap, and environment allowlist.
- File tools reject traversal, symlink escape, device files, and secret files
  unless the upstream contract explicitly allows an approved path.
- Approval is fail-closed. No auto-allow, no “YOLO by default”.
- Network providers validate TLS. Proxy and custom CA settings come from
  config; no insecure mode.
- Do not add telemetry or upload logs without explicit opt-in.

## 9. Documentation rules

- `SPEC.md` is the product contract. Update it when behavior or scope changes.
- `PLAN.md` holds architecture, parity process, and milestones.
- `TODO.md` is the ordered backlog. Mark a task done only when verified.
- `CHANGELOG.md` records every user-visible change under `Unreleased`.
- `FILEMAP.md` lists planned files and owners. One file, one owner.
- `research/` holds captured evidence and contracts. Do not invent values that
  were not observed; mark unknowns explicitly.
- Update `README.md` when entry points, status, or commands change.

## 10. Git, branches, and commits

**Every agent works on its own branch. Never commit to `main`.**

- Start from an up-to-date `main` and create a branch named
  `agent/<agent>/<package-id>-<slug>`:

  ```bash
  git switch main
  git pull --ff-only
  git switch -c agent/<agent>/<package-id>-<slug>
  ```

  Example: `agent/codex/c1-loop`. One branch per agent per task.
- Commit only to your own branch. Never commit, merge, or push directly to
  `main`; `main` moves only through reviewed pull requests.
- Never switch to, rebase, amend, reset, or force-push another agent's branch.
  If you need its work, wait for it to merge and rebase on `main`.
- One agent per branch. Never share a branch between agents.
- If the worktree is already on another agent's branch, do not switch it. Use a
  separate worktree instead:

  ```bash
  git worktree add .worktrees/hbb-<agent> -b agent/<agent>/<package-id>-<slug> origin/main
  ```
- Keep the branch small and focused. Rebase on `main` before opening the pull
  request (`git rebase main`) only when the branch is yours alone.
- Push your branch with `git push -u origin <branch>`, then open a pull request
  into `main`. Never merge your own pull request, even when a task or prompt
  asks; the maintainer merges it.
- A package is done only when its branch is pushed to `origin` and a pull
  request is open. Unpushed commits are not done.
- Commit small, coherent changes with a descriptive message.
- Do not commit `.env`, credentials, `target/`, logs, or `.DS_Store`.
- Never rewrite or force-push shared history, including `main` and any branch
  you did not create.
- Push only after the static work is complete; CI runs the executable gate.
  An agent never blocks a push waiting for a local test run it is forbidden to
  execute.
- Keep `Cargo.lock` committed for the binary.
- Path ownership is authoritative in [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md).
  This file does not keep a second ownership table.

### Merge queue and auto-merge

Only Buffy acts as integrator. The full rule set is
[`verification/auto-merge-policy.md`](verification/auto-merge-policy.md). These
points are non-negotiable:

- Auto-merge only when all three required checks are green, the PR is `CLEAN`
  against current `main`, the changed paths are owned by the PR's lane, and no
  blocklist entry applies.
- Never merge a PR authored by the integrator. Flag it for the maintainer.
- A cut/frozen lane PR, an `UNSTABLE`/`CONFLICTING` branch, or fixture-only
  evidence where runtime proof is required never enters the queue.
- Merge one PR at a time; wait for `main` CI before the next.
- Record the merge in `verification/merge-log.md` before starting the next.
- The manual `no-automerge` label or “halt auto-merge” stops the queue.

### Sub-agents

Sub-agents are allowed only for the OpenCode-1, OpenCode-2, Hermes, Codex, and
Vibe lanes. No sub-agents outside those lanes.

- A sub-agent is an agent: its own `agent/<lane>/<slug>` branch, an explicit
  task-ID range from that lane's task file, and no overlap with another agent's
  files or task IDs.
- The lane owner stays accountable: review the sub-agent's diff, confirm the
  static work under §0.1, and open or update the pull request; CI runs the
  executable gate.
- A sub-agent never merges, never pushes `main`, and never edits `agents/`,
  `RULES.md`, or another lane's paths.
- A blocked sub-agent reports the blocker. It does not stub another lane.

## 11. Release

- A release is a tagged commit with a matching `CHANGELOG.md` entry.
- Run the full gate, then `cargo build --release` once.
- Record binary size, startup time, and RSS in release notes only when measured.
- Clean `target/` after packaging.
- State parity percentage from the ledger, with the exact pin and date.
- Document known gaps. Never call a release “1:1” if the ledger has missing or
  partial production modules.

## Amendments

- 2026-12-06 — B27 upkeep (`agent/buffy/b25-b29-upkeep`): branch names now
  include the package id; path ownership points at `ASSIGNMENTS.md`; own-PR
  merges are prohibited; auto-merge eligibility references the policy file;
  a local-run RAM guardrail was added. Reason: RULES lagged the audited branch
  names and the existing auto-merge policy. PR: Buffy B25–B29 (open).
