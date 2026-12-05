#!/usr/bin/env bash
# Secret gate: tracked .env files and high-signal credential patterns.
set -euo pipefail
cd "$(dirname "$0")/.."

status=0

if git ls-files | grep -E '(^|/)\.env($|\.)' | grep -vE '\.env\.(example|sample|template)$'; then
    echo "secret scan: tracked .env file above" >&2
    status=1
fi

patterns='-----BEGIN (RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----|AKIA[0-9A-Z]{16}|ghp_[A-Za-z0-9]{36}|gho_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9]{20,}'

# These three fixtures contain deliberately fake credentials used to exercise
# the redactor. They are the only allowlisted paths; anything else fails unless
# the line carries an explicit `secret-scan: allow` marker for a test-only fake.
raw=$(git grep -nEI -e "$patterns" -- . \
    ':!tools/scan_secrets.sh' \
    ':!upstream/golden_redact.json' \
    ':!crates/hermes-logging/src/redact.rs' \
    ':!crates/hermes-agent/tests/parity_monitoring_redaction_cron.rs') && rc=0 || rc=$?
if [ "$rc" -eq 0 ]; then
    matches=$(printf '%s\n' "$raw" | grep -v 'secret-scan: allow' || true)
    if [ -n "$matches" ]; then
        printf '%s\n' "$matches"
        echo "secret scan: potential secret above" >&2
        status=1
    fi
elif [ "$rc" -ne 1 ]; then
    echo "secret scan: grep failed with status $rc" >&2
    status=1
fi

if [ "$status" -eq 0 ]; then
    echo "secret scan: clean"
fi
exit "$status"
