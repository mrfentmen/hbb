# hermes-tools evidence (O29 tasks 96-97, O2E tasks 141-143)

Task 96 publishes the registry/toolset/MCP evidence with exact commands;
task 97 records known gaps without promoting partial work. Every path and
test name below was read in this worktree at branch tip `57fd34c`
(`agent/opencode-2/o31-evidence`, clean tree). Every PR number was fetched
live with `gh pr view N --json title,state,body` on 2026-12-05; every PR
cited is MERGED. Test-function counts were taken with
`grep -c '#\[test\]' <file>` on the named files in this worktree: they
count test attributes in the source, not executed results.

## Evidence by task group (O20–O29)

None of these commands were executed by the authoring agent — execution is
disabled in this session. CI (.github/workflows/ci.yml) runs them on the
PR; merged-PR evidence below is historical.

- `cargo test -p hermes-tools`
- `cargo test -p hermes-toolsets`
- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo run -p xtask -- scan-no-mock`
- `cargo run -p xtask -- scan-secrets`
- `cargo run -p xtask -- docs`

`ci.yml` runs, on ubuntu-latest and macos-latest: `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace --no-fail-fast -- --test-threads=1`; then on
ubuntu-latest the gates `cargo run -q -p xtask -- scan-secrets`,
`cargo run -q -p xtask -- scan-no-mock`, and `cargo run -q -p xtask -- docs`.

**O20 — tool contract (tasks 1-10).** `crates/hermes-tools/src/tool.rs`:
`Tool` trait (`name`, `description`, `schema`, `capability`, `approval`,
`execute`), `ToolCall` (`id`, `name`, `arguments`), `ToolResult` (`text`,
`data`, `truncated`), `ToolError` (`InvalidArgs`, `Denied`, `NotFound`,
`Transport`), `Capability` (Read/Write/Network/Destructive with
`default_approval`), `Approval` (Auto/NeedsApproval), and `HandlerAdapter`
bridging the base `ToolHandler` to `Tool`. The module doc records why both
traits exist during migration (task 9). Tests in the same file, 6:
`adapter_covers_trait_surface_text`, `adapter_covers_multimodal_variant`,
`adapter_covers_mcp_entry_verbatim`,
`capability_maps_approval_fail_closed`, `errors_are_typed`,
`adapter_delegates_to_real_handler_verbatim`. PR #97 ("O30: adapter
coverage, render distinction, tool-name aliases", merged). Verify:
`cargo test -p hermes-tools`.

**O21 — registry (tasks 11-20).** `crates/hermes-tools/src/registry.rs`:
`ToolRegistry` keyed by stable tool name (`register`, `deregister`,
`dispatch`, `get_definitions`, check_fn TTL cache, generation counter,
toolset aliases). `crates/hermes-tools/src/enabled.rs`: per-session
`EnabledSet` with deny-by-default `dispatch_enabled`, `validate_name`
with the 64-char provider cap (`MAX_TOOL_NAME_LEN`), deterministic alias
resolution (`register_alias`, no self/shadow/chain), and plain-data
`schema_snapshots`. Tests: `enabled.rs` module tests, 6 (`name_validation`,
`enabled_set_is_stable_and_deny_by_default`, `unknown_and_disabled_are_typed`,
`invalid_args_never_execute`, `snapshots_are_plain_data`,
`aliases_resolve_to_canonical`); `registry.rs` module test, 1
(`register_and_dispatch`); `crates/hermes-tools/tests/parity_registry.rs`, 12
(`register_and_dispatch`, `unknown_tool_returns_error_json`,
`definitions_are_openai_format`, `shared_check_fn_probed_once_per_call`,
`check_fn_controls_availability`, `handler_panic_returns_error_json`,
`cross_toolset_shadow_rejected`, `plugin_override_gate_blocks_unowned_deregister`,
`toolset_query_surfaces`, `aliases_and_generation_surfaces`,
`tool_error_and_tool_result_helpers`, `singleton_registry_roundtrip`). PRs
#97 (aliases) and #92 (parity pins). PR #129 ("O2G/O2M: registry + toolset
lifecycle edges — 3 parity rejections pinned, cap guard added (tasks
162,166,170,226,262-264)", merged) adds the lifecycle-edge evidence,
verified at `47daf93` in this worktree: task 162 is a parity rejection —
upstream registers and looks up verbatim (`target[name] = ToolEntry(...)`,
`tools/registry.py:845`, zero normalization calls in the file) — pinned by
`names_are_case_and_whitespace_sensitive` (`registry.rs` module test),
which also pins that unregistered case/whitespace variants stay unknown,
not aliases; task 166 adds the registry-level pin
`empty_registry_lists_without_error`; task 170 adds the REGISTRY LIFECYCLE
block in the `registry.rs` module doc
(register/replace/shadow/deregister/alias-warn/generation/
panic-containment, anchored to upstream pin `a6d60ed`). Verify: `cargo
test -p hermes-tools`.

**O22 — JSON schema validation (tasks 21-30).**
`crates/hermes-tools/src/validate.rs`: strict pre-execution
`validate_args` over a JSON-Schema subset (stable property order, required
fields, typed checks, nested objects and arrays, enums,
`additionalProperties`, malformed-schema rejection). Dispatch-time
enforcement is wired in `enabled.rs::dispatch_enabled`: invalid args are
`InvalidArgs` and the handler never runs. Tests in `validate.rs`, 6:
`accepts_valid_nested_call`, `rejects_missing_required`,
`rejects_wrong_types_and_enum`, `rejects_additional_where_forbidden`,
`rejects_malformed_schema`, and the byte-stability test
`schema_serialization_is_byte_stable` (PR #92). Task 29 (per-M1-tool schema
snapshots) is on the `agent/opencode-2/o32-m1-schema-snapshots` branch:
`crates/hermes-tools/tests/m1_schema_snapshots.rs`, 6 tests (counted with
`grep -c '#\[test\]'` in this worktree at `f85f6d4`):
`terminal_schema_snapshot`, `read_schema_snapshot`, `write_schema_snapshot`,
`edit_schema_snapshot`, `search_schema_snapshot`, `todo_schema_snapshot`.
Each asserts the tool's `arg_schema()` equals a literal derived field by
field from that `arg_schema()` source at `f85f6d4` ("wire M1 local tool
modules into hermes-tools lib"), the commit that declared the six M1 tool
modules in `crates/hermes-tools/src/lib.rs` and made them compilable. The
tests were not executed locally (execution disabled); CI runs them. PR #46
("O22: strict pre-execution schema validation (tasks 21-30)", merged) and
PR #91 (dispatch arg validation, merged). Verify: `cargo test -p
hermes-tools`.

**O23 — toolsets (tasks 31-40).** `crates/hermes-toolsets/src/`:
`toolsets.rs` (composition and resolution over the live `hermes-tools`
registry singleton), `model_tools.rs` (definition computation, arg
coercion, enabled-set filtering), `data.rs` (static toolset tables and
`DISTRIBUTIONS`), `distributions.rs` (sampling and validation),
`lib.rs` (exports). Tests: `crates/hermes-toolsets/tests/parity_toolsets.rs`,
34 and `crates/hermes-toolsets/tests/parity_model_tools.rs`, 22 (counts by
`grep -c '#\[test\]'`). Named coverage: `cycle_detection`,
`combines_and_deduplicates`, `resolve_special_all_alias`,
`unknown_toolset_resolves_to_empty`, `registry_tools_merge_into_builtin_toolset`,
`oracle_resolve_memo_generation_bump_invalidates`,
`enabled_toolsets_filter_definitions`, `disabled_toolset_subtracts`,
`unknown_toolset_is_explicit_not_silent`,
`memo_invalidates_on_registry_mutation`. PR #93 ("O30: toolset evidence,
M1 doc, no-mock proof, redaction test", merged). PR #129 (merged, verified
at `47daf93`) adds: tasks 226/263, a parity rejection — upstream accepts
empty tool lists (`tools/toolsets.py:526–528`), resolves them to `[]`
silently and prints "no tools" (`tools/toolsets.py:611`) — pinned by
`zero_tool_toolset_resolves_empty_silently` (`toolsets.rs` module test),
including the empty composition through the capped resolver; task 262, a
parity rejection — upstream `_apply_toolset_selection` prints a warning
and `continue`s, no typed error (`tools/toolsets.py:582–612`) — pinned by
`disabled_unknown_toolset_is_silent_no_op` in
`crates/hermes-toolsets/tests/parity_model_tools.rs`; and task 264 as a
documented INTENTIONAL DIVERGENCE — upstream has no composition cap (only
the 256-entry resolve memo, `tools/toolsets.py:430`) — this port adds
`MAX_COMPOSITION_TOOLS = 1000` + `ToolsetCompositionOverflow {limit,
resolved}` (Display + Error) + `resolve_multiple_toolsets_capped()`, the
parity function `resolve_multiple_toolsets` stays uncapped (opt-in via the
`_capped` variant), documented in PORT SEAMS (`toolsets.rs`), pinned by
`composition_cap_rejects_over_1k` (1001 overflows with the exact payload,
exactly 1000 passes). The M1-versus-parity
distribution contrast is documented in `crates/hermes-tools/PERMISSIONS.md`
("M1 toolset vs parity target"). Verify: `cargo test -p hermes-toolsets`.

**O24 — MCP stdio (tasks 41-50).**
`crates/hermes-tools/src/mcp_client.rs`: newline-delimited JSON-RPC over a
spawned stdio server (`McpTransport::Stdio`), process-group shutdown via
killpg, typed `McpError` mapped by numeric RPC code only
(`to_tool_error`, PR #91). `crates/hermes-tools/src/bin/mcp_fixture.rs` is
the test-only stdio (and loopback HTTP) fixture binary;
`crates/hermes-tools/src/bin/mcp_stdio_watchdog.rs` and
`crates/hermes-tools/tests/parity_mcp_stdio_watchdog.rs` cover the base
supervision port. Integration tests in
`crates/hermes-tools/tests/mcp_client.rs`, 4:
`stdio_lists_and_executes_one_tool`,
`stdio_crash_returns_typed_error_and_restart_works`,
`registry_registers_and_dispatches`, `http_lists_and_executes_one_tool`.
Unit tests in `mcp_client.rs`, 4: `rpc_kinds_come_from_codes`,
`error_mapping_covers_every_variant`, `response_splits_result_and_error`,
`connect_timeout_defaults_to_total_timeout`. Verify:
`cargo test -p hermes-tools`.

**O25 — MCP HTTP (tasks 51-60).** `mcp_client.rs` Streamable HTTP
transport: session-id send/store with one stale-session retry, SSE frame
parsing with JSON fallback, redirect handling, non-2xx typed status,
response size cap, and per-call timeout with the connect/read split
(`ServerConfig::connect_timeout_ms`, PR #92). Fixture:
`crates/hermes-tools/examples/mcp_http_fixture.rs` (std-only Rust, no
Python). Tests in `crates/hermes-tools/tests/mcp_http.rs`, 9:
`json_lists_and_executes`, `sse_lists_and_executes`,
`session_id_is_sent_back_on_later_calls`, `stale_session_reconnects`,
`redirect_is_followed`, `non_2xx_is_typed`, `slow_endpoint_times_out`,
`oversize_body_is_rejected`, `malformed_frames_are_typed`. PR #77 ("O25:
Streamable HTTP transport with sessions, SSE, caps (tasks 51-60)", merged).
Verify: `cargo test -p hermes-tools`.

**O26 — skills (tasks 61-70).** `crates/hermes-tools/src/skill.rs`: skill
tool schema plus a read-only `SKILL.md` loader (root containment via
canonicalization, traversal and symlink-escape rejection, 64 KiB frontmatter
size cap, malformed-frontmatter error, deterministic listing, secret-line
redaction). Tests in `crates/hermes-tools/tests/skill.rs`, 13:
`tool_schema_names_skill_loader`, `loads_skill_body_with_frontmatter`,
`loads_skill_without_frontmatter`, `rejects_unknown_skill`,
`rejects_traversal_names`, `rejects_symlink_escape`,
`rejects_malformed_frontmatter`, `rejects_oversize_file`,
`redacts_secret_lines_totally`, `redact_secrets_keeps_plain_prose`,
`lists_skills_sorted_skipping_bare_dirs`, `list_missing_dir_is_not_found`,
`parse_frontmatter_keeps_simple_pairs`. PR #58 ("O26: read-only skill
loader", merged). Verify: `cargo test -p hermes-tools`.

**O27 — later tool surfaces (tasks 71-80).**
`crates/hermes-tools/src/web.rs`: real `web_fetch` over an HTTP client
with enablement gates, env kill switch, and 2 MiB cap;
`web_search`, `browser`, and `delegate` exist as schemas only and stay
hidden (module doc: `web_search` is hidden, task 72 has no backend).
Tests in `crates/hermes-tools/tests/later_tools.rs`, 10:
`fetch_returns_stub_body` (local HTTP double, test-only per `RULES.md`),
`fetch_rejects_non_http_scheme`, `fetch_enforces_two_mib_cap`,
`fetch_gated_off_is_unavailable`, `fetch_env_kill_switch_is_unavailable`,
`fetch_enabled_by_default_without_env`, `browser_always_unavailable`,
`hidden_tools_absent_from_registry`,
`later_schemas_exist_only_as_constructors`,
`permission_matrix_covers_fetch_and_browser`. Verify:
`cargo test -p hermes-tools`.

**O28 — output and permissions (tasks 81-90).**
`crates/hermes-tools/PERMISSIONS.md`: the read/write/network/approval
matrix for every tool, including always-prompt MCP entries and
unavailable `browser`/`delegate`. Rendering lives in
`crates/hermes-tools/src/lib.rs` (`render_output`, `RenderCaps`, output
byte cap). Tests: `crates/hermes-tools/tests/render.rs`, 4
(`passes_plain_text_through`, `strips_control_chars`,
`caps_and_marks_truncation`, `flag_only_marks_when_over_cap_or_set`);
`crates/hermes-tools/tests/permissions.rs`, 5
(`upstream_output_caps_are_pinned`,
`rendered_output_has_no_ansi_or_controls`,
`text_error_and_json_render_distinctly`,
`mcp_and_write_tools_require_approval`,
`rendered_output_redacts_api_key_shaped_secret`); plus
`permission_matrix_covers_fetch_and_browser` in `later_tools.rs`. PR #79
("O28: permission matrix doc and consistency evidence (tasks 85, 88-90)",
merged), PR #93 (redaction test), PR #97 (render three-way distinction).
Verify: `cargo test -p hermes-tools`.

**O29 — evidence (tasks 91-100).** Rust-only MCP fixtures, no Python:
`crates/hermes-tools/src/bin/mcp_fixture.rs` (stdio + loopback HTTP, 0
`#[test]` in the bin itself) and
`crates/hermes-tools/examples/mcp_http_fixture.rs`, both driven by
`tests/mcp_client.rs` and `tests/mcp_http.rs` (tasks 91). CI
(`.github/workflows/ci.yml`) runs the workspace test suite — which includes
`hermes-tools` registry/schema tests (task 92) and the MCP stdio/HTTP
integration tests (task 93) — plus `scan-no-mock` (task 94) and
`scan-secrets` (task 95) as repo gates. Task 96 is this section; task 97
is the next section. Task 98: gap (below). Task 99: the commands
(`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D
warnings`) run in CI on this PR but were not executed locally. Task 100:
gap (below). Historical slice: PR #93 ("O30: toolset evidence, M1 doc,
no-mock proof, redaction test", merged).

