# Tool permission matrix (O24 task 27)

Owner: OpenCode-2. Status matches SPEC section 13. Local M1 implementations
land in OpenCode-1; until they merge, the registry holds no M1 tools and the
matrix below is the contract they must meet. No row here grants access by
itself: the agent loop denies by default and prompts per ApprovalLevel.

| Tool | Read | Write | Network | Approval | Notes |
|---|---|---|---|---|---|
| terminal | cwd files via argv | no direct write | no | NeedsApproval | argv only, no shell string; cwd, env allowlist, timeout, output cap |
| read | files in scope | no | no | ReadOnly | binary detection, line range, size cap; guards deny traversal, symlink escape, devices, secrets |
| write | parent dirs | files in scope | no | NeedsApproval | atomic replace, parent creation rules, mode preservation |
| edit | files in scope | files in scope | no | NeedsApproval | exact-match replace, conflict on drift |
| search | file names/content | no | no | ReadOnly | name/content search with caps |
| todo | session list | session list | no | ReadOnly | session-scoped, real persistence |
| mcp/* | via server | via server | via server | NeedsApproval | always prompts; remote execution |
| skill | skills dir | no | no | ReadOnly | SKILL.md read-only; traversal rejected |
| web_fetch | no | no | yes | NeedsApproval | lands after M1; unregistered until real |
| web_search | no | no | yes | NeedsApproval | lands after M1; unregistered until real |
| browser | no | no | yes | NeedsApproval | no backend; never faked |
| delegate | n/a | n/a | n/a | NeedsApproval | schema only; wired with the real loop |

Guards (OpenCode-1): path traversal, symlink escape, device files, and
secret files are denied unless an explicit approval path allows them.
Secrets never appear in errors, logs, or fixtures.
