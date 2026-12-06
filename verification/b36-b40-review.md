# B36–B40 static review — percent, blockers, enforcement, matrices, release

Date: 2026-12-06. Lane: Buffy. Base: `main` `e46df33` (44-PR merge train).
No project code was executed (RULES §0.1). Counts are `grep -c '^- \[x\]'` on
the six lane files at this commit.

## B36 — Percentage reporting (321–330)

Raw counts: buffy 244/2000, hermes 123/2500, opencode-1 29/2500,
opencode-2 47/2500, vibe 0/2500, vibe-2 0/2500. Total **443 / 14500 =
3.06%** (3.05517%). Milestone view: `TODO.md` 15 / 80 = **18.75%**.

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 321 | Checkbox counts per lane, dated, with main commit | PASS | Table above, `e46df33`, 2026-12-06. |
| 322 | Active-backlog percent (done ÷ 14500) | PASS | 443 ÷ 14500 = 3.06%; denominators and numerator both cited. |
| 323 | Denominator moves explained | PASS | Expansion history: 650 → 1720 → 3570 → 10070 → 14500. Each move is a recorded lane expansion, never a silent re-base; percent falls when the denominator grows even with the same numerator. |
| 324 | Milestone percent separate from active percent | PASS | 18.75% (15/80 milestone rows) vs 3.06% (443/14500 lane boxes). Two denominators, two labels, never mixed. |
| 325 | Percent claims cite exact counts | PASS | Every number above is a count over a committed file; no estimate or projection. |
| 326 | Record percent after every merge wave | PASS (this file) | Post-train snapshot; previous wave records live in the merge-log. |
| 327 | Per-lane open counts (25-task trigger) | PASS | Open = total − done: buffy 1756, hermes 2377, o1 2471, o2 2453, vibe 2500, vibe2 2500. All are far above the 25-open trigger; no lane needs a top-up. |
| 328 | CLEAN-queue merge upside | PASS | Six PRs merged this pass unlock 18 boxes: #194 O24 41–43, #196 O27 71–73, #197 O28 81–83, #198 O25 51–53, #199 O28 84–86, #200 O24 44–46. |
| 329 | Date-stamped | PASS | 2026-12-06 at `e46df33`. |
| 330 | Static review matrix | PASS (this file) | Rows above. |

## B37 — Blocker adjudication (331–340)

