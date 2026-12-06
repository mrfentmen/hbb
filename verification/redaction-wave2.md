# H30 redaction audit wave two — tasks 301-310

Machine (task 309): macOS arm64, macOS 27.0.1, python3 3.9.6 (stdlib scripts
only). Date: 2026-12-06. Pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6, per `upstream/PINNED`); base `09c3003`. Tree audited:
`07c0288` (= branch point of `agent/hermes/redaction-wave2`; content-identical
to `f5c2503`, merged via PR #167 — fixture SHA-256 table in
`h18-ledger-audit.md:107-130` re-verified unchanged, see task 305).
Worktree: `/Users/test/hbb-redact`, branch `agent/hermes/redaction-wave2`.
Disk free at start: 549 Gi (`df -h /`).

Method: every file read in full, then class greps over the committed tree.
Pattern classes = wave-one redaction contract (h0-h1.md:14-15, status-matrix.md
rows 14-15: api_key / bearer / cookie / query-cred / temp-path / home-path /
username) plus xtask `scan-secrets` literals (PEM, AKIA, ghp_, gho_, xox,
sk-), JWT `eyJ` headers, and password shapes. Runnable scanner committed:
`verification/probes/redaction-audit.py` (stdlib only; hard classes exit 1).

Real run this session:

```
$ python3 verification/probes/redaction-audit.py
clean api_key
clean bearer
clean jwt
clean cookie
clean query_cred
clean password
clean private_key
soft temp_path: fixtures/gateway/session.json:20: /tmp/hbb-fixture
soft temp_path: fixtures/gateway/session.json:34: /tmp/hbb-fixture
soft home_path: fixtures/acp/ide-client-session.json:38: /home/dev
clean username
redaction audit: 22 files scanned, exit 0
EXIT=0
```

Freshness: all 17 wave-two JSON fixture SHA-256 (12-hex) re-computed and
identical to the h18 task-184 table (acp `c62ffbb75c7a`/`70970bf79f11`, cron
7 files, gateway 8 files). Fixture parse gate re-run this session:
`python3 verification/parse_all_fixtures.py` → 20 JSON files checked, all
parse OK, EXIT=0.

## Task 301 — gateway fixtures re-audit

| File | Patterns found | Verdict |
|---|---|---|
| `gateway/handshake.json` | none hard. `replay_epoch` 32-hex string ×1 (uuid4-hex shape per `event_replay.py:26` cite at :47; not JWT/AKIA-shaped) | CLEAN |
| `gateway/session.json` | temp-path `/tmp/hbb-fixture` ×2 (:20,:34) — synthetic fixture cwd, wave-one redaction class but synthetic value, not a user path | CLEAN |
| `gateway/prompt.json` | none. `sess_/adm_fixture000N` ids only | CLEAN |
| `gateway/approval.json` | none. Commands are `echo ok` (redacted-approval contract cited in `_provenance`: `server.py:639` → `redact.py:925`); `req_/ap_/sess_` fixture ids | CLEAN |
| `gateway/stream.json` | none. `turn_/call_/sess_fixture000N` ids; `replay_epoch` 32-hex ×1 (synthetic, same shape note) | CLEAN |
| `gateway/clarify.json` | none. `req_/cl_/sess_` fixture ids | CLEAN |
| `gateway/error.json` | none. `replay_epoch` 32-hex ×3 incl. second epoch `1a2b…809` (synthetic); error messages are fixture text | CLEAN |
| `gateway/unknown_method.json` | none | CLEAN |
| `gateway/PROVENANCE.md` | contract prose only ("A secret-shaped value would be…") | CLEAN (doc) |

Synthetic-id check: every id value carries a fixture-namespace prefix —
`sess_fixture0001` ×35, `adm_fixture0001/0002`, `ap_fixture0001/0002`,
`req_fixture0001/0002`, `cl_fixture0001`, `turn_fixture0001`,
`call_fixture0001` — matching the declared namespace
(`gateway/PROVENANCE.md:24-26`). None is credential material.

## Task 302 — cron fixtures re-audit

