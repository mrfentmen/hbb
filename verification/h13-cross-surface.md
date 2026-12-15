# H13 cross-surface evidence — auth / redaction / shutdown compare + failure matrix (tasks 131–140)

Date: 2026-12-06. Branch: `agent/hermes/h13-cross-surface` (from `origin/main` @ `383ed62`).
Work dir: `/Users/test/hbb-h13`. Method: static read only (RULES §0.1 — nothing run).
Sources (all on main): `verification/gateway-contract.md`, `crates/hermes-gateway/src/server/{mod,tcp}.rs`,
`verification/cron-contract.md`, `crates/hermes-cron/src/*.rs`, `verification/acp-contract.md`,
`crates/hermes-acp/src/server/*.rs`, `verification/acp-error-catalog.md`,
`verification/h8-{gateway,cron,acp}-log-audit.md`, `verification/redaction-wave2.md`,
`verification/fixtures/{gateway,cron,acp}/*`, `verification/compatibility-notes-wave2.md` §316,
`verification/h14-rollup.md`. No `verification/h19-rollup.md` on main and no `h19` remote
branch found — H19 cited as absent/open (task 140).

## 131 — auth table (per surface mechanism + fail-closed behavior)

| Surface | Mechanism | Fail-closed behavior | Source cite |
|---|---|---|---|
| Gateway | Bearer token from env `GATEWAY_TOKEN`, first line of TCP connection (`Bearer <token>` or bare token) | Missing/empty token ⇒ `AuthConfig.token == None` ⇒ **every** connection rejected. Mismatch/EOF/malformed ⇒ rejection frame `{"code":-32001,"message":"unauthorized","id":null}`, connection closed. Compare is constant-time (RULES §8) | `server/mod.rs:227-263` (`AuthConfig::from_env`, `authorize_bearer`), `server/tcp.rs:48-68` |
| Cron | **No network auth surface.** `hermes-cron` is pure scheduling math (parse, next-fire, grace, ticker math) — no threads, no I/O, no dispatch, no listener | Nothing to fail closed; fire-claim TTL (300 s) is an overlap guard, not auth (see 133) | `crates/hermes-cron/src/lib.rs:1-15` (scope v1); `ticker.rs:9-10` (`FIRE_CLAIM_TTL_SECONDS = 300`) |
| ACP | `authenticate` acknowledges only advertised auth methods; capability table advertises **none** (`authMethods: []`) | Every `authenticate` attempt fails closed with app error **-32001** (`AUTH_FAILED`). `session/*` before `initialize` fails closed with -32600 | `server/mod.rs:32-34`, `:76-81` (`app_error::AUTH_FAILED`), `handle_authenticate`; `acp-error-catalog.md:18-23`; `acp-contract.md:36` |

## 132 — redaction compare (per surface verdict + cite)

| Surface | Verdict | Cite |
|---|---|---|
| Gateway | **CLEAN (static).** 14-file audit: only 4 `log::` calls (approval-request path, platform ids + truncated 20-char `session_key` routing id, not a credential); `ServerCore`'s `Debug` impl prints session count + epoch only — token never formatted. Dynamic log-capture run still deferred | `h8-gateway-log-audit.md:24-44`; `server/mod.rs:281-288` (non-exhaustive Debug, no token field) |
| Cron | **CLEAN for run history; one accepted log finding.** Ledger stores status/timestamps/sanitized bounded error text only (`MAX_PERSISTED_ERROR_CHARS = 2003`-class bound, `[REDACTED - redaction failed]` fallback); `scheduler.py:2479` logs a 100-char prompt prefix at INFO (accepted upstream, masked by `RedactingFormatter`). Rust port must log length/block-count, not content | `h8-cron-log-audit.md:13-49` |
| ACP | **CLEAN for credentials; one accepted log finding.** `server.py:903` logs a 100-char prompt prefix at INFO; credential masking comes from the pipeline (`RedactingFormatter`), not the call site. Auth material never passes through adapter logging; permission payloads carry decision ids only | `h8-acp-log-audit.md:12-53` |
| Fixtures (all surfaces) | **CLEAN.** `redaction-audit.py` (stdlib): 22 files, hard classes (api_key/bearer/jwt/cookie/query_cred/password/private_key) all 0; soft hits are synthetic fixture values only (`/tmp/hbb-fixture` ×2, `/home/dev/project` ×1). Second matrix totals: 0/0/0/0/2-synth/1-synth/0 | `redaction-wave2.md:19-36`, `:97-124` |

## 133 — shutdown / cleanup compare

