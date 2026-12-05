# hermes-agent prompt/context — evidence and known gaps (LA9, tasks 55–60)

Recorded 2026-12-05 by Lapis, on branch `agent/lapis/la9-prompt-tests`
(stacked on LA8, PR #41). Toolchain: cargo/rustc 1.100.1.
Scope: `crates/hermes-agent/src/prompt.rs` (slots 1–5), `context.rs`
(slots 6–8, budget/truncation), `compression.rs` (the port gate).
Test evidence and oracle evidence are kept in separate sections, as
in the providers EVIDENCE.md (LA4).

## Test evidence (local — unit and fixture tests, not a live service)

Commands run from the worktree root:

```bash
cargo fmt --check
cargo clippy -p hermes-agent --all-targets -- -D warnings
cargo build -p hermes-agent
cargo test -p hermes-agent --lib
cargo test -p hermes-agent
```

Result: fmt clean, clippy clean, build ok. Library tests for the
three owned modules: **prompt 21, context 26, compression 3 — all
passing**. Full `hermes-agent` suite: **642 passed, 0 failed** on the
clean run (LA8 baseline 635; LA9 adds 7). Two earlier full runs each
showed exactly one failure, `compose_probe_clean_proceeds` in
`tests/parity_verify_runner.rs` — the verify lane's docker-compose
probe, pre-existing flake recorded on the LA5 and LA6 runs as well;
it passes in isolation (1 passed) and on the clean full run. This
package does not touch verify-lane code.

### Slot coverage (task 55)

Every one of the eight frozen slots (`research/option-b/contracts.md`)
is exercised with content, and the LA9 test
`every_slot_is_exercised_in_one_full_context` assembles one fixture
with all eight present and asserts the slot record equals
`SLOT_ORDER` with every status `Loaded`:

| Slot | Where tested | What is asserted |
|---|---|---|
| 1 base-identity | prompt + context suites | caller text first, trimmed, empty identity recorded `Empty` |
| 2 SOUL | prompt suite | home-root only (never cwd), capped by `file_char_limit` (LA9) |
| 3 MEMORY | prompt suite | `memories/MEMORY.md`, capped by `memory_char_limit` on a char boundary |
| 4 USER | prompt suite | `memories/USER.md`, capped by its own `user_char_limit`, independent of the memory limit (LA9) |
| 5 project rules | prompt suite | discovery, precedence, nesting (below) |
| 6 tool schemas | context suite | registry-shaped schemas sorted by name, unusable ones dropped and counted; toolset descriptions sorted |
| 7 history | context suite | roles preserved; tool-call/result pairing enforced; orphans and unanswered calls dropped and counted |
| 8 current input | context suite | always the final message; budget/truncation metadata from LA8's report types |

### Oversized files and nested AGENTS (task 56)

- Oversized: MEMORY cut at its cap (LA5), project file cut at
  `file_char_limit` (LA6), SOUL cut at `file_char_limit` and USER cut
  at `user_char_limit` (LA9) — each asserts `truncated`, the original
  char count, and the included char count on the slot record.
- Nested AGENTS: two-level nesting with mixed `AGENTS.md` /
  `.hermes.md` (LA5); same-directory precedence (`AGENTS.md` wins),
  and the `.git` stop rule (LA5); three levels emitting outermost
  first (LA9); discovery with no `.git` boundary keeps walking up
  (LA9).

### Redaction (task 57)

Secret-looking lines are filtered before capping by the workspace's
single pattern source (`hermes_logging::redact_sensitive_text`), and
private-key blocks are dropped whole (LA6). LA9 asserts the filter
holds on every surface a secret could leak through:

- the prompt text itself (LA6 tests, per file type);
- the `Debug` rendering of `SystemPrompt` and of its slot records
  (LA9 `debug_output_never_contains_filtered_secrets`, secrets planted
  in SOUL, MEMORY, USER, and AGENTS files);
- `context_snapshot` output and the `Debug` rendering of
  `AssembledContext` (LA9 `redaction_holds_in_snapshot_and_debug_output`).

Benign lines adjacent to the planted secrets survive on every
surface. Skip warnings log path and reason only, never content (LA6).

## Oracle evidence (task 58)

**No Python-oracle comparison ran. None is claimed.** The LA9
acceptance reads "oracle comparison passes or the diff is
documented"; this section is the documented diff.

Why no comparison could run, checked 2026-12-05 on this machine:

- The repo carries no upstream Python Hermes tree. The only Python
  in the tree is code-generation tooling under `tools/`; `RULES.md`
  §1 names the Python agent a test oracle, but no oracle checkout,
  oracle fixture for prompt output, or prompt-parity harness exists
  in this repo. The `tests/parity_*.rs` files are Rust-side ports;
  none covers prompt assembly. The verify lane's harness
  (`src/verify/`) runs external project recipes, not prompt output.
- This machine has no `~/.hermes`, no `hermes` executable, and no
  Hermes Python package installed. Nothing here can produce the
  upstream prompt for a fixture.

What the Rust side produces for the fixed fixtures — pinned
byte-for-byte by tests, so the comparison can run the day an oracle
is reachable:

- **Fixture A (prompt only)** — `prompt::tests::full_fixture_snapshot`.
  Home with `SOUL.md` "Soul text.", `memories/MEMORY.md` "Memory
  text.", `memories/USER.md` "User text."; project root `AGENTS.md`
  "Root rules." with a `.git` directory; nested `.hermes.md` "Nested
  rules."; base identity "You are the test identity.". The Rust
  system prompt is exactly:
  `You are the test identity.\n\nSoul text.\n\nMemory text.\n\nUser text.\n\nRoot rules.\n\nNested rules.`
  (slot texts joined by one blank line), with six slot records, all
  `Loaded`, none truncated.
- **Fixture B (context snapshot)** — `context::tests::snapshot_fixture_is_exact`.
  Empty home, one `read_file` schema in registry shape, history of a
  user message, one paired tool call and result, current input "What
  changed?". `context_snapshot` renders the slot lines
  (`base-identity loaded 26`, `soul/memory/user missing 0`,
  `tool-schemas loaded 136`, `history loaded 29`,
  `current-input loaded 13`), the sorted tool and toolset lines, the
  dropped counters (all zero), the system text, and the four
  messages in order — the full expected string is in the test.
- **Fixture C (all eight slots)** — `context::tests::every_slot_is_exercised_in_one_full_context`
  (LA9): Fixture A's files plus a `core` toolset, the `read_file`
  schema, and the paired history; the slot record equals
  `SLOT_ORDER` with all eight statuses `Loaded`.

What could not be compared, and stays owed: everything on the
Python side of those fixtures — whether upstream joins slot texts
with the same separator, whether its discovery precedence matches
the scope this lane chose under the delegation in `contracts.md`
("Discovery scope and precedence are Lapis's"), and whether its cap
accounting matches. The frozen slot *order* is not in question: it
comes from `contracts.md` itself. When an upstream tree becomes
reachable (the verify lane's oracle work is the natural home), the
diff is: run upstream `build_system_prompt` on Fixtures A–C and
compare against the pinned strings above.

## Prompt caching research (task 59) — recorded, not implemented

What this repo documents, found 2026-12-05:

- **Profile flag only.** `ProviderProfile.supports_prompt_cache_key`
  (`crates/hermes-providers/src/base.rs`) defaults to `false`; no
  ported profile in this tree sets it `true`, and nothing in the
  prompt/context modules reads it. SPEC.md does not mention prompt
  caching at all.
- **An upstream subsystem exists and is unported.**
  `CONVERSION-LEDGER.md` lists `agent/prompt_cache_boundary`,
  `agent/prompt_cache_clock` (903 lines), `agent/prompt_cache_routes`,
  `agent/prompt_cache_scope`, and the `agent/prompt_cache_lifecycle`
  package (including a 1,138-line `warmer`, plus `economics`, `edge`,
  `in_flight`, `replay`, and `tier` modules) — all priority P2, all
  marked missing. Their upstream tests
  (`tests/agent/prompt_cache_lifecycle/*`) are likewise unported.
- **One on-disk trace.** The upstream `state.db` schema carries a
  `prompt_cache_clock` TEXT column on the sessions table
  (`research/db-schema.txt`) — evidence the lifecycle subsystem
  persists cache timing per session.

Conclusion: prompt caching upstream is a lifecycle/economics
subsystem of its own, not a flag on prompt assembly. Per task 59
nothing was implemented. The port, when scheduled, belongs with the
ledger's P2 rows and the provider transport that would send a cache
key — not bolted onto `build_system_prompt`.

## Known gaps

- **Oracle comparison (task 58) is owed**, per the section above:
  the documented-diff fallback is what this package ships.
- **Registry wiring.** `hermes-agent` does not depend on
  `hermes-tools` or `hermes-toolsets` (shared workspace manifest),
  so slot 6's schemas and toolset descriptions are populated by the
  caller into `ContextInput` until Buffy wires the dependency. No
  schema or description is invented here.
- **No `hermes-config` crate.** Caps, home, and cwd arrive
  caller-supplied in `PromptInput`; the upstream config keys are
  named in `prompt.rs` docs but nothing reads `config.yaml` yet.
  The same absence blocks LA1 tasks 7–9 and LA4 task 29.
- **No live-turn evidence for prompts.** No provider is configured
  in this environment (no `~/.hermes`, no credential), so no
  assembled context has been sent to a live provider from this
  lane. All evidence above is local test evidence.
- **Compression is a gate, not a port** (LA8): the flag defaults
  off and `request_compression` returns `CompressionError::NotPorted`
  when switched on; the upstream summarizer contract's unknowns are
  recorded in `compression.rs`. Truncation is the only size control
  this port ships.
- **Token counting is the repo's documented estimator**
  (`hermes_jev::compaction::estimate_tokens`), not a per-model BPE
  tokenizer; its limits are stated in `context.rs`. A real tokenizer
  replaces `TokenCounter::count_text` when one lands in the
  workspace.
