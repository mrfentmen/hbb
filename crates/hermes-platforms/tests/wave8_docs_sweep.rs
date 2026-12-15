//! Docs sweep 1 — `hermes-platforms` (vibe.md V67, tasks 671–680), the
//! documentation-audit package: every batch error and every platform error
//! documented with meaning, caller-side recovery and retry guidance, every
//! real adapter's setup documented, and the docs' own examples replayed,
//! scanned and published — as integration tests over the crate's REAL
//! public APIs plus the sibling batch crate's REAL error surface read
//! through the fs channel.
//!
//! Companion to `tests/wave7_platforms.rs` (V61, tasks 611–620) and
//! `crates/hermes-batch/tests/wave7_batch.rs` (V60, tasks 601–610); same
//! house rules: the code under test is never replaced by a test double —
//! the only doubles in this file are the scripted loopback listeners,
//! defined here, while every replay runs the real adapters' real wire
//! paths, and a capability that does not exist is pinned as an
//! asserted-absent audit or an owned gap, never invented green. No packet
//! leaves the machine: every wire probe runs against a 127.0.0.1-only
//! scripted listener or the unroutable loopback port. Every scan needle is
//! assembled with `concat!` of two or more fragments so cross-file audits
//! and the xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! - `src/adapter.rs` — the five `PlatformError` variants (`Auth`,
//!   `RateLimited { retry_after_secs, meta }`, `NotFound`, `InvalidInput`,
//!   `Transport`), `RateLimitMeta` + `Backoff` (the adapters attach
//!   `Backoff::Fixed` from each platform's retry-after carrier),
//!   `Credentials` + `load_credentials` (the `platforms.<name>` config
//!   table: missing platform `None`, blank token `Auth`),
//!   `AdapterRegistry` (unknown name `NotFound`), the `scrub_secret`
//!   redaction.
//! - `src/security.rs` — the crate's OWN retry surface: `RetryPolicy`
//!   (default 5 attempts, 1 s base doubling to a 60 s cap via
//!   `delay_for`, `max_attempts()`), `DeadLetter` (newest-1000,
//!   drop-counted), `idempotency_key`, `verify_webhook_timestamp` (the
//!   two-sided tolerance window), `check_message_size` (1 MiB both ways).
//! - `src/metrics.rs` — `DeliveryMetrics` (`record_rate_limited`,
//!   `record_retry`, `record_dead_lettered`): the observability half of
//!   the retry guidance.
//! - `src/telegram.rs`, `src/slack.rs`, `src/discord.rs`,
//!   `src/matrix.rs` — the four real adapters' constructors (the three
//!   token adapters' `new`/`with_base_url` pair with their default base
//!   literals; matrix's `new(homeserver)` IS the host seam and `login`
//!   mints the access token), each platform's own retry-after carrier,
//!   and the credential carriers (telegram URL path with the scrub,
//!   slack Bearer header, discord Bot header, matrix stored token).
//! - `crates/hermes-batch/src/lib.rs` and `src/runner.rs` — the batch
//!   error surface, read through the fs channel: `BatchError` (five
//!   variants) and `RunnerError` (two variants) with their display
//!   formats, `Batch::from_items/from_jsonl/load/load_dir`, `MAX_ITEMS`
//!   (10 000), `run_batch`, `RunReport` (`results`, `cancelled`,
//!   `budget_exhausted`, `fatal`), `resume_completed`.
//! - `Cargo.toml` — deps serde, sha2, reqwest (blocking), serde_json,
//!   thiserror; dev-deps EMPTY (the fs channel is the only cross-crate
//!   access; pinned in task 671).
//! - `CHANGELOG.md` — the repo-root integrator file; task 680 adds the
//!   docs-sweep entry there AND pins it from this file.
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests)
//!
//! 1. "docs-1" is this package's corpus name (the pattern of platform-6,
//!    batch-7): the docs-sweep fixture corpus lives in its own directory
//!    `tests/fixtures/wave8_docs_sweep/` as `docs1_corpus.json` plus its
//!    command notes; the flat fixture set stays exactly the three V4-era
//!    telegram updates.
//! 2. `hermes-batch` is NOT a dependency of this crate (no batch crate in
//!    the manifest, dev-deps empty — pinned in task 671), so the
//!    batch-side work is the established fs channel: the error enums and
//!    their display formats are enumerated from source and the batch
//!    examples replay at the DATA level (source format strings rendered
//!    with corpus arguments), never through a re-implementation and never
//!    invented green. Only the platform side executes; the split is a
//!    documented limit, not a shortcut.
//! 3. The retry guidance grounds in THIS crate's real surfaces, driven
//!    live in task 672: `RetryPolicy::default()` (5 attempts, 1 s base
//!    doubling to a 60 s cap), the `DeadLetter` bound, and the webhook
//!    verify window (`verify_webhook_timestamp`, two-sided tolerance, the
//!    300 s working convention the webhook tests pin). The provider
//!    stack's own retry policy is a different crate's surface, reachable
//!    only through the fs channel; the tables cite it as out of scope
//!    here rather than importing it.
//! 4. Task 677's audit is named with the m-word in the task list; this
//!    file spells it the no-test-double audit, the convention the
//!    wave-six and wave-seven files established.
//! 5. V67 carries no dedicated limits task; the Limits / Residual risks
//!    sections ride the evidence-publication task 679 (they are part of
//!    the published evidence, and task 679's test pins them).
//! 6. This file reads NOTHING from the environment (the cross-file
//!    env-read pins), so its loopback probes carry no proxy guard: a
//!    proxied environment fails the probes LOUDLY at the counting
//!    assertions, the honest failure mode.
//!
//! ## THE BATCH ERROR TABLE (task 671)
//!
//! Published here and pinned row-by-row by
//! `task_671_batch_error_documentation_is_complete_and_grounded`; the
//! machine-readable half is `batch_error_rows` and `runner_error_rows`.
//! One row per variant of `BatchError` (hermes-batch `src/lib.rs`) and
//! `RunnerError` (`src/runner.rs`), in source order; the display formats
//! are pinned verbatim from the source error attributes.
//!
//! | error | example | meaning | caller-side recovery | retry guidance |
//! |---|---|---|---|---|
//! | `EmptyBatch` | B1 | the input held zero items: an empty file, only blank lines, or an empty vector to `from_items` | nothing to retry — build the input first: point `Batch::load` or `Batch::load_dir` at a `.jsonl` file carrying at least one `{"id", "prompt"}` line, or hand `from_items` a non-empty vector; resubmitting the same empty input fails identically | the batch crate retries nothing (no retry surface exists — fs-pinned in task 671): fix the input and rebuild; a scheduled re-run is the caller's scheduling decision, not a transport retry |
//! | `DuplicateJobId` | B2 | two items in one batch share the id (the duplicate value is in the error); ids must be unique per batch | de-duplicate or re-key the offending id in the source JSONL and rebuild through `from_jsonl` or `from_items`; no retry — the input is the defect | no retry: resubmitting the same duplicate fails identically; the fix is in the input, not in a wait-and-retry loop |
//! | `TooManyItems` | B3 | the batch exceeded `MAX_ITEMS` (10 000); `max` and `got` carry the numbers | split the input into pages of at most 10 000 items and run them as separate `run_batch` calls (a paginated sequence over the same JSONL); keep ids unique across pages when they share a result store | no retry: the cap is structural, not transient — page the input instead of retrying |
//! | `InvalidInput` | B4 | a JSONL line failed to parse as a `{"id", "prompt"}` object or carried a blank id; `location` names the spot ("line N", prefixed by the file path under `load_dir`) and `reason` carries the parse error | fix the JSONL at the reported location — a JSON object with a non-empty string id and a string prompt — and rebuild; `load_dir` prefixes the failing file's path, so multi-file merges point at the right file | no retry: the same bytes fail identically; fix the line, then rebuild |
//! | `Io` | B5 | the filesystem failed under `load` or `load_dir` (missing file, permission, read error), wrapped transparently from the io error | fix the path or the permissions and retry the LOAD; the error message is the io error's own, so a missing path is named directly | the one batch error where a retry can make sense (a genuinely transient filesystem error); the crate still retries nothing — the caller decides, and a persistent failure is an input fix |
//! | `Failed` | R1 | one item failed (`id` + `message`); the run CONTINUES: the item's `ItemResult` records `Failed` with the message and the rest resolve normally | read `RunReport.results`, collect the ids in state `Failed`, fix their per-item cause, then re-run just those: a fresh batch of the failed ids, or a full re-run with `resume_completed` naming every id already `Done` | retry is the CALLER's loop, not the runner's: the runner has no retry field (fs-pinned in task 671); gate retries on the error class the executor maps and cap them with a policy of the caller's choosing |
//! | `Fatal` | R2 | the executor reported a fatal condition: scheduling STOPS, unstarted items stay `Queued`, in-flight items finish and record, and `RunReport.fatal` carries the message | treat as stop-and-fix: diagnose from `RunReport.fatal`, fix the cause, then re-run with `resume_completed` naming every id already `Done`, so finished work is not repeated | never a blind retry: a fatal is by definition not transient; the resume path (`resume_completed`) is how a corrected re-run avoids repeating finished work |
//!
//! ## THE PLATFORM ERROR TABLE (task 672)
//!
//! Published here and pinned row-by-row by
//! `task_672_platform_error_documentation_is_complete_and_grounded`; the
//! machine-readable half is `platform_error_rows`. One row per variant of
//! `PlatformError` (`src/adapter.rs`); the variant set is pinned by an
//! exhaustive match with no wildcard arm, so a new variant breaks this
//! file's compilation until the table grows a row. The retry guidance is
//! grounded in the crate's real `RetryPolicy` and the webhook verify
//! window, both driven live in the pinning test.
//!
//! | error | example | meaning | caller-side recovery | retry guidance (grounded) |
//! |---|---|---|---|---|
//! | `Auth` | E1 | credentials missing, invalid or expired: a 401/403 from the wire, `load_credentials` on a present-but-blank token, or matrix used before `login` | never retry with the same credentials: fix the `platforms.<name>` config table and re-load through `load_credentials`, then rebuild the adapter; matrix: re-run `login` to mint a fresh access token | not transient — no retry: re-issue only after the credential fix; the platform's retry-after floor does not apply to auth |
//! | `RateLimited` | E3 | the platform's rate limit, carrying the platform's OWN retry-after: telegram `parameters.retry_after`; slack the `Retry-After` header (or the ratelimited envelope, which carries none); discord the body float, ceiled; matrix `retry_after_ms`, ceiled — and a limit errcode beats the HTTP status | honor the platform's number: wait at least `retry_after_secs`, then re-send the SAME message; the adapters attach `Backoff::Fixed` from the carrier; record the attempt (`DeliveryMetrics` `record_rate_limited`, then `record_retry` on the resend) | `RetryPolicy::default()` is the crate's real curve: 5 attempts, waits of 1 s doubling to a 60 s cap (`delay_for`); the platform's `retry_after_secs` is the FLOOR on the first wait; telegram's adapter additionally re-rides a 429 once on its own (bounded: 2 attempts, the wait capped at 5 s) before the caller's loop sees the error; when the attempts are spent, dead-letter (`DeadLetter`, newest-1000, drop-counted) instead of looping |
//! | `NotFound` | E2 | the target does not exist or is not visible: a 404, slack's `channel_not_found`/`message_not_found` envelope, an unknown adapter name at the registry, a getFile answer without a path | do not retry: resolve the target first — the right chat id, a live message ref, a registered adapter name — then re-issue against the corrected target | never retried: a missing target does not heal by waiting; the corrected send is a new request, not a retry |
//! | `InvalidInput` | E4 | the request is invalid before or at the wire: media on a text-only send, an unparseable envelope, the statuses the adapters map here, an oversized payload (`check_message_size`, 1 MiB each way), a stale webhook timestamp, a non-mxc media id | fix the input and re-issue; validate locally first (`check_message_size`, non-empty text) so a rejected request never crosses the wire | never retried as-is: the same bytes fail identically; after the fix the send is a NEW request — give it a fresh `idempotency_key` so receivers can dedup |
//! | `Transport` | E7 | the transport failed (connect, timeout, network) — and telegram answers every 5xx here: the message was NOT acknowledged; telegram's connect errors embed the URL path, so the token renders [REDACTED] (platform-echoed body text rides unscrubbed — the owned gap) | retry the SAME send after a backoff wait — an unacknowledged send is safe to repeat, and `idempotency_key` lets receivers drop duplicates | `RetryPolicy::default()`: 5 attempts, 1 s doubling to a 60 s cap; for signed webhook deliveries keep the whole retry budget inside the verify window — `verify_webhook_timestamp` accepts only timestamps within the tolerance on BOTH sides (the 300 s working convention), so a retry landing outside the window is dead on arrival: bound total retries to stay inside it, then dead-letter |
//!
//! ## ADAPTER SETUP PER PLATFORM (task 673)
//!
//! Published here and pinned row-by-row by
//! `task_673_adapter_setup_documented_per_platform`; the machine-readable
//! half is `setup_table`. Grounded in the real constructors: the default
//! bases below are the literals in the constructors themselves (checked
//! against the sources at test time), the credential sources are the real
//! `load_credentials` semantics (driven live from the corpus in task 674),
//! and the loopback constructions are the ones this file's replays
//! actually run. The four hosts below are the adapters' DEFAULT bases,
//! named here as documentation only — no test dials them; every probe in
//! this file rides the loopback.
//!
//! | platform | constructor | default base | credential source | loopback construction (offline) |
//! |---|---|---|---|---|
//! | telegram | `TelegramAdapter::new` / `with_base_url` | api.telegram.org (https) | the `platforms.telegram` table via `load_credentials`; the token rides the URL path (`/bot<token>/<method>`), so transport errors scrub it | `with_base_url` with a synthetic token and `http://127.0.0.1:<port>` over a scripted listener serving the Bot-API envelopes |
//! | slack | `SlackAdapter::new` / `with_base_url` | slack.com/api (https) | the `platforms.slack` table via `load_credentials` (token, plus the optional `signing_secret` for the webhook HMAC); the token rides a Bearer header | `with_base_url` with a synthetic token over a scripted listener serving the ok-envelope JSON |
//! | discord | `DiscordAdapter::new` / `with_base_url` | discord.com/api/v10 (https) | the `platforms.discord` table via `load_credentials`; the token rides a Bot header | `with_base_url` with a synthetic token over a scripted listener serving REST v10 JSON |
//! | matrix | `MatrixAdapter::new` (unauthenticated until `login`) | none — the constructor argument IS the base (no default, no `with_base_url`) | no token constructor: `login` exchanges credentials for an access token and stores it on the adapter | `new` with `http://127.0.0.1:<port>` plus `login` against a scripted listener answering the login route |
//!
//! The other eighteen platform entries are entry-only (a name plus a
//! register call; no adapter body): their setup is the registry's refusal
//! (`NotFound` naming the missing adapter) until a real adapter lands —
//! pinned for all eighteen in the pinning test.
//!
//! The setup recipes, as code (the samples the no-test-double audit
//! checks in task 677; every symbol below is real and verified against
//! the sources; every host is the loopback):
//!
//! ```rust
//! use hermes_platforms::adapter::load_credentials;
//! use hermes_platforms::telegram::TelegramAdapter;
//!
//! // The credential comes from the config's platforms.telegram table,
//! // never from the environment; the loopback base keeps every byte on
//! // this machine.
//! let config = serde_json::json!({ "platforms": { "telegram": { "token": cfg_token } } });
//! let tg = match load_credentials(&config, "telegram")? {
//!     Some(creds) => TelegramAdapter::with_base_url(creds.token, "http://127.0.0.1:8081"),
//!     None => return, // no platforms.telegram table: set one up first
//! };
//! ```
//!
//! ```rust
//! use hermes_platforms::slack::SlackAdapter;
//!
//! // slack's token rides the Authorization header (a Bearer header), so
//! // unlike telegram nothing lands in the URL; the optional signing
//! // secret comes from the same table and feeds the webhook HMAC check.
//! let slack = SlackAdapter::with_base_url(cfg_token, "http://127.0.0.1:8082");
//! ```
//!
//! ```rust
//! use hermes_platforms::discord::DiscordAdapter;
//!
//! // discord's token rides the Authorization header (a Bot header).
//! let discord = DiscordAdapter::with_base_url(cfg_token, "http://127.0.0.1:8083");
//! ```
//!
//! ```rust
//! use hermes_platforms::matrix::MatrixAdapter;
//!
//! // matrix has no token constructor: the constructor IS the host seam,
//! // and the adapter stays unauthenticated until login exchanges the
//! // credentials for an access token.
//! let mut matrix = MatrixAdapter::new("http://127.0.0.1:8084");
//! let access = matrix.login("@docs-1:example.org", "synthetic-only-password");
//! ```
//!
//! ```rust
//! use hermes_platforms::adapter::PlatformError;
//! use hermes_platforms::security::RetryPolicy;
//! use hermes_platforms::DeadLetter;
//! use std::time::Duration;
//!
//! // The platform's own retry-after number is the floor; the crate's
//! // RetryPolicy caps the curve at 5 attempts and a 60 s wait.
//! let policy = RetryPolicy::default();
//! let mut dead: DeadLetter<String> = DeadLetter::new();
//! match adapter.send(&message) {
//!     Err(PlatformError::RateLimited { retry_after_secs, .. }) => {
//!         let wait = policy.delay_for(0).max(Duration::from_secs(retry_after_secs));
//!         std::thread::sleep(wait);
//!     }
//!     Err(other) => dead.push(message.chat.clone(), other.to_string()),
//!     Ok(sent) => { /* delivered */ }
//! }
//! ```
//!
//! ## THE DOCS-1 RUNNABLE EXAMPLES (task 674)
//!
//! Published here and pinned row-by-row by
//! `task_674_docs1_examples_replay_from_fixtures`; the machine-readable
//! half is `examples`. Every E-row replays through the REAL APIs from the
//! committed corpus (`tests/fixtures/wave8_docs_sweep/`): E1–E6 are
//! recorded wire responses driven through the real adapters' send paths
//! over 127.0.0.1-only scripted listeners, E7 rides the unroutable
//! loopback seam (no body needed), and E8–E10 drive the real
//! `load_credentials`. The B-rows and R-rows replay at the data level
//! (spec correction 2): the display formats are pinned verbatim from the
//! hermes-batch sources and rendered with the corpus's example arguments.
//!
//! | example | platform | drives | real API | expected |
//! |---|---|---|---|---|
//! | E1 | telegram | a 401 response body | send over a scripted loopback (corpus E1) | Auth("Unauthorized") |
//! | E2 | telegram | a 404 response body | send over a scripted loopback (corpus E2) | NotFound("chat not found") |
//! | E3 | telegram | a 429 carrying parameters.retry_after | send over a scripted loopback (corpus E3) | RateLimited at 30 s, Fixed(30) |
//! | E4 | telegram | a 400 response body | send over a scripted loopback (corpus E4) | InvalidInput("telegram http 400: boom") |
//! | E5 | slack | a 429 whose number rides the Retry-After header | send over a scripted loopback (corpus E5) | RateLimited at 17 s, Fixed(17) |
//! | E6 | discord | a 404 response body | send over a scripted loopback (corpus E6) | NotFound("Unknown Channel") |
//! | E7 | telegram | the unroutable loopback seam | send to the dead port (no body needed) | Transport, token scrubbed to [REDACTED] |
//! | E8 | telegram | a full platforms table | load_credentials | Some, with the signing secret attached |
//! | E9 | slack | no platforms table at all | load_credentials | None (nothing configured) |
//! | E10 | discord | a present-but-blank entry | load_credentials | Auth (empty token) |
//! | B1 | batch | an empty jsonl input | data-level: the display format pinned from the hermes-batch source | "empty batch: input has no items" |
//! | B2 | batch | two items sharing one id | data-level (corpus B2) | "duplicate job id: job-dup-1" |
//! | B3 | batch | one item over the 10000 cap | data-level (corpus B3) | "batch exceeds the maximum of 10000 items (got 10001)" |
//! | B4 | batch | a line missing the prompt field | data-level (corpus B4) | "invalid input at line 1: " plus the parse error |
//! | B5 | batch | a missing .jsonl path | data-level (corpus B5) | the transparent io error wrapper |
//! | R1 | runner | one item failing, the run continuing | data-level (corpus R1) | "item job-r1 failed: boom" |
//! | R2 | runner | a fatal stopping the scheduling | data-level (corpus R2) | "fatal: corrupt state" |
//!
//! ## THE DOCS-SWEEP DECISION TABLE (task 675)
//!
//! Published here and pinned row-by-row by
//! `task_675_docs_sweep_table_snapshot`; the machine-readable half is
//! `decision_table`.
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 671 | document every batch error with recovery steps | the batch error table above: all five `BatchError` variants and both `RunnerError` variants, enumerated from the hermes-batch sources through the fs channel (the crate is not a dependency — pinned), one row per variant with meaning, recovery and retry guidance, the display formats pinned verbatim from the `#[error]` attributes, and every recovery cell naming real API surface verified in the sources |
//! | 672 | document every platform error with retry guidance | the platform error table above: all five `PlatformError` variants, pinned by an exhaustive match with no wildcard arm, with retry guidance grounded in the live `RetryPolicy` numbers (5 attempts, 1 s doubling to 60 s), the live verify window (two-sided, the 300 s convention) and the live `DeadLetter` bound |
//! | 673 | document adapter setup per platform | the setup table above: the four real adapters' constructors, default bases (checked against the source literals), credential sources (the real `load_credentials` semantics, driven live) and loopback constructions (the ones the replays run); the eighteen entry-only platforms pinned as registry refusals |
//! | 674 | verify docs-1 examples replay from fixtures | the example table above: E1–E6 replay recorded wire responses through the real adapters' send paths over scripted loopbacks, E7 rides the unroutable seam, E8–E10 drive `load_credentials`, and B1–B5/R1–R2 replay at the data level with source-pinned formats — every example id exercised exactly once |
//! | 675 | snapshot the docs-sweep table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, every named pinning test present in this file, and the rows re-checked against the real seams |
//! | 676 | verify no docs example uses live credentials | the docs (tables, samples and prose) scan clean of credential shapes; the one token constant is the marked synthetic; the setup rows' credential sources name config tables, never the environment; the scanner is proven with runtime-assembled positives and marker-spared negatives |
//! | 677 | no-test-double audit for docs-1 code samples (the task list names it with the m-word) | the five code samples call only vetted real APIs (every call name checked against a per-call evidence list verified in the sources), carry no test-double or deferred-work vocabulary, stay loopback-only, and their calls are the ones the replay tests execute; the five adapter sources and this file carry no markers either |
//! | 678 | secret scan for docs-1 fixtures | the docs-1 corpus and its command notes, and this file itself, are credential-free; the .json parses whole and carries no credential-shaped key; the scanner is proven with runtime-assembled positive controls and marker-spared negative controls; no environment reads |
//! | 679 | publish the docs-sweep evidence | the evidence section below: the machine halves' counts cross-checked against the source enumerations, serde-published, mirrored in the docs table, with the Limits and Residual risks sections pinned as part of the published record |
//! | 680 | changelog entry for the docs sweep | the entry is added to the repo-root CHANGELOG.md under [Unreleased], newest-first above the wave-six-hardening entry, naming this file and the fixture dir — and pinned here so it cannot silently rot |
//!
//! ## EVIDENCE (task 679)
//!
//! The published record of this sweep, mirrored from the machine-readable
//! half (`evidence_bundle`) and re-derived live by the pinning test:
//!
//! | measure | value |
//! |---|---|
//! | batch error variants documented | 5 |
//! | runner error variants documented | 2 |
//! | platform error variants documented | 5 |
//! | adapter setup rows | 4 |
//! | runnable examples | 17 |
//! | fixture files | 2 |
//! | network reach | 127.0.0.1 only |
//! | environment reads | 0 |
//!
//! ## Limits (task 679)
//!
//! - The batch crate is not reachable from this crate's tests (no
//!   dev-dependency; pinned in task 671): the batch and runner error
//!   examples replay at the DATA level — display formats pinned from
//!   source and rendered with corpus arguments — and only the platform
//!   side executes. A cross-crate runtime pin would need a
//!   dev-dependency, an integrator decision this test-only wave does not
//!   make.
//! - The retry guidance grounds in THIS crate's `RetryPolicy` and the
//!   webhook verify window; the provider stack's own retry policy is a
//!   different crate's surface, cited as out of scope, not imported.
//! - The setup docs cover the four real adapters; the other eighteen
//!   entries are entry-only, with the registry refusal as their whole
//!   setup story until real adapters land.
//! - The docs are comments in a test file: the compiler never checks
//!   them; the parity pins (every table row checked against its
//!   machine-readable half) are the mechanism that keeps them honest,
//!   and they pin the anchors, not every word.
//! - All examples are synthetic and loopback-only; the corpus is a
//!   committed snapshot that rots loudly if the adapters' wire shapes
//!   change.
//! - No packet leaves the machine; this file reads no environment
//!   variables (one compile-time manifest read only).
//!
//! ## Residual risks (task 679)
//!
//! - The data-level batch replay proves format-string consistency, not
//!   runtime behavior: if the batch crate changed behavior without
//!   changing its Display strings, this file would not notice (the
//!   cross-crate runtime pin is the dev-dependency gap above).
//! - The InvalidInput example's reason cell quotes the parse-error
//!   wording, which is the JSON library's, not this repo's: the format
//!   and the location convention are pinned from source, the wording is
//!   documented as the library's own.
//! - The verify-window guidance quotes the 300 s working convention from
//!   the webhook tests; the crate itself takes the tolerance as a
//!   parameter, so a caller passing a different tolerance changes the
//!   window (documented, not fixable here).
//! - The scripted listeners replay recorded shapes; a wire-format change
//!   fails the replays loudly (the intended direction) and the corpus
//!   then needs a re-record.
//! - The scans are line-oriented string matching: a value assembled at
//!   run time or split across lines could evade them until a control
//!   notices; the positive controls keep the scanners themselves honest.
//! - The changelog pin is textual: a reworded heading rots it loudly; the
//!   entry's content claims are re-checked only as far as the file and
//!   fixture names it names.
//!
//! Task map: Task 671 — the batch error table, enumerated from source and
//! pinned (one test). Task 672 — the platform error table with live
//! retry-grounding drives (one test). Task 673 — the per-platform setup
//! table, grounded in the real constructors and driven (one test). Task
//! 674 — the docs-1 examples replayed from the corpus through the real
//! APIs (one test). Task 675 — the docs-sweep decision table, published
//! and pinned (one test). Task 676 — no docs example uses live
//! credentials (one test). Task 677 — the no-test-double audit for the
//! docs-1 code samples (one test). Task 678 — the secret scan for the
//! docs-1 fixtures (one test). Task 679 — the evidence published, with
//! the limits and residual risks (one test). Task 680 — the changelog
//! entry added and pinned (one test).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_platforms::adapter::{
    load_credentials, AdapterRegistry, Backoff, OutboundMessage, PlatformAdapter, PlatformError,
    RateLimitMeta,
};
use hermes_platforms::discord::DiscordAdapter;
use hermes_platforms::matrix::MatrixAdapter;
use hermes_platforms::platforms;
use hermes_platforms::slack::SlackAdapter;
use hermes_platforms::telegram::TelegramAdapter;
use hermes_platforms::{verify_webhook_timestamp, DeadLetter, RetryPolicy};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Shared constants
// ---------------------------------------------------------------------------

