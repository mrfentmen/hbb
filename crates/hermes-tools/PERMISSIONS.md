# Tool permission matrix (O28 tasks 85, 90)

Read/write/network risk per tool, and the approval each demands. The
agent loop denies by default; read-only tools run, everything else
prompts. Local tool behavior is owned by OpenCode-1; this file records
the contract the registry and loop enforce.

| Tool | Read | Write | Network | Approval |
|---|---|---|---|---|
| terminal | cwd files via argv | no direct write | no | NeedsApproval |
| read | files in scope | no | no | Auto (read-only) |
| write | parent dirs | files in scope | no | NeedsApproval |
| edit | files in scope | files in scope | no | NeedsApproval |
| search | file names/content | no | no | Auto (read-only) |
| todo | session list | session list | no | Auto (read-only) |
| mcp/* | via server | via server | via server | NeedsApproval, always |
| skill | skills dir | no | no | Auto (read-only) |
| web_fetch | no | no | yes | NeedsApproval, gated on |
| browser | no | no | yes | Unavailable (no backend) |
| delegate | n/a | n/a | n/a | Unavailable (no loop wiring) |

Guards (OpenCode-1): path traversal, symlink escape, device files, and
secret files are denied unless an explicit approval path allows them.
Secrets never appear in errors, logs, or fixtures. MCP entries always
prompt because execution happens on the remote server.

## M1 toolset vs parity target

M1 (SPEC §13) is 6 local tools: `terminal`, `read`, `write`, `edit`,
`search`, `todo`. All run locally with caps and sanitized output; only
read-only tools auto-approve, everything else prompts. No network tools.

The parity target is the full upstream set in
`crates/hermes-toolsets/src/data.rs` `DISTRIBUTIONS`: `default`,
`image_gen`, `research`, `science`, `development`, `safe`, `balanced`,
`minimal`, `terminal_only`, `terminal_web`, `creative`, `reasoning`,
`browser_use`, `browser_only`, `browser_tasks`, `terminal_tasks`,
`mixed_tasks`. Those distributions span the `web`, `vision`, `image_gen`,
`terminal`, `file`, and `browser` toolsets (plus `tts`, `skills`, `todo`,
`memory`, `session_search`, `cronjob`, `homeassistant`, `kanban`,
`code_execution`, `delegation`, `connections`, `computer_use`, and the
`hermes-*` bundles) — network, browser, vision, and messaging surfaces
that stay hidden or `NeedsApproval` until their backends land.
