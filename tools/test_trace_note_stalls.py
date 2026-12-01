import csv
import tempfile
import unittest
from pathlib import Path

from perf.trace_note_stalls import breakdown, run


class NoteStallTraceTests(unittest.TestCase):
    def test_archived_outlier_joins_to_the_commit_of_match_43(self):
        archive = Path(__file__).resolve().parents[1] / "docs/reviews/sqlite-atomic-import.zip"
        with tempfile.TemporaryDirectory() as temp:
            output = Path(temp) / "summary"
            run([archive], output)
            with (output / "outliers.csv").open() as file:
                rows = list(csv.DictReader(file))
        prepared = [r for r in rows if r["engine"] == "sqlite-prepared" and r["mode"] == "import"]
        self.assertEqual(len(prepared), 40)
        longest = max(prepared, key=lambda r: int(r["total_ns"]))
        self.assertEqual(longest["note_revision"], "70")
        self.assertEqual(longest["blocking_import_ordinals"], "43")
        self.assertEqual(int(longest["total_ns"]), 2_181_659_166)
        self.assertEqual(int(longest["queue_match_commit_ns"]), 1_946_830_750)
        self.assertNotIn("queue_inline_checkpoint_ns", longest)

    def test_concurrent_checkpoint_time_is_reported_separately(self):
        def row(op, start, end, durations):
            return dict(op=op, start_ns=start, end_ns=end,
                        **dict(zip(("queue_ns", "begin_ns", "statement_ns", "commit_ns"), durations)))
        match = row("match", 10, 90, [8, 2, 8, 70])
        note = row("save", 30, 130, [60, 2, 8, 30])
        hooks = {
            90: dict(frames=1800, before_commit_ns=25, wal_hook_ns=70, hook_exit_ns=85, inline_checkpoint_rc=0),
            130: dict(frames=1801, before_commit_ns=102, wal_hook_ns=120, hook_exit_ns=121, inline_checkpoint_rc=None),
        }
        result = breakdown(note, 1, [match], hooks, [dict(start_ns=60, end_ns=115, kind="PASSIVE")])
        self.assertEqual(result["queue_match_commit_ns"], 60)
        self.assertEqual(result["queue_native_commit_ns"], 40)
        self.assertEqual(result["queue_inline_checkpoint_ns"], 15)
        self.assertEqual(result["note_native_commit_ns"], 18)
        self.assertEqual(result["note_inline_checkpoint_ns"], 0)
        self.assertEqual(result["response_background_checkpoint_ns"], 55)
        self.assertEqual(result["note_commit_background_checkpoint_ns"], 15)
