| 2026-12-08T18:08:56Z | status-closeout-33 | 29 | PR #565 | done |

## Batch 3 addendum 1: 50 rows

Rows closed: **50**. Rows remaining open: **17933** (17798 missing + 135 partial).

| Row | LOC | PR | Lane |
|---|---:|---|---|
| `tests.tui_gateway.__init__` | 0 | #758 | buffy/port |
| `tests.tui_gateway.contracts.__init__` | 0 | #758 | buffy/port |
| `tests.utils.__init__` | 0 | #758 | buffy/port |
| `tui_gateway.__init__` | 0 | #758 | buffy/port |
| `cron.scripts.__init__` | 1 | #758 | buffy/port |
| `hermes_agent.__init__` | 1 | #758 | buffy/port |
| `persistence.authority.__init__` | 1 | #758 | buffy/port |
| `persistence.conversation.__init__` | 1 | #758 | buffy/port |
| `persistence.core.__init__` | 1 | #758 | buffy/port |
| `persistence.gateway.__init__` | 1 | #758 | buffy/port |
| `persistence.housekeeping.__init__` | 1 | #758 | buffy/port |
| `persistence.sqlite.conversation.__init__` | 1 | #758 | buffy/port |
| `persistence.sqlite.conversation._store.__init__` | 1 | #758 | buffy/port |
| `persistence.workers.__init__` | 1 | #758 | buffy/port |
| `scripts.code_health.__init__` | 1 | #758 | buffy/port |
| `session_rules.__init__` | 1 | #758 | buffy/port |
| `tests._fixtures.__init__` | 1 | #758 | buffy/port |
| `tests.agent.lsp.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.__init__` | 1 | #758 | buffy/port |
| `tests.contracts._reference.authority.__init__` | 1 | #758 | buffy/port |
| `tests.contracts._reference.conversation.__init__` | 1 | #758 | buffy/port |
| `tests.contracts._reference.gateway.__init__` | 1 | #758 | buffy/port |
| `tests.contracts._reference.housekeeping.__init__` | 1 | #758 | buffy/port |
| `tests.contracts._reference.workers.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.authority.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.conversation.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.core.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.gateway.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.housekeeping.__init__` | 1 | #758 | buffy/port |
| `tests.contracts.workers.__init__` | 1 | #758 | buffy/port |
| `tests.plugins.video_gen.__init__` | 1 | #758 | buffy/port |
| `tools.connectors.portal.__init__` | 1 | #758 | buffy/port |
| `persistence.sqlite._state.__init__` | 2 | #758 | buffy/port |
| `plugins.config_backends.__init__` | 4 | #758 | buffy/port |
| `hermes_platform.__init__` | 5 | #758 | buffy/port |
| `speech.wake_word.__init__` | 5 | #758 | buffy/port |
| `hermes_cli.web_routers.__init__` | 6 | #758 | buffy/port |
| `speech.voice.__init__` | 6 | #758 | buffy/port |
| `hermes_cli.subcommands.__init__` | 8 | #758 | buffy/port |
| `speech.__init__` | 10 | #758 | buffy/port |
| `speech.synthesis.__init__` | 13 | #758 | buffy/port |
| `speech.transcription.__init__` | 13 | #758 | buffy/port |
| `tests.hermes_cli.test_sizefmt` | 44 | #758 | buffy/port |
| `hermes_cli.sizefmt` | 20 | #758 | buffy/port |
| `hermes_cli.config_key_notices` | 17 | #758 | buffy/port |
| `hermes_cli.fs_utils` | 23 | #758 | buffy/port |
| `utils.path_safety` | 30 | #758 | buffy/port |
| `plugins.platforms.discord.dashboard_card` | 8 | #758 | buffy/port |
| `agent.errors` | 11 | #758 | buffy/port |
| `gateway.platforms._http_client_limits` | 48 | #758 | buffy/port |

`tools/port_status.json` now has 160 done, 135 partial, 17798 missing.
Strict: 160/18,093 = **0.88%**.

- 42 empty/docstring-only package rows: upstream bytes verified; no runtime behavior or test surface to port, so no Rust stub added.
- Real ports: `sizefmt`, `config_key_notices`, `fs_utils`, `utils.path_safety`, Discord `dashboard_card`; `agent.errors` and gateway HTTP limits re-certified. Two partials promoted only after closing their stated seam.
- Tests: 3 sizefmt, 3 config notices, 3 fs utils, 4 path safety, 1 Discord card, plus updated errors and HTTP-limit parity tests. No ignored tests.
- Verification: static checks only (`jq empty`, `git diff --check`, forbidden-marker scan); CI runs the executable gate. Ledger regeneration deferred to final closeout.
