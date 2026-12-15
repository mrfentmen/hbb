# H8 — Cron log and run-history payload-leakage audit (task 82)

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h8-gateway-log-audit` (same package branch as tasks 81/83).
Target: upstream cron scheduler at pin `a6d60ed` — `cron/` (69 modules),
primarily `cron/executions.py` (run history), `cron/jobs_error_text.py`
(scrubber), `cron/scheduler.py`, `cron/scheduler_script.py`. Method:
static read; regex inventory of all `logger.*` calls across `cron/`
continuation-aware, plus schema read of the durable stores. No process
run (RULES §0.1). Rust side: no `hermes-cron` crate on `main` yet — this
audit freezes the upstream reference behavior the future port must keep.

## Run history (executions.db)

Schema (`cron/executions.py:72-89`): one row per attempt — `id`,
`job_id`, `source`, `process_id`, `pid`, `process_started_at`, `status`
(CHECK: claimed/running/completed/failed/unknown/cancelled/missed),
`handoff_pending`, `handoff_started_at`, `claimed_at`, `started_at`,
`finished_at`, `error` (+`delivery_outcome` migration). No prompt,
payload, transcript, or output column; duration is derivable from
`started_at`/`finished_at`, never stored as content.

Error text is scrubbed at write time, before it lands on the durable
store (`cron/executions.py:365-369` -> `cron/jobs_error_text.py:12-27`):
`redact_sensitive_text(force=True, redact_url_credentials=True)`, bounded
to `MAX_PERSISTED_ERROR_CHARS = 2000`, redaction failure stores
`"[REDACTED - redaction failed]"` and never raises. Sticky stamps
(`last_failure`, `last_fire_error` in jobs.json) get the same scrub on
every run-outcome rewrite (`jobs_error_text.py:30-37`).

## Logs

| Site | Emits | Verdict |
|---|---|---|
| `cron/scheduler.py:2479` | `logger.info("Prompt: %s", prompt[:100])` — 100-char prompt prefix at INFO | accepted finding, same class as ACP `server.py:903` (see below) |
| `cron/scheduler.py:3310-3314` | exception text + traceback at ERROR | masked by `RedactingFormatter` (`agent/redact.py:1949-1968`) installed as the sole stderr handler; exception reprs can carry provider URLs — covered by `redact_log_urls` |
| `cron/scheduler.py:2950` | output file path only, never contents | CLEAN |
| `cron/scheduler_script.py:537-544` | script stdout/stderr redacted via `redact_sensitive_text` before ANY return path; redaction failure replaces both with the placeholder | CLEAN (defense in depth: the payload path itself) |
| ~45 other `logger` calls in `cron/` | job names/ids, chat ids, schedule expressions, env-var parse warnings, counts | CLEAN — no prompt/payload/content args found in the inventory |

## Verdict

Task 82: **CLEAN for run history** — the durable ledger stores status,
timestamps, and sanitized bounded error text only; payloads never reach
it, enforced at write time. **Logs: one accepted prompt-snippet site**
(`scheduler.py:2479`, masked by the formatter, content still in logs) —
same porting recommendation as task 83: a Rust port should log prompt
length + block count instead. Script-output redaction before persistence
is the load-bearing rule for the port (`scheduler_script.py:537-544`).

Dynamic confirmation (deferred — agent execution disabled):

```bash
python - <<'EOF'  # then, with the H6 runtime: capture one fixture run's
                  # executions.db row + stderr, assert sanitized columns
EOF
```

## Provenance

- Pin: upstream `a6d60ed`. Method: schema read of `executions.py`,
  regex inventory of every `logger.*` call under `cron/` (69 files),
  manual read of each risky site in context.
- No secrets present in audited source; nothing redacted.
