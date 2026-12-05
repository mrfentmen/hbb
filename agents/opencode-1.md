# OpenCode-1 — 100 tasks

Owner: OpenCode-1. Branch prefix: `agent/opencode-1/`.
Read [`RULES.md`](../RULES.md), [`ASSIGNMENTS.md`](ASSIGNMENTS.md), [`SPEC.md`](../SPEC.md),
and [`research/option-b/week-one.md`](../research/option-b/week-one.md) first.

Owned paths: `crates/hermes-tools/src/terminal.rs`, `read.rs`, `write.rs`,
`edit.rs`, `search.rs`, `todo.rs`, `guard.rs`; local tool tests.

## Independence rule

Implement against `ToolHandler`, `ToolResult`, and `ToolRegistry` already on
`main`. Do not wait for the new `Tool` trait or the loop. Test doubles live in
tests only. No shell strings, no path escape, no unbounded output.

OpenCode-2 owns `lib.rs`, `registry.rs`, `schema.rs`, `mcp.rs`, `web.rs`,
`browser.rs`, `skill.rs`, and `hermes-toolsets`. Do not edit those paths.

## O10 — Terminal argv (1–10)

- [ ] 1. Execute argv directly; never pass model text through a shell.
- [ ] 2. Resolve cwd inside the workspace or an approved backend.
- [ ] 3. Reject a cwd outside the sandbox.
- [ ] 4. Apply an environment allowlist; do not inherit secrets.
- [ ] 5. Pass stdin only when explicitly requested.
- [ ] 6. Enforce a wall-clock timeout.
- [ ] 7. Kill the whole process group on timeout.
- [ ] 8. Cap stdout and stderr independently.
- [ ] 9. Report byte counts and truncation flags.
- [ ] 10. Return typed errors for spawn, timeout, signal, and non-zero exit.

## O11 — Terminal hardening (11–20)

- [ ] 11. Handle a missing executable without a panic.
- [ ] 12. Handle a non-executable file with a typed error.
- [ ] 13. Handle a command that ignores SIGTERM; escalate to SIGKILL.
- [ ] 14. Handle a child that closes stdout early.
- [ ] 15. Handle interleaved stdout and stderr without deadlock.
- [ ] 16. Handle very large output without unbounded memory.
- [ ] 17. Strip ANSI escapes from model-facing output.
- [ ] 18. Sanitize control characters in output.
- [ ] 19. Redact secret-looking values before returning output.
- [ ] 20. Add tests for every failure path above.

## O12 — Read (21–30)

- [ ] 21. Read text files with line numbers.
- [ ] 22. Support an inclusive start/end line range.
- [ ] 23. Reject a range that exceeds the file.
- [ ] 24. Reject a range that exceeds the output cap.
- [ ] 25. Detect binary files and return a safe summary.
- [ ] 26. Detect invalid UTF-8 and return a safe summary.
- [ ] 27. Cap total bytes read and report truncation.
- [ ] 28. Preserve trailing newline behavior exactly.
- [ ] 29. Reject device files, FIFOs, and sockets.
- [ ] 30. Add tests for empty, one-line, and huge files.

## O13 — Write and edit (31–40)

- [ ] 31. Write atomically with temp file, fsync, and rename.
- [ ] 32. Preserve file mode on replace.
- [ ] 33. Create parents only within the workspace.
- [ ] 34. Refuse to write outside the workspace.
- [ ] 35. Refuse to overwrite a directory.
- [ ] 36. Implement exact-match edit with one replacement.
- [ ] 37. Reject a missing match with a typed error.
- [ ] 38. Reject an ambiguous match with a typed error.
- [ ] 39. Re-read before write and detect concurrent changes.
- [ ] 40. Add tests for atomicity, mode, conflicts, and ambiguity.

## O14 — Search names (41–50)

- [ ] 41. Search file names with a glob pattern.
- [ ] 42. Respect workspace-relative paths.
- [ ] 43. Skip ignored directories.
- [ ] 44. Skip binary files.
- [ ] 45. Cap the number of results.
- [ ] 46. Return deterministic ordering.
- [ ] 47. Reject a glob outside the workspace.
- [ ] 48. Handle symlinks without following escapes.
- [ ] 49. Report truncation when the cap is hit.
- [ ] 50. Add tests for nested, empty, and ignored directories.

## O15 — Search contents (51–60)

- [ ] 51. Search contents with a literal pattern.
- [ ] 52. Search contents with a regex pattern.
- [ ] 53. Return file, line number, and matched line.
- [ ] 54. Cap matches per file and total matches.
- [ ] 55. Skip binary and secret-store files.
- [ ] 56. Skip files above a size cap.
- [ ] 57. Handle invalid UTF-8 files safely.
- [ ] 58. Handle regex compile errors with a typed error.
- [ ] 59. Redact secret-looking matches in output.
- [ ] 60. Add tests for regex, caps, binary, and secret skips.

## O16 — Todo (61–70)

- [ ] 61. Create a session-scoped todo list.
- [ ] 62. Add a todo with a stable id.
- [ ] 63. Update content and status.
- [ ] 64. Complete and delete a todo.
- [ ] 65. List with stable ordering.
- [ ] 66. Reject an unknown id.
- [ ] 67. Reject duplicate ids.
- [ ] 68. Persist across a session reload.
- [ ] 69. Enforce a maximum item count.
- [ ] 70. Add tests for create, update, list, reload, and delete.

## O17 — Guards (71–80)

- [ ] 71. Block `..` traversal after canonicalization.
- [ ] 72. Block symlink escape.
- [ ] 73. Block hard-link escape where detectable.
- [ ] 74. Block device files.
- [ ] 75. Block FIFOs and sockets.
- [ ] 76. Block secret-store paths and `.env` files.
- [ ] 77. Block writes to the Hermes home credential files.
- [ ] 78. Add a configurable allowlist for extra roots.
- [ ] 79. Fail closed on canonicalization errors.
- [ ] 80. Add tests for every denial above.

## O18 — Approval metadata (81–90)

- [ ] 81. Attach a redacted command to terminal approval metadata.
- [ ] 82. Attach read/write paths and risk to file approval metadata.
- [ ] 83. Attach search scope and caps.
- [ ] 84. Attach todo counts, not contents.
- [ ] 85. Classify risk as read, write, network, or destructive.
- [ ] 86. Provide allow-once, allow-session, and deny choices.
- [ ] 87. Never auto-allow a destructive action.
- [ ] 88. Redact environment values from metadata.
- [ ] 89. Add metadata serialization tests.
- [ ] 90. Document the approval contract for the loop.

## O19 — Evidence (91–100)

- [ ] 91. Run local tool tests serially and in parallel; record both.
- [ ] 92. Add a temp-directory sandbox fixture helper.
- [ ] 93. Add a fuzz test for terminal input and file paths.
- [ ] 94. Add a redaction test for tool outputs.
- [ ] 95. Add a no-mock audit for owned files.
- [ ] 96. Publish evidence with exact commands and results.
- [ ] 97. Record known gaps without promoting partial work.
- [ ] 98. Add a changelog entry for local tools.
- [ ] 99. Re-run workspace fmt and clippy for owned files.
- [ ] 100. Verify the tool registry dispatches every owned tool.

Acceptance per task: its test passes. Package acceptance: no shell string, no
path escape, no unbounded output, and every denial is tested.