| File | Patterns found | Verdict |
|---|---|---|
| `cron/next-fire.json` | none (timezone names, ISO stamps) | CLEAN |
| `cron/catch-up.json` | none | CLEAN |
| `cron/overlap.json` | none | CLEAN |
| `cron/missed-run.json` | none | CLEAN |
| `cron/retry-ladder.json` | none | CLEAN |
| `cron/leap-day.json` | none (TBD placeholders) | CLEAN |
| `cron/run-history.json` | none hard. `~/.hermes/…` store paths (generic home prefix, not user-specific); `deliver: "telegram:-1001234567890"` example — chat-id shape, an identifier not a secret (delivered-to target, carries no auth) | CLEAN |
| `cron/local-job.sh` | token placeholder `$HERMES_CRON_FIXTURE_LOG` (env var, correct placeholder form); no real-shaped values | CLEAN |
| `cron/local-job.command.txt` | commands and paths only; no credential placeholders, no real-shaped values | CLEAN |

## Task 303 — ACP fixtures re-audit

| File | Patterns found | Verdict |
|---|---|---|
| `acp/ide-client-session.json` | `<BASE64>` image placeholder at :72 — verified placeholder: literal 8-char `<BASE64>` token, contains `<`/`>` (outside base64 alphabet), decodes to nothing; zero embedded image data. `sessionId` uuid-shaped value fixture-declared (`acp/PROVENANCE.md:106` "value is a fixture"); cwd `/home/dev/project` synthetic | CLEAN |
| `acp/permission-denied.json` | none. `rm -rf /` is the upstream test's own invocation value (`test_permissions.py:24-46`, cited in-file) | CLEAN |
| `acp/PROVENANCE.md` | prose ("## Secrets" section: none found) | CLEAN (doc) |

## Task 304 — probe scripts audit

No `verification/probes/` directory exists on `origin/main`; no
`agent/hermes/gw-probes` branch exists (`git fetch origin agent/hermes/gw-probes`
→ `fatal: could not fetch … could not find remote ref`; recorded, nothing
audited there). This audit adds the first probe:
`verification/probes/redaction-audit.py` — contains only regex class
definitions and path constants; no hardcoded secrets (env/fixture values come
from the scanned files, never embedded). Self-scan clean (class greps above
return no hits against it).

## Task 305 — second redaction matrix

found-count / clean per file (`—` = class not applicable, counted 0):

| Surface / file | api_key | bearer | cookie | query_cred | temp_path | home_path | username |
|---|---|---|---|---|---|---|---|
| gateway/handshake.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gateway/session.json | 0 | 0 | 0 | 0 | **2** synth | 0 | 0 |
| gateway/prompt.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gateway/approval.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gateway/stream.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gateway/clarify.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gateway/error.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| gateway/unknown_method.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| cron/*.json (7 files) | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| cron/local-job.sh | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| cron/local-job.command.txt | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| acp/ide-client-session.json | 0 | 0 | 0 | 0 | 0 | **1** synth | 0 |
| acp/permission-denied.json | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| **Totals** | **0** | **0** | **0** | **0** | **2** | **1** | **0** |

All soft hits are synthetic fixture values (`/tmp/hbb-fixture`,
`/home/dev/project`) declared in the per-surface PROVENANCE files — not leaks.
Additional literals checked and clean on all 22 files: JWT `eyJ`, PEM
`-----BEGIN`, AKIA, ghp_, gho_, xox, sk-, password shapes.
Informational (wave-one scope, root fixtures, not re-audited here):
`fixtures/provider.json:35` carries `Bearer <REDACTED>` — a redacted
placeholder shape, recorded clean by h9-audit.md:50.

## Task 306 — leaking fixtures

None. Zero fixtures carry real-shaped credential material; no
BLOCKED-until-re-redacted verdicts this wave.

## Task 307 — no-mock audit for redaction tooling

Agent sessions must not run project tooling (RULES §0.1, which overrides task
instructions to run `cargo`/`xtask`); precedent: `cron/local-job.command.txt`
records the same way. Recorded evidence:

1. Last real gate run on this tree's content (`h14-rollup.md:208-217`, worktree
   `agent/hermes/h14-rollup` @ `f5c2503`, merged as `07c0288`):
   `cargo run -q -p xtask -- scan-no-mock` → `no-mock scan: clean`, EXIT=0.
2. Static equivalent run this session on the committed tree (read-only
   `git grep`, the same predicates `scan_no_mock` uses,
   `crates/xtask/src/main.rs:181-208`):
   `git grep -nE 'todo!\(|unimplemented!\(' -- ':(glob)crates/**/*.rs'` → no
   hits (exit 1); `git grep -nE 'panic!\("(not implemented|unimplemented|todo)'
   …` → no hits (exit 1). Zero placeholder macros in production crates.
3. Deferred command for integrator (unchanged):
   `cargo run -q -p xtask -- scan-no-mock`.