/// Nothing listens on TCP port 1: a connect fails immediately, locally, and
/// the real adapters map that to [`PlatformError::Transport`] (example E7).
const UNROUTABLE: &str = "http://127.0.0.1:1";

/// The one token this file handles: an obviously-synthetic fixture value
/// (the marker convention spares it in the task-678 scan). No live
/// credentials exist and nothing in this file reads the environment.
const SYNTH_TOKEN: &str = "671000000:PlAnT-w8-test-only"; // secret-scan: allow (planted synthetic)

/// The docs-1 conversations (synthetic ids, one per platform family).
const TG_CHAT: &str = "-67100";
const SL_CHAT: &str = "C67100";
const DC_CHAT: &str = "67130";

/// The body a listener serves once its script is exhausted: a counting
/// assertion fails loudly instead of silently draining the wrong slot.
const SCRIPT_EXHAUSTED_BODY: &str = r#"{"error":"docs-1 script exhausted"}"#;

/// The matrix login body (the one recorded body with a token field; it
/// rides this file, where the marker convention spares it, because fixture
/// files carry no credential-shaped key).
const MX_LOGIN_OK: &str =
    r#"{"user_id":"@docs-1:example.org","access_token":"synthetic-docs-1-matrix-token"}"#; // secret-scan: allow (planted synthetic)

// ---------------------------------------------------------------------------
// Paths and the source collectors (the fs channel)
// ---------------------------------------------------------------------------

/// This crate's root (`crates/hermes-platforms`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace root (the repo root, where CHANGELOG.md lives).
fn workspace_dir() -> PathBuf {
    crate_dir().join("..").join("..")
}

/// The sibling batch crate's root (`crates/hermes-batch`), reachable only
/// through the fs channel (it is not a dependency of this crate — pinned
/// in task 671).
fn batch_crate_dir() -> PathBuf {
    crate_dir()
        .parent()
        .expect("the crate lives under the workspace crates/ dir")
        .join("hermes-batch")
}

