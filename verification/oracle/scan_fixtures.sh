#!/usr/bin/env bash
# Secret scan over redacted fixtures (H1 task 8). Fails on any leak.
# Usage: verification/oracle/scan_fixtures.sh
set -euo pipefail
FIXTURES="$(cd "$(dirname "$0")/../fixtures" && pwd)"
fail=0
patterns=(
  'sk-[A-Za-z0-9_-]{8,}'
  '[Bb]earer [A-Za-z0-9._~+/-]+=*'
  '/var/folders/'
  '/tmp/hbb-oracle'
  '/tmp/hermes-oracle'
  '/Users/[^/<>"'\'']+'
)
for pat in "${patterns[@]}"; do
  # /Users/<USER> placeholder is the only allowed /Users hit.
  if grep -rEn "$pat" "$FIXTURES" | grep -v '/Users/<USER>' ; then
    echo "LEAK matching: $pat" >&2
    fail=1
  fi
done
if [ "$fail" -eq 0 ]; then
  echo "scan clean: no secrets in $FIXTURES"
fi
exit "$fail"
