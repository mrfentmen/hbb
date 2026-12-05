#!/usr/bin/env python3
"""Capture oracle system-prompt fixture (H0 task 3).

Builds a minimal AIAgent against a fixed temp HERMES_HOME (empty: the
oracle seeds its default SOUL.md) and records build_system_prompt_parts
plus the joined prompt for one fixed user message. No network calls.

Writes verification/oracle/results/prompt.json (unredacted; temp paths
inside). redact.py turns it into verification/fixtures/prompt.json.
"""
from __future__ import annotations

import json
import os
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RESULTS = os.path.join(REPO, "verification", "oracle", "results")


def pin_dir() -> str:
    # Single pin source: upstream/PINNED. The checkout dir uses the short
    # hash, so match by prefix instead of exact name.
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
    home = tempfile.mkdtemp(prefix="hbb-oracle-home-")
    os.environ["HERMES_HOME"] = home
    os.environ["HERMES_INTERACTIVE"] = "0"
    sys.path.insert(0, pin_dir())

    from run_agent import AIAgent
    from agent.system_prompt import build_system_prompt_parts

    # Explicit creds required: env-only key is ignored on a fresh home.
    agent = AIAgent(
        provider="openai",
        api_key="sk-oracle-dummy-not-a-real-key",
        base_url="https://api.openai.com/v1",
        model="gpt-test",
        quiet_mode=True,
        skip_context_files=True,
        skip_memory=True,
        skip_background_review=True,
        max_iterations=1,
    )
    parts = build_system_prompt_parts(agent)
    assert set(parts) == {"stable", "context", "volatile"}, set(parts)
    assert parts["stable"] and parts["volatile"], "identity/volatile slots empty"
    # Match the upstream runtime join: filter empty tiers (system_prompt.py
    # builds "\n\n".join(p for p in ... if p)).

    fixture = {
        "provenance": {
            "script": "verification/oracle/capture_prompt.py",
            "conversation": [{"role": "user", "content": "Reply with exactly: ok"}],
            "agent_params": {
                "provider": "openai",
                "model": "gpt-test",
                "skip_context_files": True,
                "skip_memory": True,
            },
            "home": "fresh temp dir (oracle seeds default SOUL.md)",
        },
        "parts": parts,
        "system_prompt": "\n\n".join(p for p in [parts["stable"], parts["context"], parts["volatile"]] if p),
    }
    os.makedirs(RESULTS, exist_ok=True)
    out = os.path.join(RESULTS, "prompt.json")
    with open(out, "w") as f:
        json.dump(fixture, f, indent=2, sort_keys=True)
        f.write("\n")
    print(f"wrote {out} ({len(fixture['system_prompt'])} prompt chars)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