## O2E evidence (tasks 141-143)

Verified at branch tip `1bd9829` (`agent/opencode-2/o2e-141-143`, clean
tree), read-only under RULES.md §0.1: no commands executed; test counts
taken with `grep -c '#\[test\]'` on the named files in this worktree.

- **Task 141 — no-Python audit for MCP fixtures: no gap.** Every MCP
  fixture/test file in the crate is pure Rust and spawns only Rust
  binaries: `crates/hermes-tools/src/bin/mcp_fixture.rs` (stdio +
  loopback HTTP), `crates/hermes-tools/src/bin/mcp_stdio_watchdog.rs`,
  `crates/hermes-tools/src/mcp_client.rs` (the stdio transport spawns
  `Command::new(command)` from `ServerConfig` — the tests pass it Rust
  fixture binaries, not scripts), `crates/hermes-tools/examples/mcp_http_fixture.rs`
  (std-only Rust), `crates/hermes-tools/tests/mcp_client.rs` (spawns
  `CARGO_BIN_EXE_mcp_fixture`, line 16/216), and
  `crates/hermes-tools/tests/mcp_http.rs` (spawns the built
  `mcp_http_fixture` example, line 33). A case-insensitive grep for
  `python|\.py\b` over every `*.rs`/`*.toml` in `crates/hermes-tools`
  matches only `tests/parity_env_probe.rs` (a fake `python3`/`pip` shell
  stub the env-probe parity tests write themselves) and doc comments in
  `tests/parity_interrupt.rs` and `tests/parity_debug_helpers.rs` — none
  of them MCP — and no `*.py` file exists anywhere in the crate. The MCP
  fixture files contain no `include_str!`/`include_bytes!`/
  `fs::read`/`File::open`, so no Python-generated fixture files are
  loaded at runtime either.
