# H8 — ACP log prompt/credential leakage audit (task 83)

Date: 2026-12-05. Lane: Hermes (verification only). Branch:
`agent/hermes/h8-gateway-log-audit` (same package branch as task 81).
Target: upstream adapter `acp_adapter/**` at pin `a6d60ed`
(`.upstream-pin/a6d60ed`, gitignored) — the reference the future Rust
`hermes-acp` must match. Method: static read; every `logger.*`/`print`
call in the adapter inventoried (server.py 40, session.py 25, entry.py 16,
events.py 5, permissions.py 4, content.py 3, tools.py included in scan).
No process run (RULES §0.1).

## Findings

| Site | Emits | Risk | Verdict |
|---|---|---|---|
| `server.py:903` | `logger.info("Prompt on session %s: %s", session_id, user_text[:100])` | first 100 chars of the user prompt reach stderr logs | FINDING (accepted upstream risk, must not be ported blindly — see below) |
| `server.py:1028` | warning names only the refused session id | none | CLEAN |
| `tools.py:789` | tool name + exception repr on render failure | exception text is upstream-controlled, redaction applied | CLEAN with caveat |
| `entry.py:110,117,150,160,183,220,222` | version, check-ok, setup failure, shutdown, crash traceback | none directly; traceback path covered by formatter | CLEAN |
| everything else (93 calls) | session ids, chat ids, counts, status | none | CLEAN |

## The one real finding

`server.py:903` logs a 100-char prompt prefix at INFO. Credential leakage
is bounded by the logging pipeline, not by the call site:
`acp_adapter/entry.py:131-145` routes all logging through
`RedactingFormatter` (`agent/redact.py:1949-1968`), which applies
`redact_sensitive_text` + URL-credential masking to the formatted record
and strips log-forging characters from message text. So secrets shaped
like keys/tokens/query credentials are masked even inside the prompt
snippet, but the snippet itself (prompt content) still lands in logs.
This is upstream-accepted behavior; the contract note is: a Rust port may
keep the snippet only behind the same redaction guarantee, and should
prefer logging the prompt length + block count instead. Recorded as a
divergence recommendation, not a defect in the pin.

## Credential coverage

- Decrypted provider credentials never pass through adapter logging:
  `auth.py` has zero log calls; `crypto`-style material is absent from the
  adapter. `build_auth_methods` output (method ids only, no secret
  values) is returned in `initialize`, not logged.
- `entry.py:_setup_logging` clears root handlers and installs exactly one
  stderr handler with `RedactingFormatter`, so no un-redacted handler can
  receive adapter records (`entry.py:131-145`).
- ACP permission option payloads carry decision ids, never credentials
  (`permissions.py:12-44`).

## Verdict

Task 83: **CLEAN for credentials; one accepted prompt-snippet logging
site** (`server.py:903`) with redaction-provided masking and a
porting recommendation recorded above. Static audit only; dynamic
confirmation deferred — agent execution disabled:

```bash
python -m acp_adapter --check   # dependency/import check only
# then one fixture session with a planted fake token in config, asserting
# masked output on stderr (needs the H7 Rust runtime once it exists)
```

## Provenance

- Pin: upstream `a6d60ed`. Method: regex inventory of all `logger.*` and
  `print` calls across `acp_adapter/*.py` (10 modules), continuation-aware
  arg capture, manual read of each risky site in context.
- Rust side: `crates/hermes-acp` absent on `main` — nothing to audit
  there yet; audit repeats when H7 code lands.
- No secrets present in audited source; nothing redacted.
