# Fixture provenance

Oracle: Hermes Agent `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6), per `upstream/PINNED`. Base: `09c3003d752259d860d6c975c53c11e7b8f71021`.
Captured: 2026-12-05, macOS arm64, scratch venv python 3.14.8
(`~/.hermes/cache/scratch/hbb-oracle-venv`, not committed).

Pipeline (one command, from repo root):

```bash
PYTHONDONTWRITEBYTECODE=1 <venv>/bin/python verification/oracle/run_oracle.py all
PYTHONDONTWRITEBYTECODE=1 <venv>/bin/python verification/oracle/redact.py
bash verification/oracle/scan_fixtures.sh
```

`run_oracle.py` writes raw captures to `verification/oracle/results/`;
`redact.py` writes redacted copies here. Raw captures hold temp-dir paths;
the dummy credential lives in env only and never reaches any file. Fixtures hold `<TMPDIR>`, `/Users/<USER>`, `<REDACTED_*>`
instead. `scan_fixtures.sh` fails on any leak.

| Fixture | Source | Fixed inputs |
|---|---|---|
| `prompt.json` | `agent/system_prompt.py` `build_system_prompt_parts` on minimal `AIAgent` (fresh temp `HERMES_HOME`, default seeded `SOUL.md`) | user message `Reply with exactly: ok` |
| `provider.json` | `agent/transports/chat_completions.py` `build_kwargs` + `unittest.mock` intercept of `create()` — zero HTTP | model `gpt-4o-mini`, same user message |
| `tool.json` | `tools/registry.py` `dispatch`: `terminal` echo, `read_file`, `todo_list` write + read-back in sandbox temp dir | fixed command, fixed file bytes, fixed todos |

Determinism: `prompt.json` stable/context slots byte-identical across runs;
volatile differs only by temp-home path (normalized by redaction).
`provider.json` / `tool.json` deterministic modulo sandbox paths.

Blocked, not passed: live streaming deltas and error-shape evidence need a
real provider turn (H3 tasks 13-18).
