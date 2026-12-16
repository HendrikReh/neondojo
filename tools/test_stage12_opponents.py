"""Cross-family game coverage and locked input tests without licensed assets."""

import importlib.util
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import patch

if importlib.util.find_spec("numpy") is not None:
    sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
    try:
        import stage12_opponents as study
    finally:
        sys.path.pop(0)


def pair(seed, seat, changed):
    old = {"turns": 9, "points": 1, "cube": 1, "dropped": False, "correction": None}
    new = old.copy()
    if seat == 1 and changed:
        new.update(points=-1, turns=5, dropped=True, correction=[5, [0] * 26, False])
    return {"seed": seed, "seat": seat, "old": old, "new": new}


@unittest.skipUnless(importlib.util.find_spec("numpy"), "requires NumPy")
class Opponents(unittest.TestCase):
    def test_separate_seeds_and_only_opponent_depth_changes(self):
        seen = set()
        for arms in (study.paired.ARMS, study.ARMS):
            for _, _, _, start, n in arms.values():
                seeds = range(start, start + n)
                self.assertTrue(seen.isdisjoint(seeds))
                seen.update(seeds)
        for name, (_, depth, tested, _, _) in study.ARMS.items():
            self.assertEqual(tested, 1)
            self.assertEqual(name in study.DEEP, depth == 2)

    def test_equal_opponent_weights_and_frozen_shards(self):
        arms = {
            "a": ("tachiai", 2, 1, 100, 1),
            "b": ("stage12", 2, 1, 200, 3),
            "c": ("tachiai", 3, 1, 300, 1),
        }

        def invoke(_, job):
            return [
                pair(seed, seat, job["opponent"] == "tachiai")
                for seed in job["seeds"]
                for seat in (0, 1)
            ]

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(study, "ARMS", arms),
            patch.object(study, "DEEP", ("a", "b")),
            patch.object(study, "inputs", return_value={"key": 1}),
            patch.object(study.paired, "invoke", side_effect=invoke),
            redirect_stdout(StringIO()),
        ):
            data = Path(tmp)
            study.run(data, None, None, generate=True)
            result = json.loads((data / "results.json").read_text())
            self.assertEqual(result["equal_2ply"], {"delta": 0.5, "ci": [0.5, 0.5]})
            self.assertEqual(result["c"]["delta"], 1.0)
            (data / "b/200.jsonl").write_text("")
            with self.assertRaisesRegex(ValueError, "shards.json"):
                study.run(data, None, None, generate=False)

    def test_missing_opposite_seat_and_unstamped_games_fail(self):
        arms = {"bad": ("tachiai", 1, 1, 5, 1)}
        with tempfile.TemporaryDirectory() as tmp, patch.object(study, "ARMS", arms):
            data = Path(tmp)
            (data / "bad").mkdir()
            study.paired.write(data / "bad/5.jsonl", [pair(5, 0, False)])
            with self.assertRaises(ValueError):
                list(study.paired.records(data, "bad", arms=arms))
            with self.assertRaisesRegex(ValueError, "without frozen inputs"):
                study.run(data, None, None, generate=True)
