# Buffy — integrator work order

> Historical: this is the client-only work order. It is superseded by
> [`ASSIGNMENTS.md`](ASSIGNMENTS.md). Do not use the package IDs below for
> Option B work.

Owner: Buffy. Branch prefix: `agent/buffy/`.
Read [`RULES.md`](../RULES.md) and [`agents/README.md`](README.md) first.
Owned paths: `SPEC.md`, `PLAN.md`, `TODO.md`, `RULES.md`, `CHANGELOG.md`,
`FILEMAP.md`, `AGENTS.md`, `agents/**`, `verification/**`, `research/frontend/**`.

Buffy does not edit Lyra's or Rowan's crates. Review findings go in pull
request comments or `verification/`. No mock code applies to verification
scripts too: they run the real binary, real gateway, and real config.

## B1 — Spec and backlog control

Branch: `agent/buffy/b1-spec-control` (docs only)

- [ ] Keep `SPEC.md` the single product contract; resolve contradictions
      against `research/cli-rewrite-requirements.md`.
- [ ] Keep the TODO owner map current as packages merge.
- [ ] Update `PLAN.md` only when architecture or parity changes.
- [ ] Add `CHANGELOG.md` entries for every merged package.
- [ ] Reject a PR whose behavior is not covered by a requirement or a task.
- [ ] Record decisions that change scope in `verification/decisions.md`.

Acceptance: every open TODO has one owner and one package; no orphan tasks.

## B2 — Pull request gate and merge train

Branch: none; review only

- [ ] Review every PR for owned paths only, no overlap, no mock code.
- [ ] Require exact command output for the verification gate, not a claim.
- [ ] Reject `todo!()`, `unimplemented!()`, fake success, placeholder output,
      and production fixture paths.
- [ ] Enforce branch naming and "commit only to your branch".
- [ ] Merge in dependency order: L1 → L2 → L3/L4 → L5/L6; R1/R2/R4 early,
      R5/R6 after L4/L6, R7 last.
- [ ] Rebase only the PR author's clean branch; never force-push another
      agent's work.
- [ ] Keep `main` green; revert or block a merge that breaks the gate.
- [ ] Record each merge, PR, and gate result in `verification/merge-log.md`.

Acceptance: `main` passes fmt, clippy, and test after every merge.

## B3 — Live gateway conformance

Branch: `agent/buffy/b3-live-conformance`

- [ ] Run the real local gateway and capture attach output with the ticket
      redacted.
- [ ] Verify handshake order: `gateway.ready`, `client.capabilities`,
      `runtime.describe`, first prompt.
- [ ] Verify every P0 method used by chat, sessions, approvals, clarify, and
      config against the live gateway.
- [ ] Verify event names and payload fields against the captured corpus.
- [ ] Verify reconnect: fresh ticket, replay, open-request redelivery.
- [ ] Store scripts under `verification/scripts/` and evidence under
      `verification/live-gateway.md`.
- [ ] File protocol gaps as findings; do not invent or patch around them.

Acceptance: one real chat turn and one tool event pass end to end.

## B4 — Cross-crate integration audit

Branch: `agent/buffy/b4-integration-audit`

- [ ] Build the whole workspace and run every crate test from a clean state.
- [ ] Trace chat from `hb-cli` → `hb-rpc` → gateway and from `hb-tui` →
      `hb-rpc` → gateway; list any dead ends or placeholder branches.
- [ ] Verify exit codes at the process boundary, including passthrough.
- [ ] Verify profile selection reaches child processes and the RPC session.
- [ ] Verify `hb` never opens `state.db`; check with `lsof` or a trace.
- [ ] Verify the CLI emits no alternate-screen, raw-mode, or mouse escapes.
- [ ] Record findings in `verification/integration.md` with file and line.
- [ ] Open focused issues or PR comments; do not edit owner files.

Acceptance: one documented path for every P0 command, with no mock segment.

## B5 — Security and privacy audit

Branch: `agent/buffy/b5-security-audit`

- [ ] Scan the tree and git history for tickets, keys, tokens, `.env` values,
      and `target/` artifacts.
- [ ] Fuzz/check `Debug` and error output for ticket and secret leakage.
- [ ] Audit config write paths: no Rust write to `config.yaml`, `.env`, or
      `state.db` in v1.
- [ ] Audit passthrough: argv exec, no shell string, inherited stdio only.
- [ ] Audit approval defaults: deny on dismiss, timeout, and interrupt.
- [ ] Audit terminal control-character sanitization for model/tool output.
- [ ] Record commands and results in `verification/security.md`.
- [ ] Block release on any secret or fail-open finding.

Acceptance: no secret in the tree or history; approval cannot auto-allow.

## B6 — Performance gate

