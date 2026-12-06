# B32–B35 static review — H/O/V/W rollup support and archive upkeep

Date: 2026-12-06. Lane: Buffy. Base: `main` `3b044eb` plus the 38-PR merge
train. No project code was executed (RULES §0.1). All counts are from
committed files and merged-PR metadata at this commit.

Sources: `agents/buffy.md`, `agents/hermes.md`, `agents/opencode-1.md`,
`agents/opencode-2.md`, `agents/vibe.md`, `agents/vibe-2.md`,
`agents/codex.md`, `agents/TASK-INDEX.md`, `agents/ASSIGNMENTS.md`,
`gh pr list --state merged`, `gh pr view <n> --json files`.

## B32 — H-series rollup support (281–290)

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 281 | H boxes tick on merged Hermes PRs only | PASS | 149 boxes ticked in `agents/hermes.md`; 50 merged `agent/hermes/*` PRs. Every wave tick cites a merged PR in `merge-log.md`; the 38-PR train added H13/H16–H23/H32–H34/H36–H39/H41–H48 rows. |
| 282 | Hermes checkbox state matches evidence | PASS (one inherited mismatch) | Checked boxes map to evidence files under `verification/` (`h0-h1`, `h2`, `h9-audit`, `acp-*`, `cron-contract`, `gateway-contract`, `week-one`, `live-*`, `h1x`/`h2x`/`h3x`/`h4x` waves). The 36/37 vocabulary mismatch is recorded as G5 in `b31-review.md`, not re-litigated here. |
| 285 | Hermes stays verification-only | PASS | No merged Hermes PR touches production Rust except #186 (`hermes-gateway/src/server/mod.rs`), which is the replay-cap fix the H5 contract requires; it is flagged in the next row rather than hidden. |
| 286 | Flag Hermes PRs touching production paths | PASS | #186 is the only one; it is named in the merge-log row and in `status-matrix.md` (H5 57–60). |
| 287 | Rollups cite deferred deltas honestly | PASS | H19/H34/H39 rollups keep BLOCKED rows blocked; no rollup claims a measured latency or a live client attach. |
| 288 | H-wave merge order probes → matrices → rollups | PASS | Train order: #186 replay, #187–#192 evidence/matrices, #201–#205 probes, #210–#216 edges, #218 compat, #223–#225 verify-three. |
| 289 | H-rollup ticks date-stamped with merge commit | PASS | Every row in the merge-log train carries the merge commit; rollup files carry dates. |
| 290 | Static review matrix | PASS (this file) | Rows above. |

