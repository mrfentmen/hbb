"""MCP HTTP fixture server for hermes-tools integration tests (test-only).

POSTs JSON-RPC to /mcp and answers tools/list and tools/call for one
tool: fixture_echo. Run: python3 mcp_http_fixture.py <port>.
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer


def answer(req):
    method = req.get("method")
    req_id = req.get("id")
    if method == "tools/list":
        return {"tools": [{
            "name": "fixture_echo",
            "description": "Echo text back (http fixture)",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {"type": "string", "description": "text to echo"}
                },
                "required": ["text"],
            },
        }]}
    if method == "tools/call":
        params = req.get("params", {})
        if params.get("name") != "fixture_echo":
            raise ValueError("unknown tool")
        text = params.get("arguments", {}).get("text", "")
        return {"content": [{"type": "text", "text": "echo:" + str(text)}]}
    if method == "initialize":
        return {"protocolVersion": "2024-11-05", "capabilities": {}}
    raise ValueError("method not found")


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length)
        try:
            req = json.loads(body)
            result = answer(req)
            payload = json.dumps(
                {"jsonrpc": "2.0", "id": req.get("id"), "result": result}
            )
        except ValueError as e:
            payload = json.dumps({
                "jsonrpc": "2.0", "id": None,
                "error": {"code": -32602, "message": str(e)},
            })
        except json.JSONDecodeError:
            payload = json.dumps({
                "jsonrpc": "2.0", "id": None,
                "error": {"code": -32700, "message": "parse error"},
            })
        data = payload.encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18221
    HTTPServer(("127.0.0.1", port), Handler).serve_forever()
