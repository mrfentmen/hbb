# hermes-providers — evidence and known gaps (LA4, tasks 25–30)

Recorded 2026-12-05 by Lapis, on branch `agent/lapis/la4-provider-catalog`
(stacked on LA3, PR #35). Toolchain: cargo/rustc 1.100.1.

## Local evidence (test server and fixtures — not a live service)

Commands run in `crates/hermes-providers` from the worktree root:

```bash
cargo fmt --check
cargo clippy -p hermes-providers --all-targets -- -D warnings
cargo build -p hermes-providers
cargo test -p hermes-providers
```

Result: fmt clean, clippy clean, build ok, **176 tests passed, 0 failed**
(LA3 baseline 169; LA4 adds 7).

What the new tests prove, over real HTTP on loopback against the local
test server (`tests/common/mod.rs`, task 27; test-only, unreachable from
production code):

- `tests/catalog.rs` (4 tests): the model catalog is read live from the
  provider's `/models` endpoint (`read_model_catalog`,
  `ChatCompletionsProvider::model_catalog`); the recorded request carries
  the provider credential as a Bearer header. When the read fails
  (HTTP 500) or the endpoint is unreachable, the catalog is the profile's
  shipped `fallback_models`, labelled `CatalogSource::Fallback`; a
  profile with no fallback yields an empty catalog, never an invented
  list (tasks 25–26).
- `tests/wire.rs` (3 tests): a chat request crosses the wire byte-for-byte
  as the saved fixture `tests/fixtures/chat_request.json`, and the saved
  response fixture `tests/fixtures/chat_response.json` parses into the
  contract response; the SSE fixture `tests/fixtures/chat_stream.sse`
  streamed over HTTP reconstructs the same message, finish reason, and
  usage; an HTTP 429 with `Retry-After: 7` maps to
  `ProviderError::RateLimit` with the delay attached (tasks 27–28).

Fixtures are redacted by construction: synthetic model ids, a synthetic
host profile, and a test credential string (`test-key-not-real`). No real
key, token, or credentialed URL appears in any fixture.

## Live evidence

**None. Task 29 is blocked, by name:** this machine has no `~/.hermes`
directory and no provider credential in its environment (checked
2026-12-05: no `*_API_KEY` or provider credential variables are set),
and the `hermes-config` crate that would read the locally configured
provider does not exist yet (Lyra L1; the same blocker holding LA1
tasks 7–9). No live provider turn was run, and none is claimed. The
live turn stays owed until a provider is configured in this
environment; when one is, this section records the exact command,
provider, model, and date, kept separate from the local evidence
above.

## Known gaps

- LA1 tasks 7–9 remain open: choosing the locally configured provider
  and resolving values from `config.yaml` wait on `hermes-config`.
- Task 29 (one live provider turn) is blocked as described above.
- Only the chat-completions transport exposes `model_catalog()`.
  Profiles with other wire formats have profile-level `fetch_models`
  parity but no runtime transport yet, so their catalogs are not
  reachable through a live `Provider`.
- `Provider::resolve` does not validate model ids against the catalog
  (documented shortcut in `transport.rs`): the catalog read is
  caller-driven, not fetched per request.
- Fallback model lists ship inside the profiles and can go stale
  between releases; `CatalogSource::Fallback` exists so callers can
  tell a fallback list from a live one.