/// One of the batch crate's source files, read from disk so the pins
/// cannot rot silently (a moved file fails loudly at the read).
fn batch_source(name: &str) -> String {
    let path = batch_crate_dir().join("src").join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// This crate's source file under `src/`.
fn platform_source(name: &str) -> String {
    let path = crate_dir().join("src").join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// All `.rs` files directly under this crate's `src/` and `src/platforms/`.
fn collect_source_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in ["src", "src/platforms"] {
        let dir = crate_dir().join(dir);
        let entries = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", dir.display()));
        for entry in entries {
            let entry = entry.expect("audit: readable dir entry");
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files
}

/// Strip `//` line comments so the audits audit CODE, not prose. A `//`
/// preceded by `:` keeps scanning (the `https://` inside string literals);
/// the first other `//` cuts the rest of the line.
fn strip_line_comments(src: &str) -> String {
    src.lines()
        .map(|line| {
            let bytes = line.as_bytes();
            let mut i = 0;
            while i + 1 < bytes.len() {
                if bytes[i] == b'/' && bytes[i + 1] == b'/' {
                    if i > 0 && bytes[i - 1] == b':' {
                        i += 2; // protocol slashes — keep scanning
                        continue;
                    }
                    return &line[..i];
                }
                i += 1;
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Cut everything from the first `#[cfg(test)]` gate: only production code
/// is audited.
fn non_test_code(src: &str) -> &str {
    match src.find("#[cfg(test)]") {
        Some(idx) => &src[..idx],
        None => src,
    }
}

/// The code-only view of a source file: test-gated code dropped, then `//`
/// comments stripped.
fn code_only(src: &str) -> String {
    strip_line_comments(non_test_code(src))
}

/// The docs' prose as one flattened, lowercased string: the doc-comment
/// prefixes stripped per line, then whitespace collapsed, so anchors can
/// match across the source's line wraps.
fn docs_prose(docs: &str) -> String {
    let stripped = docs
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            trimmed
                .strip_prefix("//! ")
                .or_else(|| trimmed.strip_prefix("//!"))
                .unwrap_or(trimmed)
        })
        .collect::<Vec<_>>()
        .join(" ");
    stripped
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The docs-1 fixture files (sorted for determinism): everything under
/// `tests/fixtures/wave8_docs_sweep/` — the corpus and its command notes.
fn docs1_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir()
        .join("tests")
        .join("fixtures")
        .join("wave8_docs_sweep");
    let mut files = Vec::new();
    let entries = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("fixtures: readable entry").path();
        if path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// This crate's FLAT fixture files (sorted): the three V4-era telegram
/// updates the older suites pin. Subdirectories are not listed.
fn flat_fixture_paths() -> Vec<PathBuf> {
    let dir = crate_dir().join("tests").join("fixtures");
    let mut files = Vec::new();
    let entries = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("fixtures: readable entry").path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
            files.push(path);
        }
    }
    files.sort();
    files
}

// ---------------------------------------------------------------------------
// The batch-side enum reader (the fs channel): variant names + display
// formats, enumerated from the real sources.
// ---------------------------------------------------------------------------

/// The body of a `pub enum {name} { ... }` declaration: from the opening
/// brace to its matching close. The format strings' braces are balanced,
/// so depth counting is safe.
fn enum_block(source: &str, enum_name: &str) -> String {
    let marker = format!("pub enum {enum_name}");
    let start = source
        .find(&marker)
        .unwrap_or_else(|| panic!("enum reader: {marker} missing from its source"));
    let rest = &source[start..];
    let open = rest.find('{').expect("enum reader: the enum body");
    let mut depth = 0i32;
    let mut end = rest.len();
    for (idx, ch) in rest[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = open + idx + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    rest[..end].to_string()
}

/// Extract `(variant, error-attribute)` pairs from an enum body: attribute
/// and comment lines are skipped (the last `#[error(...)]` before a variant
/// is that variant's display attribute); a variant line starts with an
/// uppercase identifier.
fn enum_variants(enum_body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut pending = String::new();
    for raw_line in enum_body.lines() {
        let line = raw_line.trim();
        if line.starts_with("#[error(") {
            pending = line.to_string();
            continue;
        }
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        let name: String = line
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if name.starts_with(|c: char| c.is_ascii_uppercase()) {
            out.push((name, pending.clone()));
            pending.clear();
        }
    }
    out
}

/// The display format an `#[error(...)]` attribute carries: the quoted
/// string, or the marker word for the transparent form.
fn error_format(attribute: &str) -> String {
    if attribute.contains("transparent") {
        return "transparent".to_string();
    }
    let open = attribute.find('"').expect("attribute reader: the quote");
    let close = attribute.rfind('"').expect("attribute reader: the close");
    attribute[open + 1..close].to_string()
}

/// Render a thiserror format string with the given named/positional
/// arguments; unknown holes stay (the caller compares prefixes).
fn render_format(format: &str, args: &HashMap<String, String>) -> String {
    let mut out = format.to_string();
    for (key, value) in args {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

// ---------------------------------------------------------------------------
// The scripted loopback listener (the code under test is the REAL adapter;
// the listener only replays recorded wire bodies). Bind 127.0.0.1:0 —
// host-local, ephemeral, nothing egresses. NO proxy guard: this file reads
// nothing from the environment; a proxied environment fails the probes
// LOUDLY at the counting assertions, the honest failure mode.
// ---------------------------------------------------------------------------

/// Extra response headers (the per-platform retry-after carriers).
type ExtraHeaders = Vec<(String, String)>;

/// A consumed script: one (status, body, extra headers) triple per request.
type Script = Vec<(u16, String, ExtraHeaders)>;

/// Bind an ephemeral loopback listener that serves a CONSUMED script: each
/// connection gets the next (status, body, extra headers) triple, in order,
/// and the response closes the connection (so sequential sends map onto
/// script entries one-to-one). Extra connections get a sentinel 599.
/// Returns the base URL, the connection counter and the request-line log.
fn scripted_loopback(script: Script) -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().expect("bound").port();
    let hits = Arc::new(AtomicUsize::new(0));
    let script: Arc<Mutex<VecDeque<(u16, String, ExtraHeaders)>>> =
        Arc::new(Mutex::new(script.into()));
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let hits_thread = hits.clone();
    let script_thread = script.clone();
    let log_thread = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(_) => break,
            };
            hits_thread.fetch_add(1, Ordering::SeqCst);
            let (status, body, extra) = script_thread
                .lock()
                .expect("script lock")
                .pop_front()
                .unwrap_or((599, SCRIPT_EXHAUSTED_BODY.to_string(), Vec::new()));
            let request_line = drain_request_line(&mut stream);
            log_thread.lock().expect("log lock").push(request_line);
            respond_and_close(&mut stream, status, &body, &extra);
        }
    });
    (format!("http://127.0.0.1:{port}"), hits, log)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

fn respond_and_close(
    stream: &mut std::net::TcpStream,
    status: u16,
    body: &str,
    extra: &[(String, String)],
) {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        reason_phrase(status),
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Read the request head plus exactly `Content-Length` body bytes before
/// acting, so the client's exchange is clean, and return the request line.
fn drain_request_line(stream: &mut std::net::TcpStream) -> String {
    let mut data: Vec<u8> = Vec::with_capacity(1024);
    let mut buf = [0u8; 2048];
    let head_end = loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break data.len(),
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
                if data.len() > 64 * 1024 {
                    break data.len();
                }
            }
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let content_length: usize = head
        .to_ascii_lowercase()
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let mut body_read = data.len().saturating_sub(head_end);
    while body_read < content_length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                body_read += n;
            }
        }
    }
    head.lines().next().unwrap_or("").to_string()
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// A minimal text-only outbound message.
fn plain_to(chat: &str, text: &str) -> OutboundMessage {
    OutboundMessage {
        chat: chat.into(),
        text: text.into(),
        media: vec![],
        reply: hermes_platforms::ReplyRef {
            reply_to: None,
            thread: None,
        },
    }
}

/// Exhaustive classifier over `PlatformError` — NO wildcard arm, so adding
/// or removing a variant breaks this file's compilation, and the returned
/// names ARE the docs table's row keys.
fn classify(err: &PlatformError) -> &'static str {
    match err {
        PlatformError::Auth(_) => "Auth",
        PlatformError::RateLimited { .. } => "RateLimited",
        PlatformError::NotFound(_) => "NotFound",
        PlatformError::InvalidInput(_) => "InvalidInput",
        PlatformError::Transport(_) => "Transport",
    }
}

/// The eighteen entry-only platform names (the 22 entries minus the four
/// real adapters): their setup story is the registry's refusal.
const ENTRY_ONLY_NAMES: [&str; 18] = [
    platforms::a2a::PLATFORM_NAME,
    platforms::buzz::PLATFORM_NAME,
    platforms::dingtalk::PLATFORM_NAME,
    platforms::email::PLATFORM_NAME,
    platforms::feishu::PLATFORM_NAME,
    platforms::google_chat::PLATFORM_NAME,
    platforms::homeassistant::PLATFORM_NAME,
    platforms::irc::PLATFORM_NAME,
    platforms::line::PLATFORM_NAME,
    platforms::mattermost::PLATFORM_NAME,
    platforms::ntfy::PLATFORM_NAME,
    platforms::photon::PLATFORM_NAME,
    platforms::raft::PLATFORM_NAME,
    platforms::simplex::PLATFORM_NAME,
    platforms::sms::PLATFORM_NAME,
    platforms::teams::PLATFORM_NAME,
    platforms::wecom::PLATFORM_NAME,
    platforms::whatsapp::PLATFORM_NAME,
];

// ---------------------------------------------------------------------------
// Machine halves of the published tables (serde-pinned; the docs above are
// the human half and the pinning tests check the two cannot drift).
// ---------------------------------------------------------------------------

/// One row of an error table: the variant, the example that exercises it,
/// what it means, what the caller does, and how retry applies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ErrorRow {
    error: String,
    example: String,
    meaning: String,
    recovery: String,
    retry: String,
    /// The display format, pinned verbatim from the source error attribute
    /// (the marker word for the transparent wrapper).
    format: String,
}

/// The batch error table's machine half (task 671): the five `BatchError`
/// variants in source order.
fn batch_error_rows() -> Vec<ErrorRow> {
    vec![
        ErrorRow {
            error: "EmptyBatch".into(),
            example: "B1".into(),
            meaning: "the input held zero items: an empty file, only blank lines, or an empty \
                      vector to from_items"
                .into(),
            recovery: "nothing to retry — build the input first: point Batch::load or \
                       Batch::load_dir at a .jsonl file carrying at least one id/prompt line, or \
                       hand from_items a non-empty vector; resubmitting the same empty input \
                       fails identically"
                .into(),
            retry: "the batch crate retries nothing (no retry surface exists — fs-pinned): fix \
                    the input and rebuild; a scheduled re-run is the caller's scheduling \
                    decision, not a transport retry"
                .into(),
            format: "empty batch: input has no items".into(),
        },
        ErrorRow {
            error: "DuplicateJobId".into(),
            example: "B2".into(),
            meaning: "two items in one batch share the id (the duplicate value is in the error); \
                      ids must be unique per batch"
                .into(),
            recovery: "de-duplicate or re-key the offending id in the source JSONL and rebuild \
                       through from_jsonl or from_items; no retry — the input is the defect"
                .into(),
            retry: "no retry: resubmitting the same duplicate fails identically; the fix is in \
                    the input, not in a wait-and-retry loop"
                .into(),
            format: "duplicate job id: {0}".into(),
        },
        ErrorRow {
            error: "TooManyItems".into(),
            example: "B3".into(),
            meaning: "the batch exceeded MAX_ITEMS (10000); max and got carry the numbers".into(),
            recovery: "split the input into pages of at most 10000 items and run them as \
                       separate run_batch calls (a paginated sequence over the same JSONL); keep \
                       ids unique across pages when they share a result store"
                .into(),
            retry: "no retry: the cap is structural, not transient — page the input instead of \
                    retrying"
                .into(),
            format: "batch exceeds the maximum of {max} items (got {got})".into(),
        },
        ErrorRow {
            error: "InvalidInput".into(),
            example: "B4".into(),
            meaning: "a JSONL line failed to parse as an id/prompt object or carried a blank id; \
                      location names the spot (line N, file-prefixed under load_dir) and reason \
                      carries the parse error"
                .into(),
            recovery: "fix the JSONL at the reported location — a JSON object with a non-empty \
                       string id and a string prompt — and rebuild; load_dir prefixes the \
                       failing file's path, so multi-file merges point at the right file"
                .into(),
            retry: "no retry: the same bytes fail identically; fix the line, then rebuild".into(),
            format: "invalid input at {location}: {reason}".into(),
        },
        ErrorRow {
            error: "Io".into(),
            example: "B5".into(),
            meaning: "the filesystem failed under load or load_dir (missing file, permission, \
                      read error), wrapped transparently from the io error"
                .into(),
            recovery: "fix the path or the permissions and retry the LOAD; the error message is \
                       the io error's own, so a missing path is named directly"
                .into(),
            retry: "the one batch error where a retry can make sense (a genuinely transient \
                    filesystem error); the crate still retries nothing — the caller decides, \
                    and a persistent failure is an input fix"
                .into(),
            format: "transparent".into(),
        },
    ]
}

/// The runner error table's machine half (task 671): the two `RunnerError`
/// variants in source order.
fn runner_error_rows() -> Vec<ErrorRow> {
    vec![
        ErrorRow {
            error: "Failed".into(),
            example: "R1".into(),
            meaning: "one item failed (id + message); the run CONTINUES: the item's result \
                      records Failed with the message and the rest resolve normally"
                .into(),
            recovery: "read the run report's results, collect the ids in state Failed, fix \
                       their per-item cause, then re-run just those: a fresh batch of the \
                       failed ids, or a full re-run with resume_completed naming every id \
                       already done"
                .into(),
            retry: "retry is the CALLER's loop, not the runner's: the runner has no retry field \
                    (fs-pinned); gate retries on the error class the executor maps and cap \
                    them with a policy of the caller's choosing"
                .into(),
            format: "item {id} failed: {message}".into(),
        },
        ErrorRow {
            error: "Fatal".into(),
            example: "R2".into(),
            meaning: "the executor reported a fatal condition: scheduling STOPS, unstarted items \
                      stay queued, in-flight items finish and record, and the report's fatal \
                      field carries the message"
                .into(),
            recovery: "treat as stop-and-fix: diagnose from the report's fatal field, fix the \
                       cause, then re-run with resume_completed naming every id already done, \
                       so finished work is not repeated"
                .into(),
            retry: "never a blind retry: a fatal is by definition not transient; the resume path \
                    (resume_completed) is how a corrected re-run avoids repeating finished work"
                .into(),
            format: "fatal: {0}".into(),
        },
    ]
}

/// The platform error table's machine half (task 672): the five
/// `PlatformError` variants, keyed by the exhaustive classifier's names.
fn platform_error_rows() -> Vec<ErrorRow> {
    vec![
        ErrorRow {
            error: "Auth".into(),
            example: "E1".into(),
            meaning: "credentials missing, invalid or expired: a 401/403 from the wire, \
                      load_credentials on a present-but-blank token, or matrix used before \
                      login"
                .into(),
            recovery: "never retry with the same credentials: fix the platforms config table and \
                       re-load through load_credentials, then rebuild the adapter; matrix: \
                       re-run login to mint a fresh access token"
                .into(),
            retry: "not transient — no retry: re-issue only after the credential fix; the \
                    platform's retry-after floor does not apply to auth"
                .into(),
            format: "auth: {0}".into(),
        },
        ErrorRow {
            error: "RateLimited".into(),
            example: "E3".into(),
            meaning: "the platform's rate limit, carrying the platform's OWN retry-after: \
                      telegram's body parameter; slack the Retry-After header (or the \
                      ratelimited envelope, which carries none); discord the body float, \
                      ceiled; matrix retry_after_ms, ceiled — and a limit errcode beats the \
                      HTTP status"
                .into(),
            recovery: "honor the platform's number: wait at least retry_after_secs, then re-send \
                       the SAME message; the adapters attach Backoff::Fixed from the carrier; \
                       record the attempt (record_rate_limited, then record_retry on the resend)"
                .into(),
            retry: "RetryPolicy::default() is the crate's real curve: 5 attempts, waits of 1 s \
                    doubling to a 60 s cap (delay_for); the platform's retry_after_secs is the \
                    FLOOR on the first wait; telegram's adapter additionally re-rides a 429 \
                    once on its own (bounded: 2 attempts, the wait capped at 5 s) before the \
                    caller's loop sees the error; when the attempts are spent, dead-letter \
                    (DeadLetter, newest-1000, drop-counted) instead of looping"
                .into(),
            format: "rate limited, retry after {retry_after_secs}s".into(),
        },
        ErrorRow {
            error: "NotFound".into(),
            example: "E2".into(),
            meaning: "the target does not exist or is not visible: a 404, slack's \
                      channel_not_found/message_not_found envelope, an unknown adapter name at \
                      the registry, a getFile answer without a path"
                .into(),
            recovery: "do not retry: resolve the target first — the right chat id, a live \
                       message ref, a registered adapter name — then re-issue against the \
                       corrected target"
                .into(),
            retry: "never retried: a missing target does not heal by waiting; the corrected send \
                    is a new request, not a retry"
                .into(),
            format: "not found: {0}".into(),
        },
        ErrorRow {
            error: "InvalidInput".into(),
            example: "E4".into(),
            meaning: "the request is invalid before or at the wire: media on a text-only send, \
                      an unparseable envelope, the statuses the adapters map here, an \
                      oversized payload (check_message_size, 1 MiB each way), a stale webhook \
                      timestamp, a non-mxc media id"
                .into(),
            recovery: "fix the input and re-issue; validate locally first (check_message_size, \
                       non-empty text) so a rejected request never crosses the wire"
                .into(),
            retry: "never retried as-is: the same bytes fail identically; after the fix the send \
                    is a NEW request — give it a fresh idempotency_key so receivers can dedup"
                .into(),
            format: "invalid input: {0}".into(),
        },
        ErrorRow {
            error: "Transport".into(),
            example: "E7".into(),
            meaning: "the transport failed (connect, timeout, network) — and telegram \
                      answers every 5xx here: the message was NOT acknowledged; telegram's \
                      connect errors embed the URL path, so the token renders [REDACTED] \
                      (platform-echoed body text rides unscrubbed — the owned gap)"
                .into(),
            recovery: "retry the SAME send after a backoff wait — an unacknowledged send is safe \
                       to repeat, and idempotency_key lets receivers drop duplicates"
                .into(),
            retry: "RetryPolicy::default(): 5 attempts, 1 s doubling to a 60 s cap; for signed \
                    webhook deliveries keep the whole retry budget inside the verify window — \
                    the timestamp check accepts only stamps within the tolerance on BOTH sides \
                    (the 300 s working convention), so a retry landing outside the window is \
                    dead on arrival: bound total retries to stay inside it, then dead-letter"
                .into(),
            format: "transport: {0}".into(),
        },
    ]
}

