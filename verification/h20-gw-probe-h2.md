# H20 gateway probe hardening — tasks 201–210 (Hermes lane)

Date: 2026-12-06. Lane: Hermes. Branch: `agent/hermes/h20-gw-probes`,
worktree `/Users/test/hbb-h20`, cut from `origin/main` `383ed62` (PR #177
merge). Machine: Darwin arm64 (macOS 27.0.1, RELEASE_ARM64_T6000).
Upstream pin: `a6d60ed` (per `gateway-contract.md` Provenance; fixtures only).

Sources read (static only): `verification/probes/gw_probe_server.py`
(H15 fixture server, merged #177), `verification/probes/probe_15*.py`
(wire-shape reference), `verification/fixtures/gateway/*.json`,
`verification/gateway-contract.md`, `crates/hermes-gateway/src/server/mod.rs`
(auth/reconnect/replay — read-only, no edits).

## §0.1 — Deferred-run convention (all four probes UNRUN)

No probe was executed in this package: committed scripts only (compile-checked
with `py_compile`, never run — no sockets opened, no `probes/out/` written).
Each script's header states UNRUN and points here. Exact run commands,
deferred until a runner with loopback TCP is available:

```
python3 verification/probes/gw2_201_families.py
python3 verification/probes/gw2_202_rejections.py
python3 verification/probes/gw2_203_approval.py
python3 verification/probes/gw2_204_restart.py
```

(run from repo root; each script bootstraps `sys.path` to its own dir so
`import gw_probe_server` resolves. Expected-shape assertions are documented
per task below; a run prints `PROBE gw2-20N PASS` or `FAIL <label>: <detail>`
exit 1.)

## Task 201 — per-family probes (`gw2_201_families.py`)

One real TCP connection: handshake.json `ping` → `gateway.capabilities` →
`client.capabilities` (exact result equality — constants), session.json
`session.create` (shape) + `session.list` (contains new sid),
prompt.json `prompt.submit admitted` receipt (shape), error.json
`session.events.since` result keys (`events,latest_seq,truncated,count,
epoch,open_requests`), unknown_method.json exact response equality.

## Task 202 — unknown/malformed rejections (`gw2_202_rejections.py`)

Shapes from error.json/unknown_method.json: wrong token → `-32001`
fail-closed; unknown method → `-32601` with exact contract text
("unknown method: … — not available on this Hermes backend");
malformed JSON bytes → `-32700`; resume/events.since on unknown sid →
`4001`. error.json pins for `4000/4064/5035` asserted present (fixture
server has no backend path to emit them — recorded, not server-sent).

## Task 203 — approval round-trip + redaction (`gw2_203_approval.py`)

Two legs. (a) Redaction (placeholder-safe, no server): the logged form of
the approval.json server→client frame is scanned against the hard
credential classes of `probes/redaction-audit.py`
(api_key/bearer/jwt/cookie/query_cred/password/private_key) — any hit
FAILs; fixture values are synthetic ("echo ok") so a hit means the log
line leaks secret-shaped material. Deny-last in `choices` pinned
(fail-closed default, contract §44). (b) Live leg: `approval.pending` /
`approval.received` against FixtureServer → `-32601` (FixtureServer wires
no approval.* method — documents the gap; the Rust ServerCore DOES wire
`approval.pending`/`approval.respond`, mod.rs:401-402, so the real
round trip runs against the Rust server, see task 206).

## Task 204 — resume-after-restart (`gw2_204_restart.py`)

Restart = fresh `FixtureServer()` on a new ephemeral port (new per-process
epoch, empty session table — same semantics as process restart, §45).
Asserts: epoch1 != epoch2; stale watermark (last_seen=N, epoch1) →
`events []`, `truncated true`, fresh epoch (never partial-fills,
event_replay.py:24-25); seq-0 replay (last_seen=0, no epoch) →
full ring from seq 1, `truncated false`; `session.resume` for the
pre-restart sid → `4001` (sessions do not survive restart).

## Replay 512-vs-1024 verdict (verified against CURRENT main tip `383ed62`)

DIVERGE, still open: contract §45 pins `_REPLAY_BUFFER_MAX = 512`
(`event_replay.py:29-37`); `crates/hermes-gateway/src/server/mod.rs:51`
has `REPLAY_BUFFER_MAX = 1024` while the module doc (mod.rs:20-22) claims
"same truncation semantics as upstream's 512-frame ring". The shrink-to-512
fix exists only on `origin/agent/hermes/gw-replay-cap` (commit `73c192d`),
NOT in main — `git merge-base --is-ancestor 73c192d origin/main` is false.
PR #186 could not be confirmed from the worktree (no local ref); the
fix branch is unmerged regardless of number. FixtureServer keeps 512
(`gw_probe_server.py:32`), matching the contract.

## Rust static read (mod.rs, `383ed62` — no code touched)

- Auth: `authorize_bearer` (mod.rs:245-259) — fail-closed (`None`/empty
  token ⇒ deny), `Bearer `/`bearer ` prefix, constant-time compare.
  Matches the probe servers' fail-closed `-32001` (tcp.rs:63-67 cite).
- Reconnect: `session.events.since` dispatch (mod.rs:404) + epoch
  (`epoch_hex`, mod.rs:290; per-process, upstream event_replay.py:26).
- Codes: `-32601/4000/4001` wired (mod.rs:60-62, 408); approval/clarify
  methods wired (mod.rs:401-403) — ahead of FixtureServer (task 203 gap).

## Task 205 — coverage table (family × probed-by)

| Contract family | H15 probe | H20 probe | Status |
|---|---|---|---|
| §41 handshake + capabilities | 151 | gw2-201 | COVERED (201 reuses fixture shapes) |
| §42 session create/resume/list/history | 152 | gw2-201 | COVERED |
| §43 prompt + stream | 153 | gw2-201 (receipt; full stream in 153) | COVERED |
| §44 approval/clarify/server-request | — | gw2-203 (redaction + gap pin) | PARTIAL (live round trip needs Rust server) |
| §45 errors + reconnect | 155/156 | gw2-201 + gw2-202 + gw2-204 | COVERED |
| §46 version negotiation | — | — | CONTRACT-ONLY (no version field at pin) |
| §47 golden fixtures | source | source (all four) | SOURCE |
| §48 compatibility test | pytest oracle (CI) | — | DEFERRED to CI |
| §49 unknown-method rejection | 155 | gw2-202 | COVERED |
| §50 contract published | source | source | SOURCE |

## Task 206 — unprobed / BLOCKED list

1. §44 live approval/clarify round trip — BLOCKED on Rust-server probe
   harness (FixtureServer has no approval.* wiring; ServerCore does).
2. §46 version negotiation — BLOCKED by definition (no version field at pin).
3. §48 compat pytest execution — BLOCKED/deferred to CI (not run here).
4. 1024-vs-512 replay-bound conformance run — BLOCKED on
   `origin/agent/hermes/gw-replay-cap` merging (or a 1024-aware probe).
5. Rust-gateway TCP attach probes — BLOCKED follow-up (H15 §note stands).

## Tasks 207/208 — scans DEFERRED with h14 clean cites

Not re-run in this package (no crate code touched; probe scripts are
stdlib-only harnesses under `verification/probes/`, no credential
material — token is the `fixture-token` placeholder). Last clean runs on
identical tree content (`f5c2503`), recorded verbatim in
`verification/h14-rollup.md:211-216`:

```
$ cargo run -q -p xtask -- scan-no-mock
no-mock scan: clean
EXIT_NO_MOCK=0
$ cargo run -q -p xtask -- scan-secrets
secret scan: clean
EXIT_SECRETS=0
```

Re-run commands (deferred): `cargo run -q -p xtask -- scan-no-mock`,
`cargo run -q -p xtask -- scan-secrets`.

## Task 209 — header record

Machine/date/pin at top of file (209 DONE): Darwin arm64 macOS 27.0.1,
2026-12-06, base `383ed62`, upstream pin `a6d60ed`. Touched paths ONLY:
`verification/h20-gw-probe-h2.md` (this file) + `verification/probes/gw2_*.py`
(`gw2_` prefix avoids collision with H15 `probe_*` scripts).

## Task 210 — rollup verdicts

| Task | Verdict | Basis |
|---|---|---|
| 201 per-family probes | SCRIPTED (unrun) | `gw2_201_families.py`, compile-ok, §0.1 |
| 202 rejection probes | SCRIPTED (unrun) | `gw2_202_rejections.py`, compile-ok, §0.1 |
| 203 approval + redaction | SCRIPTED (unrun) | `gw2_203_approval.py`, compile-ok, §0.1 |
| 204 restart probe | SCRIPTED (unrun) | `gw2_204_restart.py`, compile-ok, §0.1 |
| 205 coverage table | DONE | table above |
| 206 BLOCKED list | DONE | 5 items above |
| 207/208 scans | DEFERRED | h14 clean cites above |
| 209 header | DONE | top of file |
| 210 rollup | DONE | this table |

Skipped: executing the probes and scans (no loopback runner in this
session — recorded deferred, not silently dropped). Risk: the 1024-vs-512
bound diverge means a future 512-exact replay test fails against the
current Rust server until the replay-cap branch merges.
