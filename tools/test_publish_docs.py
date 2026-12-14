"""Verify handbook source selection and publication using local Git remotes."""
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


class PublishPagesTests(unittest.TestCase):
    """Use a real gh-pages branch and count both automatic and manual triggers."""

    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.remote = self.root / "pages.git"
        self.log = self.root / "events"
        tools = self.root / "bin"
        tools.mkdir()
        self.env = {
            **os.environ,
            "PATH": f"{tools}{os.pathsep}{os.environ['PATH']}",
            "NEONDOJO_DOCS_PYTHON": "/usr/bin/true",
            "GIT_ALLOW_PROTOCOL": "file",
            "GIT_CONFIG_COUNT": "4",
            "GIT_CONFIG_KEY_0": f"url.{self.remote.as_uri()}.insteadOf",
            "GIT_CONFIG_VALUE_0": "https://github.com/HendrikReh/neondojo.git",
            "GIT_CONFIG_KEY_1": "user.name", "GIT_CONFIG_VALUE_1": "Test",
            "GIT_CONFIG_KEY_2": "user.email", "GIT_CONFIG_VALUE_2": "test@example.com",
            "GIT_CONFIG_KEY_3": "commit.gpgsign", "GIT_CONFIG_VALUE_3": "false",
            "REMOTE": str(self.remote), "EVENTS": str(self.log),
            "SOURCE": "legacy:gh-pages:/", "RESULT": "success",
        }
        self.git("init", "-q", "-b", "main")
        index = self.root / "target/docs-site/index.html"
        index.parent.mkdir(parents=True)
        index.write_text("handbook")
        self.git("add", "-f", index)
        self.git("commit", "-qm", "source")
        self.git("init", "-q", "--bare", "-b", "gh-pages", self.remote)
        self.git("push", "-q", self.remote, "HEAD:gh-pages")

        def executable(path, script):
            path.write_text("#!/bin/bash\nset -eu\n" + script)
            path.chmod(0o755)

        executable(self.remote / "hooks/post-receive", 'echo push >> "$EVENTS"\n')
        executable(tools / "sleep", "exit 0\n")
        executable(tools / "curl", 'echo http >> "$EVENTS"\necho "HTTP/2 200"\n')
        executable(tools / "gh", r"""
repo=repos/HendrikReh/neondojo
sha=$(git --git-dir="$REMOTE" rev-parse refs/heads/gh-pages)
case "$*" in
    "api $repo/pages --jq "*) echo "$SOURCE" ;;
    "api $repo/deployments?environment=github-pages&sha=$sha --jq "*)
        if ! grep -q '^lookup$' "$EVENTS"; then echo lookup >> "$EVENTS"; exit 0; fi
        if [[ -n "${DUPLICATE:-}" ]]; then echo 43; fi
        echo 42 ;;
    "api $repo/deployments/43/statuses?per_page=1 --jq "*) echo failure ;;
    "api $repo/deployments/42/statuses?per_page=1 --jq "*)
        if ! grep -q '^waiting$' "$EVENTS"; then echo waiting >> "$EVENTS"; echo in_progress
        else echo "$RESULT" >> "$EVENTS"; echo "$RESULT"; fi ;;
    "api -X POST $repo/pages/builds"*) echo manual >> "$EVENTS" ;;
    *) echo "Unexpected GitHub request: $*" >&2; exit 1 ;;
esac
""")

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, env=self.env, text=True).strip()

    def publish(self, **overrides):
        return subprocess.run([SCRIPT, "--ref", "HEAD"], cwd=self.root,
                              env={**self.env, **overrides}, capture_output=True,
                              text=True, timeout=20)

    def test_only_the_push_triggers_publication_and_http_waits_for_success(self):
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log.read_text().splitlines(),
                         ["push", "lookup", "waiting", "success", "http"])
        self.assertEqual(self.git("--git-dir", self.remote, "rev-parse", "gh-pages^"),
                         self.git("rev-parse", "HEAD"))
        self.assertEqual(self.git("--git-dir", self.remote, "ls-tree", "--name-only", "gh-pages"),
                         ".nojekyll\nindex.html")
        self.assertEqual(self.git("--git-dir", self.remote, "show", "gh-pages:index.html"),
                         "handbook")

    def test_timeout_never_requests_another_build(self):
        result = self.publish(RESULT="queued")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Timed out", result.stderr)
        events = self.log.read_text().splitlines()
        self.assertEqual(events.count("push"), 1)
        self.assertNotIn("manual", events)
        self.assertNotIn("http", events)

    def test_wrong_pages_source_stops_before_changing_the_branch(self):
        result = self.publish(SOURCE="workflow::")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.log.exists())

    def test_deployment_failure_is_reported_without_a_second_trigger(self):
        result = self.publish(RESULT="failure")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.log.read_text().splitlines(), ["push", "lookup", "waiting", "failure"])
        self.assertIn("failure", result.stderr)

    def test_failed_duplicate_does_not_mask_an_existing_success_for_the_same_commit(self):
        first = self.publish()
        self.assertEqual(first.returncode, 0, first.stderr)
        again = self.publish(DUPLICATE="1")
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertEqual(self.log.read_text().splitlines().count("push"), 1)

    def test_identical_publication_does_not_trigger_a_second_deployment(self):
        first = self.publish()
        self.assertEqual(first.returncode, 0, first.stderr)
        again = self.publish()
        self.assertEqual(again.returncode, 0, again.stderr)
        triggers = [line for line in self.log.read_text().splitlines() if line in ("push", "manual")]
        self.assertEqual(triggers, ["push"])
        self.assertIn("Skipping push", again.stdout)
        self.assertNotIn("Published", again.stdout)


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