| Surface | On disconnect / cancel / delete | Cite |
|---|---|---|
| Gateway | TCP close ⇒ `drop_client(&session_ids)`: pending approval **denied fail-closed** (`deny_pending`), then `close_on_disconnect` sessions removed from registry. `session.interrupt` stops the running turn. Live-connection probe still BLOCKED (see 139) | `server/mod.rs:655-689` (`deny_pending`, `drop_client`), `server/tcp.rs:90-93`; compat-wave2 §315 |
| Cron | No connection surface. Stuck-slot release: fire claim older than TTL (300 s) or future-dated beyond skew (60 s) is stale ⇒ slot releases (`fire_claim_is_stale`). History rotation: run-output keep 50, terminal ledger rows 1000, counted missed slots 1000 | `ticker.rs:39-48`, `history.rs:10-16`, `lib.rs:60-63`; `tests.rs:192` (stale-claim release), `:401-434` (caps) |
| ACP | `session/cancel` (notification) ⇒ transport flips its `TurnContext`; handler polls `cancelled()` between yields; nothing streams after the flag; turn answers `stop_reason: "cancelled"`. `close_session` frees the registry entry (unknown id: no-op). Permission no-reply/EOF/error ⇒ `Deny`; deadline expiry ⇒ `Timeout` (closed, bubble ends `failed`) | `server/mod.rs:22-31`, `:388-443`, `:486`; `turn.rs:13-15`; `permission.rs:70-96`, `:98-114`; error catalog `:24-33` |

## 134 — cross-surface failure-mode matrix (mode × surface → behavior/evidence)

| Failure mode | Gateway | Cron | ACP |
|---|---|---|---|
| Unknown method (incl. `ping`/`health` probes) | -32601 + contract exact text `unknown method: {method} — not available on this Hermes backend`, connection stays open | N/A (no RPC surface) | -32601, connection stays open (`acp-contract.md:55-57`) |
| Malformed envelope | -32600 | N/A | -32600 (`handle_line`/`handle_message`/`handle_request` gates) |
| Invalid JSON line | -32700 | N/A | -32700 |
| Oversized frame/line (16 MiB) | Rejected **before buffering**, -32600 (`MAX_LINE`, `mod.rs:46`) | N/A | Rejected **before buffering**, -32600 (`MAX_LINE`, `mod.rs:70`) |
| Params fail schema | 4000 `CONTRACT_VIOLATION` | Parse-time `ValueError` + usage text (croniter missing ⇒ `ValueError`/None + warning) | -32602 |
| Unknown session id | Typed **4001** `session not found` (never hang/silent drop) | N/A (job id 12-hex; unknown id not a wire case) | `session/load` ⇒ `null` result; `session/prompt` ⇒ `stop_reason: "refusal"` result (not errors) |
| Auth failure | -32001 `unauthorized`, connection closed (fail-closed on unset/empty token) | No auth surface | -32001 `AUTH_FAILED`, connection stays open |
| Disconnect mid-turn / mid-request | `drop_client`: pending cards denied, `close_on_disconnect` sessions reaped | Stale fire claim releases slot after TTL 300 s | Permission `NoReply` ⇒ `Deny`; turn `TurnContext` owned by transport; `close_session` frees entry |
| Permission/approval timeout | Approval/clarify deny-by-default on timeout/EOF/disconnect (task 56) | N/A | `Decision::Timeout` (60 s, `PERMISSION_TIMEOUT_SECS`), closed — never an allow; bubble ends `failed` |
| Replay watermark stale / epoch change | `session.events.since` returns `{events, latest_seq, truncated, count, epoch, open_requests}`; `truncated: true` ⇒ re-fetch; epoch change ⇒ reset watermark (stale `last_seen` vs new epoch returns empty page). Bound deviation: **1024 frames, no byte caps** vs contract 512 + 4 MiB/64 MiB (§316 finding 1, still current: `REPLAY_BUFFER_MAX = 1024`) | N/A (durable ledger, not a replay ring; rotation keeps newest) | N/A (no replay ring; `session/update` streams in wire order per turn) |
| Retry/ladder exhaustion | N/A | Generic failures: **no** auto-retry. Bounded ladders only: unreachable-model (5/15/30 min), storage-busy (1/5 min), quota hold (provider window). Ladder rungs never spend repeat budget | N/A |

Cites: gateway `server/mod.rs:44-63` (codes), `:762-803` (replay), compat-wave2 §312/§316;
cron `cron-contract.md` §66 (`cron/unreachable_retry.py`, `quota_hold.py`), `ticker.rs`;
ACP `acp-error-catalog.md:8-33`, `server/mod.rs:259-290` (negotiation), `:363-455` (streaming).

## 135 — fixture-reuse finding (shared vs isolated values)

Read-only inspection of all 17 JSON fixtures (`gateway` 8, `cron` 7, `acp` 2).
Namespaces are **isolated per surface** — no literal recurs across surfaces:

