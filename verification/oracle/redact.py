#!/usr/bin/env python3
"""Redact oracle fixtures (H1 task 7).

Reads verification/oracle/results/*.json (raw captures, temp paths inside)
and writes verification/fixtures/*.json with secrets replaced:

- API keys / tokens (sk-*, Bearer, Cookie headers) -> <REDACTED_*>
- absolute temp/home paths (/var/folders/..., /tmp/..., user home) -> <TMPDIR>
- machine user names in paths -> <USER>

Dummy key sk-oracle-dummy-not-a-real-key never reaches fixtures (env
only), but the pattern rule still rewrites any sk-* value defensively.
"""
from __future__ import annotations

import json
import os
import re
import sys

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RESULTS = os.path.join(REPO, "verification", "oracle", "results")
FIXTURES = os.path.join(REPO, "verification", "fixtures")

RULES = [
    # Keys and tokens.
    (re.compile(r"sk-[A-Za-z0-9_-]{8,}"), "<REDACTED_API_KEY>"),
    (re.compile(r"(?i)(bearer\s+)[A-Za-z0-9._~+/-]+=*"), r"\1<REDACTED>"),
    (re.compile(r"(?i)(api[_-]?key[\"':\s=]+)[A-Za-z0-9._~+/-]{8,}"), r"\1<REDACTED>"),
    (re.compile(r"(?i)(cookie[\"':\s=]+)[^\s\";,]{8,}"), r"\1<REDACTED>"),
    # Temp and home paths (macOS /var/folders, /tmp, /Users/<name>).
    (re.compile(r"/var/folders/[A-Za-z0-9_./-]+"), "<TMPDIR>"),
    (re.compile(r"/tmp/[A-Za-z0-9_./-]+"), "<TMPDIR>"),
    (re.compile(r"/Users/[^/\s\"']+"), "/Users/<USER>"),
]


def redact_text(text: str) -> str:
    for pattern, replacement in RULES:
        text = pattern.sub(replacement, text)
    return text


def main() -> int:
    os.makedirs(FIXTURES, exist_ok=True)
    names = sorted(f for f in os.listdir(RESULTS) if f.endswith(".json"))
    if not names:
        print(f"no raw captures in {RESULTS}", file=sys.stderr)
        return 1
    for name in names:
        with open(os.path.join(RESULTS, name)) as f:
            raw = f.read()
        clean = redact_text(raw)
        # Round-trip check: invalid JSON fails here with exit 2, never
        # a committed corrupt fixture.
        try:
            json.loads(clean)
        except json.JSONDecodeError as exc:
            print(f"{name}: redaction broke JSON: {exc}", file=sys.stderr)
            return 2
        with open(os.path.join(FIXTURES, name), "w") as f:
            f.write(clean)
        changed = sum(1 for a, b in zip(raw.splitlines(), clean.splitlines()) if a != b)
        print(f"{name}: {changed} lines redacted")
    return 0


if __name__ == "__main__":
    sys.exit(main())