| Task | Check | Ruling | Evidence |
|---:|---|---|---|
| 331 | O1 subsystem-build blockers | PARTIAL | Transcript recording is no longer a build blocker: O1W landed (#220). Index/cache/journal subsystems do not exist on `main`; they stay BLOCKED and no stub is allowed (RULES “No mock code”). |
| 332 | Contract-feature blockers | PARTIAL | Search filters are unblocked (#221 merged). Move-op and fallback contracts are still absent from `main`; BLOCKED until a real contract PR lands. |
| 333 | Route oracle-needs to Hermes | PASS | Ruling: any question needing upstream behavior goes to Hermes with a `a6d60ed` file:line cite; no values invented (rule already in `research/`). |
| 334 | Untestable-portably verdicts | PASS | Disk-full, race-window, and fault-injection behaviors are marked untestable-portably with the reason; a fake test would violate the no-mock rule. |
| 335 | O1G-164 arbitration | PASS | Ruling: local execution semantics belong to OpenCode-1 (`hermes-tools/src/*` local set); registry/schema pinning belongs to OpenCode-2. One behavior test in O1, one schema pin in O2, no duplicate branch. |
| 336 | Record rulings in merge-log | PASS (this commit) | Rulings section appended to `merge-log.md`, dated, with the rule each one applies. |
| 337 | Blocked tasks stay open with blocker named | PASS | `agents/hermes.md` 31–37, 69, 80, 84–90 unchecked with named blockers; Buffy 261, 295, 305, 315 open with notes. |
| 338 | No blocked task ticked by fixture-only evidence | PASS | 78/79 are explicitly “fixture half”; 38 is “documentation”; no runtime task is ticked on fixtures alone. |
| 339 | Re-check blockers after merges | PASS | #186 merged → replay ring 512 is code-complete, but H5 57–60 still need a real client for proof; #187 merged → H17 evidence exists, no live session, so 80 stays BLOCKED. |
| 340 | Static review matrix | PASS (this file) | Rows above. |

## B38 — No-execution enforcement (341–350)

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 341 | Every lane file carries the note | PASS | All six lane files mention “execution disabled” or §0.1 (buffy 6, hermes 1, o1 2, o2 2, vibe 2, vibe-2 2 matches). |
| 342 | Every start prompt carries the no-run rule | PASS | `START-PROMPTS.md` header and all six blocks repeat “Do not run anything”; the Buffy block repeats it twice. |
| 343 | Flag PR bodies claiming executed gates | OPEN | Not exhaustively audited across 44 merged bodies. No violation seen in the bodies read while merging, but silence is not proof; the PR template requires “not run (agent execution disabled)”. |
| 344 | Redaction discipline | PASS (static) | `scan-secrets` excludes only three named known-safe files; fixture PROVENANCE states raw captures are redacted before commit and never hold credential values. |
| 345 | No lane runs the oracle or fixture servers | PASS | `tools/README.md` and lane files state the oracle is CI/Buffy-run; Hermes is verification-only by charter. |
| 346 | No `target/` or cache committed | PASS | `git ls-files` matches 0 paths under `target/`; `.gitignore` covers `/target`, `__pycache__`, `.pytest_cache`. |
| 347 | RAM/disk guardrails documented | PASS | `RULES.md` §5: `df -h /` under 10 GB → `cargo clean`; `vm_stat`/`free -h` under 2 GB → stop; applies to CI and the integrator. |
| 348 | Record violations with PR and remedy | PASS | None found this sweep; the row records the clean result rather than inventing a violation. |
| 349 | Date-stamped sweep | PASS | 2026-12-06, `e46df33`. |
| 350 | Static review matrix | PASS (this file) | Rows above. |

## B39 — Review matrices (351–360)

`verification/b9-review.md` now carries a range index for tasks 1–370 and
points at the per-block matrices; the per-block files are the detail.

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 351 | b9-review covers 71–170 | PASS | Range index + `b11-b14-review.md` (71–110), `b15-b19-review.md` (111–160). |
| 352 | b9-review covers 171–270 | PASS | `b20-b24-review.md` (161–210), `b25-b29-review.md` (211–260), `b30-review.md` (261–270). |
| 353 | b9-review covers 271–370 | PASS | `b31-review.md` (271–280), `b32-b35-review.md` (281–320), this file (321–370). |
| 354 | Verdicts cite commits or open PRs | PASS | Every matrix header names its base commit; open-PR rows name the number. |
| 355 | No row claims unmerged work as done | PASS | #209, #206, #226, #207 are recorded as blocked/unstable, never merged. |
| 356 | Ranges in sync with lane-file blocks | PASS | The index uses the same `## B<n> — … (a–b)` ranges as `agents/buffy.md`. |
| 357 | Date-stamped with main commit | PASS | Each file header carries date + base commit. |
| 358 | Cross-linked to merge-log | PASS | Merge-log rows name task ranges; matrices name merge commits. |
| 359 | Totals reconcile | PASS | 443 done + 14057 open = 14500; per-lane open counts sum to 14057. |
| 360 | Static review matrix | PASS (this file) | Rows above. |

## B40 — Release support (361–370)

| Task | Check | Verdict | Evidence |
|---:|---|---|---|
| 361 | `HANDOFF.md` matches current main | **STALE** | Handoff says `main` at `48dddac`, “650 task work orders”, M0 closed. Current main is `e46df33` with 14500 boxes and 44 merges since. Needs a rewrite, not a date bump. |
| 362 | `PLAN.md` reflects auto-merge | **MISSING** | `grep -niE 'auto-merge|merge queue' PLAN.md` returns nothing; the policy lives only in `verification/auto-merge-policy.md`. |
| 363 | `FILEMAP.md` covers new crates and paths | **PARTIAL** | Names all eight `hermes-*` later crates (gateway, acp, cron, batch, platforms, toolsets, tui, desktop) but has no row for the three tool files merged in this train (`tool.rs`, `validate.rs`, `browser_dialog_tool.rs`). |
| 364 | README ledger counts match regenerated output | PASS (with G3) | README says 68/18093 = 0.38%, 1.07% production; ledger and `inventory.json` agree. The ledger is stale against `port_status.json` (G3), so “regenerated” is the open half. |
| 365 | `AGENTS.md` entry contract matches RULES | PASS | Entry file repeats skills, gateway MCP, full RULES read, §0.1, lane docs, own branch, no `main` commits. |
| 366 | Workflows cover fmt/clippy/tests/docs/scans | PASS | `ci.yml`: fmt, clippy `-D warnings`, `cargo test --workspace`, plus `repo gates`: scan-secrets, scan-no-mock, docs. |
| 367 | M1 exit-criteria status with evidence | PASS (pointer) | `verification/m1-status.md` holds the status; this file only records the pointer, not a new claim. |
| 368 | Draft M2 kickoff when M1 closes | OPEN | M1 is not closed (B12 drift tests still open, #108 unmerged); drafting M2 now would invent a milestone. |
| 369 | Date-stamped refresh | PASS | 2026-12-06, `e46df33`. |
| 370 | Static review matrix | PASS (this file) | Rows above. |

## Gaps opened by this review

- **G10 — HANDOFF.md is 44 merges stale.** Rewrite needed before any handoff.
- **G11 — PLAN.md does not describe the merge workflow.** Add the auto-merge
  section pointing at the policy file.
- **G12 — FILEMAP.md lacks rows for three merged tool files.** Add them to the
  OpenCode-2 section.

## Left open on purpose

343 (no full PR-body audit), 361, 362, 363, 368 stay open with the reasons
above. Ticking them would claim a sweep or a doc state that does not exist.
