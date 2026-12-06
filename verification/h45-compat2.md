# H45 compatibility wave two: adapter versions, skew matrix (tasks 451–460)

> **Executed confirmation (2026-12-06):** the replay cap is **512** on the
> current tree (`crates/hermes-gateway/src/server/mod.rs:53`), matching
> contract §45; wave-two finding 1 is closed. Gateway `server_core` is
> 19/19, ACP is 73/73, cron is 57/57. `scan-no-mock`, `scan-secrets`, and
> `parse_all_fixtures.py` (26/26) are clean. The static rows below marked
> DEFERRED or naming 1024 are superseded by this note.

Date: 2026-12-06. Lane: Hermes (verification only). Branch:
`agent/hermes/h45-compat2`, base `origin/main` @ `383ed62`.
Work dir: `/Users/test/hbb-h45`. One new file; no crate code touched.

Standing rule (inherited from compatibility-notes-wave2.md §313–315): every
claim grounded in merged Rust on main, a committed fixture, or a frozen
contract file, with the citation inline. Anything else is `BLOCKED — <why>`,
never invented.

## 451 — adapter versions vs contract table

Contract pins: gateway OpenRPC 1.3.2, 265 methods, 922 schemas @ upstream
`a6d60ed` (gateway-contract.md:22-26); ACP SDK
`agent-client-protocol==0.9.0` (acp-contract.md:8). Workspace crate version
`0.1.0` (root `Cargo.toml:26`; both `hermes-gateway` and `hermes-acp`
`Cargo.toml` say `version.workspace = true`).

| In-tree adapter / client | Version identifier | Contract methods used | Source |
|---|---|---|---|
| `hermes-gateway/src/qqbot/` (constants, crypto, keyboards, utils) | parity pin `b9aa928` (`gateway/platforms/qqbot/`); adapter/onboard transport PENDING | NONE — parity leaf only, not a gateway client; speaks no `session.*`/`prompt.*`/`approval.*` methods | `qqbot/mod.rs:1-10` doc comment; compatibility-notes.md:48-51 |
| `hermes-gateway/src/server/` (Rust server core + TCP) | workspace `0.1.0`; replay bound 512 matches contract §45 | `ping`, `gateway.capabilities`, `client.capabilities`, `session.create/resume/list/history`, `prompt.submit`, `session.interrupt`, `approval.pending/respond`, `clarify.lock`, `session.events.since` (dispatch `server/mod.rs:376-411`, cited wave2 §311) | `server/mod.rs:376-411`; wave2 §311 |
| `hermes-acp/src/server/` (Rust ACP server) | workspace `0.1.0`; `agentInfo {name: "hermes-agent", version: <crate version>}` (wave2 §311) | `initialize`, `authenticate` (fail-closed -32001), `session/new/load/resume/fork/list/prompt/cancel/set_model/set_mode`, `set_config_option` | acp-contract.md:32-48; `server/mod.rs:259-290,363-472` (via wave2 §311) |
| Upstream Python ACP adapter (reference, not in-tree) | pin `a6d60ed`, ACP SDK `0.9.0` | same 13-method surface as frozen in acp-contract.md:32-48 | acp-contract.md:6-10, 32-48 |
| No other platform adapters in-tree | — | — | `hermes-gateway/src/lib.rs:9-18` lists all modules; only `qqbot/` is platform-shaped |

Unknown-method tolerance: both Rust servers answer `-32601` and keep the
connection open — gateway `server/mod.rs:406-409` emits the contract's exact
text (`unknown method: {method} — not available on this Hermes backend`,
gateway-contract.md §59; wave2 §316 MATCH); ACP `server/mod.rs:252`
fallthrough covers `ping`/`health`/`healthcheck` probes too
(acp-contract.md:55-57; `unknown_method_is_32601_including_liveness_probes`
test at `server/mod.rs:660-663`).

## 452 — deprecated fields: NONE-DECLARED

`grep deprecat verification/` hits only compatibility-notes-wave2.md §313
("None exist … migration path written here first") — no `deprecated: true`
in the OpenRPC pin cites, no `#[deprecated]` on any contract type in
`crates/hermes-acp/src/types.rs` or `crates/hermes-gateway/src/server/`,
no deprecated keys in any fixture under `verification/fixtures/{gateway,acp}/`
(the sole `crates/` hit is an unrelated upstream-parity code comment in
`hermes-agent/src/auxiliary_client.rs:1724`, not a contract field).

Verdict: **NONE-DECLARED — that IS the verdict, not a gap.** Standing rule
(inherited from wave2 §313): a deprecation gets its migration path written
in this file first, before the deprecation ships. No migration entries yet.

## 453 — new optional fields ignored by old readers

