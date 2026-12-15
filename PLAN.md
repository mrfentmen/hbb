# hbb — architecture and delivery plan

Status: Option B pivot. The parity base is merged to `main` at `09c3003`, the
oracle is retargeted to `a6d60ed`, and CI is green on Ubuntu and repo gates;
the known wire flake recovered on a macOS rerun, with clippy `-D warnings`
enforced.
M0 is closed on base, retarget, contracts, CI, and ledger. The eight
interfaces are frozen and drift-tested (#108 at `5ec601e`), but the real
runtime types still do not exist, so compile parity against them stays
blocked. 3570 active tasks; 21 stale open PRs need rebases onto the merged
tree (#227 is CLEAN).
Date: 2026-12-06.

## 0. Decision

Reimplement Hermes Agent in Rust, including the agent runtime and CLI. Do not
keep the Python agent behind a Rust frontend.

This replaces the earlier client-only plan. The client research remains useful
for the CLI and gateway protocol, but it is no longer the product.

### Base

Use [`1deat0r/hermes-agent-rust`](https://github.com/1deat0r/hermes-agent-rust)
as the parity base. It is MIT, has a per-module conversion ledger, upstream
oracle tests, and a documented fidelity model. It is imported at `09c3003` and
is not a runnable agent yet.

Retargeted the oracle from its pin `5d59366` (Hermes v0.21.3) to the locally
installed Hermes v0.23.6 at `a6d60ed` on 2026-12-05. 126 done rows reopened:
96 line-count drifts and 30 modules absent at the new pin. After regeneration:
66 / 18,093 rows done (0.36% strict; 1.03% of production modules). See
[`research/option-b/retarget.md`](research/option-b/retarget.md) and
[`verification/m0.md`](verification/m0.md).

Full analysis: [`research/option-b/base-decision.md`](research/option-b/base-decision.md).

### Why not fork Reformed or Lumio

Reformed is active and runnable, but it is a different product with its own
binary, home directory, architecture, and feature set. Lumio and Ultra are
stale or license-unclear. They are behavioral references, not the base. Do not
copy their code without a file-level provenance review.

## 1. Fidelity model

1:1 means the same observable contract, not a line-by-line Python translation:

1. CLI surface and exit codes.
2. `~/.hermes` layout, config, and `state.db` schema.
3. Provider, MCP, ACP, gateway, and messaging wire behavior.
4. Tool names, schemas, inputs, outputs, and errors.
5. Path, environment, timezone, and lifecycle semantics.
6. Documented fail-open/fail-closed behavior.

Every ported module has a ledger row and an upstream-derived test or a
documented reason it cannot be oracle-tested. A compiling crate is not parity.

## 2. What Hermes is

Condensed from the installed v0.23.6 tree and the earlier scan:

| Surface | Approximate size | Notes |
|---|---:|---|
| Python source | 3.1M LOC, 13,266 files | 37 top-level trees |
| Tests | 9,070 files | oracle source, not shipped |
| `agent/` | 114k LOC, 283 modules | loop, prompt, context, providers |
| `hermes_cli/` | 212k LOC, 502 modules | 70 top-level commands |
| `tools/` | 106k LOC, 310 modules | 189 tool modules, registry, MCP |
| `gateway/` | 86k LOC, 159 modules | messaging gateway |
| `plugins/` | 86k LOC, 219 modules | platform/provider/memory plugins |
| `tui_gateway/` | 35k LOC, 88 modules | TUI/desktop JSON-RPC |
| `cron/` | 15k LOC, 27 modules | scheduler |
| TypeScript/desktop | ~381k LOC | later, not M1 |

Entry points: `hermes`, `hermes-agent`, `hermes-acp`. Everything else is a
subcommand. The default `hermes` chat is a terminal UI, not a simple `clap`
REPL; 1:1 CLI work includes its prompt/approval behavior.

## 3. Crate architecture

```text
hbb/
├── Cargo.toml
├── rust-toolchain.toml
├── crates/
│   ├── hermes-constants/   paths, platform, values, reasoning
│   ├── hermes-time/        time and timezone
│   ├── hermes-utils/       atomic writes, YAML/JSON, env
│   ├── hermes-logging/     logging, rotation, redaction
│   ├── hermes-state/       SQLite schema, sessions, messages, FTS
│   ├── hermes-config/      HERMES_HOME, profiles, config, .env
│   ├── hermes-providers/   registry, transport, model catalog
│   ├── hermes-agent/       prompt, context, loop, events, approval
│   ├── hermes-toolsets/    schemas and distributions
│   ├── hermes-tools/       tool implementations and guards
│   ├── hermes-batch/       batch/trajectory helpers
│   ├── hermes-cli/         `hbb` binary and command tree
│   ├── hermes-tui/         later frontend
│   ├── hermes-gateway/     later server
│   ├── hermes-platforms/   later messaging adapters
│   ├── hermes-cron/        later scheduler
│   ├── hermes-acp/         later ACP server
│   └── hermes-desktop/     last
├── upstream/               pinned oracle fixtures, read-only
├── tools/                  inventory and parity helpers
└── research/               evidence and contracts
```

Dependency direction is bottom-up. The CLI depends on the runtime; the runtime
does not depend on the CLI. No cycles.

The existing `hb-*` crates are the rejected client scaffold. They are replaced
during the base import; do not extend them.

## 4. M1 critical path

```text
base import + retarget
  -> contracts (config, state, provider, prompt, tool, approval, event, session)
  -> config/profile + state read
  -> provider transport + streaming
  -> prompt assembly
  -> agent loop + event bus
  -> terminal/file tools + approval
  -> CLI one-shot + chat
  -> session create/append/list/resume on a disposable DB
  -> oracle + live verification
```

The critical path is the agent loop. Parallel lanes cannot shorten it by
stubbing: the loop needs the real provider, prompt, and tool interfaces.

## 5. Milestones

| Milestone | Scope | Exit criterion |
|---|---|---|
| M0 | Base import, retarget, contracts, CI | builds; ledger regenerates; contracts merged |
| M1 | No-Python vertical slice | real provider turn + tool + approval + session |
| M2 | Command parity core, config writes, sessions | daily CLI usable without Python |
| M3 | Tool parity, MCP, skills, memory, search | core toolset parity |
| M4 | Gateway server, cron, ACP | existing clients attach; cron fires |
| M5 | Messaging, plugins, batch | one live platform; plugin decision |
| M6 | TUI, desktop, install/update | opt-in TUI and packaged release |
| M7 | Ledger closure | no missing production rows |

Week-one detail: [`research/option-b/week-one.md`](research/option-b/week-one.md).

## 6. Parallel work

The lanes are defined in [`agents/ASSIGNMENTS.md`](agents/ASSIGNMENTS.md), with
non-overlapping paths. The active week-one lanes:

| Lane | Owner | Package |
|---|---|---|
| Base, contracts, CI | Buffy | import, retarget, interfaces, drift tests, merge train |
| Agent loop | Vibe-2 | turn, events, approvals, dispatch (W0–W5 supersede the Codex PRs) |
| Local tools | OpenCode-1 | terminal, read, write, edit, search, todo, guards |
| Registry/toolsets | OpenCode-2 | schemas, registry, MCP, toolsets |
| Oracle/verification | Hermes | upstream tests, fixtures, gateway/cron/ACP verification |
| Batch/platforms | Vibe-1 | later; do not start before contracts |

Lyra, Rowan, Lapis, and Codex are cut; their paths are frozen and their
task files are inactive history. Active path ownership: `agents/ASSIGNMENTS.md`.

Parallelism only works after the interface freeze. Before that, agents write
tests and fixtures, not competing APIs.

## 7. Parity ledger protocol

The base already has a strict ledger. Keep it strict.

1. Pin an upstream commit in `upstream/PINNED`.
2. Regenerate `tools/inventory.json` against that pinned tree.
3. Regenerate `CONVERSION-LEDGER.md` from `tools/port_status.json`.
4. Port one logical module at most per commit.
5. Add upstream-derived tests first: `// PARITY:` reference and evidence tier
   (`unit`, `mock`, `live`).
6. Run `cargo build --workspace` and the relevant tests.
7. Mark `done` only when the observable contract and its tests are complete.
   Partial rows stay zero credit.
8. Update `PLAN.md` and `HANDOFF.md` at every checkpoint.
9. Commit and push; verify the remote.

A stale ledger or a percentage without a pin is a process failure.

### Port-driver divergence log — `hermes_cli.main_query_file` (a6d60ed)

- Upstream mutates an argparse namespace and calls `sys.exit(2)`; this port
  returns `Option<String>` or a typed `QueryFileError` with the same stderr
  message and `QUERY_FILE_EXIT_CODE = 2`. The CLI owner applies the exit.
- File reads use `String::from_utf8_lossy` plus BOM stripping, the Rust
  equivalent of `encoding="utf-8-sig", errors="replace"`.
- No dedicated upstream test file exists at pin; four derived unit tests pin
  the documented transport with no oracle claim.
- Row `hermes_cli.main_query_file` set to `done` in `tools/port_status.json`.
  Inventory and ledger regeneration are deferred — agent execution disabled
  (RULES §0.1).

### Port-driver divergence log — `hermes_cli` P3 helpers (a6d60ed)

- `TURN_LIMIT_UNLIMITED` is pinned to `i64::MAX`, the 64-bit value of
  upstream's platform-dependent `sys.maxsize`.
- `config_turn_limit` has no dedicated upstream test at pin; its two tests
  are derived from the one-function contract, with no oracle claim.
- `toolset_scope` keeps the two restricted keys as a match, not a mutable
  table: upstream's `_TOOLSET_PLATFORM_RESTRICTIONS` has no runtime mutation
  path, so no registry is invented.
- `crates/hermes-cli/**` pure-helper modules are reassigned from INACTIVE to
  Port driver in `ASSIGNMENTS.md`; the binary, command tree and TUI paths
  stay frozen. Docstring-only `__init__.py` rows are not claimed: they have no
  observable contract to port.
- Rows set to `done`: `hermes_cli.url_utils` (4 unit tests),
  `hermes_cli.toolset_scope` (3 unit tests), `hermes_cli.config_turn_limit`
  (2 derived unit tests). Inventory and ledger regeneration are deferred —
  agent execution disabled (RULES §0.1).

### Port-driver divergence log — migration guards (a6d60ed)

- `backend_retired_by_migration` takes the home as `&Path` instead of
  resolving it through the frozen `hermes-constants` lane. Missing manifest is
  `false`; unreadable/corrupt/incomplete manifests fail closed as upstream.
- `relay_plugin_cutover` helpers take config values and the environment as
  injected arguments, not from frozen config/process lanes; constants and
  sorted/deduplicated outputs match upstream.
- Rows set to `done`: `hermes_cli.backend_migration_marker` (3 tests from the
  pinned suite), `hermes_cli.relay_plugin_cutover` (3 derived unit tests).
  Inventory and ledger regeneration are deferred — agent execution disabled
  (RULES §0.1).

### Port-driver divergence log — `hermes_cli` data helpers (a6d60ed)

- `_aux` is exposed as `auxiliary_defaults`; Python `**extra` becomes an
  ordered key/value slice. Insertion order is preserved because serialized
  config snapshots are compared as data.
- `InstallPhase` is an enum with `as_str`/`parse` instead of a `StrEnum`;
  wire ids stay exactly `downloading`, `python_packages`, `loading_tools`.
- `ConfigIssue` is a plain struct and `_issue` appends to a caller-owned
  `Vec<ConfigIssue>`.
- None of the three modules has a dedicated upstream test at pin; their
  seven tests are derived from the module contracts with no oracle claim.
- Rows set to `done`: `hermes_cli.config_defaults_auxiliary` (3 tests),
  `hermes_cli.config_issues` (2 tests), `hermes_cli.plugin_install_phase`
  (2 tests). Inventory and ledger regeneration are deferred — agent execution
  disabled (RULES §0.1).

### Port-driver divergence log — `utils.url_safety` (a6d60ed)

- Config values (`security.allow_private_urls`, legacy
  `browser.allow_private_urls`, `security.fake_ip_ranges`) and the managed
  scope pin are injected as `UrlPolicy` through `policy_from_inputs`; the
  frozen `hermes-config` lane owns reading them. `UrlPolicy::from_process`
  applies the real `HERMES_ALLOW_PRIVATE_URLS` and proxy env when no config
  scope is supplied. No config value is invented or defaulted to a fake.
- There is no httpx in Rust. The transport lane owns the HTTP client and calls
  `resolved_http_connect_ips` at connect time; this crate owns the verdict
  primitives, not a client wrapper. Host/SNI stay on the caller's hostname.
- DNS resolution is behind `DnsResolver`; `StdResolver` uses the OS resolver.
  Tests inject answers, as upstream patches `socket.getaddrinfo`.
- `async_is_safe_url` has no separate API: verdicts are synchronous and pure;
  an async caller moves them off its thread itself.
- Row `utils.url_safety` set to `done` in `tools/port_status.json` with 17
  tier-labelled parity tests. Inventory and ledger regeneration are deferred —
  agent execution disabled (RULES §0.1); CI or Buffy regenerates them.

### Port-driver divergence log — `utils.env`, `utils.text`, `utils.__init__` (a6d60ed)

- `strip_ansi` is a small ECMA-48 scanner over chars, not a Python regex; the
  accepted forms (CSI, OSC with BEL/ST, DCS/SOS/PM/APC, nF, Fp/Fe/Fs, 8-bit
  C1) and clean-text passthrough are pinned by the upstream vectors.
- `strip_unicode_tags_deep` walks `serde_json::Value`; Python's tuple has no
  JSON counterpart and arrives as an array. ZWJ, ZWNJ and valid TR51 emoji
  tag sequences are preserved.
- `sanitize_no_proxy_entries` takes an `Option<&str>` and returns a `String`
  instead of `str | None -> str`; a missing value is the empty string, as
  upstream's `str(None or "")` is. In-place env normalization still writes
  both `NO_PROXY` casings with the same byte-stable fast path.
- The `utils` facade is the `hermes_utils` crate root. It re-exports the
  symbols available after these three rows; `base_url_path` and
  `same_base_url_origin` are added with the `utils.urls` row.
- Rows set to `done` in `tools/port_status.json`: `utils.env` (6 tests),
  `utils.text` (8 tests), `utils.__init__` (3 tests). Inventory and ledger
  regeneration are deferred — agent execution disabled (RULES §0.1); CI or
  Buffy regenerates them.

### Port-driver divergence log — `agent/subagents/__init__` (a6d60ed)

- Upstream is a docstring-only package facade: no imports, no `__all__`, no
  executable code, and no exports. Rust exposes the same contract as a read-only
  `MODULES` catalog and `description()` lookup in `hermes_agent::subagents` so
  it can be tested; that catalog is the one deliberate divergence from the
  "no exports" acceptance. It has no side effects, runs no child-agent code,
  and stubs none of the listed submodules — each is a separate parity row.
- `tools/port_status.json` and ledger regeneration are deferred — agent
  execution disabled (RULES §0.1); CI or Buffy records the row.
### Port-driver divergence log — `hermes_cli` notices/wrap/timeouts (a6d60ed)

- `unknown_subkey_refusal` reuses the existing crate `colors::color`, so
  `NO_COLOR`/`TERM=dumb`/non-TTY behavior is inherited, not reimplemented.
- `wrap_rows` and `prefix_wrapped_rows` take the upstream `wrap` callable as
  a generic closure; the wrapper itself belongs to the CLI panel owner.
- The gateway migrate budgets are `f64` constants, the direct Rust equivalent
  of Python floats; no new timeout logic is invented.
- None of the three modules has a dedicated upstream test at pin; seven
  derived tests pin their documented contracts with no oracle claim.
- Rows `hermes_cli.config_key_notices` (2 tests), `hermes_cli.cli_tui_wrap`
  (3 tests) and `hermes_cli.gateway_migrate_backends_timeouts` (2 tests) stay
  `missing` in this PR: the status overlay and ledger regeneration are
  deferred to a separate delivery (RULES §0.1).

## 8. Retarget procedure

Because the local install is v0.23.6 and the base is pinned to v0.21.3:

1. Fetch `NousResearch/hermes-agent` at `a6d60ed`.
2. Create a read-only worktree or clone; do not edit the installed tree.
3. Run the base inventory against the new tree.
4. Diff the module list and line counts.
5. Demote drifted rows to `partial` with a retarget note.
6. Re-run the upstream oracle tests for the modules kept `done`.
7. Record the new percentage honestly.
8. Only then start M1 ports.

Do not mix the old pin and the new pin in one ledger.

## 9. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Retarget drift | Starting percentage drops | Regenerate first; no hand-edited ledger |
| Base has no CLI binary | M1 starts with plumbing | Add a thin binary early |
| Agent loop missing | No real turn | Freeze provider/prompt/tool contracts first |
| Linux desktop code | macOS build failures | Exclude desktop from the M1 workspace if needed |
| State schema drift | Data loss | Read-only gate, backup, refuse newer schema |
| Python plugins | Not full parity | Gap through M4; opt-in sidecar at M5; native ABI rejected. See [`research/option-b/plugin-compatibility.md`](research/option-b/plugin-compatibility.md) |
| Parallel overlap | Conflicts and fake APIs | One owner per path; contract PR before implementation |
| Scope creep | M1 never ships | CLI slice first; TUI/gateway later |

## 10. Research retained from the client plan

- `research/cli-rewrite-requirements.md` — CLI/gateway protocol observations,
  kept for M2/M4. It is not the runtime contract.
- `research/cli-help.txt`, `cli-subcommands.txt`, `config-keys.txt`,
  `config-shape.txt`, `env-names.txt`, `db-tables.txt`, `doc-index.txt` —
  captured Hermes surfaces.
- `research/frontend/*` — TUI/harness survey, later.
- `research/notes.md` — install and system atlas.

These are reference evidence. The new contract is `SPEC.md` and the parity
ledger.

## 11. Definition of done for the pivot

The pivot is complete when:

- the parity base is imported with MIT notices;
- the oracle is retargeted to `a6d60ed`;
- the eight interfaces are frozen and merged;
- `hbb` builds and runs `--version`, `doctor`, `config path`, and
  `sessions list` without Python;
- one real provider turn with one tool and an approval passes;
- the evidence is in `verification/week-one.md`;
- `TODO.md` and `CHANGELOG.md` reflect what actually merged.
