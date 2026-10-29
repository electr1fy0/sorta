#!/usr/bin/env python3
"""Exercise the real bundled engine with isolated normal/adversarial fixtures."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import queue
import subprocess
import tempfile
import threading
import unittest
import uuid


class Engine:
    def __init__(self, binary, directory):
        self.messages = queue.Queue()
        environment = dict(os.environ, SORTA_DIR=str(directory / "legacy"))
        self.process = subprocess.Popen(
            [str(binary), "--data-dir", str(directory / "data"), "--cache-dir", str(directory / "cache"),
             "--global-config", str(directory / "global-config")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=environment,
        )
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        try:
            for line in self.process.stdout:
                self.messages.put(json.loads(line))
        except Exception as error:
            self.messages.put(error)
        finally:
            self.messages.put(EOFError("helper stdout closed"))

    def send(self, method, params=None, request_id=None):
        identifier = request_id or uuid.uuid4().hex
        message = {"protocol_version": 1, "request_id": identifier, "method": method, "params": params or {}}
        self.process.stdin.write(json.dumps(message).encode() + b"\n")
        self.process.stdin.flush()
        return identifier

    def receive(self):
        item = self.messages.get(timeout=20)
        if isinstance(item, Exception):
            raise item
        return item

    def call(self, method, params=None, succeeds=True):
        identifier = self.send(method, params)
        sequence = 0
        while True:
            response = self.receive()
            if response["request_id"] != identifier:
                raise AssertionError(f"unmatched response: {response}")
            if response["seq"] <= sequence:
                raise AssertionError("non-monotonic event sequence")
            sequence = response["seq"]
            if response["event"] == "progress":
                continue
            if succeeds and response["event"] != "completed":
                raise AssertionError(f"{method} failed: {response}")
            if not succeeds and response["event"] == "completed":
                raise AssertionError(f"{method} unexpectedly succeeded: {response}")
            return response.get("result", {}) if succeeds else response["error"]

    def close(self):
        if self.process.poll() is None:
            try:
                self.call("shutdown")
                self.process.stdin.close()
                self.process.wait(timeout=10)
            except Exception:
                self.process.kill()
                self.process.wait(timeout=10)
        self.reader.join(timeout=5)
        self.process.stdout.close()


RULES = "rules:\n  - folder: Documents\n    keywords: [.txt]\n  - folder: PDFs\n    keywords: [.pdf]\n"


def content_tree(root):
    return {
        str(path.relative_to(root)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in root.rglob("*")
        if path.is_file() and not path.is_symlink() and ".sorta" not in path.relative_to(root).parts
    }


class EngineIntegration(unittest.TestCase):
    binary = None

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="sorta-engine-test-")
        self.base = Path(self.temp.name)
        self.root = self.base / "files"
        self.root.mkdir()
        self.engine = Engine(self.binary, self.base)

    def tearDown(self):
        self.engine.close()
        self.temp.cleanup()

    def plan(self, mode="rules", **options):
        return self.engine.call("plan", {"root": str(self.root), "mode": mode, "config_text": RULES, **options})

    def operations(self, plan):
        operations = list(plan.get("operations") or [])
        cursor = plan.get("next_cursor", len(operations))
        total = plan.get("operation_count", len(operations))
        while cursor < total:
            page = self.engine.call("operations", {"plan_id": plan["id"], "cursor": cursor, "limit": 73})
            self.assertGreater(page["next_cursor"], cursor)
            operations.extend(page["operations"] or [])
            cursor = page["next_cursor"]
        self.assertEqual(len(operations), total)
        return operations

    def apply(self, plan, operations=None, key=None, succeeds=True):
        all_operations = self.operations(plan)
        if operations is None:
            operations = all_operations
        elif succeeds:
            by_id = {op["id"]: op for op in all_operations}
            selected = {op["id"] for op in operations}
            pending = list(selected)
            while pending:
                for dependency in by_id[pending.pop()].get("depends_on", []):
                    if dependency not in selected:
                        selected.add(dependency)
                        pending.append(dependency)
            operations = [op for op in all_operations if op["id"] in selected]
        return self.engine.call("apply", {"plan_id": plan["id"], "selection": {"include": [op["id"] for op in operations]},
                                          "idempotency_key": key or uuid.uuid4().hex}, succeeds=succeeds)

    def test_hello_and_read_only_preview(self):
        hello = self.engine.call("hello")
        self.assertEqual(hello["protocol_version"], 1)
        (self.root / "note.txt").write_text("note")
        before = content_tree(self.root)
        self.operations(self.plan())
        self.assertEqual(content_tree(self.root), before)
        self.assertFalse((self.root / ".sorta").exists())
        self.assertFalse((self.base / "global-config").exists())

    def test_selected_apply_idempotency_history_and_undo(self):
        (self.root / "a.txt").write_text("a")
        (self.root / "b.pdf").write_text("b")
        before = content_tree(self.root)
        plan = self.plan()
        selected = [op for op in self.operations(plan) if op.get("source") == "a.txt"]
        first = self.apply(plan, selected, "same-request")
        second = self.apply(plan, selected, "same-request")
        self.assertEqual(first["id"], second["id"])
        self.assertTrue((self.root / "Documents/a.txt").is_file())
        self.assertTrue((self.root / "b.pdf").is_file())
        history = self.engine.call("history", {"root": str(self.root)})["transactions"]
        self.assertEqual(len([record for record in history if record["status"] == "committed"]), 1)
        self.assertEqual(self.engine.call("inspect", {"root": str(self.root)})["transactions"], [])
        undo = self.engine.call("undo_plan", {"root": str(self.root), "transaction_id": first["id"]})
        self.apply(undo)
        self.assertEqual(content_tree(self.root), before)

    def test_duplicates_are_reversible_and_do_not_free_space(self):
        (self.root / "first.txt").write_bytes(b"same content" * 20)
        (self.root / "second.txt").write_bytes(b"same content" * 20)
        (self.root / "other.txt").write_text("different")
        before = content_tree(self.root)
        plan = self.plan("duplicates")
        self.assertEqual(len(plan["duplicate_groups"]), 1)
        record = self.apply(plan)
        holding = self.root / ".sorta/holding"
        self.assertTrue(any(path.is_file() for path in holding.rglob("*")))
        self.assertEqual(sum(path.stat().st_size for path in self.root.rglob("*") if path.is_file() and "transactions" not in path.parts), 489)
        repeated = self.plan("duplicates")
        self.assertEqual(repeated.get("operation_count", len(repeated.get("operations") or [])), 0)
        undo = self.engine.call("undo_plan", {"root": str(self.root), "transaction_id": record["id"]})
        self.apply(undo)
        self.assertEqual(content_tree(self.root), before)

    def test_deterministic_rename(self):
        (self.root / "Hello World.txt").write_text("hello")
        plan = self.plan("rename", case="snake")
        self.apply(plan)
        self.assertEqual((self.root / "hello_world.txt").read_text(), "hello")

    def test_large_review_pagination(self):
        for index in range(225):
            (self.root / f"file-{index}.txt").write_text(str(index))
        plan = self.plan()
        self.assertEqual(plan["operation_count"], 226)  # 225 moves + explicitly reviewed mkdir
        self.assertLessEqual(len(plan["operations"]), 100)
        operations = self.operations(plan)
        self.assertEqual(len({op["id"] for op in operations}), 226)

    def test_duplicate_members_are_paged_without_fingerprint_payloads(self):
        for index in range(130):
            (self.root / f"copy-{index:03}.txt").write_text("identical fixture")
        plan = self.plan("duplicates")
        group = plan["duplicate_groups"][0]
        self.assertEqual(group["member_count"], 130)
        self.assertEqual(len(group["members"]), 100)
        self.assertNotIn("fingerprints", group)
        page = self.engine.call("duplicate_members", {"plan_id": plan["id"], "group_id": group["id"], "cursor": 100, "limit": 100})
        self.assertEqual(len(page["members"]), 30)
        self.assertEqual(page["next_cursor"], 130)
        self.assertEqual(page["total"], 130)

    def test_explicit_zero_recursion_and_reserved_root(self):
        (self.root / "top.txt").write_text("root")
        nested = self.root / "nested"
        nested.mkdir()
        (nested / "inside.txt").write_text("nested")
        plan = self.plan(recurse_level=0)
        self.assertEqual([op["source"] for op in self.operations(plan) if op.get("source")], ["top.txt"])
        metadata = self.root / ".sorta"
        metadata.mkdir()
        (metadata / "user.txt").write_text("recovery data")
        error = self.engine.call("plan", {"root": str(metadata), "mode": "rules", "config_text": RULES}, succeeds=False)
        self.assertEqual(error["code"], "reserved_root")
        self.assertEqual((metadata / "user.txt").read_text(), "recovery data")

    def test_stale_source_and_destination_race_do_not_overwrite(self):
        source = self.root / "a.txt"
        source.write_text("original")
        plan = self.plan()
        source.write_text("changed since preview")
        self.apply(plan, succeeds=False)
        self.assertEqual(source.read_text(), "changed since preview")
        plan = self.plan()
        (self.root / "Documents").mkdir(exist_ok=True)
        destination = self.root / "Documents/a.txt"
        destination.write_text("unrelated file")
        self.apply(plan, succeeds=False)
        self.assertEqual(destination.read_text(), "unrelated file")
        self.assertEqual(source.read_text(), "changed since preview")

    def test_symlink_destination_and_traversal_are_rejected(self):
        outside = self.base / "outside"
        outside.mkdir()
        source = self.root / "a.txt"
        source.write_text("original")
        plan = self.plan()
        (self.root / "Documents").symlink_to(outside, target_is_directory=True)
        self.apply(plan, succeeds=False)
        self.assertEqual(list(outside.iterdir()), [])
        self.assertEqual(source.read_text(), "original")
        for folder in ["../escape", str(outside), ".sorta/transactions/bad"]:
            rules = f"rules:\n  - folder: {json.dumps(folder)}\n    keywords: [.txt]\n"
            self.engine.call("plan", {"root": str(self.root), "mode": "rules", "config_text": rules}, succeeds=False)

    def test_unknown_selection_empty_selection_and_missing_idempotency_key(self):
        (self.root / "a.txt").write_text("a")
        plan = self.plan()
        before = content_tree(self.root)
        self.engine.call("apply", {"plan_id": plan["id"], "selection": {"include": ["forged"]}, "idempotency_key": "forged"}, succeeds=False)
        self.engine.call("apply", {"plan_id": plan["id"], "selection": {"include": []}, "idempotency_key": "empty"}, succeeds=False)
        self.engine.call("apply", {"plan_id": plan["id"], "selection": {"include": [self.operations(plan)[0]["id"]]}}, succeeds=False)
        self.assertEqual(content_tree(self.root), before)

    def test_undo_does_not_overwrite_new_file(self):
        (self.root / "a.txt").write_text("a")
        record = self.apply(self.plan())
        (self.root / "a.txt").write_text("new file at original path")
        self.engine.call("undo_plan", {"root": str(self.root), "transaction_id": record["id"]}, succeeds=False)
        self.assertEqual((self.root / "a.txt").read_text(), "new file at original path")
        self.assertEqual((self.root / "Documents/a.txt").read_text(), "a")

    def test_config_revision_check_preserves_external_edits(self):
        document = self.engine.call("config", {"root": str(self.root)})
        saved = self.engine.call("save_config", {"root": str(self.root), "path": document["path"], "text": RULES, "revision": document["revision"]})
        path = Path(saved["path"])
        path.write_text(RULES + "# edited outside the app\n")
        self.engine.call("save_config", {"root": str(self.root), "path": str(path), "text": RULES, "revision": saved["revision"]}, succeeds=False)
        self.assertIn("edited outside", path.read_text())

    def test_missing_ai_credentials_and_invalid_frames(self):
        self.engine.call("plan", {"root": str(self.root), "mode": "goal", "instruction": "sort things"}, succeeds=False)
        self.engine.process.stdin.write(b'{"protocol_version":1,"request_id":"bad","method":"hello","params":{},"extra":true}\n')
        self.engine.process.stdin.flush()
        self.assertEqual(self.engine.receive()["event"], "failed")
        self.engine.call("hello")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--engine", type=Path, required=True)
    options, remaining = parser.parse_known_args()
    EngineIntegration.binary = options.engine.resolve(strict=True)
    unittest.main(argv=[__file__, *remaining], verbosity=2)