- ACP (`crates/hermes-acp/src/types.rs:1-8` header contract): every struct
  carries `#[serde(flatten)] extra: Extra` (`Extra = Map<String, Value>`,
  `types.rs:16`) so unknown fields survive a parse/serialize round trip
  instead of being dropped; optional fields use `#[serde(default)]`
  (`AgentCapabilities`, `PromptCapabilities`, `SessionCapabilities`,
  `InitializeResult`, `types.rs:69-120`); unknown tag/kind/status literals
  ride `Unknown(String)` variants. No `deny_unknown_fields` anywhere in
  `crates/` (verified by grep — zero hits). Old readers ignore-and-forward
  new optional fields by construction.
- Gateway (`crates/hermes-gateway/src/server/mod.rs:353-372`): the frame
  loop parses to `serde_json::Value`, takes `method` + `params` (defaulting
  to `{}`), and each handler extracts only its required fields — extra
  param keys are never rejected (contract violation is `4000` only when a
  method's own requirements fail). No `deny_unknown_fields` in the gateway
  crate either.
- Version-skew shock absorber: unknown *methods* (the case no serde rule can
  cover) answer `-32601` on both surfaces (§451 cites) — an old reader never
  dies on a new verb; it gets a typed, connection-open refusal.

## 454 — skew matrix (two grounded columns; rest BLOCKED)

Columns picked because both ends are code-or-fixture grounded in this repo
(wave2 §312, §316). No live version-skew pair has ever been observed —
no fixture server, no adapter process, no second deployed version exists to
run (RULES §0.1); anything beyond these two columns is BLOCKED, not guessed.

| Direction | New-field reader vs old writer | Old reader vs new-field writer | Unknown method |
|---|---|---|---|
| Gateway fixtures ↔ Rust `ServerCore::dispatch` | Fixture `extra` keys (e.g. `open_requests` entries) ignored by `Value`-based handlers; MATCH on `session.events.since` shape (wave2 §316) | `latest_seq` semantics finding (next-seq vs last-assigned, wave2 §316 finding 2) still open; replay bound 512 now matches contract §45 (finding 1 closed). Adapters must not hard-code watermarks | -32601 exact contract text, MATCH (wave2 §316) |
| ACP fixtures ↔ Rust `Server::handle_line` | `#[serde(flatten)] extra` round-trips unknown fields; `#[serde(default)]` fills absent optionals | Fixture `agentInfo.version 0.23.6` (pin) vs crate `0.1.0`: shape is the contract, values differ by build (wave2 §312 ex.1 note); `session/load` known-id shape finding (wave2 §316 finding 4) | -32601 incl. probes, connection kept, MATCH (wave2 §316) |
| Rust server vN vs vN+1 (either surface) | BLOCKED — only one crate version (`0.1.0`) exists; no second build to skew against | BLOCKED — same | BLOCKED — rule (§453) states the shock absorber, but no pair observed |
| Real-client sessions (Zed/Codex/Claude Code/OpenCode/Pi; desktop/TUI) | BLOCKED — acp-contract.md:78-80 + wave2 §315: no live ACP client process run | BLOCKED — gateway live-attach open (wave2 §315) | BLOCKED — probes answered in unit tests only (`mod.rs:660-663`) |

## 455 — compat fixtures replay map (committed files → tests)

| Fixture | Compat relevance | Replayed by |
|---|---|---|
| `fixtures/gateway/handshake.json` | capability exchange incl. epoch identity | `parse_all_fixtures.py`; gateway `server_core.rs` (handshake/capabilities cases) |
| `fixtures/gateway/session.json` | create/resume/list/history rows | `parse_all_fixtures.py`; gateway `server_core.rs` |
| `fixtures/gateway/prompt.json` | submit admission + interrupt | `parse_all_fixtures.py`; gateway `server_core.rs` |
| `fixtures/gateway/stream.json` | `event` frames, seq + turn stamps | `parse_all_fixtures.py`; `fixture_stream_and_error_files_load` (`server_core.rs`) |
| `fixtures/gateway/approval.json` | choices default + redaction | `parse_all_fixtures.py`; gateway `server_core.rs` |
| `fixtures/gateway/clarify.json` | lock + `request.answer` | `parse_all_fixtures.py` |
| `fixtures/gateway/error.json` | -32601/4000/4001/5035 + `reconnect_epoch_mismatch` trap (wave2 §312 ex.4) | `parse_all_fixtures.py`; `fixture_stream_and_error_files_load` + `fixture_error_and_reconnect_shapes` (`server_core.rs`) |
| `fixtures/gateway/unknown_method.json` | -32601 rejection text | `parse_all_fixtures.py`; dispatch fallthrough test (`server/mod.rs:406-409`) |
| `fixtures/acp/ide-client-session.json` | initialize negotiation + prompt streaming incl. image block (wave2 §312 ex.1-2) | `crates/hermes-acp/tests/fixtures.rs`; oracle `test_acp_fixtures.py` (ready, execution deferred — acp-fixture-tests.md:46) |
| `fixtures/acp/permission-denied.json` | fail-closed deny mapping, `id: 42` (wave2 §312 ex.3) | `crates/hermes-acp/tests/fixtures.rs`; permission tests (`permission.rs:70-114` paths) |

Provenance files: `fixtures/{gateway,acp}/PROVENANCE.md` (pins + per-field
derivation). ACP Rust-side replay previously BLOCKED for lack of runtime
(acp-fixture-tests.md:46) is now code-grounded via `tests/fixtures.rs` +
`tests/server_core.rs` against the merged server (`3c38d63`); live-client
halves stay BLOCKED (§454).

## 456 — compatibility snapshot table (2026-12-06, base `383ed62`)

| Surface | Wire-real? | Contract frozen? | Adapter actions required | Change since wave2 (`07c0288`) |
|---|---|---|---|---|
| ACP | YES — server core + `tests/{server_core,fixtures}.rs` | YES — acp-contract.md + error catalog | §451 method column; §453 serde rules; fail-closed permission ids; -32601 probes | None observed — wave2 claims re-cited, not re-derived |
| Gateway | YES — server core + TCP + `tests/server_core.rs` | YES — gateway-contract.md (H4) | Bearer first line; `session.events.since` epoch reset; 4001/4000/-32601 typed errors; replay bound 512; latest_seq finding open (wave2 §316) | Replay cap fixed to 512 |
| Cron | YES — core + history caps | YES — cron-contract.md | None — no external clients; schema unchanged | None |
| Adapters (qqbot) | Parity leaf only — no wire surface | N/A (not a client) | None — transport PENDING, no contract methods spoken | None |
| Deprecations | — | NONE-DECLARED (§452) | None | None |

Open PR #175 ("Compatibility notes wave two", tasks 311–320): **MERGED**
(`gh pr view 175` — state MERGED, +545/-0, file
`verification/compatibility-notes-wave2.md` only). Wave2 is baseline, not a
competitor.

## 457 — no-mock audit: PASS

```bash
cargo run -q -p xtask -- scan-no-mock   # no-mock scan: clean, exit 0
```

This lane changes no Rust; the scan covers the current tree, including the
task-433 ACP change.

## 458 — secret scan: PASS

```bash
cargo run -q -p xtask -- scan-secrets   # secret scan: clean, exit 0
python3 verification/probes/redaction-audit.py  # 28 files, exit 0
```

All fixture values remain synthetic per
`fixtures/{gateway,acp}/PROVENANCE.md`; the three soft path hits are the
pre-existing synthetic `/tmp/hbb-fixture` and `/home/dev` values.

## 459 — publish

Executed commands on this tree:

```sh
cargo test -p hermes-gateway -p hermes-cron  # gateway 19/19, cron 57/57
cargo test -p hermes-acp                     # 73/73
cargo run -q -p xtask -- scan-no-mock        # clean, exit 0
cargo run -q -p xtask -- scan-secrets        # clean, exit 0
python3 verification/parse_all_fixtures.py   # 26/26, exit 0
```

Publish = this file plus the H44 rollup entry; no crate code is changed by
this compatibility lane.

## 460 — limits

- No live version-skew pair observed (§454): single crate version `0.1.0`,
  no fixture server or adapter process ever run (RULES §0.1). Skew claims are
  structural (serde rules + -32601), not behavioral.
- Real-client sessions open: ACP task 80, gateway live-attach, cron
  live-fire — all still BLOCKED per wave2 §315 / §319; inherited, not
  re-litigated.
- Wave2 findings 2–4 (§316) still stand; finding 1 (replay bound 1024 vs
  contract 512) is closed on the current tree at 512.
- PR #175 cited as MERGED via `gh pr view 175`; wave-one notes
  (`compatibility-notes.md`) and wave2 file left untouched.

## Provenance (this file)

- Read at `383ed62`: `verification/{gateway-contract,acp-contract,
  compatibility-notes,compatibility-notes-wave2}.md`,
  `verification/h14-rollup.md:107-127`, `verification/acp-fixture-tests.md`,
  `fixtures/{gateway,acp}/PROVENANCE.md`, `crates/hermes-acp/src/types.rs`,
  `crates/hermes-acp/src/server/mod.rs` (grep), `crates/hermes-gateway/src/
  {lib,server/mod}.rs` (+ grep), `crates/hermes-gateway/src/qqbot/mod.rs`,
  root `Cargo.toml:26`, `gh pr view 175`, `gh pr list`.
- No process started, no fixture executed, nothing invented. Branch
  `agent/hermes/h45-compat2`, PR opened, no merge.
