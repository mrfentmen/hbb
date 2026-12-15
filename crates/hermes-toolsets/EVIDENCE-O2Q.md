# O2Q evidence (tasks 265-270)

This file closes the toolset-composition section. It cites the in-tree proof
for each rule and records the limits that remain.

## Composition rules

- **Union (265).** `resolve_multiple_toolsets` unions every member, removes
  duplicates through a set, and returns sorted names. `composition.json`
  pins the overlapping-member case; the fixture drives the real resolver.
- **Empty (263/265).** A known toolset with zero tools is valid and resolves
  to `[]`. Empty is not an error; the fixture pins the silent empty result.
- **Unknown members (172/265).** An unknown toolset contributes nothing and
  is not converted into a blocked record. The fixture pins the known member
  surviving beside the unknown one.
- **Cap (264/265).** `MAX_COMPOSITION_TOOLS` is 1000.
  `resolve_multiple_toolsets_capped` accepts exactly 1000 resolved tools and
  returns typed `ToolsetCompositionOverflow { limit, resolved }` at 1001.
  The parity helper `resolve_multiple_toolsets` stays uncapped.
- **Disabled subtraction (262).** Unknown names in a disable selection are
  skipped after a warning; subtraction never invents a typed missing-member
  error. The non-core delta is subtracted so a bundle disable cannot empty
  the selection.
- **Memo (261-270).** Resolutions are memoized per `(name, include_registry,
  registry_generation, registry_scope)` and invalidated by registry mutation
  or `clear_resolve_toolset_memo`. The memo key omits registry identity
  because this port's registry singleton is never swapped.
- **Plugin seam (267-270).** `_plugin_platform_bundle` currently takes the
  fail-open arm: no implicit `hermes-<plugin-platform>` bundle is returned
  until the gateway platform registry lands.

## Static boundaries

- **266.** `toolset_sources_do_not_import_local_tool_internals` scans every
  `src/**/*.rs` import and rejects `terminal`, `read`, `write`, `edit`,
  `search`, `todo`, or `guard` from `hermes_tools`.
- **267.** `toolset_tests_do_not_use_live_services` rejects socket, HTTP
  client, and loopback tokens in every toolset test file except the guard
  file itself.
- **268.** `toolset_sources_have_no_placeholder_markers` rejects
  `todo!`, `unimplemented!`, and not-implemented panics in all toolset
  source files.
- **269.** `toolset_fixtures_have_no_secret_material` walks every fixture
  under `tests/fixtures`, rejects secret-looking JSON keys recursively, and
  rejects private-key, cloud-key, GitHub, Slack, and API-key value shapes.

## Test pins

| Task | Pin |
|---|---|
| 265 | `tests/composition_snapshot.rs::composition_fixture_snapshots_union_empty_unknown` |
| 265 | `tests/composition_snapshot.rs::composition_fixture_snapshots_cap_boundary` |
| 266 | `tests/static_boundaries.rs::toolset_sources_do_not_import_local_tool_internals` |
| 267 | `tests/static_boundaries.rs::toolset_tests_do_not_use_live_services` |
| 268 | `tests/static_boundaries.rs::toolset_sources_have_no_placeholder_markers` |
| 269 | `tests/static_boundaries.rs::toolset_fixtures_have_no_secret_material` |

## Residual risks

- **Platform bundle gap.** Until the gateway platform registry is wired, a
  plugin platform gets no implicit toolset bundle. This is the documented
  upstream fail-open arm, not a fake success path.
- **Alias order.** Alias display scans sorted keys, while upstream scans
  insertion order. A single-alias mapping is deterministic in both; two
  aliases to one canonical may display a different alias name.
- **Cap divergence.** The 1000-tool cap is a port guard, not upstream
  behavior. Callers must choose the capped helper explicitly.
- **Silent unknown names.** Unknown toolsets and unknown disable names remain
  silent by parity. Callers that need a hard failure must validate names
  before composition.
- **Fixtures are narrow.** The secret scan covers toolset fixtures only; the
  repository-wide `xtask scan-secrets` remains the broader gate.

## Verification commands

```bash
cargo fmt -p hermes-toolsets -- --check
cargo test -p hermes-toolsets
cargo clippy -p hermes-toolsets --all-targets -- -D warnings
```

Buffy runs these locally as integrator; CI re-runs them on the PR.
