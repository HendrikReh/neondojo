"""Check paired scoring, payout validation and coverage without engine assets."""

import importlib.util
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

if importlib.util.find_spec("numpy") is not None:
    sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
    try:
        import stage12_strength as study
    finally:
        sys.path.pop(0)


def terminal(points):
    return {
        "points": points,
        "cube": 1,
        "dropped": False,
        "turns": 24,
        "correction": None,
    }


@unittest.skipUnless(importlib.util.find_spec("numpy"), "requires NumPy")
class PairedGames(unittest.TestCase):
    def test_jacoby_and_pass_are_scored_before_multiplication(self):
        for cube, points, drop in [(1, 2, False), (2, 4, True), (3, 3, False)]:
            game = {**terminal(points), "cube": cube, "dropped": drop}
            with self.assertRaises(ValueError):
                study.validate({"seed": 1, "seat": 0, "old": game, "new": game}, 1, 0)

    def test_unexplained_divergence_and_wrong_player_fail(self):
        row = {"seed": 2, "seat": 1, "old": terminal(1), "new": terminal(-1)}
        with self.assertRaisesRegex(ValueError, "Unexplained"):
            study.validate(row, 2, 1)
        row["new"].update(dropped=True, turns=4, correction=[4, [0] * 26, False])
        with self.assertRaisesRegex(ValueError, "Illegal correction"):
            study.validate(row, 2, 1)
        row["new"].update(turns=5, correction=[5, [0] * 26, False])
        study.validate(row, 2, 1)

    def test_seat_sign_and_shared_dice_are_preserved(self):
        # The opening side always wins the control. With the new profile
        # only the second seat changes outcome, for one point per game.
        rows = [
            {"seed": 2, "seat": k, "old": terminal(1), "new": terminal(1 - 2 * k)}
            for k in (0, 1)
        ]
        rows[1]["new"].update(dropped=True, turns=5, correction=[5, [0] * 26, False])
        with patch.object(study, "records", return_value=rows):
            score = study.summarize(None)
        self.assertEqual(score["stage12"]["points"], [0, 2])
        self.assertEqual(score["primary"]["delta"], 1.0)
        self.assertEqual(score["primary"]["ci"], [1.0, 1.0])
