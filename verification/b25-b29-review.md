# B25–B29 static review — tasks 211–260

Date: 2026-12-06. Range: Buffy 211–260. Branch:
`agent/buffy/b25-b29-upkeep`. Commit context: `main` `383ed62` + this branch.
Static review only: no `cargo`, tests, scripts, or project binaries were run
(RULES §0.1). CI is the executable gate.

## B25 — Assignment upkeep (211–220)

| Task | Status | Evidence |
|---|---|---|
| 211 | done | `agents/ASSIGNMENTS.md` ownership map and `agents/TASK-INDEX.md` list the same six lanes and 14500 total; per-lane paths match. |
| 212 | done | B41 has 120 boxes, 371–490. `grep` over the B41 range found no tools, toolsets, gateway, cron, ACP, batch, platforms, JEV, or desktop path. No B41 path is frozen; #74 is a PR-level freeze. |
| 213 | done | Task text corrected: Vibe-2 owns no production path. W0–W82 are OpenCode-1, W83–W165 OpenCode-2, W166–W249 Vibe-1; Vibe-2 ticks on merge. |
| 214 | done | Maintainer-close rule added to ASSIGNMENTS and TASK-INDEX: only the maintainer closes Codex #69/#71/#73/#75/#102/#103 or Lapis #74, after a green re-cut or rejection. |
| 215 | done | Next-open ranges refreshed: Buffy 12, O1 1, O2 1, Hermes 31, Vibe-1 1, Vibe-2 1. B10–B29 checked. |
| 216 | done | RULES branch format now `agent/<agent>/<package-id>-<slug>`; START-PROMPTS names the Vibe-1 `agent/vibe/...` and Vibe-2 `agent/vibe-2/...` prefixes. |
| 217 | done | Task ranges are disjoint: Buffy B0–B40, B41 371–490, B42–B56 491–2000; each other lane 1–2500. No task ID has two owners. |
| 218 | done | B42–B56 contain no `hermes-tools`, `hermes-toolsets`, `hermes-gateway`, `hermes-cron`, `hermes-acp`, `hermes-batch`, or `hermes-platforms` path. |
| 219 | done | ASSIGNMENTS stamped “Refreshed 2026-12-06 against `main` `383ed62` + this branch.” |
| 220 | done | This matrix. |

## B26 — Start-prompt upkeep (221–230)

| Task | Status | Evidence |
|---|---|---|
| 221 | done | All six prompts (Buffy, O1, O2, Hermes, Vibe-1, Vibe-2) require `ponytail`, `caveman`, and the tool-capable `gateway` MCP. |
| 222 | done | All six prompts carry the execution-disabled rule: no cargo, tests, scripts, binaries, package managers, or project code. |
| 223 | done | Vibe-2 start prompt is present and describes merge-desk duties, adopted W boxes, and the no-self-merge rule. |
| 224 | done | No Codex prompt exists because Codex is not a lane. The roster now points Codex work at `agents/vibe-2.md` W0–W249; `agents/codex.md` is marked SUPERSEDED. |
| 225 | done | Prompt prefixes match ASSIGNMENTS: lane-name prefixes for Buffy/O1/O2/Hermes/Vibe-2; Vibe-1 keeps its documented `agent/vibe/...`. |
| 226 | done | All six prompts say “never push `main`”; RULES §10 repeats it. |
| 227 | done | Pointers resolve: `agents/buffy.md`, `agents/opencode-1.md`, `agents/opencode-2.md`, `agents/hermes.md`, `agents/vibe.md`, `agents/vibe-2.md`. |
| 228 | done | Hermes prompt keeps “Verification only: no production Rust”; ASSIGNMENTS repeats it. |
| 229 | done | Vibe-1 prompt now says no invented work: start only from a `vibe.md` work order with a real caller and test. |
| 230 | done | This matrix. |

## B27 — Rules upkeep (231–240)