Branch: `agent/buffy/b6-performance-gate`

- [ ] Measure cold `hb --version`, idle attached RSS, stripped binary size,
      event-to-render p95, session-open latency, and session-list latency.
- [ ] Use the release binary, record machine, OS, command, and sample count.
- [ ] Compare against the budgets in `SPEC.md` §15.
- [ ] Refuse a release claim without numbers; mark unmeasured metrics TBD.
- [ ] Record results in `verification/performance.md`.
- [ ] Check `df -h /` and clean `target/` after packaging.

Acceptance: every claimed number has a command and raw output.

## B7 — Release engineering

Branch: `agent/buffy/b7-release` (release files only)

- [ ] Confirm the full gate, PTY suite, live smoke, security audit, and
      performance report.
- [ ] Update version, `CHANGELOG.md`, and release notes.
- [ ] Tag the release and publish only after explicit user approval.
- [ ] Verify cargo install and the Homebrew recipe from a clean checkout.
- [ ] Keep the Python `hermes` fallback documented and working.
- [ ] Clean build artifacts; do not commit `target/`.

Acceptance: a tagged commit builds and runs from a clean clone.

## B8 — Repository hygiene and public readiness

Branch: `agent/buffy/b8-repo-hygiene` (docs/settings only)

- [ ] Verify the public README states status honestly and links the spec,
      rules, changelog, and agent work orders.
- [ ] Verify license, CI status, and no generated artifacts in the tree.
- [ ] Enable branch protection for `main`: PR required, no direct pushes,
      required checks.
- [ ] Verify no secret exists in history before advertising the repo.
- [ ] Keep issue and PR templates aligned with the branch/no-mock rules.
- [ ] Record the audit in `verification/repo.md`.

Acceptance: a new contributor can clone, build, and run the gate from README.

## B9 — Agent coordination

Branch: none; coordination only

- [ ] Audit branches weekly: correct `agent/<name>/...` naming, pushed, PR open.
- [ ] Detect overlapping file edits and stop them before merge.
- [ ] Resolve interface disputes with a written decision in `verification/`.
- [ ] Unblock agents by reordering packages, not by stubbing APIs.
- [ ] Keep the ownership table and integration order current.
- [ ] Report blocked packages with the exact missing contract.

Acceptance: no two open PRs touch the same owned path.

## B10 — Acceptance sign-off

Branch: `agent/buffy/b10-acceptance`

- [ ] Run the sixteen first-slice acceptance tests from `SPEC.md` §17.
- [ ] Run the P0 command matrix and record pass/fail per command.
- [ ] Verify no mock code by searching for stubs, fake branches, and fixture
      usage in production paths.
- [ ] Record evidence in `verification/acceptance.md`.
- [ ] Sign off only when every MUST requirement for the milestone passes.
- [ ] List every unverified item as a limitation, never as a pass.

Acceptance: signed milestone has a reproducible evidence file.

## B11 — Harness research, parity inventory, file map

Branch: `agent/buffy/b11-harness-survey` · TODO 63, 65, 67

- [ ] Publish `research/frontend/harness-survey.md` with sources and a
      capability matrix for Codex, Claude Code, Gemini CLI, OpenCode, Crush,
      and Hermes.
- [ ] Publish `FILEMAP.md` with every planned file, owner, purpose, and task.
- [ ] Inventory Hermes CLI/TUI keymaps, slash commands, overlays, status fields,
      and config keys; publish `research/frontend/hermes-parity.md`.
- [ ] Record the clean-room policy: behavior patterns only, no copied code,
      assets, themes, or licensed text.
- [ ] Keep links and counts consistent across SPEC, TODO, and FILEMAP.

Acceptance: a new agent can find its files and tasks from these documents.

## B12 — Frontend gap triage and parity sign-off

Branch: `agent/buffy/b12-frontend-parity` · TODO 64

- [ ] Triage every surveyed gap as adopt, match, research, or reject; publish
      `research/frontend/gaps.md`.
- [ ] Reject runtime/service features from the client boundary with a reason.
- [ ] Verify the TUI matches the Hermes baseline in `SPEC.md` §13 before
      calling it better.
- [ ] Verify `--tui`/`--cli`/env/config precedence and session resume across
      both interfaces.
- [ ] Verify no TUI feature requires a mouse or a color terminal.
- [ ] Record sign-off in `verification/acceptance.md`.

Acceptance: no duplicate Hermes feature is scheduled as new; no out-of-scope
runtime feature is assigned to Rowan or Lyra.

## Rules for every package

- One branch per package; commit only there; push before opening the PR.
- Do not edit another agent's files. File findings instead.
- Run the full gate once per code package; docs-only packages run a
  consistency check.
- Never merge a PR with a failing gate, mock code, or a secret.
