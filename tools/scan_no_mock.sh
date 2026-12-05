#!/usr/bin/env bash
# No-mock gate: placeholder macros and explicit not-implemented panics.
# A documented deferred seam in a partial module is not a mock; fake success
# paths are caught in review, not by this regex.
set -euo pipefail
cd "$(dirname "$0")/.."

status=0
spec=':(glob)crates/**/*.rs'

if git grep -nE 'todo!\(|unimplemented!\(' -- "$spec"; then
    echo "no-mock scan: placeholder macro above" >&2
    status=1
fi

if git grep -nE 'panic!\("(not implemented|unimplemented|todo)' -- "$spec"; then
    echo "no-mock scan: not-implemented panic above" >&2
    status=1
fi

if [ "$status" -eq 0 ]; then
    echo "no-mock scan: clean"
fi
exit "$status"