- Gateway: `sess_fixture0001` (×35+), `adm_fixture0001/0002`, `ap_fixture0001/0002`, `req_fixture0001/0002`, `cl_fixture0001`, `turn_fixture0001`, `call_fixture0001`, 32-hex `replay_epoch` (synthetic, uuid4-hex shape per `event_replay.py:26`); `echo ok` commands; `/tmp/hbb-fixture` cwd (synthetic).
- Cron: no `sess_/adm_` ids. Own values: 12-hex job id `a1b2c3d4e5f6` (job-id shape per `cron/jobs.py:1833`), `~/.hermes/cron/jobs.json` store path, `telegram:-1001234567890` (chat-id, not a secret). Zero overlap with gateway/ACP literals.
- ACP: uuid `9f0c1e2a-7b34-4a41-9d55-0f2b6c8e1a77` (fixture-declared), cwd `/home/dev/project` (synthetic), `s1`, `rm -rf /` (upstream test's own invocation value). Zero overlap with gateway/cron literals.

No cross-surface id/token/path reuse; no credential-shaped material in any fixture
(redaction-wave2 §305 matrix confirms: hard classes all 0).
**Leaks → BLOCKED list: none. No entries.**

## 136 — scan-tooling coverage (which scans cover which surfaces)

| Scan | Scope | Surfaces covered | Clean result cite |
|---|---|---|---|
| `cargo run -q -p xtask -- scan-no-mock` (patterns `todo!\(/unimplemented!\(`/`panic!("(not implemented\|unimplemented\|todo)`, `crates/**/*.rs`) | Whole workspace: `hermes-gateway`, `hermes-cron`, `hermes-acp`, all other crates | All three | h14-rollup `:107-120` (EXIT 0 @ `f5c2503`); compat-wave2 §317 (EXIT 0 @ `07c0288`) |
| `cargo run -q -p xtask -- scan-secrets` (tracked-`.env` check + `git grep` PEM/AKIA/ghp_/gho_/xox/sk- + `secret-scan: allow` marker) | Whole repo | All three | h14-rollup `:122-134` (EXIT 0 @ `f5c2503`); compat-wave2 §318 (EXIT 0 @ `07c0288`) |
| `python3 verification/probes/redaction-audit.py` (stdlib regex classes, 22 fixture files) | `verification/fixtures/**` (gateway/cron/acp) + probe self-scan | All three fixture sets | redaction-wave2 `:19-36` (exit 0) |
| `python3 verification/parse_all_fixtures.py` | 20 JSON fixtures parse gate | All three | redaction-wave2 `:38-42` (20 files, EXIT 0) |

Static equivalent re-run recorded in redaction-wave2 §306 (`git grep` no-mock predicates ⇒ no hits).
No new Rust in this lane ⇒ no new scan obligations.

## 137 — BLOCKED (needs latency runs; owner CI/Buffy + deferred command shape)

**Verdict: BLOCKED.** No latency numbers exist on main for any surface: no latency targets
are defined, no live server/client runs have been executed (RULES §0.1), and this lane
adds no runtime code to measure. Owner: **CI/Buffy** (integrator runs the deferred commands
once the H5/H6/H7 runtimes and targets land).

Deferred command shape (not run this session):

```bash
# Gateway: live bearer-auth + replay + interrupt latency against the merged server core
GATEWAY_TOKEN=<fixture-token> cargo test -p hermes-gateway --test server_core
# ACP: prompt-turn / cancel / permission-round-trip latency against the merged server
cargo test -p hermes-acp --test server_core
# Cron: scheduler tick/drift assertions (ticker math + live fire when the runtime lands)
cargo test -p hermes-cron
```

Gating conditions: gateway live-attach probe (compat-wave2 §315), ACP real-client session
(task 80), cron live job fire (cron-contract §69). Until those run, §134 timings are
code-grounded, not measured.

## 138 — contract-vs-runtime table per surface (wire-real on main vs contract-only)

| Surface | Wire-real on main (merged Rust) | Contract-only (no runtime yet) | Cite |
|---|---|---|---|
| Gateway | Bearer auth, 16 MiB frame cap, session create/resume/list/history, prompt submit + seq-stamped stream frames, interrupt, approval/clarify deny-by-default, `drop_client` teardown, `session.events.since` replay (1024-frame ring), typed 4001/4000/-32601 | Upstream byte caps (4 MiB/session, 64 MiB/process); `latest_seq` exact semantics; live-attach behavior; real turn-handler binding (echo seam only) | compat-wave2 §312 (client-visible shapes), §314 table, §315-316; `server/mod.rs:1-35` |
| Cron | Schedule parse, TZ-aware next-fire, grace/lateness, ticker math, claim-TTL/stale rules, history caps (50/1000/1000), retry-ladder predicates — all as pure functions | Live scheduler process end-to-end fire; leap-day (Feb 29) expected values (TBD); dispatch/delivery/claim I/O | compat-wave2 §312/§314; `lib.rs:1-28` (v1 scope + divergences); cron-contract §67/§69 |
| ACP | Initialize negotiation, session registry (new/load/resume/fork/list), prompt streaming via `session/update`, fail-closed permissions, cancel (`TurnContext`), `close_session`, -32601 probes, 16 MiB cap, -32001 auth-fail, error catalog | Real-client session evidence (task 80); `models`/`modes` catalog contents (`fixture_models`/`fixture_modes` placeholders, `TODO(contract)`); SDK-side `protocolVersion`/`authMethods` beyond `[]` | compat-wave2 §311/§314/§315; `server/mod.rs:1-48`; error catalog |

## 139 — untested-path BLOCKED list

| # | Path | Blocker | Owner |
|---|---|---|---|
| 1 | Gateway live-attach (real client vs merged server: auth handshake, replay reconnect, interrupt) | No live probe run (§0.1); needs a running server + client | Hermes H5 / CI |
| 2 | Gateway `close_on_disconnect` teardown against a real connection | Implemented + unit-tested (`drop_client`), no live-connection probe | Hermes H5 / CI |
| 3 | Gateway replay byte-cap eviction (4 MiB/session, 64 MiB/process) | Not implemented (1024-frame cap only); §316 finding 1 unreconciled | Gateway lane |
| 4 | Gateway `latest_seq` exact semantics (next-to-assign vs last-assigned) | §316 finding 2 unpinned; returns `next_seq` (`mod.rs:787`) | Gateway lane |
| 5 | ACP real-client session (task 80) | Needs a live ACP client process against the merged server | Hermes H7 / CI |
| 6 | ACP `models`/`modes` catalog contents | Committed placeholders (`TODO(contract)`); real catalog comes with the model slice | ACP lane |
| 7 | ACP `session/load` known-id payload type (`NewSessionResponse` vs contract `LoadSessionResponse`) | §316 finding 4; needs task-80 client evidence to decide | ACP lane |
| 8 | Cron live job fire end-to-end | No live scheduler process probed | Hermes H6 / CI |
| 9 | Cron leap-day (Feb 29) next-fire values | Upstream pins no expectation; fixtures hold TBD | Hermes H6 (decision: pin our own or wait) |
| 10 | Latency runs on all surfaces | No targets defined; see 137 | CI/Buffy |
| 11 | Dynamic log-leak confirmation (all surfaces) | Needs running servers emitting real logs (H8 audits are static) | Hermes H8 / CI |

## 140 — rollup + gaps

H13 verdict: **evidence complete for static comparison; runtime-gated paths BLOCKED.**
Tasks 131–136 and 138 are grounded above (code + contract + fixture cites on current main).
Tasks 137 and 139 are BLOCKED lists with owners, not gaps papered over.

Prior rollups: `verification/h14-rollup.md` is merged on main (H0–H9 index + H10–H13
BLOCKED-on-runtimes note, `:35-49`). **H19: absent** — no `verification/h19-rollup.md`
and no `h19` remote branch found; nothing from H19 is counted here. When an H19 rollup
merges, reconcile its latency/runtime claims against §137/§139 above.

Gaps carried forward (not introduced here): replay bound 1024 vs contract 512 + byte caps
(§316.1, still current on this HEAD — `REPLAY_BUFFER_MAX = 1024`, `mod.rs:51`);
`latest_seq = next_seq` (§316.2, still current — `mod.rs:787`); fixture id formats
(`sess_%08d` runtime vs `sess_fixtureNNNN` fixtures, cosmetic NOTE §316.3);
ACP load-payload type (§316.4, per compat-wave2, not re-verified this session).
The gateway/ACP lanes own the reconcile decisions; this file does not decide them.

## Provenance (this file)

- HEAD read: `383ed62` (worktree `/Users/test/hbb-h13`, branch `agent/hermes/h13-cross-surface`).
- Full-file reads: gateway-contract.md (§41-45), cron-contract.md (§61-66), acp-contract.md
  (method surface), acp-error-catalog.md, h8-*-log-audit.md, redaction-wave2.md (§301-308),
  compat-wave2.md (§311-320), h14-rollup.md (§141-147).
- Code reads: `crates/hermes-gateway/src/server/{mod.rs (880 lines), tcp.rs (100 lines)}`,
  `crates/hermes-acp/src/server/{mod.rs, permission.rs, turn.rs}`, `crates/hermes-acp/src/lib.rs`,
  `crates/hermes-cron/src/{lib,record,history,ticker,parse}.rs`; grep inventories for
  auth/shutdown/replay/claim/TTL sites; read-only literal extraction over all 17 JSON fixtures.
- No process run, no network, no secrets touched. Touched file: only this one.
