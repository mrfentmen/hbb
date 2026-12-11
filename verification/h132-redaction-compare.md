# H132 — Redaction behavior compare: gateway / cron / ACP

Date: 2026-12-08. Branch: `agent/hermes/cross-131-133` (from `origin/main` @ `950a0df2670c1daa2b53d16c6f69d1d2678379a5`). Method: static read only (RULES §0.1 — nothing run). Worktree: `/Users/test/hbb/.worktrees/hermes/cross-131-133`.

## Verdict table

| Surface | Redactor | Audited verdict | Cite |
|---|---|---|---|
| Gateway | No dedicated redactor in `server/`; token excluded from `Debug` by a non-exhaustive impl; transport logs only the connection-error `Display` | CLEAN for the server surface (static). Whole-crate log re-inventory deferred (prior audit cited below) | `gateway/server/mod.rs:285-292`; `gateway/server/tcp.rs:33`, `:106-111` |
| Cron | No Rust-side scrubber located in `hermes-cron/src` (static grep found no `redact`/`REDACT`/`sanitiz` identifiers); upstream reference scrubs error text at write time with a bounded length and failure placeholder | CLEAN for run-history shape on the reference; Rust-side scrub port status unknown (marked below) | `h8-cron-log-audit.md:13-29`; `cron/src/record.rs:38-80`; `cron/src/history.rs:1-27` |
| ACP | `redact_permission_params` + `redact_command` + `redact_secrets` (kv/bearer/token regexes); permission wire carries program name + arg count only, secret shapes masked | Covered by unit test asserting no secret/arg leakage and the `[REDACTED]` marker | `acp/server/permission.rs:100-185`; test `:307-342` |
| Fixtures (all three) | `verification/probes/redaction-audit.py` (stdlib): hard classes (api_key/bearer/jwt/cookie/query_cred/password/private_key) all 0; soft hits are synthetic fixture values only | CLEAN (static; wave-two re-audit) | `redaction-wave2.md:19-42` |

## Gateway (detail)

- `ServerCore` has a manual `Debug` impl printing session count + epoch only; the bearer token field is never formatted (`gateway/server/mod.rs:285-292`).
- The TCP transport's only `log::` call in `server/` logs the connection-ended error `Display` (`gateway/server/tcp.rs:33`); no credential, prompt, or token is formatted there.
- Prior whole-crate audit (14 files, older HEAD) found only approval-path platform ids and a truncated 20-char routing `session_key`, not a credential (`h8-gateway-log-audit.md:22-44`). A whole-crate log re-inventory on the current HEAD was not performed this session and is marked unknown below.

## Cron (detail)

- The persisted job record carries scheduling fields only; history rotation keeps newest-first with per-job run-output keep 50, terminal ledger rows 1000, counted missed slots 1000 (`cron/src/history.rs:10-16`, `:22-27`; `cron/src/lib.rs:65-68`).
- Upstream reference behavior frozen by the audit: error text scrubbed at write time via `redact_sensitive_text(force=True, redact_url_credentials=True)`, bounded to `MAX_PERSISTED_ERROR_CHARS = 2000`, redaction failure stores `"[REDACTED - redaction failed]"`; sticky stamps get the same scrub; script stdout/stderr redacted before any return path (`h8-cron-log-audit.md:23-29`, `:38`).
- Accepted upstream log finding (same class as ACP): 100-char prompt prefix at INFO, masked by `RedactingFormatter`, with the porting recommendation to log length/block-count instead (`h8-cron-log-audit.md:35-36`, `:46-48`).

## ACP (detail)

- `redact_permission_params` (`acp/server/permission.rs:104-115`) serializes the permission params then replaces the full command string with `redact_command` output and applies `redact_secrets` to every string in the value (`redact_value`, `:134-157`).
- `redact_command` (`:119-131`) keeps the program name + argument count only (e.g. `curl (5 args)`); argument bytes never cross the wire.
- `redact_secrets` (`:162-185`) masks `key = value` credentials, `Bearer <token>`, and `AKIA`/`ghp_|gho_`/`xox`/`sk-` token shapes with `[REDACTED]`.
- Unit test `permission_prompt_redacts_command_args_and_secrets` (`:307-342`) asserts the wire payload contains neither the secret nor the raw command args, pins `rawInput.command == "curl (5 args)"`, and asserts the `[REDACTED]` marker is present.
- Credential coverage on the reference adapter: auth material never passes through adapter logging; permission payloads carry decision ids only (`h8-acp-log-audit.md:37-47`); the one accepted finding is the 100-char prompt prefix at INFO with formatter-provided masking (`h8-acp-log-audit.md:22-35`).

## Fixtures (detail)

- Wave-two re-audit: 22 files scanned, exit 0; hard classes all clean; soft hits are synthetic fixture values only (`/tmp/hbb-fixture` ×2 in `gateway/session.json`, `/home/dev` ×1 in `acp/ide-client-session.json`) (`redaction-wave2.md:19-42`).
- Sets inventoried this session: gateway 8 JSON + PROVENANCE, cron 7 JSON + command/sh + PROVENANCE, ACP 5 JSON + PROVENANCE (`verification/fixtures/{gateway,cron,acp}/`).

## Unknowns (marked explicitly)

- Whole-crate gateway log re-inventory on the current HEAD (qqbot and other non-server modules) was not performed this session; the verdict above covers `server/` only plus the cited prior audit.
- Whether the cron upstream scrubber (`jobs_error_text.py` behavior) has a Rust-side port is unknown; no scrubber was located in `hermes-cron/src`.
- Dynamic confirmation (log-capture run with a planted fake credential) is deferred per RULES §0.1.

## Deferred checks (RULES §0.1 — CI owns executables)

```bash
python3 verification/probes/redaction-audit.py
python3 verification/parse_all_fixtures.py
cargo test -p hermes-acp permission
rg -n "log::(trace|debug|info|warn|error)|println!|eprintln!|dbg!" crates/hermes-gateway/src/ crates/hermes-acp/src/ crates/hermes-cron/src/
```

Plus, once runtimes land: one authenticated gateway session, one cron fixture run, and one ACP fixture session, each with a planted fake credential asserted absent from stderr/logs/fixtures.
