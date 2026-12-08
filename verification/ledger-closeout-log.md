# Ledger closeout log

Branch: `agent/buffy/closeout-1`, cut from `origin/main` at `2902595`
(2026-12-08). Owner: Buffy. Execution disabled per `RULES.md` §0.1.
PR: #479.

## Verified starting state

`tools/port_status.json` on the branch base had 18,093 rows:

| Status | Rows |
|---|---:|
| done | 81 |
| partial | 137 |
| missing | 17,875 |
| open (partial + missing) | 18,012 |

Strict completion from `port_status.json` was 81/18,093 = **0.45%**.
`CONVERSION-LEDGER.md` still reads 68/18,093 (0.38%) because the generated
file was not regenerated after the last port wave. The prompt's figure of
17,920 missing + 105 partial = 18,025 open was stale by 13 newly done rows
and 32 newly partial rows.

## Batch 1 result

Rows closed: **4**. Rows remaining open: **18,008**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.build_info` | 6 | #479 | buffy/port |
| `hermes_cli.secret_prompt` | 139 | #479 | buffy/port |
| `hermes_cli.__init__` | 76 | #479 | buffy/port |
| `hermes_cli.lifecycle` | 115 | #479 | buffy/port |

After this batch `tools/port_status.json` has 85 done, 133 partial, 17,875
missing. Strict: 85/18,093 = **0.47%**. Ledger header not regenerated.

The batch is 2 rows, not 50. A 50-row batch was not constructible: see
blockers 1-3.

## What changed

- `hermes_cli.build_info`: added the a6d60ed `get_code_identity` shim
  (`sha`/`short_sha`/`version` None, `source` `"unknown"`, for both `refresh`
  values). The older `.hermes_build_sha` readers stay as an internal extra
  surface for `hermes dump`; the shim is the current upstream module.
- `hermes_cli.secret_prompt`: added the POSIX key-sequence folder from
  `_posix_key_reader`: CSI and SS3 tails, the Linux-console `ESC [ [ A` form,
  a lone Escape, and truncated sequences returning control characters to the
  queue so Ctrl-C/Enter/EOF still act. Raw-mode reads now go through it.
- `hermes_cli.__init__`: release date advanced to `2026.9.24`; the lazy
  `__version__` stamp read is `install_version_at` (BOM-tolerant
  `baseVersion`, `0.0.0` on missing or malformed stamp). `_ensure_utf8` is
  documented as not applicable: Rust strings and stdout are UTF-8.
- `hermes_cli.lifecycle`: safe-worker gate seam (invoke_hook/has_hook
  short-circuit, hook_known_unused true); async `ainvoke_hook` with an async
  plugin seam; `hook_known_unused` over the 14-hook HANDLED_HOOKS set;
  `session_end_messages` display-text extraction.
- Parity tests: 1 identity shim, 2 key-folding (7 upstream token cases), 4
  package/version, 4 lifecycle (safe mode, unused hooks, async, messages).

## Skip log

Rule 2 skips rows named by an open PR or claimed by Vibe-2.

| Row(s) | LOC | Reason |
|---|---:|---|
| `utils.spill_safety` | 92 | Named by open PR #256, branch `agent/port/utils-spill-urls-path`. |
| `utils.urls` | 70 | Named by open PR #256. |
| `utils.path_safety` | 30 | Named by open PR #256. |
| `hermes_cli.managed_scope` | 197 | Rust port lives in `crates/hermes-agent/src/managed_scope.rs`; `hermes-agent` is outside the Port driver path (`ASSIGNMENTS.md` gives its loop/turn/event paths to Vibe-2), so re-certifying it here would be a §10 path violation. |

Open-PR sweep: `gh pr list --state open --limit 500` returned 164 open PRs.
All rows named by those titles are skipped, including
`Port: utils.spill_safety, utils.urls, utils.path_safety at a6d60ed` (#256),
`Port: P3 sizefmt and fs_utils at a6d60ed`, and the per-row
`loop <lane>:` / `batch-N row:` PRs. `agents/vibe-2.md` claims task boxes
(W0-W64), not ledger keys; its open PRs are covered by the same open-PR sweep.
`hermes_cli.build_info` and `hermes_cli.secret_prompt` are not named by any
open PR.

## Blockers

1. **The three remaining `utils.*` rows are owned by open PR #256.**
   `crates/hermes-utils` is otherwise fully done at this pin.
2. **The next-smallest rows are not dependency-safe.** Rows at 6-8 LOC are
   TypeScript desktop files (`ts:apps.desktop.*`) or Python package facades
   such as `gateway.platforms.__init__` and `speech.voice.__init__`. Those
   facades re-export adapters (`BasePlatformAdapter`, `MessageEvent`,
   `SendResult`) that do not exist in Rust yet. Writing an empty Rust facade
   or re-exporting invented names is a stub, which `RULES.md` "No mock code"
   forbids.
3. **The remaining partial rows split into two groups.**
   - `hermes-cli` seams still open in this lane: `cli_output` (86),
     `toolset_validation` (180), and the `dashboard_auth.*` family. Each needs
     its own seam work; they are queued, not impossible.
   - 137 rows total are partial; the rest sit in `hermes-agent`,
     `hermes-tools`, `hermes-gateway`, and `hermes-providers`, assigned to
     Vibe-2, OpenCode-1, OpenCode-2, and Hermes. Buffy editing them is a
     `RULES.md` §10 path violation.
4. **A 50-row batch is still not constructible.** 18,008 open rows at 50 rows
   per PR would require 361 PRs; Buffy may not merge them (task rule 6), so
   the 100.00% stop condition needs other integrators and many sessions.
5. **The final ledger step is forbidden in this environment.** `RULES.md` §0.1
   forbids `cargo`, `xtask`, scripts, and binaries. The task allows
   `cargo run -q -p xtask -- ledger` as an exception, but `RULES.md` §0.1
   states it overrides every task instruction. The ledger was not regenerated
   and its header was not hand-edited.

## Not done

- No `tools/inventory.json` or `CONVERSION-LEDGER.md` edits.
- No count-pin changes without CI proof.
- 18,008 rows remain open.

## Batch 1 addendum: a6d60ed re-certification

Rows closed: **2**. Rows remaining open: **18,006**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.cli_output` | 86 | #479 | buffy/port |
| `hermes_cli.toolset_validation` | 180 | #479 | buffy/port |

`tools/port_status.json` now has 87 done, 131 partial, 17,875 missing.
Strict: 87/18,093 = **0.48%**.

- `cli_output`: added `print_truncated` / `truncated_line` (exact
  `cli.shared.n_more` / `more_not_shown` English strings, optional hint,
  U+2026 ellipsis) and `prompt_yes_no_localized` (catalog hint, localized
  affirmative initial beside English `y`, empty-initial arm) with the
  interactive `prompt_yes_no`.
- `toolset_validation`: full a6d60ed module — `parse_platform_toolsets_value`
  (list passthrough; Python list-literal parsing with `str()` element
  stringification for str/int/float/True/False/None), the platform default
  table with `whatsapp_cloud -> hermes-whatsapp` folding, per-platform
  invalid/null/scalar fallback warnings, per-platform empty and
  no-valid-toolsets warnings, platform-scope warnings, and the global
  zero-valid net. Plugin bundle / registry lookups cross as injected closures
  because those registry rows are not ported in this crate.
- Tests: 13 upstream oracles plus parse, type-name, exact-text, bundle, and
  localized yes/no / truncation cases.

Seam noted in code: nested list/dict literals in a saved string value are
rejected instead of `str()`-ed. No other divergence.

## Batch 1 addendum 2: dashboard_auth facade and ws tickets

Rows closed: **2**. Rows remaining open: **18,004**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.__init__` | 34 | #479 | buffy/port |
| `hermes_cli.dashboard_auth.ws_tickets` | 102 | #479 | buffy/port |

`tools/port_status.json` now has 89 done, 129 partial, 17,875 missing.
Strict: 89/18,093 = **0.49%**.

- `__init__`: added the upstream `__all__` re-exports from `base` and
  `registry`, including the new `list_interactive_providers`.
- `ws_tickets`: added `mint_ticket_at_full` with upstream's `issuer` and
  `extra` keyword surface; `extra` merges over the base identity and a
  non-empty `issuer` wins last, exactly like `{**base, **(extra or {})}`.
- `registry` stays partial: `list_interactive_providers` and the exact
  merge/restore contract are in, but upstream's `scope=None` resolves to the
  current `hermes_home_key()` overlay, and that helper is an unported
  `hermes_constants` row. This port takes a resolved scope and documents the
  seam.
- Tests: interactive-login filtering (headless provider excluded), facade
  re-export use, `extra` override, issuer precedence/omission.

## Batch 1 addendum 3: audit and prefix

Rows closed: **2**. Rows remaining open: **18,002**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.audit` | 116 | #479 | buffy/port |
| `hermes_cli.dashboard_auth.prefix` | 137 | #479 | buffy/port |

`tools/port_status.json` now has 91 done, 127 partial, 17,875 missing.
Strict: 91/18,093 = **0.50%**.

- `audit`: bounded every field at 256 chars including nested objects/arrays,
  added the 5MB/3-backup rotation (the agent.log convention), and the
  `session_rejected` / `peer_control` events.
- `prefix`: rejects backslashes in prefixes/URLs (upstream's `_REJECT_CHARS`)
  and carries the `listener_public_url` tier, authoritative even when empty.
- Tests: nested/list truncation, rotation chain (`.1`->`.2`->`.3`), new event
  values, backslash rejection, listener precedence.

## Batch 1 addendum 4: refresh single-flight

Rows closed: **1**. Rows remaining open: **18,001**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.refresh_singleflight` | 136 | #479 | buffy/port |

`tools/port_status.json` now has 92 done, 126 partial, 17,875 missing.
Strict: 92/18,093 = **0.51%**.

- `refresh_singleflight`: added the `generation` counter bumped by `forget`,
  the bidirectional rotation-chain cache eviction, and the
  `refresh_reuse_detection` cache gate (successes only; dead tokens always
  cache). Non-cached outcomes let the next waiter run its own provider call,
  matching upstream's per-caller check under `flight.lock`.
- `base`: added the `refresh_reuse_detection` trait default (True).
- Tests: no success replay when detection is disabled, dead-token caching
  with detection disabled, and forgetting either end of the rotation chain.

## Batch 1 addendum 5: base and request_utils

Rows closed: **2**. Rows remaining open: **17,999**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.base` | 195 | #479 | buffy/port |
| `hermes_cli.dashboard_auth.request_utils` | 169 | #479 | buffy/port |

`tools/port_status.json` now has 94 done, 124 partial, 17,875 missing.
Strict: 94/18,093 = **0.52%**.

- `base`: added `Session.issuer` (empty for non-federated providers),
  `supports_peer_pass` (default false), the `verify_peer_pass` seam (default
  fails loudly, `Ok(None)` is a non-match, `Err` only an outage), and the
  `revoke_access_session` best-effort no-op hook.
- `request_utils`: `client_ip` now takes only the ASGI peer (no spoofable
  `X-Forwarded-For`); added `is_same_origin_path` (backslash/control forms
  browsers normalise into `//`), the `cookie_origin_is_allowed` gate over
  `CookieOriginRequest` with Fetch Metadata first and authority fallback
  (public URL, else request URL), and `_http_origin` validation (scheme,
  userinfo, path, port, IPv6). The `_is_accepted_host` import crosses as an
  injected predicate.
- Tests: peer-only client_ip, backslash/tab/CR redirects, Fetch Metadata
  same-origin/cross-site/duplicate, authority fallback, no-Origin native
  shapes, bound-host guard, and malformed-origin rejections including IPv6.

## Batch 1 addendum 6: cookies

Rows closed: **1**. Rows remaining open: **17,998**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.cookies` | 258 | #479 | buffy/port |

`tools/port_status.json` now has 95 done, 123 partial, 17,875 missing.
Strict: 95/18,093 = **0.53%**.

- `cookies`: every setter/reader/clear is now gateway-scoped
  (`gateway_cookie_name`), the Webapp sign-in binding
  (`hermes_webapp_signin`) rides beside the session cookies with the RT
  Max-Age, HTTPS readers accept only the `__Host-`/`__Secure-` name the
  setter writes for that deploy shape (planted bare or alternate-prefix
  names are ignored), HTTP readers keep trying all variants, and PKCE
  parsing accepts padded base64url JSON and `str()`-converts decoded
  values.
- Tests: gateway suffix isolation across set/clear/read, Webapp binding
  round trip and cross-gateway rejection, HTTPS-only reader acceptance
  versus HTTP fallback, and padded base64url round trip.
- Divergence: JSON array/object values in a PKCE payload use serde_json's
  compact display instead of Python `repr`; upstream only ever packs
  strings.

## Batch 1 addendum 7: middleware

Rows closed: **1**. Rows remaining open: **17,997**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.middleware` | 385 | #479 | buffy/port |

`tools/port_status.json` now has 96 done, 122 partial, 17,875 missing.
Strict: 96/18,093 = **0.53%**.

- `middleware`: added the exact page-icon and saved-gateway OAuth callback
  public paths; plugin-activation and token/native-principal passthroughs;
  the cookie-write refusal table (own-origin and browser-declared other-page,
  including cookie-consuming logout); the deployment session-token header
  arm when no cookie exists; Webapp sign-in binding rejection; provider-hint
  propagation; and `peek_session_decision` with no gate side effects.
- The unported `webapp_sign_in`, `plugin_activation` and `web_server_surface`
  rows cross as injected booleans on `GateInputs` / `PeekInputs`.
- Tests: branch order, all new bypass arms, Fetch Metadata parsing, write
  refusal matrix, logout ordering, session-token vs auto-SSO, Webapp signed
  out, hint propagation, and peek decisions.

## Batch 1 addendum 8: login_page render surface

Rows closed: **1**. Rows remaining open: **17,996**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.dashboard_auth.login_page` | 609 | #479 | buffy/port |

`tools/port_status.json` now has 97 done, 121 partial, 17,875 missing.
Strict: 97/18,093 = **0.54%**.

- `login_page`: carried the full upstream templates byte-for-byte (login,
  notice, empty, token-mode, private-launch, native-done), the password
  form + delegated submit script, reverse-proxy `data-prefix` injection,
  OAuth anchors with escaped `next`, and the native provider chooser using
  Python `urlencode` (`quote_plus`) semantics.
- Tests: empty roster, provisioned-only token mode, escaped OAuth anchor,
  password form/script-once, native chooser re-entry, and notice headings.
- Verification: Ubuntu was green through `18fce6a` (base, request_utils,
  cookies, middleware). GitHub Actions had not created a run for the
  login_page head `b20abd3` when this batch stopped, so login_page is
  committed but not CI-verified yet.

## Open-row blockers (not closed)

These rows are open with a concrete blocker, per the closeout rules:

- `hermes_cli.dashboard_auth.registry` (114 LOC): upstream `scope=None`
  resolves through `hermes_home_key` / `normalize_scope` from
  `hermes_constants`, and storage is the shared `ProviderRegistry`.
  Neither helper exists in the Rust `hermes-constants` crate (only home
  resolution), and that crate is INACTIVE under `ASSIGNMENTS.md`. Porting
  the helpers here would duplicate an unported row; this lane did not.
- `hermes_cli.managed_scope` (197 LOC): the existing Rust port lives in
  `crates/hermes-agent/src/managed_scope.rs`, which is outside this lane's
  `crates/hermes-cli/**` ownership, and it lacks a6d60ed's
  `pinned_terminal_backend`, strict loaders and config-backend gate.
- `hermes_cli.main` (3,322 LOC): the command tree / TUI surface is frozen
  under `ASSIGNMENTS.md` and is not a leaf port.

## Deferred checks

`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test -p hermes-cli`, `cargo run -q -p xtask -- ledger` — deferred,
agent execution disabled.

## Main ledger refresh entry (merged from main)

| 2026-12-08T18:08:56Z | status-closeout-33 | 29 | PR #565 | done |

## Batch 1 addendum 9: config key notices and gateway timeout budgets

Rows closed: **2**. Rows remaining open: **17,965**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.config_key_notices` | 17 | #479 | buffy/port |
| `hermes_cli.gateway_migrate_backends_timeouts` | 19 | #479 | buffy/port |

`tools/port_status.json` now has 128 done, 121 partial, 17,844 missing.
Strict: 128/18,093 = **0.71%**.

- `config_key_notices`: ported `unknown_subkey_refusal` with the exact
  refusal line, Python-truthy suggestion hint, and forced-write footer; 3
  upstream-derived tests cover no suggestion, suggestion, and empty hint.
- `gateway_migrate_backends_timeouts`: ported the three shared f64 budgets
  as one leaf so plan/host/apply read the same values; 2 tests pin exact
  values and their ordering.
- Verification: pushed on PR #479; Ubuntu/macOS CI on the exact head is
  pending. Ledger regeneration is deferred to the final closeout step.
- Skipped rows named by open PRs: `utils.urls`, `utils.path_safety`,
  `utils.spill_safety` are claimed by an open port PR, so this lane did not
  duplicate them.

## Batch 1 addendum 10: CLI wrap, replay gap, and plugin compat

Rows closed: **3**. Rows remaining open: **17,962**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.cli_tui_wrap` | 20 | #479 | buffy/port |
| `hermes_cli.gateway_replay_gap` | 32 | #479 | buffy/port |
| `hermes_cli.plugin_compat` | 22 | #479 | buffy/port |

`tools/port_status.json` now has 131 done, 121 partial, 17,841 missing.
Strict: 131/18,093 = **0.72%**.

- `cli_tui_wrap`: ported the two row wrappers; tests pin index propagation,
  the `subsequent_indent` keyword, and first-prefix-only application.
- `gateway_replay_gap`: ported `pending_status`, `settled`, and `owed_reply`;
  tests pin admission matching, non-string statuses, terminal outcomes, exact
  prefix splicing, and the `[output resumed]` fallback.
- `plugin_compat`: ported the frozen inert exports; tests pin empty reports,
  always-true removal, and empty summary lines.
- Verification: login_page is Ubuntu-green on `226d08f`. These three rows
  are pushed on PR #479 and await a run on the new head; ledger regeneration
  is deferred to the final closeout step.

## Batch 1 addendum 11: platform registry

Rows closed: **1**. Rows remaining open: **17,961**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.platforms` | 61 | #479 | buffy/port |

`tools/port_status.json` now has 132 done, 121 partial, 17,840 missing.
Strict: 132/18,093 = **0.73%**.

- `platforms`: ported the ordered 14-entry builtin registry with exact
  labels/toolsets, builtin-first label lookup, the gateway plugin label seam
  (`emoji + two spaces + label`), and duplicate-suppressing merge where
  plugins append with `hermes-<name>`.
- 5 derived tests pin order, metadata, fallback, plugin labels, builtin
  precedence, and duplicate suppression.
- Verification: pushed on PR #479; CI on the exact head is queued. Ledger
  regeneration is deferred to the final closeout step.

## Batch 1 addendum 12: profile slots and shared-profile advisory

Rows closed: **2**. Rows remaining open: **17,959**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.models_profile_cache` | 32 | #479 | buffy/port |
| `hermes_cli.shared_profile_warning` | 24 | #479 | buffy/port |

`tools/port_status.json` now has 134 done, 121 partial, 17,838 missing.
Strict: 134/18,093 = **0.74%**.

- `models_profile_cache`: ported launch vs routed slot isolation as
  `ProfileSlots`; the caller supplies the active override and home key. Tests
  pin cold defaults, per-home isolation, launch isolation, and per-attribute
  isolation.
- `shared_profile_warning`: ported the verified-entry decision with injected
  install id/home key and the exact advisory text. Tests pin another install,
  same install, different home, empty/missing ids, missing home, and an
  arbitrary matching entry.
- Verification: `0ce6842` is Ubuntu-green (fmt, clippy, tests). These two rows
  are pushed on PR #479 and need a run on the new head. Ledger regeneration is
  deferred to the final closeout step.

## Batch 1 addendum 13: host gateway cleanup

Rows closed: **1**. Rows remaining open: **17,958**.

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.gateway_host_record` | 32 | #479 | buffy/port |

`tools/port_status.json` now has 135 done, 121 partial, 17,837 missing.
Strict: 135/18,093 = **0.75%**.

- `gateway_host_record`: ported the dead-rendezvous retraction and memoized
  probe invalidation as optional callbacks; a missing callback models the
  import-failure arm and an `Err` models a raised exception, both fail-open.
- 3 derived tests pin the `gateway` role, the boolean result, error handling,
  missing seams, and the probe callback.
- Verification: `44b1c5d` is Ubuntu-green (fmt, clippy, tests). This row is
  pushed on PR #479 and needs a run on the new head. Ledger regeneration is
  deferred to the final closeout step.

## Batch 1 addendum 14: empty package markers (50 rows)

Rows closed: **50**. Rows remaining open: **17908** (17787 missing + 121 partial).

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `evals.__init__` | 0 | #479 | buffy/port |
| `evals.codebase_navigability.__init__` | 0 | #479 | buffy/port |
| `evals.postmortem.__init__` | 0 | #479 | buffy/port |
| `evals.postmortem.forensics.__init__` | 0 | #479 | buffy/port |
| `evals.postmortem.live_ab.__init__` | 0 | #479 | buffy/port |
| `evals.postmortem.review_probes.__init__` | 0 | #479 | buffy/port |
| `evals.postmortem.tests.__init__` | 0 | #479 | buffy/port |
| `optional-skills.creative.pixel-art.scripts.__init__` | 0 | #479 | buffy/port |
| `tests.__init__` | 0 | #479 | buffy/port |
| `tests.acp_adapter.__init__` | 0 | #479 | buffy/port |
| `tests.agent.__init__` | 0 | #479 | buffy/port |
| `tests.agent.checkpoints.__init__` | 0 | #479 | buffy/port |
| `tests.agent.prompt_cache_lifecycle.__init__` | 0 | #479 | buffy/port |
| `tests.agent.redaction.__init__` | 0 | #479 | buffy/port |
| `tests.agent.subagents.__init__` | 0 | #479 | buffy/port |
| `tests.agent.transports.__init__` | 0 | #479 | buffy/port |
| `tests.approval.__init__` | 0 | #479 | buffy/port |
| `tests.bots.__init__` | 0 | #479 | buffy/port |
| `tests.bots.desktop.__init__` | 0 | #479 | buffy/port |
| `tests.browser.__init__` | 0 | #479 | buffy/port |
| `tests.conformance.__init__` | 0 | #479 | buffy/port |
| `tests.conformance.persistence.__init__` | 0 | #479 | buffy/port |
| `tests.contracts._reference.core.__init__` | 0 | #479 | buffy/port |
| `tests.cron.__init__` | 0 | #479 | buffy/port |
| `tests.docker.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.chaos.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.cli_tmux.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.compaction.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.dashboard.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.delivery.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.history.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.kanban.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.live.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.mcp_plugins.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.parity.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.platforms.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.providers.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.security.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.serve_ownership.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.sqlite.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.tenancy.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.terminal.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.tui_pty.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.upgrade.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.upgrade.git.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.upgrade.handoff.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.upgrade.hosts.__init__` | 0 | #479 | buffy/port |
| `tests.e2e.core.upgrade.network.__init__` | 0 | #479 | buffy/port |

`tools/port_status.json` now has 185 done, 121 partial, 17787 missing.
Strict: 185/18,093 = **1.02%**.

- All 50 upstream `__init__.py` files are byte-empty at a6d60ed (`wc -c` = 0); no runtime behavior, API, or test surface exists to port, so no Rust stub is added.
- Verification: static file-size checks only; no code changed. Ledger regeneration deferred to the final closeout step.
