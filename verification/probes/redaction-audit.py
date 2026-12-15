#!/usr/bin/env python3
"""Second redaction audit (tasks 301-306): scan verification/fixtures for
credential-shaped material. Stdlib only (RULES §1: verification scripts must
not need the Python oracle to run).

Hard classes (any hit = exit 1): api_key, bearer, jwt, cookie, query_cred,
password, private_key. Soft classes (temp_path, home_path, username) are
reported for the evidence-file verdict; hits there are expected to be
synthetic fixture values.

Run: python3 verification/probes/redaction-audit.py
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]  # verification/
FIXTURES = ROOT / "fixtures"

# Hard: credential material. Soft: redaction-wave-one path/username classes,
# reported so the evidence file can classify each hit as synthetic or real.
CLASSES = {
    "api_key": [
        r"sk-[A-Za-z0-9_-]{16,}",
        r"AKIA[A-Z0-9]{16}",
        r"ghp_[A-Za-z0-9]{20,}",
        r"gho_[A-Za-z0-9]{20,}",
        r"xox[baprs]-[A-Za-z0-9-]{10,}",
        r"(?i)api[_-]?key[\"':= ]+[A-Za-z0-9._~+/-]{8,}",
    ],
    "bearer": [r"(?i)bearer\s+[A-Za-z0-9._~+/-]{6,}"],
    "jwt": [r"eyJ[A-Za-z0-9_-]{10,}"],
    "cookie": [r"(?i)cookie[\"':= ]+[^\s\";,]{8,}"],
    "query_cred": [
        r"[?&](?:token|access_token|api_?key|secret|password|sig|signature)=[^\s\"&]{4,}"
    ],
    "password": [r"(?i)\b(?:password|passwd)\b[\"':= ]+[^\s\"',}{]{4,}"],
    "private_key": [r"-----BEGIN [A-Z ]*PRIVATE KEY-----"],
    "temp_path": [r"/var/folders/[A-Za-z0-9_./-]+", r"/tmp/[A-Za-z0-9_./-]+"],
    "home_path": [r"/Users/[A-Za-z0-9_.-]+", r"/home/[A-Za-z0-9_.-]+"],
    "username": [
        r"(?i)\"(?:user(?:name)?|account|email)\"\s*:\s*\"[^\"]+\"",
    ],
}
HARD = ("api_key", "bearer", "jwt", "cookie", "query_cred", "password", "private_key")


def main() -> int:
    targets = sorted(
        p
        for p in FIXTURES.rglob("*")
        if p.is_file() and (p.suffix == ".json" or p.name == "PROVENANCE.md" or p.suffix in (".sh", ".txt"))
        and p.parent != FIXTURES  # root wave-one fixtures are h0-h1 scope
    )
    status = 0
    hits: dict[str, list[str]] = {}
    for path in targets:
        text = path.read_text(encoding="utf-8", errors="replace")
        rel = path.relative_to(ROOT)
        for cls, patterns in CLASSES.items():
            for pattern in patterns:
                for match in re.finditer(pattern, text):
                    line = text.count("\n", 0, match.start()) + 1
                    value = match.group(0)
                    hits.setdefault(cls, []).append(f"{rel}:{line}: {value[:60]}")
    for cls in CLASSES:
        found = hits.get(cls, [])
        tag = "HARD" if cls in HARD else "soft"
        if found:
            for entry in found:
                print(f"{tag} {cls}: {entry}")
        else:
            print(f"clean {cls}")
        if found and cls in HARD:
            status = 1
    files = len(targets)
    print(f"redaction audit: {files} files scanned, exit {status}")
    return status


if __name__ == "__main__":
    sys.exit(main())
