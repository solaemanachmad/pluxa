"""Read-only Kaggle tools for the Pluxa Hub."""
import argparse
import csv
import hmac
import io
import json
import os
import re
import subprocess
import tempfile
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import quote

ACCOUNT_PATTERN = r"[a-z][a-z0-9-]{0,31}"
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
            "properties": {
                "notebook": {"type": "string", "pattern": f"^{NOTEBOOK_PATTERN}$"},
                "account": {
                    "type": "string",
                    "pattern": f"^{ACCOUNT_PATTERN}$",
                    "description": "Account alias. Required when multiple accounts are configured.",
                },
            },
            "required": ["notebook"],
            "additionalProperties": False,
        },
        "annotations": {"readOnlyHint": True, "openWorldHint": True},
    }
    for name, description in TOOL_DESCRIPTIONS.items()
]

ACCOUNT_TOOL = {
    "name": "accounts",
    "description": "List configured Kaggle account aliases and notebook counts.",
    "inputSchema": {"type": "object", "additionalProperties": False},
    "annotations": {"readOnlyHint": True},
}


@dataclass(frozen=True)
class Account:
    notebooks: frozenset[str]
    token: str = field(repr=False, default="")


def allowlist(notebooks):
    if not isinstance(notebooks, list) or not 1 <= len(notebooks) <= 200 or any(
        not isinstance(item, str) or not re.fullmatch(NOTEBOOK_PATTERN, item) for item in notebooks
    ):
        raise ValueError("Configure exact owner/slug notebook references.")
    return frozenset(notebooks)


def load_accounts(environ):
    config = environ.get("PLUXA_KAGGLE_ACCOUNTS")
    if config is None:
        notebooks = [item.strip() for item in environ.get("PLUXA_KAGGLE_NOTEBOOKS", "").split(",") if item.strip()]
        return {"default": Account(allowlist(notebooks))}
    try:
        profiles = json.loads(config, object_pairs_hook=unique_object)
    except ValueError:
        raise ValueError("Configure valid Kaggle account JSON with unique aliases.") from None
    if not isinstance(profiles, dict) or not 1 <= len(profiles) <= 32:
        raise ValueError("Configure between 1 and 32 Kaggle account aliases.")
    accounts = {}
    used_tokens = set()
    for alias, notebooks in profiles.items():
        if not re.fullmatch(ACCOUNT_PATTERN, alias):
            raise ValueError("Invalid Kaggle account alias.")
        variable = "PLUXA_KAGGLE_TOKEN_" + alias.upper().replace("-", "_")
        token = environ.get(variable, "")
        if not token or token.strip() != token or any(ch.isspace() for ch in token):
            raise ValueError(f"Configure a valid secret in {variable}.")
        if token in used_tokens:
            raise ValueError("Use a distinct Kaggle token for each account alias.")
        used_tokens.add(token)
        accounts[alias] = Account(allowlist(notebooks), token)
    return accounts


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate alias")
        result[key] = value
    return result


def run_cli(command, token):
    env = {key: val for key, val in os.environ.items() if not key.startswith("PLUXA_KAGGLE_")}
    if not token:
        return subprocess.run(
            command, stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=15, env=env
        ).stdout

    env = {key: val for key, val in env.items() if not key.startswith("KAGGLE_")}
    with tempfile.TemporaryDirectory(prefix="pluxa-kaggle-") as config_dir:
        env.update(KAGGLE_API_TOKEN=token, KAGGLE_CONFIG_DIR=config_dir)
        return subprocess.run(
            command, stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=15, env=env
        ).stdout


