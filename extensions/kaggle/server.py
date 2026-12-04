"""Read-only Kaggle tools for the Pluxa Hub."""
import argparse
import csv
import hmac
import io
import json
import os
import re
import subprocess
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import quote

NOTEBOOK_PATTERN = r"[a-z0-9][a-z0-9_-]{0,63}/[a-z0-9][a-z0-9_-]{0,127}"
MAX_REQUEST_BYTES = 8192
MAX_OUTPUT_BYTES = 64 * 1024
TOOL_DESCRIPTIONS = {
    "status": "Read the latest run status for an authorized Kaggle notebook.",
    "files": "List up to 50 output files from an authorized Kaggle notebook.",
}
TOOLS = [
    {
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {"notebook": {"type": "string", "pattern": f"^{NOTEBOOK_PATTERN}$"}},
            "required": ["notebook"],
            "additionalProperties": False,
        },
        "annotations": {"readOnlyHint": True, "openWorldHint": True},
    }
    for name, description in TOOL_DESCRIPTIONS.items()
]


def read_notebook(name, arguments, allowed):
    if name not in TOOL_DESCRIPTIONS:
        raise ValueError("Unknown Kaggle tool.")
    if not isinstance(arguments, dict) or set(arguments) != {"notebook"}:
        raise ValueError("Provide a notebook in owner/slug format.")
    notebook = arguments["notebook"]
    if not isinstance(notebook, str) or notebook not in allowed:
        raise ValueError("This notebook is outside the configured allowlist.")

    command = ["kaggle", "kernels", name, notebook]
    if name == "files":
        command.extend(["--csv", "--page-size", "50"])

    try:
        output = subprocess.run(
            command, stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=15
        ).stdout
    except FileNotFoundError as exc:
        raise ValueError("Kaggle CLI is unavailable on the extension host.") from exc
    except subprocess.TimeoutExpired as exc:
        raise ValueError("Kaggle did not respond in time.") from exc
    except subprocess.CalledProcessError as exc:
        raise ValueError("Kaggle request failed. Check the notebook and credential configuration.") from exc

    if len(output) > MAX_OUTPUT_BYTES:
        raise ValueError("Kaggle response exceeds the extension output limit.")
    text = output.decode("utf-8-sig")
    result = {"notebook": notebook, "url": f"https://www.kaggle.com/code/{quote(notebook, safe='/')}"}
    if name == "status":
        result["status_message"] = text.strip()
    else:
        result["files"] = list(csv.DictReader(io.StringIO(text)))
        result["limit"] = 50
    return result


def rpc_response(request, allowed):
    if not isinstance(request, dict) or request.get("jsonrpc") != "2.0":
        return {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid request."}}

    envelope = {"jsonrpc": "2.0", "id": request.get("id")}
    method = request.get("method")
    if method == "tools/list":
        return {**envelope, "result": {"tools": TOOLS}}
    if method != "tools/call":
        return {**envelope, "error": {"code": -32601, "message": "Method not found."}}

    params = request.get("params")
    try:
        if not isinstance(params, dict) or not isinstance(params.get("name"), str):
            raise ValueError("Provide a tool name and notebook arguments.")
        result = read_notebook(params["name"], params.get("arguments"), allowed)
        content = {"type": "text", "text": json.dumps(result, ensure_ascii=False)}
        return {**envelope, "result": {"content": [content]}}
    except ValueError as exc:
        content = {"type": "text", "text": str(exc)}
        return {**envelope, "result": {"isError": True, "content": [content]}}


class KaggleHandler(BaseHTTPRequestHandler):
    def setup(self):
        self.request.settimeout(5)
        super().setup()

    def reply(self, status, data):
        payload = json.dumps(data).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def authenticated(self):
        received = self.headers.get("Authorization", "").encode("utf-8")
        if hmac.compare_digest(received, self.server.authorization):
            return True
        self.reply(401, {"error": "Unauthorized"})
        return False

    def do_GET(self):
        if self.authenticated():
            if self.path == "/health":
                self.reply(200, {"ok": True})
            else:
                self.reply(404, {"error": "Not found"})

    def do_POST(self):
        if not self.authenticated():
            return
        if self.path != "/mcp":
            self.reply(404, {"error": "Not found"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= MAX_REQUEST_BYTES:
                raise ValueError
            request = json.loads(self.rfile.read(length))
        except (ValueError, UnicodeError, TimeoutError):
            self.reply(400, {"error": "Invalid request body"})
            return
        self.reply(200, rpc_response(request, self.server.allowed))

    def log_message(self, *_):
        # The Hub records tool outcomes. Do not log extension traffic or notebook references.
        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bind", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8710)
    args = parser.parse_args()
    token = os.environ.get("PLUXA_KAGGLE_EXTENSION_TOKEN", "")
    allowed = frozenset(filter(None, (
        item.strip() for item in os.environ.get("PLUXA_KAGGLE_NOTEBOOKS", "").split(",")
    )))
    if not re.fullmatch(r"[A-Za-z0-9_-]{32,256}", token) or not allowed or any(
        not re.fullmatch(NOTEBOOK_PATTERN, notebook) for notebook in allowed
    ):
        parser.error("Configure a random extension token and an allowlist of owner/slug notebooks.")

    with HTTPServer((args.bind, args.port), KaggleHandler) as server:
        server.authorization = f"Bearer {token}".encode("ascii")
        server.allowed = allowed
        server.serve_forever()


if __name__ == "__main__":
    main()