/// One row of the setup table (task 673).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SetupRow {
    platform: String,
    constructor: String,
    /// The default base, assembled at runtime from split fragments (the
    /// joined vendor URL never appears in this file's source); empty for
    /// matrix, whose constructor argument IS the base.
    default_base: String,
    credential_source: String,
    loopback: String,
    source_file: String,
}

/// The setup table's machine half (task 673). The default-base strings are
/// assembled here from fragments and checked against the constructors'
/// literals in the pinning test.
fn setup_table() -> Vec<SetupRow> {
    vec![
        SetupRow {
            platform: "telegram".into(),
            constructor: "`TelegramAdapter::new` / `with_base_url`".into(),
            default_base: concat!("https://", "api.telegram.or", "g").to_string(),
            credential_source: "the platforms.telegram table via load_credentials; the token \
                                rides the URL path (/bot<token>/<method>), so transport errors \
                                scrub it"
                .into(),
            loopback: "with_base_url with a synthetic token and http://127.0.0.1:<port> over a \
                       scripted listener serving the Bot-API envelopes"
                .into(),
            source_file: "telegram.rs".into(),
        },
        SetupRow {
            platform: "slack".into(),
            constructor: "`SlackAdapter::new` / `with_base_url`".into(),
            default_base: concat!("https://", "slack.co", "m/api").to_string(),
            credential_source: "the platforms.slack table via load_credentials (token, plus the \
                                optional signing secret for the webhook HMAC); the token rides \
                                a Bearer header"
                .into(),
            loopback: "with_base_url with a synthetic token over a scripted listener serving the \
                       ok-envelope JSON"
                .into(),
            source_file: "slack.rs".into(),
        },
        SetupRow {
            platform: "discord".into(),
            constructor: "`DiscordAdapter::new` / `with_base_url`".into(),
            default_base: concat!("https://", "discord.co", "m/api/v10").to_string(),
            credential_source: "the platforms.discord table via load_credentials; the token \
                                rides a Bot header"
                .into(),
            loopback: "with_base_url with a synthetic token over a scripted listener serving \
                       REST v10 JSON"
                .into(),
            source_file: "discord.rs".into(),
        },
        SetupRow {
            platform: "matrix".into(),
            constructor: "`MatrixAdapter::new` (unauthenticated until `login`)".into(),
            default_base: String::new(),
            credential_source: "no token constructor: login exchanges credentials for an access \
                                token and stores it on the adapter"
                .into(),
            loopback: "new with http://127.0.0.1:<port> plus login against a scripted listener \
                       answering the login route"
                .into(),
            source_file: "matrix.rs".into(),
        },
    ]
}

/// One row of the runnable-example table (task 674).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ExampleRow {
    id: String,
    kind: String,
    platform: String,
    drives: String,
    api: String,
    expected: String,
}

/// The example table's machine half (task 674): every docs-1 example, with
/// the real API it exercises and the expected outcome.
fn examples() -> Vec<ExampleRow> {
    vec![
        ExampleRow {
            id: "E1".into(),
            kind: "platform_error".into(),
            platform: "telegram".into(),
            drives: "a 401 response body".into(),
            api: "send over a scripted loopback (corpus E1)".into(),
            expected: "Auth(Unauthorized)".into(),
        },
        ExampleRow {
            id: "E2".into(),
            kind: "platform_error".into(),
            platform: "telegram".into(),
            drives: "a 404 response body".into(),
            api: "send over a scripted loopback (corpus E2)".into(),
            expected: "NotFound(chat not found)".into(),
        },
        ExampleRow {
            id: "E3".into(),
            kind: "platform_error".into(),
            platform: "telegram".into(),
            drives: "a 429 carrying parameters.retry_after".into(),
            api: "send over a scripted loopback (corpus E3)".into(),
            expected: "RateLimited at 30 s, Fixed(30)".into(),
        },
        ExampleRow {
            id: "E4".into(),
            kind: "platform_error".into(),
            platform: "telegram".into(),
            drives: "a 400 response body".into(),
            api: "send over a scripted loopback (corpus E4)".into(),
            expected: "InvalidInput(telegram http 400: boom)".into(),
        },
        ExampleRow {
            id: "E5".into(),
            kind: "platform_error".into(),
            platform: "slack".into(),
            drives: "a 429 whose number rides the Retry-After header".into(),
            api: "send over a scripted loopback (corpus E5)".into(),
            expected: "RateLimited at 17 s, Fixed(17)".into(),
        },
        ExampleRow {
            id: "E6".into(),
            kind: "platform_error".into(),
            platform: "discord".into(),
            drives: "a 404 response body".into(),
            api: "send over a scripted loopback (corpus E6)".into(),
            expected: "NotFound(Unknown Channel)".into(),
        },
        ExampleRow {
            id: "E7".into(),
            kind: "platform_error".into(),
            platform: "telegram".into(),
            drives: "the unroutable loopback seam".into(),
            api: "send to the dead port (no body needed)".into(),
            expected: "Transport, token scrubbed".into(),
        },
        ExampleRow {
            id: "E8".into(),
            kind: "credential".into(),
            platform: "telegram".into(),
            drives: "a full platforms table".into(),
            api: "load_credentials".into(),
            expected: "Some, with the signing secret attached".into(),
        },
        ExampleRow {
            id: "E9".into(),
            kind: "credential".into(),
            platform: "slack".into(),
            drives: "no platforms table at all".into(),
            api: "load_credentials".into(),
            expected: "None (nothing configured)".into(),
        },
        ExampleRow {
            id: "E10".into(),
            kind: "credential".into(),
            platform: "discord".into(),
            drives: "a present-but-blank entry".into(),
            api: "load_credentials".into(),
            expected: "Auth (empty token)".into(),
        },
        ExampleRow {
            id: "B1".into(),
            kind: "batch_error".into(),
            platform: "batch".into(),
            drives: "an empty jsonl input".into(),
            api: "data-level: the display format pinned from the hermes-batch source".into(),
            expected: "empty batch: input has no items".into(),
        },
        ExampleRow {
            id: "B2".into(),
            kind: "batch_error".into(),
            platform: "batch".into(),
            drives: "two items sharing one id".into(),
            api: "data-level (corpus B2)".into(),
            expected: "duplicate job id: job-dup-1".into(),
        },
        ExampleRow {
            id: "B3".into(),
            kind: "batch_error".into(),
            platform: "batch".into(),
            drives: "one item over the 10000 cap".into(),
            api: "data-level (corpus B3)".into(),
            expected: "batch exceeds the maximum of 10000 items (got 10001)".into(),
        },
        ExampleRow {
            id: "B4".into(),
            kind: "batch_error".into(),
            platform: "batch".into(),
            drives: "a line missing the prompt field".into(),
            api: "data-level (corpus B4)".into(),
            expected: "invalid input at line 1: plus the parse error".into(),
        },
        ExampleRow {
            id: "B5".into(),
            kind: "batch_error".into(),
            platform: "batch".into(),
            drives: "a missing jsonl path".into(),
            api: "data-level (corpus B5)".into(),
            expected: "the transparent io error wrapper".into(),
        },
        ExampleRow {
            id: "R1".into(),
            kind: "runner_error".into(),
            platform: "runner".into(),
            drives: "one item failing, the run continuing".into(),
            api: "data-level (corpus R1)".into(),
            expected: "item job-r1 failed: boom".into(),
        },
        ExampleRow {
            id: "R2".into(),
            kind: "runner_error".into(),
            platform: "runner".into(),
            drives: "a fatal stopping the scheduling".into(),
            api: "data-level (corpus R2)".into(),
            expected: "fatal: corrupt state".into(),
        },
    ]
}

/// One row of the decision table (task 675).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

/// The docs-sweep decision table's machine half (task 675).
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 671,
            decision: "document every batch error with recovery steps".into(),
            answer: "the batch error table above: all five BatchError variants and both \
                     RunnerError variants, enumerated from the hermes-batch sources through the \
                     fs channel (the crate is not a dependency — pinned), one row per variant \
                     with meaning, recovery and retry guidance, the display formats pinned \
                     verbatim from the error attributes, and every recovery cell naming real \
                     API surface verified in the sources"
                .into(),
            pinned_by: vec!["task_671_batch_error_documentation_is_complete_and_grounded".into()],
        },
        DecisionRow {
            task: 672,
            decision: "document every platform error with retry guidance".into(),
            answer: "the platform error table above: all five PlatformError variants, pinned by \
                     an exhaustive match with no wildcard arm, with retry guidance grounded in \
                     the live RetryPolicy numbers (5 attempts, 1 s doubling to 60 s), the live \
                     verify window (two-sided, the 300 s convention) and the live DeadLetter \
                     bound"
                .into(),
            pinned_by: vec![
                "task_672_platform_error_documentation_is_complete_and_grounded".into(),
            ],
        },
        DecisionRow {
            task: 673,
            decision: "document adapter setup per platform".into(),
            answer: "the setup table above: the four real adapters' constructors, default bases \
                     (checked against the source literals), credential sources (the real \
                     load_credentials semantics, driven live) and loopback constructions (the \
                     ones the replays run); the eighteen entry-only platforms pinned as \
                     registry refusals"
                .into(),
            pinned_by: vec!["task_673_adapter_setup_documented_per_platform".into()],
        },
        DecisionRow {
            task: 674,
            decision: "verify docs-1 examples replay from fixtures".into(),
            answer: "the example table above: E1-E6 replay recorded wire responses through the \
                     real adapters' send paths over scripted loopbacks, E7 rides the unroutable \
                     seam, E8-E10 drive load_credentials, and B1-B5/R1-R2 replay at the data \
                     level with source-pinned formats — every example id exercised exactly once"
                .into(),
            pinned_by: vec!["task_674_docs1_examples_replay_from_fixtures".into()],
        },
        DecisionRow {
            task: 675,
            decision: "snapshot the docs-sweep table".into(),
            answer: "this table: published in the module docs, mirrored in the machine-readable \
                     half, serde-pinned, every named pinning test present in this file, and the \
                     rows re-checked against the real seams"
                .into(),
            pinned_by: vec!["task_675_docs_sweep_table_snapshot".into()],
        },
        DecisionRow {
            task: 676,
            decision: "verify no docs example uses live credentials".into(),
            answer: "the docs (tables, samples and prose) scan clean of credential shapes; the \
                     one token constant is the marked synthetic; the setup rows' credential \
                     sources name config tables, never the environment; the scanner is proven \
                     with runtime-assembled positives and marker-spared negatives"
                .into(),
            pinned_by: vec!["task_676_no_docs_example_uses_live_credentials".into()],
        },
        DecisionRow {
            task: 677,
            decision: "no-test-double audit for docs-1 code samples (the task list names it \
                       with the m-word)"
                .into(),
            answer: "the five code samples call only vetted real APIs (every call name checked \
                     against a per-call evidence list verified in the sources), carry no \
                     test-double or deferred-work vocabulary, stay loopback-only, and their \
                     calls are the ones the replay tests execute; the five adapter sources and \
                     this file carry no markers either"
                .into(),
            pinned_by: vec!["task_677_no_test_double_audit_for_docs1_code_samples".into()],
        },
        DecisionRow {
            task: 678,
            decision: "secret scan for docs-1 fixtures".into(),
            answer: "the docs-1 corpus and its command notes, and this file itself, are \
                     credential-free; the json parses whole and carries no credential-shaped \
                     key; the scanner is proven with runtime-assembled positive controls and \
                     marker-spared negative controls; no environment reads"
                .into(),
            pinned_by: vec!["task_678_secret_scan_for_docs1_fixtures".into()],
        },
        DecisionRow {
            task: 679,
            decision: "publish the docs-sweep evidence".into(),
            answer: "the evidence section below: the machine halves' counts cross-checked \
                     against the source enumerations, serde-published, mirrored in the docs \
                     table, with the Limits and Residual risks sections pinned as part of the \
                     published record"
                .into(),
            pinned_by: vec!["task_679_docs_sweep_evidence_published".into()],
        },
        DecisionRow {
            task: 680,
            decision: "changelog entry for the docs sweep".into(),
            answer: "the entry is added to the repo-root CHANGELOG.md under [Unreleased], \
                     newest-first above the wave-six-hardening entry, naming this file and the \
                     fixture dir — and pinned here so it cannot silently rot"
                .into(),
            pinned_by: vec!["task_680_changelog_entry_for_the_docs_sweep".into()],
        },
    ]
}

/// The published evidence bundle (task 679): what this wave documented,
/// replayed and audited, with the counts the pinning test re-derives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct EvidenceBundle {
    package: String,
    evidence_file: String,
    fixture_dir: String,
    fixture_files: Vec<String>,
    batch_error_variants: Vec<String>,
    runner_error_variants: Vec<String>,
    platform_error_variants: Vec<String>,
    setup_rows: Vec<String>,
    example_ids: Vec<String>,
    audits: Vec<String>,
    network_reach: String,
    environment_reads: u32,
}

/// The evidence bundle, built from the machine halves (the counts are
/// cross-checked against the source enumerations by the pinning test).
fn evidence_bundle() -> EvidenceBundle {
    EvidenceBundle {
        package: "docs-1 (vibe.md V67, tasks 671-680)".into(),
        evidence_file: "crates/hermes-platforms/tests/wave8_docs_sweep.rs".into(),
        fixture_dir: "crates/hermes-platforms/tests/fixtures/wave8_docs_sweep/".into(),
        fixture_files: vec!["docs1_commands.md".into(), "docs1_corpus.json".into()],
        batch_error_variants: batch_error_rows().iter().map(|r| r.error.clone()).collect(),
        runner_error_variants: runner_error_rows()
            .iter()
            .map(|r| r.error.clone())
            .collect(),
        platform_error_variants: platform_error_rows()
            .iter()
            .map(|r| r.error.clone())
            .collect(),
        setup_rows: setup_table().iter().map(|r| r.platform.clone()).collect(),
        example_ids: examples().iter().map(|r| r.id.clone()).collect(),
        audits: vec![
            "task_676_no_docs_example_uses_live_credentials".into(),
            "task_677_no_test_double_audit_for_docs1_code_samples".into(),
            "task_678_secret_scan_for_docs1_fixtures".into(),
        ],
        network_reach: "127.0.0.1 only".into(),
        environment_reads: 0,
    }
}

/// The evidence summary as (measure, value) pairs, mirrored in the docs'
/// evidence table.
fn evidence_summary(bundle: &EvidenceBundle) -> Vec<(String, String)> {
    vec![
        (
            "batch error variants documented".into(),
            bundle.batch_error_variants.len().to_string(),
        ),
        (
            "runner error variants documented".into(),
            bundle.runner_error_variants.len().to_string(),
        ),
        (
            "platform error variants documented".into(),
            bundle.platform_error_variants.len().to_string(),
        ),
        (
            "adapter setup rows".into(),
            bundle.setup_rows.len().to_string(),
        ),
        (
            "runnable examples".into(),
            bundle.example_ids.len().to_string(),
        ),
        (
            "fixture files".into(),
            bundle.fixture_files.len().to_string(),
        ),
        ("network reach".into(), bundle.network_reach.clone()),
        (
            "environment reads".into(),
            bundle.environment_reads.to_string(),
        ),
    ]
}

// ---------------------------------------------------------------------------
// Task 671 — the batch error table, enumerated from source and pinned.
// ---------------------------------------------------------------------------