def read_notebook(name, arguments, accounts):
    if name == "accounts":
        if arguments not in (None, {}):
            raise ValueError("Account listing accepts no arguments.")
        return {"accounts": [
            {"alias": alias, "notebook_count": len(profile.notebooks)}
            for alias, profile in sorted(accounts.items())
        ]}
    if name not in TOOL_DESCRIPTIONS:
        raise ValueError("Unknown Kaggle tool.")
    if not isinstance(arguments, dict) or "notebook" not in arguments or set(arguments) - {"notebook", "account"}:
        raise ValueError("Provide a notebook in owner/slug format and, when required, an account alias.")

    alias = arguments.get("account", next(iter(accounts)) if len(accounts) == 1 else None)
    if not isinstance(alias, str) or alias not in accounts:
        raise ValueError("Choose a configured account alias using the accounts tool.")
    account = accounts[alias]
    notebook = arguments["notebook"]
    if not isinstance(notebook, str) or notebook not in account.notebooks:
        raise ValueError("This notebook is outside the account's configured allowlist.")

    command = ["kaggle", "kernels", name, notebook]
    if name == "files":
        command.extend(["--csv", "--page-size", "50"])

    try:
        output = run_cli(command, account.token)
    except FileNotFoundError as exc:
        raise ValueError("Kaggle CLI is unavailable on the extension host.") from exc
    except subprocess.TimeoutExpired as exc:
        raise ValueError("Kaggle did not respond in time.") from exc
    except subprocess.CalledProcessError as exc:
        raise ValueError("Kaggle request failed. Check the notebook and credential configuration.") from exc

    if len(output) > MAX_OUTPUT_BYTES:
        raise ValueError("Kaggle response exceeds the extension output limit.")
    text = output.decode("utf-8-sig")
    result = {"account": alias, "notebook": notebook, "url": f"https://www.kaggle.com/code/{quote(notebook, safe='/')}"}
    if name == "status":
        result["status_message"] = text.strip()
    else:
        result["files"] = list(csv.DictReader(io.StringIO(text)))
        result["limit"] = 50
    return result


def rpc_response(request, accounts):
    if not isinstance(request, dict) or request.get("jsonrpc") != "2.0":
        return {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid request."}}

    envelope = {"jsonrpc": "2.0", "id": request.get("id")}
    method = request.get("method")
    if method == "tools/list":
        return {**envelope, "result": {"tools": [ACCOUNT_TOOL, *TOOLS]}}
    if method != "tools/call":
        return {**envelope, "error": {"code": -32601, "message": "Method not found."}}

    params = request.get("params")
    try:
        if not isinstance(params, dict) or not isinstance(params.get("name"), str):
            raise ValueError("Provide a tool name and notebook arguments.")
        result = read_notebook(params["name"], params.get("arguments"), accounts)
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

    def authenticated(self, expected=None):
        received = self.headers.get("Authorization", "").encode("utf-8")
        if expected is None:
            expected = self.server.authorization
        if expected and hmac.compare_digest(received, expected):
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
        is_check = self.path == "/connection/check"
        if not self.authenticated(self.server.connection_authorization if is_check else self.server.authorization):
            return
        if self.path not in ("/mcp", "/connection/check"):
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
        if is_check:
            if not isinstance(request, dict) or set(request) != {"notebook", "token"}:
                self.reply(400, {"error": "Invalid connection check"})
                return
            notebook, token = request["notebook"], request["token"]
            if not isinstance(notebook, str) or not re.fullmatch(NOTEBOOK_PATTERN, notebook) or not (
                isinstance(token, str) and re.fullmatch(r"[!-~]{16,512}", token)
            ):
                self.reply(400, {"error": "Invalid connection check"})
                return
            try:
                read_notebook("status", {"notebook": notebook}, {"check": Account(frozenset([notebook]), token)})
            except (ValueError, OSError):
                self.reply(422, {"error": "Kaggle could not verify this connection"})
                return
            self.reply(200, {"ok": True})
            return
        self.reply(200, rpc_response(request, self.server.accounts))

    def log_message(self, *_):
        # The Hub records tool outcomes. Do not log extension traffic or notebook references.
        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bind", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8710)
    args = parser.parse_args()
    token = os.environ.get("PLUXA_KAGGLE_EXTENSION_TOKEN", "")
    connection_token = os.environ.get("PLUXA_KAGGLE_CONNECTION_BEARER", "")
    if not (token or connection_token) or any(
        raw and not re.fullmatch(r"[A-Za-z0-9_-]{32,256}", raw) for raw in (token, connection_token)
    ) or (token and token == connection_token):
        parser.error("Configure distinct random bearer tokens for the enabled Kaggle endpoints.")
    try:
        accounts = load_accounts(os.environ) if token else {}
    except ValueError as exc:
        parser.error(str(exc))

    with HTTPServer((args.bind, args.port), KaggleHandler) as server:
        server.authorization = f"Bearer {token}".encode("ascii") if token else b""
        server.connection_authorization = f"Bearer {connection_token}".encode("ascii") if connection_token else b""
        server.accounts = accounts
        server.serve_forever()


if __name__ == "__main__":
    main()
