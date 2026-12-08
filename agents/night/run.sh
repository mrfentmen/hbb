#!/bin/bash
# Night runner: cron fires every 10 min; this script gates to one flight
# per 40 min, one at a time. Each flight feeds the prompt in prompt.md to
# claude -p with a 35-minute kill, logs everything, then releases the lock.
set -u

REPO="/Users/test/Desktop/hermes but better"
NIGHT="$REPO/agents/night"
STATE_DIR="$REPO/.claude-night"
LOCK="$STATE_DIR/flight.lock"
LAST="$STATE_DIR/last"
LOG="$STATE_DIR/night.log"
PROMPT="$NIGHT/prompt.md"
AGE_LIMIT=2400        # 40 min in seconds
FLIGHT_LIMIT=2100     # 35 min in seconds

mkdir -p "$STATE_DIR"

if [ "${1:-}" = "--dry-run" ]; then
  echo "DRY-RUN: repo=$REPO"
  echo "DRY-RUN: prompt exists: $([ -f "$PROMPT" ] && echo yes || echo NO)"
  if [ -d "$LOCK" ]; then
    echo "DRY-RUN: lock held"
  else
    echo "DRY-RUN: lock free"
  fi
  if [ -f "$LAST" ]; then
    now=$(date +%s); prev=$(cat "$LAST" 2>/dev/null || echo 0)
    echo "DRY-RUN: last flight $((now - prev))s ago (gate: >=${AGE_LIMIT}s)"
  else
    echo "DRY-RUN: no .last, gate open"
  fi
  echo "DRY-RUN: would run: claude -p --dangerously-skip-permissions \"\$(cat $PROMPT)\" >> $LOG"
  echo "DRY-RUN: would set $LAST, kill after ${FLIGHT_LIMIT}s, release $LOCK"
  exit 0
fi

# --- single-flight lock ---
if ! mkdir "$LOCK" 2>/dev/null; then
  lock_age=$(( $(date +%s) - $(stat -f %m "$LOCK" 2>/dev/null || echo 0) ))
  if [ "$lock_age" -gt "$AGE_LIMIT" ]; then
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

# --- one flight, killed at 35 minutes ---
claude -p --dangerously-skip-permissions "$(cat "$PROMPT")" >> "$LOG" 2>&1 &
pid=$!
( sleep "$FLIGHT_LIMIT"; kill "$pid" 2>/dev/null ) &
watchdog=$!
wait "$pid" 2>/dev/null
kill "$watchdog" 2>/dev/null