- **Task 142 — registry/schema tests in the CI target list: coverage
  already exists.** `.github/workflows/ci.yml:27` runs `cargo test
  --workspace --no-fail-fast -- --test-threads=1` (the `Tests` step of
  the `rust` job, on ubuntu-latest and macos-latest, no `--exclude`),
  which compiles and runs every `hermes-tools` test target, including
  the registry/schema tests: `src/registry.rs` module tests, 3
  (`register_and_dispatch`, `names_are_case_and_whitespace_sensitive`,
  `empty_registry_lists_without_error`), `src/validate.rs` module tests,
  20 (the strict pre-execution schema validator), `tests/parity_registry.rs`,
  12, and `tests/m1_schema_snapshots.rs`, 6. This is the same CI
  inclusion the O29 section above records as its task 92; no CI edit
  needed.
- **Task 143 — MCP stdio/HTTP tests in the CI target list: coverage
  already exists.** The same `ci.yml:27` workspace-test step runs
  `tests/mcp_client.rs` (12 `#[test]`: `stdio_lists_and_executes_one_tool`,
  `stdio_crash_returns_typed_error_and_restart_works`,
  `registry_registers_and_dispatches`,
  `stdio_partial_write_framing_reassembles`,
  `stdio_half_frame_at_eof_is_typed`, `stdio_id_mismatch_is_typed`,
  `stdio_unsupported_protocol_version_is_rejected`,
  `stdio_notification_is_skipped_before_reply`,
  `stdio_notification_only_is_typed`, `registry_collision_keeps_existing_tool`,
  `registry_duplicate_advertised_tool_rejected`,
  `http_lists_and_executes_one_tool`) and `tests/mcp_http.rs` (11
  `#[test]`: `json_lists_and_executes`, `sse_lists_and_executes`,
  `session_id_is_sent_back_on_later_calls`, `stale_session_reconnects`,
  `redirect_is_followed`, `non_2xx_is_typed`, `slow_endpoint_times_out`,
  `oversize_body_is_rejected`, `malformed_frames_are_typed`,
  `server_5xx_retries_are_bounded`,
  `dropped_sse_stream_is_typed_and_next_call_reconnects`). Plain `cargo
  test` builds the `mcp_http_fixture` example before the tests run (see
  the `example()` helper comment in `tests/mcp_http.rs`). This is the
  same CI inclusion the O29 section above records as its task 93; no CI
  edit needed.

