"""Exercise the local PR merge gate against a disposable, file-only Git remote."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parent


def executable(path, text):
    path.write_text("#!/bin/sh\nset -eu\n" + text)
    path.chmod(0o755)


class KnowledgeMergeTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="knowledge merge ")
        self.addCleanup(scratch.cleanup)
        home = Path(scratch.name)
        self.root = home / "checkout"
        self.root.mkdir()
        self.remote = home / "origin.git"
        self.events = home / "events"
        self.events.touch()
        stubs = home / "bin"
        stubs.mkdir()
        self.env = {
            **os.environ,
            "HOME": str(home),
            "GIT_ALLOW_PROTOCOL": "file",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": os.devnull,
            "REAL_GIT": shutil.which("git"),
            "PATH": f"{stubs}{os.pathsep}{os.environ['PATH']}",
            "ORIGIN": str(self.remote),
            "EVENTS": str(self.events),
        }
        # Preserve the script's GitHub origin check, but route network commands locally.
        executable(stubs / "git", """\
case "$1" in
  fetch|ls-remote|push) exec "$REAL_GIT" -c "url.$ORIGIN.insteadOf=https://github.com/HendrikReh/neondojo.git" "$@" ;;
  *) exec "$REAL_GIT" "$@" ;;
esac
""")
        executable(stubs / "gh", """\
state=OPEN
if [ "$(git --git-dir="$ORIGIN" rev-parse main)" = "$PR_HEAD" ]; then state=MERGED; fi
echo "$state main $PR_HEAD"
""")
        tools = self.root / "tools"
        tools.mkdir()
        for name in ("merge_local_pr.sh", "check_knowledge.sh"):
            shutil.copy2(TOOLS / name, tools / name)
        executable(tools / "verify_local.sh", 'echo "verify $*" >> "$EVENTS"\n')
        self.python = home / "BundleWalker/.venv/bin/python"
        self.python.parent.mkdir(parents=True)
        self.python.symlink_to(sys.executable)
        self.helper = home / "Library/Application Support/NeonGammonSuite/okf-sync/sync.py"
        self.helper.parent.mkdir(parents=True)
        self.helper.write_text("""\
import os, sys
from pathlib import Path
assert sys.flags.isolated and sys.argv[1:] == ["--check", os.environ["TREE"]]
events = Path(os.environ["EVENTS"])
with events.open("a") as log:
    print("audit", file=log)
if events.read_text().count("audit") == int(os.environ.get("REJECT_ON", "0")):
    sys.exit("changed page needs a new verification event")
""")
        self.page = self.root / "knowledge/page.md"
        self.page.parent.mkdir()
        self.page.write_text("original")
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "Test")
        self.git("config", "user.email", "test@example.com")
        self.git("remote", "add", "origin", "https://github.com/HendrikReh/neondojo.git")
        self.base = self.commit()
        self.git("clone", "--bare", "-q", ".", self.remote)

    def git(self, *args):
        return subprocess.check_output(
            ["git", *args], cwd=self.root, env=self.env, text=True
        ).strip()

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-qm", "test")
        return self.git("rev-parse", "HEAD")

    def merge(self, *, reject_on=0):
        self.head = self.commit()
        tree = self.git("ls-tree", "--format=%(objectname)", "HEAD", "knowledge")
        # Neither the checkout's HEAD nor a local edit is the PR tree.
        self.git("switch", "--quiet", "--detach", self.base)
        self.page.write_text("uncommitted edit")
        self.verify = f"verify --commit {self.head} --docs --neongammon --tachiai --release"
        result = subprocess.run(
            ["tools/merge_local_pr.sh", "1", "--release"],
            cwd=self.root,
            env={**self.env, "PR_HEAD": self.head, "REJECT_ON": str(reject_on), "TREE": tree},
            capture_output=True, text=True, timeout=20,
        )
        self.assertEqual(
            self.git("--git-dir", self.remote, "rev-parse", "main"),
            self.base if result.returncode else self.head,
        )
        self.calls = self.events.read_text().splitlines()
        return result

    def test_committed_tree_checked_before_and_after_full_verification(self):
        self.page.write_text("reviewed")
        result = self.merge()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls, ["audit", self.verify, "audit"])

    def test_stale_review_blocks_before_build(self):
        self.page.write_text("stale")
        result = self.merge(reject_on=1)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("new verification event", result.stderr)
        self.assertEqual(self.calls, ["audit"])

    def test_review_expiring_during_build_blocks_push(self):
        self.page.write_text("expiring")
        result = self.merge(reject_on=2)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("new verification event", result.stderr)
        self.assertEqual(self.calls, ["audit", self.verify, "audit"])

    def test_changed_knowledge_requires_local_helper(self):
        self.page.write_text("changed")
        self.helper.unlink()
        result = self.merge()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("sync.py", result.stderr)
        self.assertEqual(self.calls, [])

    def test_missing_interpreter_blocks_changed_bundle(self):
        self.page.write_text("changed")
        self.python.unlink()
        result = self.merge()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("BundleWalker/.venv/bin/python", result.stderr)
        self.assertEqual(self.calls, [])

    def test_unrelated_pr_needs_no_local_helper(self):
        self.helper.unlink()
        self.python.unlink()
        (self.root / "other").write_text("unrelated")
        result = self.merge()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls, [self.verify])

    def test_removing_the_whole_bundle_blocks_push(self):
        self.page.unlink()
        result = self.merge()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("knowledge/", result.stderr)
        self.assertEqual(self.calls, [])
