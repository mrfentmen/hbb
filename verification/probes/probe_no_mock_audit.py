#!/usr/bin/env python3
"""No-mock audit for probe code (H25 task 257; was H20 task 207).

Probe scripts must exercise the real wire path or the committed fixture
server. They must not monkeypatch the code under test or replace a network
call with a mock library. This audit scans ``verification/probes/*.py`` for
mock frameworks and placeholder markers; it excludes itself so its pattern
table is not a self-hit.

The fixture server (``gw_probe_server.py``) is a contract-shaped test double,
not a mock of the Rust gateway: the Rust probes in
``crates/hermes-gateway/tests/`` use real loopback TCP. ``xtask scan-no-mock``
covers the Rust side.

Run: python3 verification/probes/probe_no_mock_audit.py
"""

import re
import sys
from pathlib import Path

PROBES = Path(__file__).resolve().parent
AUDIT = Path(__file__).resolve()

CLASSES = {
    "mock framework": [
        r"\bunittest\.mock\b",
        r"\bfrom\s+unittest\s+import\s+mock\b",
        r"\bMagicMock\b",
        r"\bmonkeypatch\b",
        r"\bhttpretty\b",
        r"\brequests_mock\b",
        r"\bresponses\.(?:activate|add|start)\b",
        r"\bmock\.patch\b",
    ],
    "placeholder marker": [
        r"\bTODO\b",
        r"\bFIXME\b",
        r"\bNotImplementedError\b",
    ],
}


def main() -> int:
    targets = sorted(path for path in PROBES.glob("*.py") if path.resolve() != AUDIT)
    status = 0
    hits = {}
    for path in targets:
        text = path.read_text(encoding="utf-8", errors="replace")
        for cls, patterns in CLASSES.items():
            for pattern in patterns:
                for match in re.finditer(pattern, text):
                    line = text.count("\n", 0, match.start()) + 1
                    hits.setdefault(cls, []).append(
                        f"{path.name}:{line}: {match.group(0)}"
                    )

    for cls in CLASSES:
        found = hits.get(cls, [])
        if found:
            for entry in found:
                print(f"HIT {cls}: {entry}")
            status = 1
        else:
            print(f"clean {cls}")
    print(f"probe no-mock audit: {len(targets)} files scanned, exit {status}")
    return status


if __name__ == "__main__":
    sys.exit(main())
