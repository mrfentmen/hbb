| 2026-12-08T18:08:56Z | status-closeout-33 | 29 | PR #565 | done |

## Batch 2 addendum 1: empty package markers (50 rows)

Rows closed: **50**. Rows remaining open: **17933** (17796 missing + 137 partial).

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `tests.e2e.core.upgrade.pm.__init__` | 0 | #741 | buffy/port |
| `tests.e2e.core.windows_update.__init__` | 0 | #741 | buffy/port |
| `tests.e2e.core.windows.__init__` | 0 | #741 | buffy/port |
| `tests.evals.__init__` | 0 | #741 | buffy/port |
| `tests.fakes.platforms.__init__` | 0 | #741 | buffy/port |
| `tests.fakes.providers.__init__` | 0 | #741 | buffy/port |
| `tests.gateway.__init__` | 0 | #741 | buffy/port |
| `tests.gateway.outbound.__init__` | 0 | #741 | buffy/port |
| `tests.gateway.platforms.__init__` | 0 | #741 | buffy/port |
| `tests.gateway.platforms.api_server.__init__` | 0 | #741 | buffy/port |
| `tests.gateway.relay.__init__` | 0 | #741 | buffy/port |
| `tests.gateway.status_report.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_agent.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_cli.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_cli.gateway_migrate_backends_apply.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_cli.gateway_migrate_backends_plan.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_cli.plugins_settings.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_cli.web_routers.__init__` | 0 | #741 | buffy/port |
| `tests.hermes_platform.__init__` | 0 | #741 | buffy/port |
| `tests.installation.__init__` | 0 | #741 | buffy/port |
| `tests.monitoring.__init__` | 0 | #741 | buffy/port |
| `tests.neutral.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite._main_callers.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.admin.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.authority.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.conversation_store.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.conversation.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.coordination.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.core.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.gateway.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.hosted.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.housekeeping.__init__` | 0 | #741 | buffy/port |
| `tests.persistence_sqlite.workers.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.browser.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.config_backends.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.conformance.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.image_gen.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.memory.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.transcription.__init__` | 0 | #741 | buffy/port |
| `tests.plugins.tts.__init__` | 0 | #741 | buffy/port |
| `tests.pm.__init__` | 0 | #741 | buffy/port |
| `tests.providers.__init__` | 0 | #741 | buffy/port |
| `tests.secret_sources.__init__` | 0 | #741 | buffy/port |
| `tests.session_rules.__init__` | 0 | #741 | buffy/port |
| `tests.speech.__init__` | 0 | #741 | buffy/port |
| `tests.terminal_backends.__init__` | 0 | #741 | buffy/port |
| `tests.tools.__init__` | 0 | #741 | buffy/port |
| `tests.tools.mcp.__init__` | 0 | #741 | buffy/port |

`tools/port_status.json` now has 160 done, 137 partial, 17796 missing.
Strict: 160/18,093 = **0.88%**.

- All 50 upstream `__init__.py` files are byte-empty at a6d60ed (`wc -c` = 0); no runtime behavior, API, or test surface exists to port, so no Rust stub is added.
- Verification: static file-size checks only; no code changed. Ledger regeneration deferred to the final closeout step.

## Batch 2 addendum 2: build-info shim

Rows closed: **1**. Rows remaining open: **17932** (17796 missing + 136 partial).

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `hermes_cli.build_info` | 6 | #741 | buffy/port |

`tools/port_status.json` now has 161 done, 136 partial, 17796 missing.
Strict: 161/18,093 = **0.88%**.

- `build_info`: upstream @ a6d60ed is a six-line old-updater shim. Added `get_code_identity(refresh)` returning the exact unknown identity map (`sha`/`short_sha`/`version` null, `source` unknown); `refresh` is accepted and ignored. Existing build-SHA helpers retained for their callers.
- 1 derived test pins both refresh values and the exact four keys.
- Verification: CI deferred; ledger regeneration deferred to the final closeout step.
