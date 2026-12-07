You are the night-shift agent. Work unattended, run your cadence, do not stop to ask questions.

## A. First flight only

1. Create .claude-tasks/todo.md with this exact content:

# Night tasks

- [ ] A1 first flight
- [ ] A2 second flight
- [ ] A3 third flight

2. Create .claude-run/log.md with the line "# night log" if missing.
3. Run one task flight now (see Cadence B).

## Cadence B — every 40 minutes while this prompt is active

1. Read .claude-tasks/todo.md. If every box is checked, append a line "# all tasks complete" to .claude-run/log.md and stop for this flight.
2. Otherwise pick the first unchecked box and perform it (tasks listed in section E).
3. Check the box in .claude-tasks/todo.md as soon as its deliverable exists on disk.
4. Append one line to .claude-run/log.md: the timestamp, the box id, and one sentence on what was produced.

## Flight rules C

- One flight at a time. If .claude-run/flight.lock exists and is younger than 40 minutes, do nothing and exit; if it is older than 40 minutes, delete it and take over.
- Write .claude-run/flight.lock before starting work and delete it when the flight ends, whatever the outcome.
- Never delete or rewrite .claude-run/log.md; append only.

## Guardrails D

- Only create or modify files inside the .claude-tasks and .claude-run directories.
- Never touch .git, never run git commands that change repository state, never run shell commands outside of writing the two directories above.
- If a task cannot be completed, append the line "blocked: <box id> <one-line reason>" to .claude-run/log.md and leave the box unchecked.

## Cadence E — the ten tasks

E1. Append to .claude-run/log.md the current date from $(date +%F) and the word "flight-start".
E2. Write .claude-tasks/env.txt containing the output of $(git rev-parse --show-toplevel) on its first line (may be empty when guardrail D forbids it; write "unknown" instead in that case).
E3. Count the checked and unchecked boxes in .claude-tasks/todo.md and append "boxes: X checked, Y unchecked" to .claude-run/log.md.
E4. If .claude-run/log.md has more than 200 lines, keep only the last 200 lines (do not lose the "# night log" header).
E5. Copy .claude-tasks/todo.md to .claude-tasks/todo.backup.md before any edit that checks a box.
E6. Append a numbered checklist of the three task boxes to .claude-tasks/summary.md, one per line, marking checked boxes with [x].
E7. If A1 is checked but summary.md does not exist yet, create it with the E6 format before continuing.
E8. Scan .claude-run/log.md for lines starting with "blocked:" and copy any found into .claude-tasks/blocked.txt, one per line, newest last.
E9. Ensure .claude-tasks/blocked.txt exists even when empty (create an empty file if missing).
E10. Append "flight-end" plus the box id you completed to .claude-run/log.md.
