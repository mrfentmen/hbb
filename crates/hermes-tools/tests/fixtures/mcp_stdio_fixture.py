"""MCP stdio fixture server for hermes-tools integration tests (test-only).

Reads newline-delimited JSON-RPC from stdin, answers initialize,
tools/list (one tool: fixture_echo), and tools/call. Exits on EOF.
Production code never selects this file; tests spawn it as a child process.
"""
import json
import sys


def reply(req_id, result=None, error=None):
    msg = {"jsonrpc": "2.0", "id": req_id}
    if error is not None:
        msg["error"] = error
    else:
        msg["result"] = result
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()


def handle(req):
    method = req.get("method")
    req_id = req.get("id")
    if method == "initialize":
        return reply(req_id, {
            "protocolVersion": "2024-11-05",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fixture", "version": "0.1.0"},
        })
    if method == "tools/list":
        return reply(req_id, {
            "tools": [{
                "name": "fixture_echo",
                "description": "Echo text back (fixture)",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": {"type": "string", "description": "text to echo"}
                    },
                    "required": ["text"],
                },
            }]
        })
    if method == "tools/call":
        params = req.get("params", {})
        name = params.get("name")
        args = params.get("arguments", {})
        if name != "fixture_echo":
            return reply(req_id, error={"code": -32602, "message": "unknown tool"})
        text = args.get("text", "")
        return reply(req_id, {
            "content": [{"type": "text", "text": "echo:" + str(text)}]
        })
    return reply(req_id, error={"code": -32601, "message": "method not found"})


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except json.JSONDecodeError:
            sys.stdout.write(json.dumps({
                "jsonrpc": "2.0", "id": None,
                "error": {"code": -32700, "message": "parse error"},
            }) + "\n")
            sys.stdout.flush()
            continue
        handle(req)


if __name__ == "__main__":
    main()
