#!/usr/bin/env python3
"""Exercise the signed bundle CLI and a standalone installed copy in temporary folders."""

import argparse
import filecmp
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tempfile
import unittest


class BundledCLI(unittest.TestCase):
    bundle = None

    @classmethod
    def setUpClass(cls):
        cls.helper = cls.bundle / "Contents" / "Helpers" / "sorta"
        with (cls.bundle / "Contents" / "Info.plist").open("rb") as file:
            cls.revision = plistlib.load(file)["SortaRevision"]
        if not cls.helper.is_file() or not os.access(cls.helper, os.X_OK):
            raise AssertionError(f"Missing executable CLI helper: {cls.helper}")
        cls.install = tempfile.TemporaryDirectory(prefix="sorta installed CLI ")
        cls.addClassCleanup(cls.install.cleanup)
        bin_dir = Path(cls.install.name) / "bin with spaces"
        bin_dir.mkdir()
        cls.cli = bin_dir / "sorta"
        shutil.copy2(cls.helper, cls.cli)

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="sorta CLI test ")
        self.addCleanup(self.temp.cleanup)
        self.base = Path(self.temp.name)
        home = self.base / "home"
        home.mkdir()
        self.env = {
            "HOME": str(home),
            "SORTA_DIR": str(self.base / "sorta state"),
            "TMPDIR": str(self.base),
            "PATH": "/usr/bin:/bin",
            "LANG": "en_US.UTF-8",
        }
        self.config = self.base / "rules.yml"
        self.config.write_text(
            "rules:\n  - folder: Documents\n    keywords: [.txt]\n", encoding="utf-8"
        )

    def run_cli(self, *args, input=None, bundled=False, executable=None, succeeds=True):
        executable = executable or (self.helper if bundled else self.cli)
        result = subprocess.run(
            [str(executable), *map(str, args)],
            cwd=self.base,
            env=self.env,
            input=input,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        if succeeds:
            self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        else:
            self.assertNotEqual(result.returncode, 0, result.stdout)
        return result

    def test_bundle_and_installed_copy_expose_full_cli(self):
        bundled = self.run_cli("version", bundled=True).stdout
        self.assertEqual(self.run_cli("version").stdout, bundled)
        self.assertRegex(bundled, r"(?m)^sorta version [0-9]+\.[0-9]+\.[0-9]+")
        self.assertRegex(
            bundled,
            rf"(?m)^built on: [0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}} \({re.escape(self.revision)}\)$",
        )
        help_text = self.run_cli("--help").stdout
        for command in ("sort", "rename", "duplicates", "agent", "config", "history", "undo", "update"):
            self.assertRegex(help_text, rf"(?m)^  {command}\s")
            self.assertIn("Usage:", self.run_cli(command, "--help").stdout)

    def test_preview_cancel_apply_and_undo(self):
        root = self.base / "folder with spaces"
        root.mkdir()
        source = root / "notes.txt"
        source.write_text("original content", encoding="utf-8")
        args = ("--config-path", self.config)
        preview = self.run_cli(*args, "--dry-run", "sort", root)
        self.assertIn("Dry run complete", preview.stdout)
        self.assertEqual(source.read_text(encoding="utf-8"), "original content")
        self.assertFalse((root / "Documents").exists())
        self.assertFalse((root / ".sorta").exists())

        cancelled = self.run_cli(*args, "sort", root, input="n\n")
        self.assertIn("Operation cancelled", cancelled.stdout)
        self.assertTrue(source.exists())
        applied = self.run_cli(*args, "sort", root, input="y\n")
        self.assertIn("Committed transaction", applied.stdout)
        self.assertFalse(source.exists())
        self.assertEqual((root / "Documents" / "notes.txt").read_text(encoding="utf-8"), "original content")
        self.assertIn("Undid last operation", self.run_cli("undo", root, input="y\n").stdout)
        self.assertEqual(source.read_text(encoding="utf-8"), "original content")

    def test_shell_metacharacters_and_unicode_are_literal(self):
        root = self.base / "folder ; $(touch INJECTION) café"
        root.mkdir()
        name = "notes $(touch INJECTION) & café.txt"
        (root / name).write_text("keep me", encoding="utf-8")
        self.run_cli("--config-path", self.config, "sort", root, input="y\n")
        self.assertEqual((root / "Documents" / name).read_text(encoding="utf-8"), "keep me")
        self.assertFalse((self.base / "INJECTION").exists())
        self.run_cli("undo", root, input="y\n")
        self.assertEqual((root / name).read_text(encoding="utf-8"), "keep me")
        self.assertFalse((self.base / "INJECTION").exists())

    def test_symlink_destination_cannot_escape_root(self):
        root = self.base / "root"
        outside = self.base / "outside"
        root.mkdir()
        outside.mkdir()
        (root / "notes.txt").write_text("source", encoding="utf-8")
        (outside / "notes.txt").write_text("untouched", encoding="utf-8")
        (root / "Documents").symlink_to(outside, target_is_directory=True)
        result = self.run_cli("--config-path", self.config, "sort", root, input="y\n", succeeds=False)
        self.assertIn("symbolic link", result.stderr)
        self.assertEqual((root / "notes.txt").read_text(encoding="utf-8"), "source")
        self.assertEqual((outside / "notes.txt").read_text(encoding="utf-8"), "untouched")
        self.assertTrue((root / "Documents").is_symlink())

    def test_invalid_inputs_fail_without_changes(self):
        root = self.base / "root"
        root.mkdir()
        (root / "notes.txt").write_text("source", encoding="utf-8")
        self.run_cli("--unknown-flag", succeeds=False)
        self.run_cli("--config-path", self.config, "sort", root / "missing", succeeds=False)
        self.assertEqual(list(root.iterdir()), [root / "notes.txt"])

    def test_bundled_update_refuses_to_replace_signed_code(self):
        helper = self.base / "Sorta.app" / "Contents" / "Helpers" / "sorta"
        helper.parent.mkdir(parents=True)
        shutil.copy2(self.helper, helper)
        # A failed guard must not reach the network or touch the real bundle.
        self.env.update(HTTP_PROXY="http://127.0.0.1:1", HTTPS_PROXY="http://127.0.0.1:1", NO_PROXY="")
        result = self.run_cli("update", executable=helper, succeeds=False)
        self.assertIn("update Sorta.app", result.stderr)
        self.assertTrue(filecmp.cmp(self.helper, helper, shallow=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True, help="Path to Sorta.app")
    options, remaining = parser.parse_known_args()
    BundledCLI.bundle = options.bundle.resolve(strict=True)
    unittest.main(argv=[__file__, *remaining])
