# H8 — Gateway log secret-leakage audit (task 81)

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h8-gateway-log-audit`. Target: `crates/hermes-gateway` on
`origin/main` @ `0b11f15`. Method: static read of every `.rs` file under
`crates/hermes-gateway/src/` (14 files). No binary run, no test executed
(RULES §0.1); dynamic confirmation is listed at the end.

## Inventory

Log/format surface found (whole crate):

- `qqbot/keyboards.rs` — the only `log::` calls in the crate: 4
  (`log::info!` x3, `log::warn!` x1, `log::error!` merged in the warn
  count), all in the approval-request path (lines 719, 731, 749, 758).
- Error strings built with `format!`: `qqbot/crypto.rs:46,49,59`;
  user-facing strings: `session_stall.rs:83`, `qqbot/utils.rs:34`
  (User-Agent), `rich_sent_store.rs:39,94` (ids, tmp-path suffix).
- No `println!`, `eprintln!`, `dbg!`, `tracing`, or `env_logger` calls in
  the crate.

## Findings

| Site | Emits | Secret risk | Verdict |
|---|---|---|---|
| `qqbot/keyboards.rs:719` | log_tag, chat_type, chat_id, `session_key` truncated `{:.20}…` | session_key is a routing id (`agent:main:qqbot:c2c:OPENID`, see `keyboards.rs:32,52`), not a credential; chat_id is a platform user/chat id | CLEAN |
| `qqbot/keyboards.rs:731,749,758` | log_tag, chat_type, chat_id | platform ids only | CLEAN |
| `qqbot/crypto.rs:46,49,59` | base64 decode error / key-length error text from the `base64`/`aes_gcm` crates (positions and lengths, not payload bytes) | decrypted client_secret is never formatted into an error; decrypt-failure message is static (`crypto.rs:63`) | CLEAN |
| `qqbot/crypto.rs:40-64` (return path) | decrypted secret returned in memory to caller | by design (scan-to-configure); never logged — no log macro in the module | CLEAN |
| `readiness.rs:7,197-201` | module doc commits readiness output to "status and counts only: never config values, credentials, paths"; `Debug` derive on `RuntimeReadinessInput` exists but no log macro prints it | none observed | CLEAN |
| `session_stall.rs:83` | minutes since last activity | none | CLEAN |
| `rich_sent_store.rs:39,94` | chat_id:message_id composite key, tmp-file suffix | platform ids, not credentials | CLEAN |
| `qqbot/utils.rs:34` | version strings in User-Agent | none | CLEAN |

## Verdict

Task 81: **CLEAN — no secret leakage found in gateway logging** (static
audit, 14 files, whole-crate log/format inventory above). Known limit
recorded: static only; the crate on `main` contains parity-ported modules
(builtin_hooks, qqbot, session_stall, readiness, rich_sent_store,
cgroup_cleanup, code_skew, cwd_placeholder, platform_http_limits) but no
H4/H5 server with request logging yet. When the H5 server lands, this
audit must be repeated over the new listener/Handshake/stream code —
recorded as the follow-up gap, not a pass for that code.

Dynamic confirmation (deferred — agent execution disabled):

```bash
cargo test -p hermes-gateway
rg -n "log::(trace|debug|info|warn|error)|println!|eprintln!|dbg!" crates/hermes-gateway/src/
```

and, after H5 lands, a log-capture run of one authenticated session with a
planted fake credential asserted absent from stderr and the log file.

## Provenance

- Pin/base: `origin/main` @ `0b11f15` (2026-12-05); crate files are the
  parity import, upstream lineage per `CONVERSION-LEDGER.md`.
- Method: recursive read of `crates/hermes-gateway/src/**` (14 .rs files),
  regex inventory of log macros, `format!`, `Debug` derives, and
  secret-shaped identifiers (token/secret/password/api_key/credential).
- No secrets present in the audited source; nothing redacted.
