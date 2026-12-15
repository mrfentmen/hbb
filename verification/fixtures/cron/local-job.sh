#!/bin/sh
# H6 task 69 fixture: real local short-schedule cron job payload.
# Appends one line per fire to a counter file; used as the job's --script
# (upstream no-agent mode: the script IS the job, its stdout is delivered
# verbatim — website/docs/user-guide/features/cron.md "No-agent mode",
# and the upstream missed-window test uses the same shape,
# tests/cron/test_missed_window_catchup.py:63-66).
echo "hbb-cron-fire $(date -u +%Y-%m-%dT%H:%M:%SZ)" >> "$HERMES_CRON_FIXTURE_LOG"
echo "fired"
