#!/usr/bin/env python3
"""Capture oracle tool fixture (H0 task 5).

Dispatches three tools directly through the oracle ToolRegistry — no agent
turn, no network: terminal echo in a sandbox dir, file read, todo
write + read-back. Tool modules self-register on import, so imports come
before dispatch.

Writes verification/oracle/results/tool.json (unredacted temp paths
inside). redact.py turns it into verification/fixtures/tool.json.
"""
from __future__ import annotations

import json
import os
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RESULTS = os.path.join(REPO, "verification", "oracle", "results")


def pin_dir() -> str:
    want = ""
    with open(os.path.join(REPO, "upstream", "PINNED")) as f:
        for line in f:
            if line.startswith("upstream_commit"):
                want = line.split("=", 1)[1].strip()
                break
    base = os.path.join(REPO, ".upstream-pin")
    for entry in sorted(os.listdir(base)):
        full = os.path.join(base, entry)
        if os.path.isdir(full) and (entry == want or want.startswith(entry)):
            return full
    raise RuntimeError(f"pin tree for {want} not found under {base}")


def main() -> int:
    os.environ["HERMES_HOME"] = tempfile.mkdtemp(prefix="hbb-oracle-home-")
    os.environ["HERMES_INTERACTIVE"] = "0"
    sys.path.insert(0, pin_dir())

    from tools.registry import registry
    import tools.terminal_tool  # noqa: F401  (self-registers "terminal")
    import tools.file_tools  # noqa: F401  (self-registers "read_file")
    from tools.todo_tool import TodoStore

    box = tempfile.mkdtemp(prefix="hbb-oracle-sandbox-")
    calls = []

    term_in = {"command": "echo hello-oracle && pwd", "workdir": box}
    term_out = registry.dispatch("terminal", term_in)
    calls.append({"tool": "terminal", "input": term_in, "output": term_out})

    with open(os.path.join(box, "hello.txt"), "w") as f:
        f.write("line1-oracle\nline2-oracle\n")
    read_in = {"path": os.path.join(box, "hello.txt")}
    read_out = registry.dispatch("read_file", read_in)
    calls.append({"tool": "read_file", "input": read_in, "output": read_out})

    store = TodoStore()
    todos = [
        {"id": "a", "content": "oracle probe alpha", "status": "pending"},
        {"id": "b", "content": "oracle probe beta", "status": "in_progress"},
    ]
    todo_write_out = registry.dispatch("todo_list", {"todos": todos}, store=store)
    calls.append({"tool": "todo_list", "input": {"todos": todos},
                  "output": todo_write_out})
    todo_read_out = registry.dispatch("todo_list", {}, store=store)
    calls.append({"tool": "todo_list", "input": {},
                  "output": todo_read_out, "read_back": True})
    assert todo_write_out == todo_read_out, "todo read-back differs"

    fixture = {
        "provenance": {
            "script": "verification/oracle/capture_tool.py",
            "registry": "tools/registry.py dispatch (direct, no agent turn)",
            "sandbox": "fresh temp dir per run",
        },
        "calls": calls,
    }
    os.makedirs(RESULTS, exist_ok=True)
    out = os.path.join(RESULTS, "tool.json")
    with open(out, "w") as f:
        json.dump(fixture, f, indent=2, sort_keys=True, default=str)
        f.write("\n")
    print(f"wrote {out} ({len(calls)} calls)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
