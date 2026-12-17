"""Exercise the timing study without any engine or private game data."""

import importlib.util
import sys
import unittest
from pathlib import Path

if importlib.util.find_spec("numpy") is not None:
    sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
    try:
        import stage12_timing as timing
    finally:
        sys.path.pop(0)


def fixture(points, *, deep_double=True):
    game = {
        "points": points,
        "turns": 12,
        "first_take": 2 if abs(points) > 1 else None,
        "dropped": False,
        "cube": 2 if abs(points) > 1 else 1,
        "trace": "12" * 32,
        "later_cash": None,
    }
    trials = [
        {
            "seed": timing.TRIAL_SEED + i,
            "dice": sorted([1 + i // 6 % 6, 1 + i % 6], reverse=True),
            "wait": game.copy(),
            "original": game.copy(),
        }
        for i in range(72)
    ]
    return {
        "play": {
            "board": [0] * 26,
            "seed": timing.TRIAL_SEED,
            "cash": 1,
            "raw": [1.1, 1.3, 1],
            "response": [1.2, 1],
            "deep": [1.1, 1.2, 1],
            "deep_double": deep_double,
            "trials": trials,
        },
        "referee": {"seed": timing.REF_SEED, "trials": 1296, "marks": [1.1, 1.4, 1]},
    }


@unittest.skipUnless(importlib.util.find_spec("numpy"), "requires NumPy")
class Timing(unittest.TestCase):
    def test_select_before_scoring_and_exclude_takes(self):
        rows = [
            {"seed": i, "seat": 0, "new": {"correction": r}}
            for i, r in enumerate([None, [8, [0] * 26, False], [4, [0] * 26, True]])
        ]
        self.assertEqual([x["seed"] for x in timing.candidates(rows)], [1])
        for r in rows:
            r["old"] = {"points": 16}
        self.assertEqual([x["seed"] for x in timing.candidates(rows)], [1])

    def test_delay_minus_certain_point_and_root_uncertainty(self):
        positive = fixture(2, deep_double=False)
        negative = fixture(-1)
        result = timing.summarize([positive, negative])
        self.assertEqual(result["wait_once"], {"points": -0.5, "ci": [-2.0, 1.0]})
        self.assertEqual(result["defer_if_deep_waits"]["points"], 0.5)
        self.assertEqual(result["also_referee"], 1)
        self.assertEqual(result["upside"], 72)
        self.assertEqual(result["downside"], 144)
        self.assertIsNone(timing.summarize([negative])["where_deep_waits"])

    def test_missing_doubles_drift_and_bad_response_fail(self):
        case = {"board": [0] * 26}
        timing.verify(case, 0, fixture(2))
        for field in ("dice", "seed", "drift", "response", "take", "payout"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                row = fixture(2)
                sim = row["play"]
                trial = sim["trials"][0]
                if field == "dice":
                    trial["dice"] = [2, 1]
                elif field == "seed":
                    trial["seed"] += 1
                elif field == "drift":
                    trial["original"]["points"] = -2
                elif field == "response":
                    sim["response"] = [1, 1]
                elif field == "take":
                    trial["wait"]["first_take"] = 0
                else:
                    trial["wait"]["points"] = 3
                timing.verify(case, 0, row)