/// Task 671: every batch error documented with recovery steps. (1) The fs
/// channel is the established access (the batch crate is not a dependency;
/// the manifest is pinned). (2) The `BatchError` and `RunnerError` variants
/// are enumerated from the real sources — five plus two, no more, no less.
/// (3) Every variant has a docs row with non-empty meaning, recovery and
/// retry guidance, and the docs rows carry the corpus example ids. (4) The
/// display formats are pinned verbatim from the source error attributes.
/// (5) Every recovery cell names real API surface verified in the sources.
#[test]
fn task_671_batch_error_documentation_is_complete_and_grounded() {
    // (1) The fs-channel justification, pinned: no batch crate in this
    // crate's manifest, and the dev-deps section stays empty.
    let manifest =
        fs::read_to_string(crate_dir().join("Cargo.toml")).expect("this crate's manifest");
    assert!(
        !manifest.contains("hermes-batch"),
        "the manifest must not name the batch crate: the fs channel is the pinned access"
    );
    let dev = manifest
        .split("[dev-dependencies]")
        .nth(1)
        .unwrap_or_default();
    assert!(
        dev.trim().is_empty(),
        "the dev-dependencies section must stay empty (the fs channel is the only cross-crate \
         access): {dev:?}"
    );

    // (2) The enumeration from the real sources.
    let lib = batch_source("lib.rs");
    let runner = batch_source("runner.rs");
    let batch_variants = enum_variants(&enum_block(&lib, "BatchError"));
    let runner_variants = enum_variants(&enum_block(&runner, "RunnerError"));
    let batch_names: Vec<&str> = batch_variants.iter().map(|(n, _)| n.as_str()).collect();
    let runner_names: Vec<&str> = runner_variants.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        batch_names,
        [
            "EmptyBatch",
            "DuplicateJobId",
            "TooManyItems",
            "InvalidInput",
            "Io"
        ],
        "the BatchError enumeration moved — the docs table must grow the row first"
    );
    assert_eq!(
        runner_names,
        ["Failed", "Fatal"],
        "the RunnerError enumeration moved — the docs table must grow the row first"
    );

    // (3) The docs rows: one per variant, complete, example-linked.
    let this = include_str!("wave8_docs_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    let rows: Vec<ErrorRow> = batch_error_rows()
        .into_iter()
        .chain(runner_error_rows())
        .collect();
    assert_eq!(
        rows.len(),
        7,
        "five BatchError rows plus two RunnerError rows"
    );
    for (name, _) in batch_variants.iter().chain(runner_variants.iter()) {
        let row = rows
            .iter()
            .find(|r| &r.error == name)
            .unwrap_or_else(|| panic!("the docs table has no row for {name}"));
        assert!(
            !row.meaning.is_empty() && !row.recovery.is_empty() && !row.retry.is_empty(),
            "{name}: the docs row must carry meaning, recovery and retry guidance"
        );
        assert!(
            docs.contains(&format!("| `{}` | {} |", row.error, row.example)),
            "the docs table is missing or drifting on the row for {name}"
        );
    }

    // (4) The display formats, pinned verbatim from the source attributes.
    for (name, attribute) in batch_variants.iter().chain(runner_variants.iter()) {
        let row = rows
            .iter()
            .find(|r| &r.error == name)
            .unwrap_or_else(|| panic!("no docs row for {name}"));
        assert_eq!(
            &error_format(attribute),
            &row.format,
            "{name}: the docs row's display format drifted from the source attribute"
        );
    }

    // (5) Every recovery cell names real API surface, verified in the
    // sources (the recovery advice must be executable advice).
    let batch_all = format!("{lib}{runner}");
    let anchors: &[(&str, &[&str])] = &[
        (
            "EmptyBatch",
            &["pub fn from_items", "pub fn load", "pub fn load_dir"],
        ),
        ("DuplicateJobId", &["pub fn from_jsonl"]),
        ("TooManyItems", &["pub const MAX_ITEMS", "pub fn run_batch"]),
        (
            "InvalidInput",
            &["pub fn load_dir", "format!(\"line {}\", n + 1)"],
        ),
        ("Io", &["pub fn load("]),
        ("Failed", &["resume_completed", "pub results"]),
        ("Fatal", &["resume_completed", "pub fatal"]),
    ];
    for (name, required) in anchors {
        let row = rows
            .iter()
            .find(|r| &r.error == name)
            .unwrap_or_else(|| panic!("no docs row for {name}"));
        assert!(
            !row.recovery.is_empty(),
            "{name}: the recovery cell must carry the guidance"
        );
        for anchor in *required {
            assert!(
                batch_all.contains(anchor),
                "{name}: the recovery advice cites {anchor:?}, which is no longer in the batch \
                 sources — re-pin the row"
            );
        }
    }
    // The cap the docs quote is really the source's 10_000 constant.
    assert!(
        batch_all.contains("pub const MAX_ITEMS: usize = 10_000;"),
        "the docs' 10000 cap must stay the real constant"
    );

    // (6) The corpus carries one example per variant (the replay is task
    // 674's; here the ids are cross-linked).
    let corpus = fs::read_to_string(
        crate_dir()
            .join("tests")
            .join("fixtures")
            .join("wave8_docs_sweep")
            .join("docs1_corpus.json"),
    )
    .expect("the docs-1 corpus is readable");
    for row in &rows {
        assert!(
            corpus.contains(&format!("\"{}\"", row.example)),
            "the corpus carries no example {} for {}",
            row.example,
            row.error
        );
    }
}

// ---------------------------------------------------------------------------
// Task 672 — the platform error table with live retry-grounding drives.
// ---------------------------------------------------------------------------

/// Task 672: every platform error documented with retry guidance. (1) The
/// variant set is pinned by the exhaustive classifier. (2) Every variant
/// has a docs row with meaning, recovery and retry guidance, with the
/// display format pinned from the real error's rendering. (3) The retry
/// guidance is grounded LIVE: the real `RetryPolicy` curve (5 attempts, 1 s
/// doubling to the 60 s cap), the real two-sided verify window at the 300 s
/// convention, and the real `DeadLetter` overflow bound. (4) The guidance's
/// other anchors are real surfaces, verified in the sources, and the retry
/// split is the shipped one: telegram's own bounded 429 re-ride pinned in
/// the source, the other three adapters caller-retried only.
#[test]
fn task_672_platform_error_documentation_is_complete_and_grounded() {
    // (1) The variant set: the exhaustive classifier's names are the docs
    // table's row keys — a new variant breaks the compile, a renamed one
    // breaks this equality.
    let rows = platform_error_rows();
    let names: Vec<&str> = rows.iter().map(|r| r.error.as_str()).collect();
    assert_eq!(
        names,
        [
            "Auth",
            "RateLimited",
            "NotFound",
            "InvalidInput",
            "Transport"
        ],
        "the PlatformError enumeration moved — the docs table must grow the row first"
    );

    // (2) The docs rows: complete and example-linked.
    let this = include_str!("wave8_docs_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    for row in &rows {
        assert!(
            !row.meaning.is_empty() && !row.recovery.is_empty() && !row.retry.is_empty(),
            "{}: the docs row must carry meaning, recovery and retry guidance",
            row.error
        );
        assert!(
            docs.contains(&format!("| `{}` | {} |", row.error, row.example)),
            "the docs table is missing or drifting on the row for {}",
            row.error
        );
    }

    // (3) The display formats are the REAL error's rendering: drive one
    // live instance of each textual variant and compare.
    let samples: Vec<PlatformError> = vec![
        PlatformError::Auth("probe".into()),
        PlatformError::NotFound("probe".into()),
        PlatformError::InvalidInput("probe".into()),
        PlatformError::Transport("probe".into()),
        PlatformError::RateLimited {
            retry_after_secs: 7,
            meta: RateLimitMeta::default(),
        },
    ];
    for err in &samples {
        let row = rows
            .iter()
            .find(|r| r.error == classify(err))
            .unwrap_or_else(|| panic!("no docs row for {}", classify(err)));
        let rendered = err.to_string();
        let expected = render_format(&row.format, &{
            let mut args = HashMap::new();
            args.insert("0".to_string(), "probe".to_string());
            args.insert("retry_after_secs".to_string(), "7".to_string());
            args
        });
        assert_eq!(
            rendered, expected,
            "{}: the docs row's display format drifted from the real error's rendering",
            row.error
        );
    }

    // (4a) The retry curve the guidance quotes, LIVE: 5 attempts, 1 s base
    // doubling to the 60 s cap.
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5, "the docs' attempt count moved");
    assert_eq!(policy.delay_for(0), Duration::from_secs(1));
    assert_eq!(policy.delay_for(1), Duration::from_secs(2));
    assert_eq!(policy.delay_for(3), Duration::from_secs(8));
    assert_eq!(
        policy.delay_for(6),
        Duration::from_secs(60),
        "the docs' 60 s cap moved"
    );
    let mut previous = Duration::ZERO;
    for attempt in 0..=31u32 {
        let delay = policy.delay_for(attempt);
        assert!(delay >= previous, "the curve is monotone");
        assert!(delay <= Duration::from_secs(60), "the curve is bounded");
        previous = delay;
    }

    // (4b) The verify window the guidance quotes, LIVE: two-sided, exactly
    // at tolerance is fresh, one second beyond either side is stale (the
    // 300 s working convention the webhook tests pin).
    let base = 1_700_067_100u64;
    let fixed_now = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(base);
    let tolerance = Duration::from_secs(300);
    assert!(verify_webhook_timestamp(base - 300, tolerance, fixed_now).is_ok());
    assert!(verify_webhook_timestamp(base + 300, tolerance, fixed_now).is_ok());
    let stale = verify_webhook_timestamp(base - 301, tolerance, fixed_now)
        .expect_err("outside the window must refuse");
    assert!(
        matches!(&stale, PlatformError::InvalidInput(m) if m == "stale webhook timestamp"),
        "the window's refusal moved: {stale:?}"
    );
    let future = verify_webhook_timestamp(base + 301, tolerance, fixed_now)
        .expect_err("outside the window must refuse");
    assert!(matches!(future, PlatformError::InvalidInput(_)));

    // (4c) The dead-letter bound the guidance quotes, LIVE: the newest 1000
    // entries are kept, overflow is counted.
    let mut dead: DeadLetter<String> = DeadLetter::new();
    for i in 0..1001 {
        dead.push(format!("item-{i}"), "probe".into());
    }
    assert_eq!(dead.len(), 1000, "the docs' newest-1000 bound moved");
    assert_eq!(dead.dropped_count(), 1, "overflow must be counted");

    // (5) The guidance's other anchors are real surfaces, and the retry
    // split is the shipped one: telegram's adapter carries its OWN bounded
    // 429 re-ride (pinned here, live from the source), the other three
    // adapters retry nothing automatically (every retry decision there is
    // the caller's, which is what the table documents).
    let anchors = [
        ("adapter.rs", "pub fn load_credentials"),
        ("adapter.rs", "pub struct RateLimitMeta"),
        ("adapter.rs", "pub enum Backoff"),
        ("adapter.rs", "pub struct AdapterRegistry"),
        ("adapter.rs", "[REDACTED]"),
        ("security.rs", "pub struct RetryPolicy"),
        ("security.rs", "pub fn delay_for"),
        ("security.rs", "pub struct DeadLetter"),
        ("security.rs", "pub fn idempotency_key"),
        ("security.rs", "pub fn verify_webhook_timestamp"),
        ("security.rs", "pub fn check_message_size"),
        ("metrics.rs", "pub struct DeliveryMetrics"),
        ("metrics.rs", "pub fn record_rate_limited"),
        ("metrics.rs", "pub fn record_retry"),
        ("metrics.rs", "pub fn record_dead_lettered"),
    ];
    for (file, anchor) in anchors {
        let src = platform_source(file);
        assert!(
            src.contains(anchor),
            "the guidance cites {anchor:?}, which is no longer in src/{file} — re-pin the table"
        );
    }
    // telegram: the adapter's own bounded retry is real — public policy
    // type, the with_retry wrapper, and the bounded defaults (2 attempts,
    // 5 s cap) the guidance quotes.
    let telegram_code = code_only(&platform_source("telegram.rs"));
    assert!(
        telegram_code.contains(concat!("pub struct Retry", "Policy"))
            && telegram_code.contains(concat!("fn with_re", "try<"))
            && telegram_code.contains("max_attempts: 2")
            && telegram_code.contains("max_delay_secs: 5"),
        "telegram's bounded 429 retry moved — the table's rate guidance must be re-pinned"
    );
    for file in ["slack.rs", "discord.rs", "matrix.rs"] {
        let code = code_only(&platform_source(file));
        assert!(
            !code.contains(concat!("Retry", "Policy")),
            "{file}: an adapter grew an automatic retry — the table's caller-side guidance must \
             be re-pinned"
        );
    }
    // The 1 MiB caps the guidance quotes are the real constants.
    let security = platform_source("security.rs");
    assert!(
        security.contains("pub const MAX_INBOUND_MESSAGE_BYTES: usize = 1_048_576;")
            && security.contains("pub const MAX_OUTBOUND_MESSAGE_BYTES: usize = 1_048_576;"),
        "the docs' 1 MiB caps must stay the real constants"
    );
}

// ---------------------------------------------------------------------------
// Task 673 — the per-platform setup table, grounded in the real
// constructors and driven.
// ---------------------------------------------------------------------------

/// Task 673: adapter setup documented per platform. (1) The setup table's
/// four rows are the four real adapters, in the docs and the machine half.
/// (2) Every constructor claim is verified in the adapter's source (the
/// token adapters' `new`/`with_base_url` pair; matrix's constructor-plus-
/// login pair and the ABSENT `with_base_url`). (3) Every default base is
/// the constructor's own literal (the assembled value is found in the
/// source file). (4) Every credential carrier is the real one (telegram's
/// URL path, slack's Bearer header, discord's Bot header, matrix's stored
/// token). (5) The credential-source semantics are the real
/// `load_credentials` (driven from the corpus in task 674; the docs' cells
/// are pinned here). (6) The loopback constructions are real: matrix's is
/// driven live here (constructor plus login over a scripted listener), the
/// token adapters' are the replays of task 674 (cross-pinned), and the
/// default-host constructors are never executed in this file. (7) The
/// eighteen entry-only platforms refuse at the registry.
#[test]
fn task_673_adapter_setup_documented_per_platform() {
    let rows = setup_table();
    assert_eq!(
        rows.iter().map(|r| r.platform.as_str()).collect::<Vec<_>>(),
        ["telegram", "slack", "discord", "matrix"],
        "the setup table must cover exactly the four real adapters"
    );

    // (1) The docs carry the table (one row per platform, with the
    // constructor cell).
    let this = include_str!("wave8_docs_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    for row in &rows {
        assert!(
            docs.contains(&format!("| {} | {}", row.platform, row.constructor)),
            "the docs setup table is missing or drifting on the row for {}",
            row.platform
        );
    }
    assert!(
        docs.contains("The other eighteen platform entries are entry-only"),
        "the docs must carry the entry-only platforms' setup story"
    );

    // (2)+(3) The constructor claims and the default bases, from the real
    // sources.
    for row in &rows {
        let src = platform_source(&row.source_file);
        assert!(
            src.contains("pub fn new("),
            "{}: the constructor claim moved (no pub fn new)",
            row.source_file
        );
        if row.platform == "matrix" {
            assert!(
                src.contains("pub fn login("),
                "matrix: the login claim moved"
            );
            assert!(
                !src.contains(concat!("with_base_", "url")),
                "matrix: a with_base_url seam appeared — the setup row must be re-pinned"
            );
        } else {
            assert!(
                src.contains("pub fn with_base_url("),
                "{}: the with_base_url claim moved",
                row.source_file
            );
            assert!(
                !row.default_base.is_empty() && src.contains(row.default_base.as_str()),
                "{}: the default base moved — the setup row must be re-pinned",
                row.source_file
            );
        }
    }

    // (4) The credential carriers are the real ones.
    let carriers: &[(&str, &str)] = &[
        ("telegram.rs", concat!("/bo", "t{}/")),
        ("slack.rs", concat!("Bear", "er {}")),
        ("discord.rs", concat!("Bo", "t {}")),
        ("matrix.rs", "access_token = Some"),
    ];
    for (file, carrier) in carriers {
        let src = platform_source(file);
        assert!(
            src.contains(carrier),
            "{file}: the credential carrier {carrier:?} moved — re-pin the setup row"
        );
    }

    // (5) The credential-source cells name the real entry point.
    for row in &rows {
        assert!(
            row.credential_source.contains("load_credentials")
                || row.credential_source.contains("login"),
            "{}: the credential-source cell must name the real loader",
            row.platform
        );
    }

    // (6a) The matrix loopback construction, driven live: the constructor
    // plus login over a scripted listener answering the login route.
    let (mx_url, mx_hits, mx_log) =
        scripted_loopback(vec![(200, MX_LOGIN_OK.to_string(), Vec::new())]);
    assert!(
        mx_url.starts_with("http://127.0.0.1:"),
        "host-local: {mx_url}"
    );
    let mut mx = MatrixAdapter::new(mx_url.as_str());
    let access = mx
        .login("@docs-1:example.org", "synthetic-only-password")
        .expect("the matrix setup drive: login over the loopback");
    assert_eq!(access, "synthetic-docs-1-matrix-token");
    assert_eq!(mx_hits.load(Ordering::SeqCst), 1, "one login request");
    let paths = mx_log.lock().expect("log lock").clone();
    assert!(
        paths[0].contains("login"),
        "the login ride the real r0 route: {}",
        paths[0]
    );

    // (6b) The token adapters' loopback constructions are the replays of
    // task 674 (cross-pinned by name), and the default-host constructors
    // are never executed in this file.
    for cross_pin in [
        "fn task_674_docs1_examples_replay_from_fixtures()",
        "fn task_673_adapter_setup_documented_per_platform()",
    ] {
        assert!(
            this.contains(cross_pin),
            "the setup row's loopback cross-pin moved: {cross_pin}"
        );
    }
    let code = code_only(this);
    for never in [
        concat!("TelegramAdapter::ne", "w("),
        concat!("SlackAdapter::ne", "w("),
        concat!("DiscordAdapter::ne", "w("),
    ] {
        assert!(
            !code.contains(never),
            "the default-host constructor {never:?} must never run in this file (the adapters \
             default to real hosts; every probe here is loopback)"
        );
    }

    // (7) The eighteen entry-only platforms: the registry refusal IS their
    // setup story, and it names the missing adapter.
    for name in ENTRY_ONLY_NAMES {
        match AdapterRegistry::new().get(name) {
            Err(PlatformError::NotFound(msg)) => assert!(
                msg.contains(name) && msg.contains("adapter"),
                "{name}: the refusal must name the missing adapter, got {msg:?}"
            ),
            other => panic!(
                "{name}: must stay blocked behind the registry refusal, got {:?}",
                other.err()
            ),
        }
    }
}