No gaps found in tasks 141-143: nothing to fix, and no `.github/` or
`.rs` file was touched by this audit.

## O2B — registry gates (tasks 111-113)

Verified statically against the pinned oracle (`tools/registry.py` and
`tools/toolsets.py` @ a6d60ed, read in this worktree); no command executed
(RULES.md §0.1). CI runs the tests on the PR.

- **Task 111 — no typed duplicate rejection exists upstream; the two silent
  arms and the one typed gate are pinned, not invented.** A same-name/
  same-toolset re-registration replaces in place — the MCP reconnect path
  (`tools/registry.py:833-836 @ a6d60ed`; the module header comment at
  :82-84 names it) — pinned by
  `same_name_same_toolset_reregistration_replaces_in_place`
  (`tests/parity_registry.rs`; the cross-toolset shadow arm was already
  pinned by `cross_toolset_shadow_rejected`). The only typed duplicate
  rejection upstream is the plugin-override gate: a plugin module replacing
  a built-in needs operator opt-in even with `override=True`
  (`tools/registry.py:842-846`, PermissionError) — pinned by
  `plugin_override_of_built_in_without_opt_in_is_typed` (the
  deregister-side twin was already pinned by
  `plugin_override_gate_blocks_unowned_deregister`).
- **Task 112 — alias collisions resolve deterministically on both alias
  surfaces, by different upstream rules; both pinned.** The registry
  toolset-alias surface overwrites with a WARN
  (`tools/registry.py:632-645 @ a6d60ed`) — pinned by
  `toolset_alias_collision_overwrites_deterministically` (last write wins;
  same-target re-registration is silent). The session policy layer rejects
  a re-aliased key (`crates/hermes-tools/src/enabled.rs`, lane rule —
  self/shadow/chain were already pinned by `aliases_resolve_to_canonical`);
  `alias_collision_is_rejected_deterministically` adds the alias-vs-alias
  arm: first binding wins, identical error on every repeat, nothing
  overwritten.