## Task 308 — secret scan

Same §0.1 method as 307:

1. Last real gate run on this tree's content (`h14-rollup.md:214-216` @
   `f5c2503`): `cargo run -q -p xtask -- scan-secrets` →
   `secret scan: clean`, EXIT=0.
2. Static equivalents run this session: `git ls-files` filtered for tracked
   `.env` (excluding `.env.example|sample|template`) → none (exit 1);
   `git grep -nEI -e '<scan_secrets pattern>'` (PEM/AKIA/ghp_/gho_/xox/sk-,
   with the three upstream exclusions and `secret-scan: allow` filter,
   `crates/xtask/src/main.rs:141-152`) → no hits (exit 1).
3. Fixture-focused scan: `python3 verification/probes/redaction-audit.py`
   (output at top) → all hard classes clean, 22 files, EXIT=0.
4. Deferred command for integrator: `cargo run -q -p xtask -- scan-secrets`.

## Task 310 — second redaction rollup

| Surface | Files | Hard classes | Soft hits | Verdict |
|---|---|---|---|---|
| gateway | 8 JSON + PROVENANCE | 0 | 2 synthetic temp-path | CLEAN |
| cron | 7 JSON + 2 scripts + PROVENANCE | 0 | 0 | CLEAN |
| acp | 2 JSON + PROVENANCE | 0 | 1 synthetic home-path | CLEAN |
| probes | 1 (new, this audit) | 0 | 0 | CLEAN |

**Wave-two verdict: CLEAN — no leaks, no re-redaction required.** Wave-one
redaction contract (api_key, bearer, cookie, query-cred, temp-path, home-path,
username) verified intact on every re-audited surface; synthetic-id namespaces
(`sess_/adm_/ap_/req_/cl_/turn_/call_fixture…`) verified non-credential per
PROVENANCE declarations.

Gaps:

- 307/308 record branch-point real runs (`f5c2503`) plus static equivalents;
  the integrator should re-run both xtask scans on the merge candidate (§0.1
  bars agent execution).
- `gateway/session.json` `/tmp/hbb-fixture` and `acp/ide-client-session.json`
  `/home/dev/project` sit inside wave-one-redacted path classes by shape; they
  are declared synthetic in PROVENANCE and harmless, but any future tool that
  fails fixtures on path-shaped strings will flag them (documented here so the
  next auditor does not re-derive it).
- Wave-one root fixtures (`prompt/provider/tool.json`) are h0-h1 scope and
  were only spot-checked (provider bearer placeholder), not fully re-audited.

## Task 669 preview — redaction classes not yet covered (wave-three candidates)

Compared wave-one redacted classes (h0-h1.md:14-15) + xtask redact rules
(`crates/xtask/src/oracle.rs:455-487`), oracle-scan patterns
(`oracle.rs:560-567`), scan-secrets literals (`main.rs:141`) against current
threat classes. Not covered anywhere in repo tooling:

1. **Cloud SDK env blobs** — `AWS_SECRET_ACCESS_KEY` (40-char, no stable
   prefix), `AWS_SESSION_TOKEN`; `scan-secrets` has AKIA only, redact rules
   have neither. Suggested: `(?i)(aws_secret_access_key|aws_session_token)\s*[=:]\s*\S+`.
2. **OAuth refresh/access token JSON keys** — `"refresh_token"|"access_token"`
   key-value shapes; `hermes-logging` egress redaction has them
   (`redact.rs:236`) but `xtask redact`/`oracle-scan`/`scan-secrets` do not.
3. **JWT blobs** — `eyJ…` header shapes; audited manually this wave, no
   automated pattern in scan-secrets or redact rules.
4. **Connection strings** — `scheme://user:password@host`
   (`postgres(ql)?://`, `mongodb(\+srv)?://`, `redis://`, `mysql://`); query-cred
   class catches `?token=` forms only, not userinfo creds.
5. **Provider-prefixed key families** — Google `AIza[0-9A-Za-z_\-]{35}` /
   `ya29\.`, Stripe `sk_live_`/`pk_live_` (note: `sk-[A-Za-z0-9]{20,}` does NOT
   match `sk_live_…` — underscore breaks the class), GitLab `glpat-`.
6. **PEM headers in redact/scan paths** — `-----BEGIN … PRIVATE KEY-----` is
   scan-secrets-only; `xtask redact` and oracle-scan would pass a PEM through
   into a fixture unredacted (scan would catch it afterwards — defense in one
   layer, not two).
