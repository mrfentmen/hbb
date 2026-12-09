# Closure evidence (one line per row: key, reason, Rust path, PR)

- tests.gateway.test_telegram_contact_observe | close: covered by telegram_ingress.rs @ a6d60ed (Observe branch + rendered content) | crates/hermes-platforms/tests/telegram_ingress.rs | PR #950 (closure batch 1)
- tests.e2e.core.platforms.test_telegram_ingress_shapes | close: covered by same file @ a6d60ed (stop-drops-buffered-photo/album, flush, dropped) | crates/hermes-platforms/tests/telegram_ingress.rs | PR #950 (closure batch 1)
- tools.connectors.gateway.errors | DEMOTE done->missing: bare done, zero Rust code (no parse_gateway_error/render_connection_recover/SIDE_AGENT_HINT hits), zero parity test; portal_errors.rs disclaims ownership | n/a | PR #950 (closure batch 1)
