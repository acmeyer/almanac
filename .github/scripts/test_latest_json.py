"""Exercise the publication check with real signatures from a temporary key."""

import base64
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

import latest_json


class FeedTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dist = pathlib.Path(tmp.name)
        self.secret = self.dist / "test.key"
        public = self.dist / "test.pub"
        subprocess.run(["minisign", "-G", "-W", "-s", self.secret, "-p", public], check=True, capture_output=True)
        self.key = base64.b64encode(public.read_bytes()).decode()
        for name in latest_json.TARGETS:
            self.file = self.dist / name
            self.file.write_text(name)
            self.sign("version:1.2.3")

    def sign(self, version):
        sig = self.dist / "test.minisig"
        comment = f"timestamp:1\tfile:{self.file.name}\t{version}"
        subprocess.run(["minisign", "-S", "-s", self.secret, "-x", sig, "-m", self.file, "-t", comment], check=True)
        self.file.with_name(self.file.name + ".sig").write_bytes(base64.b64encode(sig.read_bytes()))

    def feed(self, success=False, mode="--all"):
        result = subprocess.run(
            [sys.executable, latest_json.__file__, self.dist, mode, "--pubkey", self.key,
             "--base-url", "https://example.invalid/", "--version", "1.2.3"],
            capture_output=True, text=True,
        )
        if success:
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads(result.stdout)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stdout, "")
        self.assertIn(self.file.name, result.stderr)

    def test_all_platforms(self):
        feed = self.feed(success=True)
        for name, targets in latest_json.TARGETS.items():
            for target in targets:
                self.assertEqual(feed["platforms"][target]["url"], f"https://example.invalid/{name}")

    def test_dry_run_verifies_one_platform(self):
        for name in latest_json.TARGETS:
            if name != self.file.name:
                (self.dist / name).unlink()
                (self.dist / (name + ".sig")).unlink()
        self.feed(success=True, mode="--verify")
        self.file.write_text("changed")
        self.feed(mode="--verify")

    def test_changed_file(self):
        self.file.write_text("changed")
        self.feed()

    def test_missing_file(self):
        self.file.unlink()
        self.feed()

    def test_wrong_or_ambiguous_version(self):
        self.sign("version:1.2.2")
        self.feed()
        self.sign("version:1.2.2\tversion:1.2.3")
        self.feed()


if __name__ == "__main__":
    unittest.main()