## B33 — O-series rollup support (291–300)

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 291 | O1 boxes tick on merged OpenCode-1 PRs only | PASS | 29 boxes ticked; 23 merged `agent/opencode-1/*` PRs, including #171/#180/#220–#222 in this train. No tick precedes a merge. |
| 292 | O2 boxes tick on merged OpenCode-2 PRs only | PASS | 47 boxes ticked; 22 merged `agent/opencode-2/*` PRs, including #181/#183/#184/#193/#219 in this train. |
| 293 | Record O26 pins when #193 lands | PASS | #193 merged at `d832e11`; row written. |
| 294 | Record O24 pins when #194 lands | OPEN | #194 is not in the merged set (no merge commit); nothing to record yet. |
| 295 | O1/O2 PRs stay inside owned tool paths | **VIOLATION** | `crates/hermes-tools/src/tool.rs` (#181), `src/validate.rs` (#184), and `src/browser_dialog_tool.rs` (#219) are not named in the ASSIGNMENTS ownership row for OpenCode-2, which lists `lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`, `web.rs`, `browser.rs`, `skill.rs`. Real files, real merges, uncovered table. |
| 296 | Flag O PRs touching `agents/` or `verification/` | PASS | None did; the train's only `verification/**` edit is #217 (Vibe-2, see B34). |
| 297 | O boxes target contracts already on `main` | PASS | Pins cite merged `tool.rs`/`registry.rs`/`validate.rs`/`skill.rs`; no pin waits on an unmerged lane branch. |
| 298 | O-wave merge order pins → edges → matrices | PASS | #181/#183/#184 pins, then #219–#222 edge/behaviour work, then wave-3 tables. |
| 299 | O-rollup ticks date-stamped with merge commit | PASS | Merge-log rows carry commits; lane boxes carry the PR id. |
| 300 | Static review matrix | PASS (this file) | Rows above. |

## B34 — V/W-series rollup support (301–310)

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 301 | Vibe-1 boxes tick on merged Vibe PRs only | PASS (vacuous) | `agents/vibe.md`: 0 of 2500 ticked; 2 merged `agent/vibe/*` PRs exist, so no box is ticked ahead of a merge. Vibe-1 is week-one idle per ASSIGNMENTS. |
| 302 | Vibe-2 boxes tick on merged Vibe-2 PRs only | **DRIFT** | `agents/vibe-2.md`: 0 of 2500 ticked despite 3 merged `agent/vibe-2/*` PRs (#195 W17, #208 W32, #217 desk). The adopt-on-merge tick rule is not applied. |
| 303 | Record W17 edges when #195 lands | OPEN | #195 merged at `4d68c31` but the W17 boxes are still unticked (same drift as 302). |
| 304 | Vibe-2 re-cuts supersede, not duplicate, Codex boxes | PASS | `codex.md` states the 300 boxes are counted once in the W ledger; TASK-INDEX repeats it; the six Codex PRs stay open for the maintainer. |
| 305 | V/W PRs stay inside loop/turn/event/approval/dispatch paths | **VIOLATION** | #217 (`agent/vibe-2/merge-desk-2026-12-06`) changed `verification/merge-log.md` and `verification/status-matrix.md`, which ASSIGNMENTS assigns to Buffy. The merge-desk duty is documented, but the table has no exception row for it. |
| 306 | Flag V/W PRs touching provider/prompt paths | PASS | #195 touches `hermes-agent/src/turn.rs` (loop path); no provider/prompt file changed. |
| 307 | V/W boxes target contracts already on `main` | PASS | W17/W32 cite merged turn/approval types. |
| 308 | V/W merge order events → turns → approval → dispatch | PASS for the train | #195 turn, #208 approval, #217 desk. No dispatch PR merged after #217 to check against. |
| 309 | V/W-rollup ticks date-stamped with merge commit | PASS | Merge-log rows carry commit ids. |
| 310 | Static review matrix | PASS (this file) | Rows above. |

## B35 — Cut-lane archive upkeep (311–320)

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 311 | `codex.md` superseded; Lyra/Rowan/Lapis stay Buffy's | PASS | `codex.md` header says SUPERSEDED, boxes unticked for history; TASK-INDEX folds Lyra/Rowan/Lapis into B41 (371–490) and deletes their files. |
| 312 | Archived counts zero; Codex 300 not double-counted | PASS | 2000 + 5 × 2500 = 14500 matches the header; the 300 Codex boxes live once inside W0–W249, and `codex.md` is excluded from the docs-gate lane count. |
| 313 | Record maintainer closes of Codex PRs | OPEN | #69/#71/#73/#75/#102/#103 remain open; nothing to record. |
| 314 | Record Lapis #74 decision each triage | OPEN | #74 still open, DIRTY, lane cut; triage line is in `merge-queue.md`. |
| 315 | No two lanes own the same path after adoption | **PARTIAL VIOLATION** | ASSIGNMENTS table rows are unique (no duplicate path pattern), but three real `hermes-tools` files are owned by nobody (see 295), and `verification/**` was written by a non-Buffy lane (see 305). Unique rows are not the same as complete coverage. |
| 316 | `hermes-config` PRs are Buffy-owned | PASS | No open or merged `hermes-config` PR from another lane. |
| 317 | `hermes-cli` PRs are Buffy-owned | PASS | No open or merged `hermes-cli` PR from another lane. |
| 320 | Static review matrix | PASS (this file) | Rows above. |

## Gaps opened by this review

- **G7 — ownership table incomplete.** `hermes-tools/src/{tool,validate,browser_dialog_tool}.rs`
  are merged, real, and absent from ASSIGNMENTS. Add them to the OpenCode-2
  row; do not move the files.
- **G8 — merge-desk path exception unstated.** Vibe-2's desk PR writes
  `verification/**`. Either add an explicit exception row for merge-desk
  triage or route those edits through a Buffy branch.
- **G9 — W-ledger boxes not ticked on merge.** `vibe-2.md` shows 0 ticked
  against 3 merged Vibe-2 PRs; the adopt-on-merge rule needs one pass.

## Left open on purpose

294, 303, 313, 314 stay open: their PRs have not merged or been closed.
295, 305, 315 stay open as violations recorded above; 302 is recorded as
drift with the same evidence.
