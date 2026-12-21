#!/usr/bin/env python3
"""Exercise the installed command as an external automation client."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

CLI = Path(sys.argv.pop(1)).resolve()


class MachineTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.root = self.base / "client's files"
        self.root.mkdir()
        self.env = dict(os.environ, SORTA_DIR=str(self.base / "state"), HOME=str(self.base))

    def call(self, action, *options, succeeds=True):
        result = subprocess.run([CLI, "machine", action, self.root, *options], cwd=self.base,
                                stdin=subprocess.DEVNULL, capture_output=True, env=self.env, timeout=30)
        self.assertEqual(result.returncode == 0, succeeds, result)
        response = json.loads(result.stdout)
        self.assertEqual(response["event"], "completed" if succeeds else "failed")
        self.assertEqual(response["protocol_version"], 1)
        return response["result" if succeeds else "error"]

    def test_round_trip(self):
        for mode, flags in [("rules", []), ("rename", ["--case", "snake"]), ("duplicates", [])]:
            with self.subTest(mode=mode):
                source = self.root / "Sample File.pdf"
                source.write_text("original")
                copy = self.root / "Second File.pdf"
                copy.write_text("original")
                options = ["--mode", mode, *flags]
                preview = self.call("preview", *options)
                self.assertTrue(preview["operations"])
                token = preview["review_token"]
                self.assertEqual(token, self.call("preview", *options)["review_token"])
                self.assertTrue(source.exists() and copy.exists())
                self.call("apply", *options, "--confirm", token, "--dry-run", succeeds=False)
                result = self.call("apply", *options, "--confirm", token)
                self.assertEqual(result["status"], "committed")
                self.assertFalse(source.exists() and copy.exists())
                self.call("apply", *options, "--confirm", token, succeeds=False)
                undo = self.call("undo", result["id"])
                self.assertFalse(source.exists() and copy.exists())
                self.call("undo", result["id"], "--confirm", token, succeeds=False)
                self.call("undo", result["id"], "--confirm", undo["review_token"])
                self.assertEqual(source.read_text(), "original")
                self.assertEqual(copy.read_text(), "original")

    def test_reject_stale_wrong_and_missing_confirmation(self):
        source = self.root / "Photo.jpg"
        source.write_text("one")
        token = self.call("preview")["review_token"]
        self.call("apply", succeeds=False)
        self.call("apply", "--confirm", "incorrect", succeeds=False)
        source.write_text("changed size")
        error = self.call("apply", "--confirm", token, succeeds=False)
        self.assertEqual(error["code"], "preview_mismatch")
        self.assertEqual(source.read_text(), "changed size")
        self.assertFalse((self.root / ".sorta").exists())


if __name__ == "__main__":
    unittest.main(verbosity=2)
