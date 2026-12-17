"""Check suite exclusions without opening any private games or loading weights."""

import copy
import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

if importlib.util.find_spec("numpy") is not None:
    sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
    try:
        import suite_audit as audit
        import suite_history as history
        import suite_replay as replay
        import suite_sources as sources
        from gnubg_stage12 import START, after, flip
        from stage12_archive import key
    finally:
        sys.path.pop(0)


@unittest.skipUnless(importlib.util.find_spec("numpy"), "requires NumPy")
class SuiteHistory(unittest.TestCase):
    def setUp(self):
        self.one = after(START, [(8, 5), (6, 5)])
        self.two = after(START, [(13, 9)])
        self.row = {
            "board": START,
            "candidates": [self.one, self.two],
            "dice": [3, 1],
            "slot": 1,
        }
        self.legal = {"slot": 1, "candidates": [self.one, self.two]}

    def test_key_only_cube_requires_a_known_reference(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "manifest.jsonl"
            path.write_text(
                '{"kind":"cube","key":"known"}\n{"trials":2,"summary":{}}\n'
            )
            self.assertEqual(list(sources.positions(path, {"known": START})), [START])
            with self.assertRaises(KeyError):
                list(sources.positions(path, {}))

    def test_puretd_parent_preserves_colour_bars_and_counts(self):
        state = list(START[1:25]) + [1, 0, 0, 0, 1]
        state[23] -= 1
        self.assertEqual(sources.parent(state), [0, *state[:24], 1])
        state[25] = 1
        with self.assertRaises(ValueError):
            sources.parent(state)

    def test_drop_adds_a_final_pre_roll_board(self):
        g = {"turns": 1, "dropped": True, "trace": "fixed"}
        prior = {"seed": 1, "seat": 0, "old": g, "new": g}
        actual = {
            **prior,
            "old": {**g, "roots": [START, self.one]},
            "new": {**g, "roots": [START, self.two]},
        }
        self.assertEqual(len(replay.unpack(copy.deepcopy(actual), prior)), 3)
        changed = copy.deepcopy(actual)
        changed["new"]["trace"] = "different"
        with self.assertRaisesRegex(ValueError, "drift"):
            replay.unpack(changed, prior)
        actual["old"]["roots"].pop()
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            replay.unpack(actual, prior)

    def test_corrupt_resume_is_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp)
            spec = ["stage11r", 1, 1, 7, 1]
            record = {
                "inputs": {"source": {}, "spec": spec, "runner": "r"},
                "sha256": "invalid",
            }
            (path / "7-1.json").write_text(json.dumps(record))
            (path / "7-1.bin").write_bytes(b"bad")
            with self.assertRaisesRegex(ValueError, "Changed input"):
                replay.recover(None, "r", path, None, {}, spec)
            with self.assertRaisesRegex(ValueError, "Changed inputs"):
                replay.recover(None, "other", path, None, {}, spec)

    def test_packet_width_and_uniqueness(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "keys"
            for bad in (b"", b"short", key(START) * 2):
                path.write_bytes(bad)
                with self.assertRaises(ValueError):
                    history.packet(path)
            path.write_bytes(key(START))
            self.assertEqual(history.packet(path), {key(START)})

    def test_check_archive_alternatives_and_orientation(self):
        with patch.object(audit, "native", return_value=[self.legal]):
            for first, old in [
                ({key(flip(self.two))}, set()),
                (set(), {key(self.one)}),
            ]:
                with self.assertRaisesRegex(ValueError, "Surplus"):
                    audit.partition(None, [self.row], iter([self.row]), first, old)
            _, counts, slots, n = audit.partition(
                None, [self.row], iter([self.row]), set(), set()
            )
            self.assertEqual((counts, slots, n), ({"kept": 1}, {"1": 1}, 2))
            with self.assertRaisesRegex(ValueError, "Missing"):
                audit.partition(None, [self.row], iter([]), set(), set())
            with self.assertRaisesRegex(ValueError, "Different legal"):
                audit.partition(
                    None,
                    [{**self.row, "candidates": [self.one]}],
                    iter([]),
                    set(),
                    set(),
                )
