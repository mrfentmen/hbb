# M1 upstream test results (H0 task 2)

Date: 2026-12-05. Oracle `a6d60ed`. Scratch venv python 3.14.8.
Command per file (from pin dir):

```bash
PYTHONDONTWRITEBYTECODE=1 <venv>/bin/python -m pytest -p no:cacheprovider -q <file>
```

Combined log: `verification/oracle/results/m1-pytest.log`
(`cargo run -q -p xtask -- oracle tests`: 525 passed, 6 skipped, 0 failed).

| Area | File (under pin `tests/`) | Result |
|---|---|---|
| config | `hermes_cli/test_config_env_refs.py` | 2 passed |
| config | `hermes_cli/test_config.py` | 169 passed, 4 skipped |
| state/session | `session_rules/test_session_ids.py` | 3 passed |
| state/session | `test_hermes_state_standin.py` | 38 passed, 1 skipped |
| provider | `providers/test_provider_registry.py` | 4 passed |
| provider | `agent/test_vertex_adapter.py` | 8 passed |
| prompt | `agent/test_prompt_builder.py` | 65 passed, 1 skipped |
| prompt | `agent/test_system_prompt.py` | 77 passed |
| tools | `tools/test_todo_tool.py` | 27 passed |
| tools | `tools/test_terminal_tool.py` | 12 passed |
| tools | `tools/test_read_file_schema_gating.py` | 6 passed |
| CLI | `hermes_cli/test_doctor.py` | 92 passed |
| CLI | `hermes_cli/test_active_sessions.py` | 22 passed |

Notes:

- Scratch venv adds `packaging` + `aiohttp` over the pinned venvs; with
  them, the probe's `test_system_prompt` (7), `test_read_file_schema_gating`
  (1), and `test_hermes_state_standin` (2) failures resolve to green.
- The m0-known red
  (`test_routed_records_follow_their_own_profiles_redaction_policy[routed-env-optout]`)
  passes here (3 passed); it reproduces only under the pinned venvs.
- pytest runs with conftest-managed homes: `HERMES_HOME` is not preset
  (a preset trips the real-home guard and turns one doctor test red).
