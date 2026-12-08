"""Verify the revision chosen by the handbook publisher using a local Git remote."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("publish_docs.sh").resolve()


class PublishSourceTests(unittest.TestCase):
    def test_wrong_zensical_does_not_change_the_supplied_environment(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            python = root / "other-project-python"
            python.write_text('#!/bin/bash\nif [[ "$1" == -c ]]; then exit 1; fi\ntouch pip-was-called\n')
            python.chmod(0o755)
            result = subprocess.run(
                [SCRIPT, "--dry-run", "--ref", "HEAD"], cwd=root,
                env={**os.environ, "NEONDOJO_DOCS_PYTHON": str(python)},
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse((root / "pip-was-called").exists())
            self.assertIn("NEONDOJO_DOCS_PYTHON must point to an environment with Zensical 0.1.4.",
                          result.stderr)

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


class PublishZipTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.log = self.root / "gh.log"
        manifest = self.root / "crates/neondojo-desktop/Cargo.toml"
        manifest.parent.mkdir(parents=True)
        manifest.write_text('[package]\nversion = "2.0.0"\n')
        index = self.root / "target/docs-site/index.html"
        index.parent.mkdir(parents=True)
        index.write_text("handbook")
        self.git("init", "-q", "-b", "main")
        self.git("add", "-f", "crates", "target")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.com",
                 "-c", "commit.gpgsign=false", "commit", "-qm", "handbook fixture")
        self.git("tag", "v2.0.0")
        self.git("tag", "v2.0.1")
        tools = self.root / "bin"
        tools.mkdir()
        python = tools / "docs-python"
        python.write_text('#!/bin/bash\nif [[ "$2" == *tomllib* ]]; then exec "$TEST_PYTHON" "$@"; fi\n')
        python.chmod(0o755)
        gh = tools / "gh"
        gh.write_text(
            '#!/bin/bash\nprintf "%s\n" "$*" >> "$TEST_GH_LOG"\n'
            'if [[ "$1 $2" == "release view" ]]; then printf "%s\n" "$TEST_ASSETS"; fi\n'
        )
        gh.chmod(0o755)
        self.env = {
            **os.environ,
            "NEONDOJO_DOCS_PYTHON": str(python),
            "PATH": f"{tools}{os.pathsep}{os.environ['PATH']}",
            "TEST_PYTHON": sys.executable,
            "TEST_GH_LOG": str(self.log),
            "TEST_ASSETS": "SHA256SUMS",
        }

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def run_publisher(self, *args):
        return subprocess.run([SCRIPT, "--zip", *args], cwd=self.root, env=self.env,
                              capture_output=True, text=True)

    def test_zip_uses_the_release_archive_name(self):
        result = self.run_publisher("v2.0.0")
        self.assertEqual(result.returncode, 0, result.stderr)
        short = self.git("rev-parse", "--short=12", "HEAD")
        path = self.root / f"target/local-release/NeonDojo-Handbook-2.0.0-{short}.zip"
        self.assertTrue(path.is_file())
        self.assertFalse(self.log.exists())

    def test_zip_rejects_a_tag_with_the_wrong_version(self):
        result = self.run_publisher("v2.0.1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not match the NeonDojo version 2.0.0", result.stderr)
        self.assertFalse(self.log.exists())

    def test_upload_refuses_a_release_with_checksums(self):
        result = self.run_publisher("v2.0.0", "--upload")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("has SHA256SUMS", result.stderr)
        self.assertEqual(len(self.log.read_text().splitlines()), 1)
        self.assertIn("release view v2.0.0", self.log.read_text())

    def test_upload_without_checksums_never_clobbers(self):
        self.env["TEST_ASSETS"] = "COMMIT"
        result = self.run_publisher("v2.0.0", "--upload")
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.log.read_text().splitlines()
        self.assertEqual(len(calls), 2)
        self.assertIn("release upload v2.0.0", calls[-1])
        self.assertNotIn("--clobber", calls[-1])