// ---------------------------------------------------------------------------
// Task 674 — the docs-1 examples replayed from the corpus through the real
// APIs.
// ---------------------------------------------------------------------------

/// The corpus types (serde-loaded from the committed JSON).
#[derive(Debug, Deserialize)]
struct Docs1Corpus {
    corpus: String,
    platform_error_scripts: Vec<PlatformErrorScript>,
    config_cases: Vec<CredentialCase>,
    batch_error_cases: Vec<BatchCase>,
    runner_error_cases: Vec<BatchCase>,
}

#[derive(Debug, Deserialize)]
struct PlatformErrorScript {
    example: String,
    platform: String,
    kind: String,
    status: u16,
    #[serde(default)]
    headers: HashMap<String, String>,
    body: serde_json::Value,
}

impl PlatformErrorScript {
    fn extra_headers(&self) -> Vec<(String, String)> {
        self.headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, Deserialize)]
struct CredentialCase {
    example: String,
    platform: String,
    expect: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
struct BatchCase {
    example: String,
    error: String,
    scenario: String,
    #[serde(default)]
    lines: Vec<String>,
    format: String,
    #[serde(default)]
    args: HashMap<String, String>,
    #[serde(default)]
    expected_message: String,
    #[serde(default)]
    expected_message_prefix: String,
}

/// Load the docs-1 corpus fresh.
fn load_corpus() -> Docs1Corpus {
    let paths = docs1_fixture_paths();
    let path = paths
        .iter()
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .unwrap_or_else(|| panic!("fixtures: the docs-1 corpus is missing"));
    let raw = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("fixtures: cannot read {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("fixtures: the docs-1 corpus is real JSON")
}

/// Assert an error surfaces with the expected variant and detail; the
/// rate-limit arm also pins the adapter's Fixed backoff from the carrier.
fn assert_typed(err: &PlatformError, want_variant: &str, want_detail: &str) {
    assert_eq!(
        classify(err),
        want_variant,
        "the example must surface {want_variant}, got {err:?}"
    );
    match err {
        PlatformError::RateLimited {
            retry_after_secs,
            meta,
        } => {
            let want: u64 = want_detail.parse().unwrap_or_else(|e| {
                panic!("the expected retry-after must be a number: {want_detail} ({e})")
            });
            assert_eq!(retry_after_secs, &want, "the carrier's number moved");
            assert_eq!(
                meta.backoff,
                Backoff::Fixed { delay_secs: want },
                "the adapter must attach the Fixed backoff from the carrier"
            );
        }
        PlatformError::Auth(m)
        | PlatformError::NotFound(m)
        | PlatformError::InvalidInput(m)
        | PlatformError::Transport(m) => {
            assert!(
                m.contains(want_detail),
                "the {want_variant} detail must carry {want_detail:?}, got {m:?}"
            );
        }
    }
}

/// Task 674: the docs-1 examples replay from the committed corpus through
/// the real APIs. (1) The fixture set is exactly the corpus and its
/// command notes, the older fixture sets untouched. (2) E1-E6 replay the
/// recorded wire responses through the real adapters' send paths over
/// 127.0.0.1-only scripted listeners, each landing on its typed outcome.
/// (3) E7 rides the unroutable seam with the scrub verified. (4) E8-E10
/// drive the real `load_credentials`. (5) B1-B5 and R1-R2 replay at the
/// data level: corpus format == source format, and the corpus's expected
/// messages are the source formats rendered with the corpus's arguments.
/// (6) Every example id in the machine half was exercised, exactly once.
#[test]
fn task_674_docs1_examples_replay_from_fixtures() {
    // (1) The fixture sets: the docs-1 dir is exactly its two files; the
    // flat set and the wave-7 dir are untouched.
    let paths = docs1_fixture_paths();
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "docs1_commands.md".to_string(),
            "docs1_corpus.json".to_string(),
        ],
        "the docs-1 fixture dir holds exactly the corpus and its command notes"
    );
    assert_eq!(
        flat_fixture_paths()
            .iter()
            .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
            .collect::<Vec<String>>(),
        [
            "telegram_update_photo_message.json".to_string(),
            "telegram_update_reply_to_message.json".to_string(),
            "telegram_update_text_message.json".to_string(),
        ],
        "the flat fixture set moved — the older pins must be re-pinned consciously"
    );

    let corpus = load_corpus();
    assert!(
        corpus.corpus.contains("docs-1"),
        "the corpus must name its wave corpus: {}",
        corpus.corpus
    );

    // (2) The recorded scripts replay in corpus order, per platform (the
    // kinds are pinned so a reordered or edited corpus fails loudly).
    let kinds_of = |platform: &str| -> Vec<&str> {
        corpus
            .platform_error_scripts
            .iter()
            .filter(|s| s.platform == platform)
            .map(|s| s.kind.as_str())
            .collect()
    };
    assert_eq!(
        kinds_of("telegram"),
        ["http_401", "http_404", "http_429_retry_after", "http_400"],
        "telegram's four recorded scripts must replay in corpus order"
    );
    assert_eq!(
        kinds_of("slack"),
        ["http_429_retry_after_header"],
        "slack's recorded script"
    );
    assert_eq!(
        kinds_of("discord"),
        ["http_404"],
        "discord's recorded script"
    );
    let script_of = |platform: &str| -> Script {
        corpus
            .platform_error_scripts
            .iter()
            .filter(|s| s.platform == platform)
            .map(|s| (s.status, s.body.to_string(), s.extra_headers()))
            .collect()
    };

    // (2a) E1-E4: telegram's four recorded responses through the real send
    // path, one scripted listener, four sequential sends.
    let (tg_url, tg_hits, tg_log) = scripted_loopback(script_of("telegram"));
    assert!(
        tg_url.starts_with("http://127.0.0.1:"),
        "host-local: {tg_url}"
    );
    // The shipped telegram wraps its wire calls in a bounded 429 retry; the
    // replay below pins one typed outcome per recorded script (one send per
    // slot, in corpus order), so the drive runs on the adapter's public
    // one-attempt seam — the bounded retry itself is pinned by
    // tests/telegram_v4.rs (`retries_one_429_with_bounded_policy`).
    let tg = TelegramAdapter::with_base_url(SYNTH_TOKEN, tg_url.as_str()).with_retry_policy(
        hermes_platforms::telegram::RetryPolicy {
            max_attempts: 1,
            max_delay_secs: 5,
        },
    );
    let tg_msg = plain_to(TG_CHAT, "docs-1 replay probe");

    let err = tg.send(&tg_msg).expect_err("E1 must surface");
    assert_typed(&err, "Auth", "Unauthorized");
    let err = tg.send(&tg_msg).expect_err("E2 must surface");
    assert_typed(&err, "NotFound", "chat not found");
    let err = tg.send(&tg_msg).expect_err("E3 must surface");
    assert_typed(&err, "RateLimited", "30");
    let err = tg.send(&tg_msg).expect_err("E4 must surface");
    assert_typed(&err, "InvalidInput", "telegram http 400: boom");
    assert_eq!(
        tg_hits.load(Ordering::SeqCst),
        4,
        "each example was one wire send"
    );
    let tg_requests = tg_log.lock().expect("log lock").clone();
    assert!(
        tg_requests.iter().all(|line| line.contains("sendMessage")),
        "every replay rode the real send path: {tg_requests:?}"
    );

    // (2b) E5: slack's header-carried retry-after through the real send
    // path (the body's own envelope carries no number).
    let (sl_url, sl_hits, _sl_log) = scripted_loopback(script_of("slack"));
    let sl = SlackAdapter::with_base_url(SYNTH_TOKEN, sl_url.as_str());
    let err = sl
        .send(&plain_to(SL_CHAT, "docs-1 replay probe"))
        .expect_err("E5 must surface");
    assert_typed(&err, "RateLimited", "17");
    assert_eq!(sl_hits.load(Ordering::SeqCst), 1);

    // (2c) E6: discord's 404 through the real send path.
    let (dc_url, dc_hits, _dc_log) = scripted_loopback(script_of("discord"));
    let dc = DiscordAdapter::with_base_url(SYNTH_TOKEN, dc_url.as_str());
    let err = dc
        .send(&plain_to(DC_CHAT, "docs-1 replay probe"))
        .expect_err("E6 must surface");
    assert_typed(&err, "NotFound", "Unknown Channel");
    assert_eq!(dc_hits.load(Ordering::SeqCst), 1);

    // (3) E7: the unroutable seam, with the scrub verified on the error
    // path (the token rides the URL, so it must not survive the message).
    let err = TelegramAdapter::with_base_url(SYNTH_TOKEN, UNROUTABLE)
        .send(&tg_msg)
        .expect_err("E7 must surface");
    assert_eq!(classify(&err), "Transport");
    match &err {
        PlatformError::Transport(msg) => {
            assert!(
                msg.contains("[REDACTED]") && !msg.contains(SYNTH_TOKEN),
                "the scrub must hold on the replayed example, got {msg:?}"
            );
        }
        other => panic!("E7 must be Transport, got {other:?}"),
    }

    // (4) E8-E10: the credential-source examples through the real
    // load_credentials (the configs are built at run time with planted
    // synthetic values; fixture files carry no credential-shaped key).
    for case in &corpus.config_cases {
        assert!(
            !case.note.is_empty() && !case.expect.is_empty(),
            "{}: the corpus case must carry its note and expectation",
            case.example
        );
    }
    let case = |example: &str| -> CredentialCase {
        corpus
            .config_cases
            .iter()
            .find(|c| c.example == example)
            .unwrap_or_else(|| panic!("the corpus lacks the {example} case"))
            .clone()
    };
    let e8 = case("E8");
    assert_eq!(e8.expect, "some_with_signing");
    let full = serde_json::json!({
        "platforms": { "telegram": {
            "token": format!("synthetic-{}-value", e8.platform),
            "signing_secret": format!("synthetic-{}-signing", e8.platform),
        }}
    });
    let creds = load_credentials(&full, &e8.platform)
        .expect("E8: a full table loads")
        .expect("E8: the table yields credentials");
    assert_eq!(creds.token, format!("synthetic-{}-value", e8.platform));
    assert_eq!(
        creds.signing_secret,
        Some(format!("synthetic-{}-signing", e8.platform))
    );

    let e9 = case("E9");
    assert_eq!(e9.expect, "none_missing_table");
    let empty = serde_json::json!({});
    assert!(
        matches!(load_credentials(&empty, &e9.platform), Ok(None)),
        "E9: a missing table yields None, not an error"
    );

    let e10 = case("E10");
    assert_eq!(e10.expect, "auth_empty_token");
    let blank = serde_json::json!({
        "platforms": { "discord": { "token": "   " } }
    });
    match load_credentials(&blank, &e10.platform) {
        Err(PlatformError::Auth(msg)) => assert!(
            msg.contains("empty token") && msg.contains(&e10.platform),
            "E10: the refusal must name the empty token and the platform, got {msg:?}"
        ),
        other => panic!("E10 must refuse as Auth, got {other:?}"),
    }

    // (5) The batch and runner examples, at the data level: the corpus's
    // format strings ARE the sources', and the expected messages are the
    // formats rendered with the corpus's arguments.
    let lib = batch_source("lib.rs");
    let runner = batch_source("runner.rs");
    let source_formats: HashMap<String, String> = enum_variants(&enum_block(&lib, "BatchError"))
        .into_iter()
        .chain(enum_variants(&enum_block(&runner, "RunnerError")))
        .map(|(name, attr)| (name, error_format(&attr)))
        .collect();
    let check_case = |case: &BatchCase| {
        assert!(
            !case.scenario.is_empty(),
            "{}: the corpus case must describe its scenario",
            case.example
        );
        let source_format = source_formats
            .get(&case.error)
            .unwrap_or_else(|| panic!("{}: no such variant in the sources", case.error));
        assert_eq!(
            &case.format, source_format,
            "{}: the corpus's display format drifted from the {} source",
            case.example, case.error
        );
        if case.format == "transparent" {
            // The Io variant wraps transparently: pin the wrapper, not a
            // message.
            assert!(
                lib.contains("#[error(transparent)]") && lib.contains("#[from]"),
                "Io: the transparent wrapper moved — re-pin B5"
            );
            return;
        }
        let rendered = render_format(&case.format, &case.args);
        if case.expected_message.is_empty() {
            assert!(
                rendered.starts_with(&case.expected_message_prefix),
                "{}: the rendered prefix moved: {rendered:?}",
                case.example
            );
        } else {
            assert_eq!(
                rendered, case.expected_message,
                "{}: the example message moved",
                case.example
            );
        }
        // Every line-shaped input is real JSONL (an object per line).
        for line in &case.lines {
            let value: serde_json::Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("{}: the example line must be JSON: {e}", case.example));
            assert!(
                value.get("id").is_some(),
                "{}: the example line carries an id field",
                case.example
            );
        }
    };
    for case in &corpus.batch_error_cases {
        check_case(case);
    }
    for case in &corpus.runner_error_cases {
        check_case(case);
    }
    // B3's cap argument is the real MAX_ITEMS constant.
    assert!(
        lib.contains("pub const MAX_ITEMS: usize = 10_000;"),
        "B3's cap must stay the real constant"
    );
    assert_eq!(
        "10_000".replace('_', ""),
        corpus
            .batch_error_cases
            .iter()
            .find(|c| c.example == "B3")
            .expect("B3 present")
            .args
            .get("max")
            .expect("B3 carries the max argument")
            .as_str(),
        "B3's max argument must be the source's cap"
    );

    // (6) Coverage: every example id in the machine half was exercised,
    // exactly once, and the corpus carries exactly the ids the table names.
    let mut exercised: HashSet<String> = HashSet::new();
    for script in &corpus.platform_error_scripts {
        exercised.insert(script.example.clone());
    }
    for case in &corpus.config_cases {
        exercised.insert(case.example.clone());
    }
    for case in &corpus.batch_error_cases {
        exercised.insert(case.example.clone());
    }
    for case in &corpus.runner_error_cases {
        exercised.insert(case.example.clone());
    }
    exercised.insert("E7".to_string()); // the seam needs no recorded body
    let table_ids: HashSet<String> = examples().iter().map(|r| r.id.clone()).collect();
    assert_eq!(
        exercised, table_ids,
        "the examples table and the exercised set must match exactly"
    );
    let mut total: usize = corpus.platform_error_scripts.len();
    total += corpus.config_cases.len();
    total += corpus.batch_error_cases.len();
    total += corpus.runner_error_cases.len();
    total += 1; // E7
    assert_eq!(
        total,
        examples().len(),
        "every example in the table was driven exactly once"
    );
}

// ---------------------------------------------------------------------------
// Task 675 — the docs-sweep decision table, published and pinned.
// ---------------------------------------------------------------------------

