import json
import os
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from server import load_accounts, read_notebook, rpc_response, run_cli


class KaggleAccountsTest(unittest.TestCase):
    env = {
        "PLUXA_KAGGLE_ACCOUNTS": '{"lab-a":["team-a/base"],"lab-b":["team-b/shared"]}',
        "PLUXA_KAGGLE_TOKEN_LAB_A": "fake-a",
        "PLUXA_KAGGLE_TOKEN_LAB_B": "fake-b",
    }

    def test_separate_account_tokens_and_allowlists(self):
        accounts = load_accounts(self.env)
        with patch("server.run_cli", return_value=b"complete") as cli:
            for alias, notebook, token in (
                ("lab-a", "team-a/base", "fake-a"),
                ("lab-b", "team-b/shared", "fake-b"),
            ):
                result = read_notebook("status", {"account": alias, "notebook": notebook}, accounts)
                self.assertEqual(result["account"], alias)
                self.assertEqual(cli.call_args.args, (["kaggle", "kernels", "status", notebook], token))
            with self.assertRaises(ValueError):
                read_notebook("status", {"account": "lab-b", "notebook": "team-a/base"}, accounts)
            with self.assertRaises(ValueError):
                read_notebook("status", {"notebook": "team-a/base"}, accounts)
            self.assertEqual(cli.call_count, 2)

    def test_child_environment_has_only_selected_kaggle_credentials(self):
        with patch.dict(os.environ, {
            **self.env, "KAGGLE_API_TOKEN": "shared", "KAGGLE_KEY": "legacy",
            "PLUXA_KAGGLE_EXTENSION_TOKEN": "adapter-token",
        }, clear=True), patch("server.subprocess.run") as cli:
            def inspect(*args, **kwargs):
                env = kwargs["env"]
                self.assertEqual(env["KAGGLE_API_TOKEN"], "fake-a")
                self.assertTrue(Path(env["KAGGLE_CONFIG_DIR"]).is_dir())
                self.assertNotIn("KAGGLE_KEY", env)
                self.assertFalse(any(key.startswith("PLUXA_KAGGLE_") for key in env))
                return SimpleNamespace(stdout=b"complete")

            cli.side_effect = inspect
            self.assertEqual(run_cli(["kaggle"], "fake-a"), b"complete")

    def test_discovery_and_legacy(self):
        accounts = load_accounts(self.env)
        reply = rpc_response({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                              "params": {"name": "accounts", "arguments": {}}}, accounts)
        body = json.loads(reply["result"]["content"][0]["text"])
        self.assertEqual(body["accounts"], [
            {"alias": "lab-a", "notebook_count": 1}, {"alias": "lab-b", "notebook_count": 1},
        ])
        legacy = load_accounts({"PLUXA_KAGGLE_NOTEBOOKS": "team-a/base"})
        with patch("server.run_cli", return_value=b"complete") as cli:
            read_notebook("status", {"notebook": "team-a/base"}, legacy)
            self.assertEqual(cli.call_args.args[1], "")

    def test_misconfiguration_fails_closed(self):
        for overrides in (
            {"PLUXA_KAGGLE_TOKEN_LAB_B": ""},
            {"PLUXA_KAGGLE_TOKEN_LAB_B": "fake-a"},
            {"PLUXA_KAGGLE_ACCOUNTS": '{"lab-a":["team-a/base"],"lab-a":["team-b/base"]}'},
        ):
            with self.subTest(overrides=overrides), self.assertRaises(ValueError):
                load_accounts({**self.env, **overrides})