- **Task 113 — the empty/over-limit name gate lives in the session policy
  layer only, pinned at every entry point.** `validate_name` +
  `MAX_TOOL_NAME_LEN` = 64 gate `enable`, `register_alias` (both sides) and
  `dispatch_enabled` (before lookup) — pinned by
  `enable_and_register_alias_reject_empty_and_over_limit_names` and
  `dispatch_rejects_over_limit_name_before_lookup` (`src/enabled.rs`),
  boundary 64/65 included. The raw registry stays name-agnostic upstream
  (`tools/registry.py:845 @ a6d60ed` stores `target[name] =
  ToolEntry(...)` unchecked) — pinned by
  `registry_stores_names_verbatim_name_gate_is_policy_layer`
  (`tests/parity_registry.rs`) so the gate is not duplicated. No
  registration-time name check exists upstream (zero name-length matches in
  `tools/registry.py` @ a6d60ed); the nearest upstream 64 is the MCP
  namespace clamp (`tools/mcp/schema.py:171`
  `_MCP_TOOL_NAME_MAX_LENGTH`) — a hash-suffix rename with a WARN, not a
  rejection, so the lane policy rejects where upstream clamps.

No production code changed in tasks 111-113: every behavior was already on
`main` (PRs #92/#97 and #129's lifecycle block); this batch adds the
missing pins only.

## Known gaps (task 97)

Recorded as gaps. Nothing here is implemented as partial or fake work.

- **Task 100 is blocked: the agent loop is not merged.**
  `crates/hermes-agent/Cargo.toml` does not depend on `hermes-tools`, and
  nothing in `crates/hermes-agent/src` references `dispatch_enabled` or
  `EnabledSet` (verified by grep over the tree at `57fd34c`), so no loop
  wiring can list and call every enabled tool yet. The Codex-lane loop PRs
  #102 ("C1.14: reject concurrent turns per session") and #103 ("C1.15: add
  turn registry") were OPEN at audit time (checked with `gh pr view` on
  2026-12-05). This lane added no partial wiring while waiting.
