import csv
import tempfile
import unittest
from pathlib import Path

from perf.trace_note_stalls import breakdown, commit_io_rows, physical_writes, run, submission_phase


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

    def test_partial_blocking_commit_bounds_possible_flush_time(self):
        match = dict(op="match", start_ns=0, end_ns=100, begin_ns=1, statement_ns=9, commit_ns=90)
        note = dict(op="save", start_ns=70, end_ns=120, queue_ns=30, begin_ns=1,
                    statement_ns=1, commit_ns=18)
        def hook(start, end, flush):
            return dict(before_commit_ns=start, wal_hook_ns=end, hook_exit_ns=end, frames=1,
                        inline_checkpoint_rc=None, io={"fullfsync": {"ns": flush}})
        hooks = {100: hook(10, 100, 80), 120: hook(102, 120, 12)}
        result = breakdown(note, 1, [match], hooks, [])
        self.assertEqual(result["queue_fullfsync_lower_ns"], 20)
        self.assertEqual(result["queue_fullfsync_upper_ns"], 30)
        self.assertEqual(result["note_fullfsync_ns"], 12)

    def test_grouped_note_ack_after_match_counts_one_physical_flush(self):
        match = dict(op="match", end_ns=100, commit_ns=60)
        note = dict(op="save", end_ns=109, durable_ns=100, commit_ns=60)
        physical = physical_writes([note, match])
        hooks = {100: dict(before_commit_ns=45, wal_hook_ns=95, inline_checkpoint_rc=None,
                           io={"fullfsync": {"ns": 40, "calls": 1}})}
        [row] = commit_io_rows({}, physical, hooks, [])
        self.assertEqual((row["op"], row["ordinal"]), ("match+save", "1+1"))
        self.assertEqual((row["end_ns"], row["fullfsync_calls"]), (100, 1))

    def test_group_stalls_join_to_physical_commit_and_backup_window(self):
        archive = Path(__file__).resolve().parents[1] / "docs/reviews/sqlite-group-commit.zip"
        with tempfile.TemporaryDirectory() as temp:
            output = Path(temp) / "trace"
            run([archive], output)
            with (output / "outliers.csv").open() as f:
                grouped = [r for r in csv.DictReader(f) if r["engine"] == "sqlite-group"]
            with (output / "exposure.csv").open() as f:
                totals = {(r["mode"], r["submission_phase"]): r
                          for r in csv.DictReader(f) if r["engine"] == "sqlite-group"}
        self.assertEqual((totals["all", "all"]["saves"], totals["all", "all"]["stalls"]), ("6287", "15"))
        self.assertEqual((totals["midpoint", "during_backup"]["saves"],
                          totals["midpoint", "during_backup"]["stalls"]), ("118", "0"))
        self.assertEqual(len(grouped), 15)
        longest = max(grouped, key=lambda r: int(r["total_ns"]))
        self.assertEqual((longest["note_revision"], longest["joined_match_ordinal"]), ("293", "269"))
        self.assertEqual(int(longest["note_fullfsync_ns"]), 1_002_844_375)
        midpoint = [r for r in grouped if r["mode"] == "midpoint"]
        self.assertCountEqual([r["backup_relation"] for r in midpoint], ["before"] * 8 + ["after"])
        self.assertTrue(all(int(r["backup_gap_ns"]) > 0 for r in midpoint))
        self.assertEqual(sum(r["joined_match_ordinal"] == "" for r in midpoint), 5)


    def test_submission_phase_uses_half_open_windows(self):
        windows = {"import": (20, 100), "backup": (40, 60)}
        self.assertEqual([submission_phase(windows, t) for t in (19, 20, 39, 40, 59, 60, 99, 100)],
                         ["warmup", "before_backup", "before_backup", "during_backup",
                          "during_backup", "after_backup", "after_backup", "after_import"])
