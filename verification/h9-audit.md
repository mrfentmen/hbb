# H9 secret + no-mock audit — Hermes crates

Audit type: static code review mimicking the xtask gates; no gate was
executed. Date: 2026-12-05. Commit audited: `cda074f` (origin/main HEAD at
the time, post-dates the prompt's `0b11f15` pin).

> Historical snapshot: `cda074f` predates the runtime merges. Cron (#138),
> ACP (#145), and the gateway server core (#160) now exist, so the
> "NOT PRESENT" notes below describe that commit, not current `main`.

## Scanner behavior (source: `crates/xtask/src/main.rs`)

- **scan-secrets** (`scan_secrets()`, `main.rs:127-180`):
  1. Fails on any tracked file matching `(^|/)\.env($|\.)` except
     `.env.(example|sample|template)` (`main.rs:129-140`, `git ls-files`).
  2. `git grep -nEI` over the whole repo for
     `-----BEGIN (RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{36}|gho_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,}`
     (`main.rs:142`), excluding `upstream/golden_redact.json`,
     `crates/hermes-logging/src/redact.rs`,
     `crates/hermes-agent/tests/parity_monitoring_redaction_cron.rs`
     (`main.rs:150-152`), and dropping lines containing the inline
     `secret-scan: allow` marker (`main.rs:159`).
- **scan-no-mock** (`scan_no_mock()`, `main.rs:182-208`): `git grep -nE` over
  `:(glob)crates/**/*.rs` for
  `todo!\(|unimplemented!\(` and `panic!\("(not implemented|unimplemented|todo)`
  (`main.rs:185-189`).
- Both exit 0 = clean, 1 = hits. `verification/run_gates.sh:23-24` wires them
  via `cargo run -q -p xtask -- scan-secrets` / `scan-no-mock`.

## Mimic run 1 — tracked `.env` files (ownership: everything)

`git ls-files | grep -E '(^|/)\.env($|\.)' | grep -vE '\.env\.(example|sample|template)$'`
→ no matches. Clean.

## Mimic run 2 — secret patterns, owned paths

`git grep -nEI -e <main.rs:142 pattern> -- verification crates/hermes-gateway`
→ no matches. Clean (gateway exists on this snapshot, 26 tracked files, src +
tests).

Broad token/secret-word sweep over `verification` + `crates/hermes-gateway`
(`api[_-]?key|secret|password|passwd|token|bearer|credential|BEGIN [A-Z ]*KEY|sk-…`),
with the `secret-scan: allow` marker line excluded as the scanner does. Hits,
each judged:

| Hit | Location | Verdict |
|---|---|---|
| `pub const TOKEN_URL: &str = "https://bots.qq.com/app/getAppAccessToken"` | `crates/hermes-gateway/src/qqbot/constants.rs:25` | benign — public OAuth token endpoint URL, no credential |
| doc text "bot's *client_secret*… key never travels in plaintext" | `crates/hermes-gateway/src/qqbot/crypto.rs:21-22` | benign — prose, no value |
| `pub fn decrypt_secret(encrypted_base64: &str, key_base64: &str)` | `crates/hermes-gateway/src/qqbot/crypto.rs:40` | benign — signature; secrets never hard-coded, derived at call time |
| test `let secret = "s3cret_client_secret_value";` | `crates/hermes-gateway/tests/parity_qqbot.rs:160` | benign — invented test fixture value in a `tests/` file, not a real credential |
| test `"top secret"` wrong-key case | `crates/hermes-gateway/tests/parity_qqbot.rs:169` | benign — test fixture |
| `authorization: Bearer <REDACTED>` shape | `verification/fixtures/provider.json:35` | benign — redacted placeholder shape |
| prompt-fixture blobs (system prompt text with `<TMPDIR>`, `/Users/<USER>`, `<REDACTED_*>` placeholders) | `verification/fixtures/prompt.json`, `verification/oracle/results/prompt.json` | benign — redacted fixture content; words like "credential" appear as prose only |
| gate command names / prose | `verification/h0-h1.md`, `verification/m0.md`, `verification/release-checklist.md`, `verification/run_gates.sh`, `verification/merge-log.md`, `verification/README.md`, `verification/b2-clippy.md`, `verification/fixtures/PROVENANCE.md` | benign — documentation prose and command names, no values |

No pattern match is a real credential.

## Mimic run 3 — no-mock patterns, Hermes crates

`git grep -nE 'todo!\(|unimplemented!\(' -- crates/hermes-gateway` (src +
tests) → no matches. `git grep -nE 'panic!\("(not implemented|unimplemented|todo)'`
→ no matches. Clean.

Edge: the scanner's panic pattern requires the paren directly after
`panic!(`; `panic!("not implemented")`-style strings would trip it. Swept
`not.implemented|hard.cod|canned` over `crates/hermes-gateway/src`: only
`cwd_placeholder.rs` matches, and every hit is the *placeholder cwd value*
feature (`CWD_PLACEHOLDERS`, `is_placeholder()` — a legit domain concept,
not a stub). Clean. Full-repo `crates/**` scan not run — execution banned
(see limits).

## Docs gate (task-checkbox accounting)

- Gate: `docs()` in `crates/xtask/src/main.rs:50-125` — counts lines matching
  `^- \[[ xX]\]` (`main.rs:58`) per file, expected `agents/hermes.md` = 100
  (`main.rs:100`), `TODO.md` = 80 (`main.rs:114`); also validates markdown
  relative links (`main.rs:57-90`).
- Checked/unchecked split is *not* part of the gate — only the total.
- Measured now: `agents/hermes.md` total=100, checked=33, unchecked=67 →
  matches expected 100. Docs gate would pass. No count change from this
  audit (checkbox 99 flips in the same commit as this file; 33→34 checked,
  total stays 100).

## Verdicts

| Area | Verdict |
|---|---|
| `verification/**` (19 tracked files) | CLEAN — no real secret, no mock code |
| `crates/hermes-gateway/**` (src + tests) | CLEAN — no real secret, no `todo!`/`unimplemented!`/panic-stub, no fake-success path found |
| `crates/hermes-cron/**` | NOT PRESENT on this snapshot (empty `git ls-files`); noted, nothing to scan |
| `crates/hermes-acp/**` | NOT PRESENT on this snapshot; same note |

Gate commands: **not run (agent execution banned by RULES.md §0.1)** —
`cargo run -q -p xtask -- scan-secrets`, `-- scan-no-mock`, `-- docs`
(hermes.md #97-99). This file is the static mimic only.

## Limits

- Scanner greps run repo-wide; my greps covered owned paths + `verification/`
  only. Non-owned crates (agent, tools, cli, …) not swept by this audit.
- Prompt-fixture JSON blobs match `token|bearer|credential` word sweeps by
  containing the words "prompt", "credential", etc. in prose — reviewed, all
  redacted placeholder text (`<REDACTED_*>`), no value leaks.
- No `hermes-cron`/`hermes-acp` crate exists yet; when the in-flight
  `gateway-contract`/`cron-contract` fixture work lands, re-run this audit.
