#!/usr/bin/env python3
"""Parse-gate for verification fixtures: every verification/fixtures/**/*.json
must parse as JSON or this script exits nonzero. Stdlib json only (RULES §1:
verification scripts must not need the Python oracle to build or run).

Run: python3 verification/parse_all_fixtures.py
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent / "fixtures"


def main() -> int:
    files = sorted(ROOT.glob("**/*.json"))
    failures = []
    for path in files:
        try:
            json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as exc:
            failures.append(f"{path.relative_to(ROOT.parent)}: {exc}")
    print(f"fixture parse gate: {len(files)} JSON files checked")
    for line in failures:
        print(f"  FAIL {line}")
    if failures:
        print(f"fixture parse gate: {len(failures)} failure(s)")
        return 1
    print("fixture parse gate: all parse OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
