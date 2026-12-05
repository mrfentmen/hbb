#!/usr/bin/env python3
"""Docs gate: relative links resolve and task counts match the index."""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LINK = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
TASK_FILES = {
    "agents/buffy.md": 30,
    "agents/lyra.md": 30,
    "agents/rowan.md": 30,
    "agents/lapis.md": 60,
    "agents/codex.md": 30,
    "agents/opencode-1.md": 30,
    "agents/opencode-2.md": 30,
    "agents/hermes.md": 30,
    "agents/vibe.md": 30,
}
failures = []


def tracked_markdown():
    out = subprocess.run(
        ["git", "ls-files", "*.md"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout
    return [ROOT / line for line in out.splitlines() if line]


for doc in tracked_markdown():
    text = doc.read_text(encoding="utf-8", errors="replace")
    for match in LINK.finditer(text):
        raw = match.group(1).strip()
        if raw.startswith(("http://", "https://", "mailto:", "#")):
            continue
        target = raw.split("#", 1)[0].strip().strip("<>")
        if not target or target.startswith("/"):
            continue
        resolved = (doc.parent / target).resolve()
        if not resolved.exists():
            failures.append(f"{doc.relative_to(ROOT)}: broken link {raw}")

for rel, expected in TASK_FILES.items():
    path = ROOT / rel
    count = sum(1 for line in path.read_text().splitlines() if re.match(r"^- \[[ xX]\]", line))
    if count != expected:
        failures.append(f"{rel}: {count} tasks, expected {expected}")

todo = ROOT / "TODO.md"
todo_count = sum(1 for line in todo.read_text().splitlines() if re.match(r"^- \[[ xX]\]", line))
if todo_count != 80:
    failures.append(f"TODO.md: {todo_count} tasks, expected 80")

if failures:
    print("\n".join(failures), file=sys.stderr)
    sys.exit(1)
print("docs gate: clean")