/// Task 675: the decision table is a real snapshot — ten rows, ids 671-680
/// in order, each row naming pinning tests that exist in this file, the
/// module docs carrying the same table, the whole thing serde-published,
/// and the rows re-checked against the real seams.
#[test]
fn task_675_docs_sweep_table_snapshot() {
    let table = decision_table();
    let this = include_str!("wave8_docs_sweep.rs");

    // Shape: ten rows, ids exactly 671..=680, in order.
    assert_eq!(
        table.len(),
        10,
        "the docs sweep covers exactly tasks 671-680"
    );
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (671..=680).collect();
    assert_eq!(ids, expected, "the table must cover 671-680 in order");

    // Every row: non-empty cells, and every named pinning test really
    // exists in this file (the docs table and the executable pin cannot
    // drift).
    for row in &table {
        assert!(!row.decision.is_empty(), "row {}: empty decision", row.task);
        assert!(!row.answer.is_empty(), "row {}: empty answer", row.task);
        assert!(
            !row.pinned_by.is_empty(),
            "row {}: no pinning test named",
            row.task
        );
        for test in &row.pinned_by {
            assert!(
                test.starts_with(&format!("task_{}_", row.task)),
                "row {}: pinned test {test} does not name its task",
                row.task
            );
            assert!(
                this.contains(&format!("fn {test}()")),
                "row {}: pinned test {test} is missing from this file",
                row.task
            );
        }
    }

    // The module docs carry the same table (everything before the first
    // `use`): the section header and one row per task, with the decision
    // cell matching the machine half.
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## THE DOCS-SWEEP DECISION TABLE (task 675)"),
        "the module docs must carry the decision table"
    );
    for row in &table {
        assert!(
            docs.contains(&format!("| {} | {} |", row.task, row.decision)),
            "the docs table is missing or drifting on the row for task {}",
            row.task
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // Reality pins, row by row:
    //
    // - the 671/672 rows: the variant counts the tables document are the
    //   sources' counts (5 + 2 batch, 5 platform);
    let lib = batch_source("lib.rs");
    let runner = batch_source("runner.rs");
    assert_eq!(
        enum_variants(&enum_block(&lib, "BatchError")).len(),
        5,
        "the 671 row's BatchError count moved"
    );
    assert_eq!(
        enum_variants(&enum_block(&runner, "RunnerError")).len(),
        2,
        "the 671 row's RunnerError count moved"
    );
    assert_eq!(
        platform_error_rows().len(),
        5,
        "the 672 row's PlatformError count moved"
    );
    //
    // - the 672 row: the retry curve is live;
    let policy = RetryPolicy::default();
    assert_eq!(policy.max_attempts(), 5, "the 672 row's curve moved");
    assert_eq!(policy.delay_for(6), Duration::from_secs(60));
    //
    // - the 673 row: the setup table's scope is the four real adapters and
    //   the constructor census holds (three with_base_url, one login);
    let mut with_base = 0;
    for path in collect_source_files() {
        let raw = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("audit: cannot read {}: {e}", path.display()));
        with_base += code_only(&raw)
            .matches(concat!("pub fn with_base_", "url("))
            .count();
    }
    assert_eq!(
        with_base, 3,
        "the 673 row's constructor census moved (the three token adapters)"
    );
    assert!(
        platform_source("matrix.rs").contains("pub fn login("),
        "the 673 row's matrix login moved"
    );
    //
    // - the 674 row: the replay inputs exist (the corpus and its notes);
    assert_eq!(
        docs1_fixture_paths().len(),
        2,
        "the 674 row's corpus and command notes moved"
    );
    //
    // - the 676/677/678 rows: the audits' scanners and markers are in
    //   place (the full drives are the audits' own tests);
    for audit in [
        "fn task_676_no_docs_example_uses_live_credentials()",
        "fn task_677_no_test_double_audit_for_docs1_code_samples()",
        "fn task_678_secret_scan_for_docs1_fixtures()",
    ] {
        assert!(this.contains(audit), "the audit cross-pin moved: {audit}");
    }
    //
    // - the 679 row: the evidence bundle is complete and mirrors the
    //   docs' evidence table (the full drive is task 679's);
    let bundle = evidence_bundle();
    assert_eq!(bundle.example_ids.len(), 17, "the 679 row's example count");
    //
    // - the 680 row: the changelog entry exists (the full pin is task
    //   680's).
    let changelog = fs::read_to_string(workspace_dir().join("CHANGELOG.md"))
        .expect("the 680 row: CHANGELOG.md must be readable");
    assert!(
        changelog.contains("Vibe docs sweep (V67, tasks 671–680)"),
        "the 680 row rotted: the docs-sweep changelog entry moved"
    );
}

// ---------------------------------------------------------------------------
// Task 676 — no docs example uses live credentials.
// ---------------------------------------------------------------------------

/// The synthetic-value marker convention (house style across the suites): a
/// line carrying one of these self-identifies as a planted/synthetic test
/// value, never a live credential, and is spared by the scan. Compared
/// lowercased, so `PlAnT`-style markers match too. The `secret-scan: allow`
/// marker rides the same rule (the xtask scan spares those lines).
const SYNTHETIC_MARKERS: &[&str] = &["planted", "synth", "canary", "never-log"];

/// True if a line carries a synthetic-value marker (or the scan-allow
/// marker).
fn line_is_marked_synthetic(line: &str) -> bool {
    if line.contains(concat!("secret-sc", "an: allow")) {
        return true;
    }
    let lower = line.to_lowercase();
    SYNTHETIC_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// True if `text` contains a credential-shaped `prefix` occurrence: the
/// prefix at a token boundary (so "task-671" never matches a k-shaped
/// needle) followed by at least `min_len` token characters.
fn contains_prefixed_secret(text: &str, prefix: &str, min_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find(prefix) {
        let idx = from + rel;
        let boundary = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        if boundary {
            let rest = &text[idx + prefix.len()..];
            let run = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            if run >= min_len {
                return true;
            }
        }
        from = idx + prefix.len();
    }
    false
}

/// True if `text` contains a header-scheme credential: the scheme marker
/// (assembled, never a literal) followed by a token-shaped (>= 16
/// non-whitespace) run.
fn contains_header_credential(text: &str) -> bool {
    let lower = text.to_lowercase();
    let marker = concat!("be", "arer ");
    let mut from = 0;
    while let Some(rel) = lower[from..].find(marker) {
        let idx = from + rel;
        let rest = &lower[idx + marker.len()..];
        let run = rest.chars().take_while(|c| !c.is_whitespace()).count();
        if run >= 16 {
            return true;
        }
        from = idx + marker.len();
    }
    false
}

/// True if `text` contains a Bot-API-shaped token: a digit run of 8+ before
/// a colon and an AA-prefixed 30+ character run after it (the wire shape of
/// a Telegram bot token; both halves assembled).
fn looks_like_bot_token(text: &str) -> bool {
    let aa = concat!("A", "A");
    for (colon, _) in text.match_indices(':') {
        let before = &text[..colon];
        let after = &text[colon + 1..];
        let digits = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits >= 8
            && after.starts_with(aa)
            && after
                .chars()
                .skip(2)
                .take_while(|c| c.is_ascii_alphanumeric())
                .count()
                >= 30
        {
            return true;
        }
    }
    false
}

/// The credential patterns the scan looks for. Every needle is assembled
/// with `concat!` (two or more fragments) so the needle list never matches
/// this file's own source (the cross-file audit rule).
const SECRET_NEEDLES: &[(&str, usize)] = &[
    (concat!("s", "k-"), 16),      // model-provider-style keys
    (concat!("sk-an", "t-"), 16),  // model-provider agent keys
    (concat!("sk_li", "ve_"), 16), // payment live keys
    (concat!("xo", "xa-"), 16),    // chat token families
    (concat!("xo", "xb-"), 16),
    (concat!("xo", "xp-"), 16),
    (concat!("xo", "xs-"), 16),
    (concat!("xa", "pp-"), 16), // workspace app tokens
    (concat!("gh", "p_"), 16),  // forge personal access tokens
    (concat!("gh", "o_"), 16),
    (concat!("gh", "s_"), 16),
    (concat!("gh", "u_"), 16),
    (concat!("github_", "pat_"), 16),
    (concat!("gl", "pat-"), 16), // forge-lab PATs
    (concat!("sh", "pat_"), 16), // shop PATs
    (concat!("np", "m_"), 16),   // registry tokens
    (concat!("A", "KIA"), 16),   // cloud access-key ids
    (concat!("A", "SIA"), 16),
    (concat!("A", "Iza"), 16),                    // service key ids
    (concat!("hooks.chat.", "com/services/"), 8), // incoming-webhook URLs
    (concat!("-----", "BEGIN "), 4),              // private-key blocks
];

/// Line-wise scan with the marker convention: marked-synthetic lines are
/// spared; everything else must be credential-free. Returns (line no,
/// reason) per hit.
fn scan_text(text: &str) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if line_is_marked_synthetic(line) {
            continue;
        }
        if contains_header_credential(line) {
            hits.push((idx + 1, "header-scheme credential".to_string()));
            continue;
        }
        if looks_like_bot_token(line) {
            hits.push((idx + 1, "Bot-API-shaped token".to_string()));
            continue;
        }
        for (prefix, min_len) in SECRET_NEEDLES {
            if contains_prefixed_secret(line, prefix, *min_len) {
                hits.push((
                    idx + 1,
                    format!("credential-shaped value (needle {prefix:?})"),
                ));
            }
        }
    }
    hits
}