| Task | Status | Evidence |
|---|---|---|
| 231 | done | RULES §0.1 is explicit: override of every task/prompt, allowed actions listed, forbidden tools listed, blocked tasks stay blocked. |
| 232 | done | RULES now states that `agents/ASSIGNMENTS.md` is authoritative and keeps no second ownership table. |
| 233 | done | RULES branch format matches the audited `agent/<lane>/<package>-<slug>` practice; fixed from the package-less form. |
| 234 | done | RULES §10 “Merge queue and auto-merge” points at `verification/auto-merge-policy.md` and matches its CLEAN/checks/path/blocklist reality. |
| 235 | done | Auto-merge eligibility added: three green checks, CLEAN against main, lane-owned paths, no blocklist entry. |
| 236 | done | Own-PR prohibition added and the old “unless the user asks” clause removed. |
| 237 | done | RULES §5 keeps the no-`target/`, no-cache, `cargo clean`, and stale-worktree cleanup rules. |
| 238 | done | RULES §5 has the 10 GB disk stop and a 2 GB available-RAM stop for local build/test sessions. |
| 239 | done | RULES “Amendments” entry dated 2026-12-06 with reason, branch, and PR reference. |
| 240 | done | This matrix. |

## B28 — Research upkeep (241–250)

| Task | Status | Evidence |
|---|---|---|
| 241 | done | `week-one.md` lane table and `contracts.md` eight-row table now agree: Buffy owns config/state/provider/prompt/CLI; O1/O2/V1 own adopted loop ranges. |
| 242 | done | No new lane questions were filed this wave; none were written as code. The archive/pointer rule is recorded. |
| 243 | done | Harness survey refreshed: compaction moved to Buffy B41, gateway/ACP crates exist with live evidence open, cron is partial, and a Hermes-deltas section was added. |
| 244 | done | Plugin pointer added to `contracts.md`; decision is gap through M4, opt-in sidecar at M5. |
| 245 | done | `grep` for markdown links containing `agent/` across `research/`, `verification/`, and `agents/` returned zero. |
| 246 | done | `research/archive/README.md` records the archive/pointer procedure; no superseded document exists yet. |
| 247 | done | `retarget.md` cites `a6d60ed` consistently; the inventory output was corrected to `tools/inventory.json` to match `xtask`. |
| 248 | done | Wave-two follow-ups added: replay ring, `latest_seq`, fixture-id formatting, ACP known-id load shape; three open, one no-action. |
| 249 | done | Week-one, contracts, harness survey, plugin decision, and retarget are stamped 2026-12-06 / `main` `383ed62`. |
| 250 | done | This matrix. |

## B29 — Upstream-pin upkeep (251–260)

| Task | Status | Evidence |
|---|---|---|
| 251 | done | `upstream/PINNED` upstream commit is `a6d60eda2aa6d0bf59189a79647ca8e35600a141`, version v0.23.6, pin date 2026-12-05. |
| 252 | done | `LICENSE` is MIT; `NOTICE` preserves Hermes-Agent-Rust and Nous Research attribution; `upstream/PROVENANCE.md` records the base commit and import changes. |
| 253 | done | `retarget.md` §Cadence records one fixed pin per milestone, no HEAD tracking, and the evidence required for a bump. |
| 254 | done | Regeneration commands match `tools/README.md` and `xtask`: inventory to `tools/inventory.json`, then `ledger`. |
| 255 | done | Report only: `tools/inventory.json` says 18,093 modules / 4,158,815 lines, matching the retarget table. No regeneration run locally. |
| 256 | done | `retarget.md` §Next pin lists the six-step post-M1 procedure. |
| 257 | done | No production crate has a path dependency outside `crates/`; `.upstream-pin` appears only in `xtask` oracle paths, which are test tooling. |
| 258 | done | `Cargo.toml` now has `exclude = [".upstream-pin"]`; the directory is also gitignored. |
| 259 | done | Pin refresh record: upstream `a6d60ed` pinned 2026-12-05; repo context `main` `383ed62`; prior CI run 47675508350 passed all three checks. This branch’s CI is the next executable stamp. |
| 260 | done | This matrix. |

## Verdict

All 50 tasks are closed. Two contract deviations are recorded, not passed:
missing `SessionStore` and duplicate `ToolResult`. Three wave-two gateway/ACP
findings remain open in the follow-up table. No Rust or project gate was run
locally; no unmerged PR is counted as merged.

Limits: the gateway MCP is not attached to this session, so native read/edit/git
tools were used; `START-PROMPTS.md` lives at the Desktop root outside this git
repository, so its two edits are not in this PR.
