#!/bin/bash
# Vibe-1 work runner. Launchd fires every 10 min; single-flight lock
# (stolen only after 45 min) keeps codex passes from overlapping; no
# cadence gate (work runs back-to-back). Pass killed after 35 min.
set -u
REPO="/Users/test/hbb"
STATE="$REPO/.night"; LOCK="$STATE/vibe-1.lock"; LAST="$STATE/vibe-1.last"; LOG="$STATE/vibe-1.log"
AGE_LIMIT=2700; FLIGHT_LIMIT=2100
mkdir -p "$STATE"
if [ "${1:-}" = "--dry-run" ]; then
  echo "DRY-RUN(work): repo=$REPO prompt=$( [ -f "$REPO/agents/night/vibe-1.md" ] && echo yes || echo NO) codex=$(command -v codex || echo MISSING) lock=$([ -d "$LOCK" ] && echo held || echo free)"
  exit 0
fi
if ! mkdir "$LOCK" 2>/dev/null; then
  lock_age=$(( $(date +%s) - $(stat -f %m "$LOCK" 2>/dev/null || echo 0) ))
  if [ "$lock_age" -gt "$AGE_LIMIT" ]; then rmdir "$LOCK" 2>/dev/null; mkdir "$LOCK" 2>/dev/null || exit 0; else exit 0; fi
fi
trap 'rmdir "$LOCK" 2>/dev/null' EXIT
cd "$REPO" || exit 0
RUNP=$(mktemp); trap 'rmdir "$LOCK" 2>/dev/null; rm -f "$RUNP"' EXIT
sed 's|/Users/test/Desktop/hermes but better|/Users/test/hbb|g' "$REPO/agents/night/vibe-1.md" > "$RUNP"
codex exec --skip-git-repo-check --dangerously-bypass-approvals-and-sandbox -C "$REPO" "$(cat "$RUNP")" >> "$LOG" 2>&1 &
pid=$!
( sleep "$FLIGHT_LIMIT"; kill "$pid" 2>/dev/null ) &
wd=$!
wait "$pid" 2>/dev/null
kill "$wd" 2>/dev/null
date +%s > "$LAST"
