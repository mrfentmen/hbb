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