- **Task 98: no changelog entry in this branch.** `CHANGELOG.md` is
  updated by Buffy at merge time per the `agents/README.md` definition of
  done ("Buffy updates `TODO.md` and `CHANGELOG.md` after merge; package
  owners do not edit them"), so the tool-contract entry text rides in the
  PR body instead.
- **Parity-pinned divergences, documented rather than typed rejections:**
  - Cross-toolset duplicate registration is a silent shadow-reject:
    `registry.rs::register` hits the "Reject every cross-toolset shadow"
    branch and returns `Ok(())`, keeping the original entry (upstream
    parity). `cross_toolset_shadow_rejected` in
    `crates/hermes-tools/tests/parity_registry.rs` pins the semantics,
    including the `override_allowed` replacement path.
  - Unknown/empty toolset names resolve to empty per parity:
    `unknown_toolset_is_explicit_not_silent` in
    `crates/hermes-toolsets/tests/parity_model_tools.rs` and
    `unknown_toolset_resolves_to_empty` in
    `crates/hermes-toolsets/tests/parity_toolsets.rs` pin this explicitly.
    Tasks 34 and 35 are satisfied as documented parity divergences, not
    typed rejections.
  - Name normalization rejected per parity (task 162, PR #129): upstream
    registers and looks up verbatim (`tools/registry.py:845`, zero
    normalization calls); `names_are_case_and_whitespace_sensitive` pins
    that case/whitespace variants are distinct tools and unregistered
    variants stay unknown, not aliases.
  - Zero-tool toolset and empty composition resolve silently (tasks
    226/263, PR #129): upstream accepts an empty tool list
    (`tools/toolsets.py:526–528`) and prints "no tools"
    (`tools/toolsets.py:611`); `zero_tool_toolset_resolves_empty_silently`
    pins the silent `[]`, including through the capped resolver.
  - Subtraction with a missing member is a silent no-op (task 262, PR
    #129): upstream `_apply_toolset_selection` warns and `continue`s, no
    typed error (`tools/toolsets.py:582–612`);
    `disabled_unknown_toolset_is_silent_no_op` pins the Rust mirror.
- **Later tools stay hidden until real backends exist.** `browser` and
  `delegate` are unavailable (`browser_always_unavailable`,
  `hidden_tools_absent_from_registry`,
  `later_schemas_exist_only_as_constructors` in
  `crates/hermes-tools/tests/later_tools.rs`), and `web_search` has no
  real backend (`crates/hermes-tools/src/web.rs` module doc records task
  72 as blocked). No fake search or browser backend was added.
- **MCP live-server behavior is untested by design.** Only local Rust
  fixtures exist (`src/bin/mcp_fixture.rs`,
  `examples/mcp_http_fixture.rs`, `tests/mcp_http.rs`). Live
  provider/gateway evidence would need real servers and is recorded as a
  gap here, not faked with a double claiming to be live.
- **O22-29 (schema snapshot tests for every M1 tool) is now on this
  branch** (`agent/opencode-2/o32-m1-schema-snapshots`).
  `crates/hermes-tools/tests/m1_schema_snapshots.rs` pins the six M1 tool
  schemas (`terminal`, `read`, `write`, `edit`, `search`, `todo`) against
  literals derived field by field from each `arg_schema()` source at
  `f85f6d4`, the wiring commit that declared the modules in `lib.rs` and
  cleared the earlier blocker (OpenCode-1 tool modules unmerged). The
  snapshot tests were not executed locally (execution is disabled in this
  session); CI runs them on the PR. The strict validator's own unit tests
  in `validate.rs` are unchanged.
- **Task 99 (re-run workspace fmt and clippy) has no local run in this
  session.** Execution is disabled; the commands run in CI on the PR. No
  local pass is claimed.
