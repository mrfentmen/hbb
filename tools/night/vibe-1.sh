#!/bin/bash
# Vibe-1 night runner: cron fires every 10 min; this script gates to one
# flight per 40 min, single-flight (lock stolen only after 45 min). Each
# flight feeds agents/night/vibe-1.md to one headless codex exec pass,
# killed after 35 minutes. All output appends to .night/vibe-1.log; the
# flight timestamp lands in .night/vibe-1.last; the lock is the directory
# .night/vibe-1.lock and is released on exit whatever the outcome.
set -u

REPO="/Users/test/Desktop/hermes but better"
PROMPT="$REPO/agents/night/vibe-1.md"
STATE="$REPO/.night"
LOCK="$STATE/vibe-1.lock"
LAST="$STATE/vibe-1.last"
LOG="$STATE/vibe-1.log"
AGE_LIMIT=2400        # 40 min gate between flights
STEAL_LIMIT=2700      # steal a stale lock only after 45 min
FLIGHT_LIMIT=2100     # kill the pass after 35 min

mkdir -p "$STATE"

if [ "${1:-}" = "--dry-run" ]; then
  echo "DRY-RUN: repo=$REPO"
  echo "DRY-RUN: prompt exists: $([ -f "$PROMPT" ] && echo yes || echo NO)"
  echo "DRY-RUN: codex binary: $(command -v codex || echo MISSING)"
  if [ -d "$LOCK" ]; then
    lock_age=$(( $(date +%s) - $(stat -f %m "$LOCK" 2>/dev/null || echo 0) ))
    echo "DRY-RUN: lock held (age ${lock_age}s, steal after ${STEAL_LIMIT}s)"
  else
    echo "DRY-RUN: lock free"
  fi
  if [ -f "$LAST" ]; then
    now=$(date +%s); prev=$(cat "$LAST" 2>/dev/null || echo 0)
    echo "DRY-RUN: last flight $((now - prev))s ago (gate: >=${AGE_LIMIT}s)"
  else
    echo "DRY-RUN: no .last, gate open"
  fi
  echo "DRY-RUN: would run: codex exec --skip-git-repo-check --dangerously-bypass-approvals-and-sandbox -C \"$REPO\" \"\$(cat $PROMPT)\" >> $LOG 2>&1"
  echo "DRY-RUN: would write $LAST, kill after ${FLIGHT_LIMIT}s, release $LOCK"
  exit 0
fi

# --- single-flight lock (steal only if older than 45 min) ---
if ! mkdir "$LOCK" 2>/dev/null; then
  lock_age=$(( $(date +%s) - $(stat -f %m "$LOCK" 2>/dev/null || echo 0) ))
  if [ "$lock_age" -gt "$STEAL_LIMIT" ]; then
    rmdir "$LOCK" 2>/dev/null
    mkdir "$LOCK" 2>/dev/null || exit 0
  else
    exit 0
  fi
fi
trap 'rmdir "$LOCK" 2>/dev/null' EXIT

# --- 40-minute cadence gate ---
if [ -f "$LAST" ]; then
  now=$(date +%s); prev=$(cat "$LAST" 2>/dev/null || echo 0)
  [ $((now - prev)) -lt "$AGE_LIMIT" ] && exit 0
fi
date +%s > "$LAST"

# --- one headless pass, killed at 35 minutes ---
cd "$REPO" || exit 0
codex exec --skip-git-repo-check \
  --dangerously-bypass-approvals-and-sandbox -C "$REPO" \
  "$(cat "$PROMPT")" >> "$LOG" 2>&1 &
pid=$!
( sleep "$FLIGHT_LIMIT"; kill "$pid" 2>/dev/null ) &
watchdog=$!
wait "$pid" 2>/dev/null
kill "$watchdog" 2>/dev/null
