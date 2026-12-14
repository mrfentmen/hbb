# test-row closure: telegram gateway tests batch 4 — blocker evidence

Source: `tools/inventory.json` rows in file order with `is_test=true`, key prefix
`tests.gateway.`, leaf containing `telegram`, `port_status != done`, excluding every exact key
listed in PR #814, #823 or #851 bodies. All 25 candidate rows were read at
`.upstream-pin/a6d60ed/tests/gateway/<leaf>.py`. No Rust parity test was added for any row:
`crates/hermes-platforms` on `origin/main` exposes no production API for the behavior the row
asserts. No test is stubbed or weakened; each key stays open.

| # | Key (exact) | Upstream cases | Blocker in the Rust tree |
|--:|---|---|---|
| 1 | `tests.gateway.test_telegram_reply_quote` | native partial quote as reply text; hidden text-link expansion in reply, caption and quote; mismatched quote position | `parse_webhook_update` maps only text/caption and a reply id; no `reply_to_text`, `quote`, or entity model |
| 2 | `tests.gateway.test_telegram_lazy_install_typehandler` | lazy-install rebinds all 13 Python SDK placeholders, including `TypeHandler` | Python `sys.modules`/PTB import mechanism has no Rust counterpart |
| 3 | `tests.gateway.test_telegram_text_link_expansion` | `text_link` expansion for text/caption, UTF-16 offsets, idempotence, malformed entities, quote links | `telegram_entities::expand_link_entities` is not ported on `origin/main` |
| 4 | `tests.gateway.test_telegram_video_metadata` | explicit width/height/duration and 320px thumbnail on large uploads; unreadable media still sends | `telegram_audio_meta` is not merged into `origin/main`; no probe seam in the crate |
| 5 | `tests.gateway.test_telegram_fifo_grace` | follow-up grace before durable FIFO/relay preemption; edit-time, long text and voice cases | `GatewayRunner` busy/grace admission and `run_inbound` timing have no Rust counterpart |
| 6 | `tests.gateway.test_telegram_callback_auth_fail_closed` | empty allowlist denies; allowlist match permits; injected check wins over env fallback | no callback-user authorization seam or injected check in the Rust Telegram adapter |
| 7 | `tests.gateway.test_telegram_bot_auth_bypass` | bot-origin authorization policy and `is_bot` source flag | `GatewayRunner._is_user_authorized` and `SessionSource.is_bot` are not ported |
| 8 | `tests.gateway.test_telegram_rich_newlines` | hard-break normalization, paragraph/table preservation, ordered-list separation, email detection | `_rich_message_payload` and `rich_markdown` are not ported |
| 9 | `tests.gateway.test_telegram_topic_handoff_move` | repeated handoff moves a DM topic; cross-profile binding refusal; binding race | `SessionStore`/routing DB and `_process_handoff` are not ported |
| 10 | `tests.gateway.test_telegram_audio_vs_voice` | voice goes to STT, audio attachment gets a file-path note, mixed media splits | gateway STT/enrichment pipeline is absent; Rust media mapping does not distinguish routing |
| 11 | `tests.gateway.test_telegram_forum_commands` | lazy forum command registration once, race safety, off-loop menu scan | PTB command menu and `set_my_commands` seam absent |
| 12 | `tests.gateway.test_telegram_topic_profile_isolation` | v1→v3 topic-table migration; profile-namespaced mode and bindings | `telegram_dm_topic_*` SQLite tables/routing are in `hermes-state`, not exposed by `hermes-platforms` |
| 13 | `tests.gateway.test_telegram_mention_context` | multi-bot addressing, channel prompts, sole-addressee cleanup, stable prompt signature | group handler/addressing and `gateway.run` prompt signature are absent |
| 14 | `tests.gateway.test_telegram_proxy_error_text_kept` | secret-free proxy keeps error detail at 8 sites; secret-bearing proxy redacts | PTB proxy/recovery ladder and log-capture seam absent |
| 15 | `tests.gateway.test_telegram_split_send_flood` | split-send resume from undelivered tail, partial-overflow ledger, per-chat cooldown, no interleaving | adapter `_send_with_retry`/flood-cooldown ledger absent |
| 16 | `tests.gateway.test_telegram_command_botname` | `/command@ourbot` normalization across 20 forms, prose mention cleanup, full-length username | adapter command handler/entity normalization absent |
| 17 | `tests.gateway.test_telegram_media_read_timeout` | both `send_image` paths pass `_MEDIA_SEND_READ_TIMEOUT` | PTB `read_timeout` seam and URL-download fallback absent |
| 18 | `tests.gateway.test_telegram_status_description_restore` | capture operator description, crash-safe restore, BotFather edits, 120-char cap | `telegram_status_indicator` is not merged into `origin/main` |
| 19 | `tests.gateway.test_telegram_image_precompress` | raster sniffing, threshold/resize, transparent PNG handling | Pillow-based `_compress_image_to_jpeg` absent; no image codec dependency in the crate |
| 20 | `tests.gateway.test_telegram_typing_backoff` | transient typing cooldown, topic fallback, per-chat once-per-tick, flood-window quiet | `send_typing` cooldown/slot state machine absent |
| 21 | `tests.gateway.relay.test_relay_roundtrip_telegram` | capability descriptor JSON round trip, relay inbound event wiring | relay `CapabilityDescriptor`/`RelayAdapter` are not ported |
| 22 | `tests.gateway.test_telegram_observe_resume_ownership` | observed group `/resume` ownership guard for per-user vs shared rows | gateway session store and `_resume_target_allowed` are absent |
| 23 | `tests.gateway.test_telegram_long_command_batching` | near-limit command batches with continuation; short commands dispatch immediately | adapter text-batch pipeline and `_handle_command` are absent |
| 24 | `tests.gateway.test_telegram_init_deadline` | thread-deadline abandonment, cleanup on timeout, blocked-loop diagnostics | asyncio/deadline watchdog helpers are absent from the Rust crate |
| 25 | `tests.gateway.test_telegram_local_bot_api_files` | local Bot API file mapping, URL-embedded paths, traversal bound, no-HTTP fallback | `telegram_media_fetch::local_bot_api_path` is not ported |

Checks deferred to CI (RULES 0.1); no cargo, fmt, clippy or tests were run locally.
