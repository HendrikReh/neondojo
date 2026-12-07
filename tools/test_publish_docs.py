"""Verify the revision chosen by the handbook publisher using a local Git remote."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("publish_docs.sh").resolve()


class PublishSourceTests(unittest.TestCase):
    def test_default_fetches_main_and_an_explicit_ref_stays_local(self):
        with tempfile.TemporaryDirectory() as tmp:
            upstream = Path(tmp) / "upstream"
            publisher = Path(tmp) / "publisher"

            def git(*args):
                return subprocess.check_output(["git", *args], text=True).strip()

            git("init", "-q", "-b", "main", upstream)
            index = upstream / "target/docs-site/index.html"
            index.parent.mkdir(parents=True)
            index.write_text("first")
            git("-C", upstream, "add", "-f", index)
            def commit(message):
                git("-C", upstream, "-c", "user.name=Test", "-c", "user.email=test@example.com",
                    "-c", "commit.gpgsign=false", "commit", "-qam", message)
                return git("-C", upstream, "rev-parse", "--short", "HEAD")

            first = commit("first")
            git("clone", "-q", upstream, publisher)
            index.write_text("second")
            second = commit("second")
            for args, expected in [(["--ref", "HEAD"], first), ([], second)]:
                output = subprocess.check_output([SCRIPT, "--dry-run", *args], cwd=publisher,
                    env={**os.environ, "NEONDOJO_DOCS_PYTHON": "/usr/bin/true"}, text=True)
                self.assertIn(f"at {expected})", output)
