#!/usr/bin/env python3
"""Repeatable oracle runner (H0 task 1).

Runs upstream M1 tests and the three fixture captures against the pinned
oracle tree with a fixed environment. Every run logs the exact command,
python version, pin commit, and raw output.

Usage (from repo root):
  verification/oracle/run_oracle.py tests     # M1 upstream tests only
  verification/oracle/run_oracle.py capture   # prompt + provider + tool captures
  verification/oracle/run_oracle.py all       # both

Environment: uses the scratch venv python when invoked through it; the pin
tree is read-only (PYTHONDONTWRITEBYTECODE=1, pytest -p no:cacheprovider).
HERMES_HOME is NOT preset for pytest (conftest manages homes; a preset
trips the real-home guard). Capture scripts set their own temp homes.
"""
from __future__ import annotations

import argparse
import datetime
import os
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ORACLE_DIR = os.path.join(REPO, "verification", "oracle")
RESULTS_DIR = os.path.join(ORACLE_DIR, "results")
PIN_FILE = os.path.join(REPO, "upstream", "PINNED")

# M1 test files, mapped by the test-map probe (H0 task 2).
M1_TESTS = [
    "tests/hermes_cli/test_config_env_refs.py",
    "tests/hermes_cli/test_config.py",
    "tests/session_rules/test_session_ids.py",
    "tests/test_hermes_state_standin.py",
    "tests/providers/test_provider_registry.py",
    "tests/agent/test_vertex_adapter.py",
    "tests/agent/test_prompt_builder.py",
    "tests/agent/test_system_prompt.py",
    "tests/tools/test_todo_tool.py",
    "tests/tools/test_terminal_tool.py",
    "tests/tools/test_read_file_schema_gating.py",
    "tests/hermes_cli/test_doctor.py",
    "tests/hermes_cli/test_active_sessions.py",
]

CAPTURES = ["capture_prompt.py", "capture_provider.py", "capture_tool.py"]


def pin_commit() -> str:
    with open(PIN_FILE) as f:
        for line in f:
            if line.startswith("upstream_commit"):
                return line.split("=", 1)[1].strip()
    return "unknown"


def pin_dir() -> str:
    # Checkout dir uses the short hash; match by prefix.
    want = pin_commit()
    base = os.path.join(REPO, ".upstream-pin")
    for entry in sorted(os.listdir(base)):
        full = os.path.join(base, entry)
        if os.path.isdir(full) and (entry == want or want.startswith(entry)):
            return full
    raise RuntimeError(f"pin tree for {want} not found under {base}")


def run(cmd: list[str], log: str, env_extra: dict[str, str] | None = None) -> int:
    env = dict(os.environ)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    env.pop("HERMES_HOME", None)  # conftest manages homes; preset trips guard
    if env_extra:
        env.update(env_extra)
    header = (
        f"# command: {' '.join(cmd)}\n"
        f"# date: {datetime.datetime.now(datetime.timezone.utc).isoformat()}\n"
        f"# python: {sys.version.split()[0]}\n"
        f"# pin: {pin_commit()}\n"
    )
    proc = subprocess.run(cmd, cwd=pin_dir(), env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    os.makedirs(RESULTS_DIR, exist_ok=True)
    with open(os.path.join(RESULTS_DIR, log), "w") as f:
        f.write(header + proc.stdout)
    print(proc.stdout[-2000:])
    return proc.returncode


def cmd_tests() -> int:
    return run(
        [sys.executable, "-m", "pytest", "-p", "no:cacheprovider", "-q"] + M1_TESTS,
        "m1-pytest.log",
    )


def cmd_capture() -> int:
    rc = 0
    for script in CAPTURES:
        rc |= run([sys.executable, os.path.join(ORACLE_DIR, script)],
                  script.replace(".py", ".log"))
    return rc


def main() -> int:
    ap = argparse.ArgumentParser(description="Repeatable oracle runner (H0.1).")
    ap.add_argument("what", choices=["tests", "capture", "all"],
                    help="which oracle step to run")
    args = ap.parse_args()
    if not os.path.isdir(pin_dir()):
        print(f"pin tree missing: {pin_dir()} (symlink .upstream-pin/<pin>)",
              file=sys.stderr)
        return 2
    if args.what == "tests":
        return cmd_tests()
    if args.what == "capture":
        return cmd_capture()
    return cmd_tests() | cmd_capture()


if __name__ == "__main__":
    sys.exit(main())