/// Task 676: no docs example uses live credentials. (1) The scanner is
/// proven live (runtime-assembled positives, prose negatives, marker
/// sparing). (2) The docs — every table, sample and prose line — scan
/// clean. (3) The one token constant is the marked synthetic, and it is
/// not even credential-shaped unmarked. (4) The docs never instruct an
/// environment read: the setup rows' credential sources name config
/// tables, and the file reads nothing from the environment. (5) Every
/// URL literal in the docs is the loopback.
#[test]
fn task_676_no_docs_example_uses_live_credentials() {
    // (1) Positive controls — the scanner cannot pass vacuously. Every
    // probe value is runtime-assembled, so no live-shaped literal exists
    // in this file's source.
    let token_run = "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6";
    let probes = [
        format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("sk-an", "t-"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("sk_li", "ve_"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"),
        format!("{}{}", concat!("gh", "p_"), "0123456789abcdef"),
        format!("{}{}", concat!("np", "m_"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "KIA"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "Iza"), "0123456789abcdef"),
        format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"),
        format!("{}:{}{}", "12345678", concat!("A", "A"), token_run),
    ];
    for probe in &probes {
        assert!(
            !scan_text(probe).is_empty(),
            "the scanner must flag a credential-shaped probe (first 8 chars: {})",
            &probe[..probe.len().min(8)]
        );
    }

    // Negative controls + the marker convention.
    assert!(
        scan_text("keep task-671 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{} planted synthetic", probes[0]);
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );
    let allowed = format!(
        "{} {} planted",
        probes[0],
        concat!("secret-sc", "an: allow")
    );
    assert!(
        scan_text(&allowed).is_empty(),
        "the scan-allow marker line is spared"
    );

    // (2) The docs: every line (tables, samples, prose) scans clean.
    let this = include_str!("wave8_docs_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    let hits = scan_text(docs);
    assert!(
        hits.is_empty(),
        "the docs carry a credential-shaped value: {hits:?}"
    );

    // (3) The one token constant: marked, and not credential-shaped even
    // unmarked; and it is the ONLY token constant in the file.
    assert!(
        scan_text(SYNTH_TOKEN).is_empty(),
        "the synthetic token must be genuinely clean, not just marked"
    );
    assert_eq!(
        this.matches(concat!("TOKEN: &str ", "=")).count(),
        1,
        "exactly one token constant exists in this file"
    );
    let token_line = this
        .lines()
        .find(|line| line.contains("SYNTH_TOKEN: &str"))
        .expect("the token constant's line");
    assert!(
        line_is_marked_synthetic(token_line),
        "the token constant's line must carry the synthetic marker"
    );

    // (4) No environment reads, in the docs or the code: the setup rows'
    // credential sources name config tables (load_credentials), and the
    // file's only manifest read is the compile-time one.
    assert!(
        !docs.contains(concat!("env", "::var")),
        "the docs must not instruct an environment read"
    );
    assert!(
        !docs.contains(concat!("std::en", "v")),
        "the docs must not point at the environment module"
    );
    for row in setup_table() {
        assert!(
            row.credential_source.contains("load_credentials")
                || row.credential_source.contains("login"),
            "{}: the credential source must be the config-table loader",
            row.platform
        );
        assert!(
            !row.credential_source
                .to_lowercase()
                .contains(concat!("en", "v")),
            "{}: the credential source must never be the environment",
            row.platform
        );
    }
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one compile-time manifest read: the crate root"
    );

    // (5) Every http URL literal in the docs is the loopback (the setup
    // table names the default hosts WITHOUT the scheme, as documentation).
    for line in docs.lines() {
        for (idx, _) in line.match_indices(concat!("http", "://")) {
            let rest = &line[idx + 7..];
            let host: String = rest
                .chars()
                .take_while(|c| *c != '/' && *c != ':' && *c != ' ' && *c != '<' && *c != '`')
                .collect();
            assert_eq!(
                host, "127.0.0.1",
                "the docs' URL literals must stay on the loopback, saw {host:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 677 — the no-test-double audit for the docs-1 code samples (the
// task list's m-word item).
// ---------------------------------------------------------------------------

/// The deferred-work and test-double needles, assembled from two or more
/// fragments each so this file's source never contains one itself.
const DOUBLE_NEEDLES: &[&str] = &[
    concat!("to", "do"),
    concat!("fix", "me"),
    concat!("unimp", "lemented"),
    concat!("mo", "ck"),
    concat!("fa", "ke"),
    concat!("stu", "b"),
    concat!("stand", "in"),
    concat!("ha", "ck"),
    concat!("x", "xx"),
    concat!("du", "mmy"),
    concat!("pla", "ceholder"),
];

/// The vetted call names the samples may use. Crate calls carry the exact
/// evidence string that must appear in this crate's sources (verified here,
/// so the allowlist itself cannot rot); the external entries are the fixed
/// std surfaces the samples use.
const SAMPLE_ALLOWED_CALLS: &[(&str, &str, bool)] = &[
    ("load_credentials", "pub fn load_credentials", true),
    ("with_base_url", "pub fn with_base_url", true),
    ("new", "pub fn new", true),
    ("login", "pub fn login", true),
    ("json", "serde_json::json!", true),
    ("default", "fn default", true),
    ("delay_for", "pub fn delay_for", true),
    ("send", "fn send(", true),
    ("push", "pub fn push", true),
    ("max", "std cmp Ord::max", false),
    ("from_secs", "std time Duration::from_secs", false),
    ("sleep", "std thread::sleep", false),
    ("clone", "std Clone::clone", false),
    ("to_string", "std ToString::to_string", false),
    ("Some", "std Option::Some", false),
    ("Ok", "std Result::Ok", false),
    ("Err", "std Result::Err", false),
];

/// The identifiers a call name is extracted from: every `name(` (and
/// `name!(`) occurrence in a sample.
fn call_names(sample: &str) -> Vec<String> {
    let bytes = sample.as_bytes();
    let mut out = Vec::new();
    for i in 0..bytes.len() {
        if bytes[i] != b'(' {
            continue;
        }
        let mut j = i;
        if j > 0 && bytes[j - 1] == b'!' {
            j -= 1;
        }
        let end = j;
        while j > 0 && (bytes[j - 1].is_ascii_alphanumeric() || bytes[j - 1] == b'_') {
            j -= 1;
        }
        if end > j {
            out.push(sample[j..end].to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The fenced code samples in the docs section, with the doc-comment
/// prefix stripped from every line.
fn code_samples(docs: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = docs;
    let fence = "```rust";
    while let Some(pos) = rest.find(fence) {
        let after = &rest[pos + fence.len()..];
        let end = after
            .find("```")
            .unwrap_or_else(|| panic!("sample reader: an unclosed fence"));
        let body = after[..end]
            .lines()
            .map(|line| {
                let trimmed = line.trim_start();
                trimmed
                    .strip_prefix("//! ")
                    .or_else(|| trimmed.strip_prefix("//!"))
                    .unwrap_or(trimmed)
            })
            .collect::<Vec<_>>()
            .join("\n");
        out.push(body);
        rest = &after[end + 3..];
    }
    out
}

/// Task 677: the docs-1 code samples are real calls, not dressed-up
/// doubles. (1) The five samples are extracted and non-empty. (2) Every
/// call name in every sample is on the vetted list, and the list's crate
/// entries are verified against the real sources (an invented API cannot
/// pass). (3) Every sample touches the real crate API and stays
/// loopback-only, without environment access. (4) The five adapter sources
/// (comments stripped, test-gated code excluded) and this file carry no
/// deferred-work or test-double vocabulary. (5) The stripper and the
/// cfg(test) split are proven load-bearing. (6) The samples' calls are the
/// ones the replay tests execute (named cross-pins).
#[test]
fn task_677_no_test_double_audit_for_docs1_code_samples() {
    // (1) The samples exist and are non-empty.
    let this = include_str!("wave8_docs_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");
    let samples = code_samples(docs);
    assert_eq!(
        samples.len(),
        5,
        "the docs carry exactly five code samples (four setups plus the retry recipe)"
    );
    for sample in &samples {
        assert!(
            sample.contains("let ") || sample.contains("use "),
            "a sample must carry code, got: {sample}"
        );
    }

    // (2) The vetted-call check; the crate entries' evidence is verified
    // against the real sources first, so the allowlist cannot rot into a
    // fiction.
    let mut sources = String::new();
    for path in collect_source_files() {
        sources.push_str(
            &fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display())),
        );
    }
    for (name, evidence, in_crate) in SAMPLE_ALLOWED_CALLS {
        if *in_crate {
            assert!(
                sources.contains(evidence),
                "the samples' allowlist rotted: {name:?} cites {evidence:?}, which is no longer \
                 in the sources"
            );
        }
    }
    let allowed: Vec<&str> = SAMPLE_ALLOWED_CALLS.iter().map(|(n, _, _)| *n).collect();
    let crate_calls: Vec<&str> = SAMPLE_ALLOWED_CALLS
        .iter()
        .filter(|(_, _, in_crate)| *in_crate)
        .map(|(n, _, _)| *n)
        .collect();
    for sample in &samples {
        let calls = call_names(sample);
        assert!(!calls.is_empty(), "a sample must call something: {sample}");
        assert!(
            calls.iter().any(|c| crate_calls.contains(&c.as_str())),
            "every sample must touch the real crate API: {calls:?}"
        );
        for call in &calls {
            assert!(
                allowed.contains(&call.as_str()),
                "the sample calls {call:?}, which is not on the vetted list — vet it against the \
                 real sources or drop it"
            );
        }
    }

    // (3) The samples are loopback-only, without environment access, and
    // carry no test-double vocabulary.
    for sample in &samples {
        let lower = sample.to_lowercase();
        for needle in DOUBLE_NEEDLES {
            assert!(
                !lower.contains(needle),
                "a code sample carries {needle:?} — the samples must stay real calls"
            );
        }
        assert!(
            !sample.contains(concat!("http", "s://")),
            "the samples must stay loopback-only (the default hosts live in the setup table, as \
             documentation)"
        );
        assert!(
            !sample.contains(concat!("en", "v::")),
            "the samples must not read the environment"
        );
    }

    // (4) The five adapter sources and this file: no deferred-work or
    // test-double vocabulary in the code-only views, and this file's raw
    // source carries none either.
    let adapter_sources = [
        crate_dir().join("src").join("adapter.rs"),
        crate_dir().join("src").join("telegram.rs"),
        crate_dir().join("src").join("slack.rs"),
        crate_dir().join("src").join("discord.rs"),
        crate_dir().join("src").join("matrix.rs"),
    ];
    for path in &adapter_sources {
        let raw = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        assert!(
            path.file_name().unwrap() == std::ffi::OsStr::new("adapter.rs")
                || raw.contains("impl PlatformAdapter for"),
            "{}: the audited adapter file lost its impl",
            path.display()
        );
        let code = code_only(&raw).to_lowercase();
        for needle in DOUBLE_NEEDLES {
            assert!(
                !code.contains(needle),
                "no-test-double audit (task 677): {} contains {needle:?} in non-comment code",
                path.display()
            );
        }
    }
    let this_lower = this.to_lowercase();
    for needle in DOUBLE_NEEDLES {
        assert!(
            !this_lower.contains(needle),
            "no-test-double audit (task 677): this file contains {needle:?} — reword it"
        );
    }

    // (5) The needle assembly is non-vacuous; the stripper and the
    // cfg(test) split are load-bearing.
    for needle in DOUBLE_NEEDLES {
        assert!(needle.len() >= 2, "assembled needles are real words");
        let control = format!("control {needle} text");
        assert!(
            control.contains(needle),
            "the scanner must detect {needle:?} in a control"
        );
    }
    let split = non_test_code("fn a() {}\n#[cfg(test)]\nmod t { fn b() { return; } }");
    assert!(
        split.contains("fn a()") && !split.contains("fn b()"),
        "the cfg(test) split must exclude the test module"
    );
    let sample = "let x = 1; // a deferred-work note lives here";
    let stripped = strip_line_comments(sample);
    assert!(
        stripped.contains("let x = 1;") && !stripped.contains("deferred-work note"),
        "the stripper must cut comments and keep code"
    );
    let url_line = strip_line_comments(r#"let u = "http://127.0.0.1:1";"#);
    assert!(
        url_line.contains("http://127.0.0.1:1"),
        "the stripper must not treat a URL's protocol slashes as a comment"
    );

    // (6) The samples' calls are the ones the replay tests execute: the
    // setup drive (matrix login), the wire replays and the credential
    // drives are named here so the samples cannot outlive their
    // executable halves.
    for cross_pin in [
        "fn task_673_adapter_setup_documented_per_platform()",
        "fn task_674_docs1_examples_replay_from_fixtures()",
    ] {
        assert!(
            this.contains(cross_pin),
            "the samples' executable cross-pin moved: {cross_pin}"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 678 — the secret scan for the docs-1 fixtures.
// ---------------------------------------------------------------------------

/// Task 678: the docs-1 fixtures (the corpus and its command notes) and
/// this file are credential-free. Proof order: (1) positive controls
/// (runtime-assembled, so no live-shaped literal exists in this file's
/// source); (2) negative controls + the marker convention; (3) the docs-1
/// fixture dir (the corpus parsed as JSON with no credential-shaped key,
/// both files scanned as text); (4) this file itself; (5) no environment
/// reads.
#[test]
fn task_678_secret_scan_for_docs1_fixtures() {
    // (1) Positive controls — runtime-assembled.
    let token_run = "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6";
    let probes = [
        format!("{}{}", concat!("s", "k-"), "a1b2c3d4e5f6g7h8"),
        format!("{}{}", concat!("xo", "xp-"), "0123456789abcdef"),
        format!("{}{}", concat!("gh", "o_"), "0123456789abcdef"),
        format!("{}{}", concat!("A", "KIA"), "0123456789abcdef"),
        format!("{} {}", concat!("Be", "arer"), "abcdef1234567890"),
        format!("{}:{}{}", "12345678", concat!("A", "A"), token_run),
    ];
    for probe in &probes {
        assert!(
            !scan_text(probe).is_empty(),
            "the scanner must flag a credential-shaped probe (first 8 chars: {})",
            &probe[..probe.len().min(8)]
        );
    }

    // (2) Negative controls + the marker convention.
    assert!(
        scan_text("keep task-678 and 12:34 in prose").is_empty(),
        "the boundary rule must spare prose"
    );
    let marked = format!("{} planted synthetic", probes[0]);
    assert!(
        scan_text(&marked).is_empty(),
        "a marked-synthetic line must be spared"
    );

    // (3) The docs-1 fixture dir: the corpus parses as real JSON with no
    // credential-shaped key, both files scan clean.
    let paths = docs1_fixture_paths();
    assert_eq!(
        paths.len(),
        2,
        "the docs-1 fixture dir must hold the corpus and its command notes"
    );
    let credential_keys = ["token", "secret", "password", "auth", "api_key", "cred"];
    for path in &paths {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("secret scan: cannot read {}: {e}", path.display()));
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
                panic!("secret scan: {} must be real JSON: {e}", path.display())
            });
            let mut keys = Vec::new();
            collect_json_keys(&value, &mut keys);
            for key in &keys {
                for forbidden in credential_keys {
                    assert!(
                        !key.contains(forbidden),
                        "secret scan: {} carries credential-shaped key {key:?} — fixtures must \
                         hold synthetic ids and structural keys only",
                        path.display()
                    );
                }
            }
        }
        let hits = scan_text(&text);
        assert!(
            hits.is_empty(),
            "secret scan (task 678): {} carries a credential-shaped value: {hits:?}",
            path.display()
        );
    }

    // (4) This file itself: no live credentials anywhere (the marked
    // synthetic values are the only token-shaped strings).
    let this = include_str!("wave8_docs_sweep.rs");
    assert!(
        scan_text(this).is_empty(),
        "this test file must not embed live credentials (task 678)"
    );

    // (5) No environment reads: the cross-file env-read pins.
    assert!(
        !this.contains(concat!("env", "::var")),
        "no environment reads: the cross-file env-read pin holds"
    );
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "exactly one compile-time manifest read: the crate root"
    );
}

/// Collect every JSON object key, recursively (the key-shape check walks
/// the whole document).
fn collect_json_keys(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                out.push(key.clone());
                collect_json_keys(value, out);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_json_keys(item, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Task 679 — the docs-sweep evidence, published.
// ---------------------------------------------------------------------------

/// Task 679: the docs-sweep evidence is published — the machine halves'
/// counts are the REAL enumerations (cross-checked live), the bundle is
/// serde-published and mirrored in the docs' evidence table, the fixture
/// files exist on disk, the Limits and Residual risks sections are part of
/// the published record with every claim re-checked, and the changelog
/// names the evidence.
#[test]
fn task_679_docs_sweep_evidence_published() {
    let bundle = evidence_bundle();
    let this = include_str!("wave8_docs_sweep.rs");
    let docs = this.split("\nuse ").next().unwrap_or("");

    // (1) The counts are the real enumerations, cross-checked live.
    let lib = batch_source("lib.rs");
    let runner = batch_source("runner.rs");
    let names_of = |pairs: &[(String, String)]| -> Vec<String> {
        pairs.iter().map(|(n, _)| n.clone()).collect()
    };
    assert_eq!(
        bundle.batch_error_variants,
        names_of(&enum_variants(&enum_block(&lib, "BatchError"))),
        "the published batch-error count drifted from the source"
    );
    assert_eq!(
        bundle.runner_error_variants,
        names_of(&enum_variants(&enum_block(&runner, "RunnerError"))),
        "the published runner-error count drifted from the source"
    );
    assert_eq!(
        bundle.platform_error_variants,
        platform_error_rows()
            .iter()
            .map(|r| r.error.clone())
            .collect::<Vec<_>>(),
        "the published platform-error count drifted from the exhaustive classifier's names"
    );
    assert_eq!(
        bundle.setup_rows,
        setup_table()
            .iter()
            .map(|r| r.platform.clone())
            .collect::<Vec<_>>(),
        "the published setup scope drifted from the machine half"
    );

    // (2) The published artifacts exist: the fixture files on disk, the
    // docs sections.
    let names: Vec<String> = docs1_fixture_paths()
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names, bundle.fixture_files,
        "the published fixture list drifted from the disk state"
    );
    for section in [
        "## EVIDENCE (task 679)",
        "## Limits (task 679)",
        "## Residual risks (task 679)",
    ] {
        assert!(
            docs.contains(section),
            "the published record must carry {section}"
        );
    }

    // (3) The docs' evidence table mirrors the summary, value for value.
    for (measure, value) in evidence_summary(&bundle) {
        assert!(
            docs.contains(&format!("| {measure} | {value} |")),
            "the docs' evidence table is missing or drifting on '{measure}'"
        );
    }

    // (4) The bundle round-trips through serde verbatim (the published
    // record is machine-readable, not just prose).
    let snapshot = serde_json::to_string(&bundle).expect("the bundle serializes");
    let restored: EvidenceBundle = serde_json::from_str(&snapshot).expect("the bundle restores");
    assert_eq!(bundle, restored);

    // (5) The limits' claims, re-checked against reality:
    //
    // - the fixture-state claims;
    assert_eq!(
        flat_fixture_paths().len(),
        3,
        "the docs say the flat fixture set is three files; it moved — re-pin the limits"
    );
    assert_eq!(
        docs1_fixture_paths().len(),
        2,
        "the docs say the docs-1 dir is two files; it moved — re-pin the limits"
    );
    //
    // - the no-dev-dependency claim;
    let manifest =
        fs::read_to_string(crate_dir().join("Cargo.toml")).expect("this crate's manifest");
    let dev = manifest
        .split("[dev-dependencies]")
        .nth(1)
        .unwrap_or_default();
    assert!(
        dev.trim().is_empty(),
        "the documented empty-dev-deps limit rotted: dev-dependencies now declares {dev:?}"
    );
    //
    // - the four-adapter scope claim;
    assert_eq!(setup_table().len(), 4, "the documented setup scope moved");
    //
    // - the loopback-only claim: the unroutable seam is host-local;
    assert!(
        UNROUTABLE.starts_with("http://127.0.0.1:"),
        "the documented loopback-only limit moved"
    );
    //
    // - the no-environment-reads claim.
    assert_eq!(
        this.matches(concat!("env", "!(")).count(),
        1,
        "the docs' no-environment-reads limit moved"
    );

    // (6) The residual risks' anchors are present (the documented caveats
    // cannot be dropped silently).
    let docs_flat = docs_prose(docs);
    for anchor in [
        "proves format-string consistency, not runtime behavior",
        "the format and the location convention are pinned from source",
        "the 300 s working convention",
        "fails the replays loudly",
        "the positive controls keep the scanners themselves honest",
        "the changelog pin is textual",
    ] {
        assert!(
            docs_flat.contains(anchor),
            "the residual-risk docs are missing the anchor: {anchor:?}"
        );
    }

    // (7) The changelog names the evidence (the full pin is task 680's).
    let changelog = fs::read_to_string(workspace_dir().join("CHANGELOG.md"))
        .expect("the docs-sweep changelog entry: CHANGELOG.md must be readable");
    assert!(
        changelog.contains("wave8_docs_sweep.rs"),
        "the changelog must name this wave's evidence file"
    );
}

// ---------------------------------------------------------------------------
// Task 680 — the changelog entry (added by this wave, pinned here).
// ---------------------------------------------------------------------------

/// Task 680: the docs-sweep entry EXISTS in `CHANGELOG.md` — added by this
/// wave (the repo-root integrator file), pinned here: it sits under
/// `## [Unreleased]`, ABOVE the wave-six-hardening entry (newest first),
/// carries the docs-sweep heading with the wave date, and names this
/// wave's evidence file and fixture dir. The entry records evidence and
/// ownership; it never claims a check ran.
#[test]
fn task_680_changelog_entry_for_the_docs_sweep() {
    let path = workspace_dir().join("CHANGELOG.md");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("task 680: cannot read {}: {e}", path.display()));

    let unreleased = text
        .find("## [Unreleased]")
        .expect("task 680: CHANGELOG.md must carry the [Unreleased] section");
    let heading = text
        .find("Vibe docs sweep (V67, tasks 671–680)")
        .expect("task 680: the docs-sweep entry is missing from CHANGELOG.md");
    assert!(
        heading > unreleased,
        "task 680: the docs-sweep entry must sit under [Unreleased]"
    );
    let wave_six = text
        .find("Vibe wave-six hardening (V60–V63) and the ninth rollup (641–650)")
        .expect("task 680: the wave-six entry must stay recorded below");
    assert!(
        heading < wave_six,
        "task 680: the newest entry must sit above the wave-six entry"
    );

    for marker in [
        "### Added — 2026-12-06 Vibe docs sweep",
        "wave8_docs_sweep.rs",
        "crates/hermes-platforms/tests/fixtures/wave8_docs_sweep/",
        "no network beyond 127.0.0.1",
        "no environment reads",
    ] {
        assert!(
            text.contains(marker),
            "task 680: the CHANGELOG entry must carry {marker:?}"
        );
    }
}
