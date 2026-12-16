"""Independent checks for the live cube study, without local engine assets."""

import importlib.util
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import stage12_cube_history as history
    import stage12_live_cube as live
    from gnubg_cube_history import choice
    from gnubg_stage12 import START, rolls
finally:
    sys.path.pop(0)


def fixture():
    # Keep a symmetric board to isolate cube transitions from the legal-play audit.
    stream = rolls(history.SEED, 1)
    rows = []
    for i, (owner, value, action) in enumerate(
        [
            (None, 1, "opening"),
            (None, 1, "take"),
            (0, 2, "hold"),
            (0, 2, "unavailable"),
            (0, 2, "pass"),
        ]
    ):
        r = {
            "game": 1,
            "turn": i,
            "player": i % 2,
            "board": START,
            "owner": owner,
            "value": value,
            "action": action,
        }
        if action != "pass":
            r.update(dice=next(stream), played=START)
        if action in ("take", "pass", "hold"):
            r["marks"] = {
                "take": [0.5, 0.9, 1],
                "pass": [0.9, 1.1, 1],
                "hold": [0.5, 0.2, 1],
            }[action]
        rows.append(r)
    return rows


class HistoryTests(unittest.TestCase):
    def test_owner_gets_next_redouble_and_passing_ends_game(self):
        rows = fixture()
        self.assertEqual(list(history.replay(1, rows)), rows)
        for turn, update in [
            (0, {"marks": [0.1, 0.2, 1]}),
            (2, {"owner": 1}),
            (2, {"value": 1}),
            (3, {"marks": [0.7, 0.8, 1]}),
            (4, {"dice": [6, 6]}),
            (1, {"action": "pass"}),
            (3, {"player": 0}),
        ]:
            with self.subTest(turn=turn, update=update), self.assertRaises(ValueError):
                bad = fixture()
                bad[turn].update(update)
                list(history.replay(1, bad))
        with self.assertRaisesRegex(ValueError, "Truncated"):
            list(history.replay(1, rows[:-1]))

    def test_pre_roll_filter_checks_future_unplayed_rolls_and_flipped_positions(self):
        row = fixture()[1]
        other = list(START)
        other[6] -= 1
        other[5] += 1
        legal = [{"slot": 2, "candidates": [START]} for _ in history.DICE]
        legal[-1] = {"slot": 2, "candidates": [START, other]}
        with patch.object(history, "native", return_value=legal) as run:
            blocked = {history.key(history.flip(other))}
            (r,) = history.scopes(None, [row], blocked)
            self.assertTrue(r["prior"])
            self.assertEqual(len(run.call_args.args[2]), 21)
            row["played"] = [0] * 26
            with self.assertRaisesRegex(ValueError, "Illegal checker play"):
                list(history.scopes(None, [row], blocked))

    def test_response_tie_and_offer_tie_are_separate(self):
        self.assertEqual(choice([0.6, 1, 1]), "take")
        self.assertEqual(choice([1.0, 1.1, 1]), "hold")
        self.assertEqual(choice([0.9, 1.01, 1]), "pass")
        with self.assertRaises(ValueError):
            choice([0.6, 0.7, 2])

    def test_puretd_bar_and_off_orientation(self):
        b = [2] + [0] * 24 + [1]
        b[1], b[24] = 11, -12
        self.assertEqual(live.puretd_board(b), (b[1:25], [1, 2], [3, 1], 0))

    def test_no_extension_to_specialists_or_owned_cubes(self):
        for slot in range(24):
            for owner in ("centered", "player"):
                self.assertEqual(
                    live.centered({"slot": slot, "cube_owner": owner}),
                    owner == "centered" and 1 <= slot <= 16,
                )

    def test_missing_wrong_seed_or_nonfinite_referee_result_is_rejected(self):
        jobs = [(("live", 1, 1), START, 42)]
        ok = {"seed": 42, "marks": [0.6, 1.1, 1], "trials": 1296}
        for data in [
            [],
            [ok, ok],
            [dict(ok, seed=41)],
            [dict(ok, trials=1295)],
            [dict(ok, marks=[0, float("nan"), 1])],
        ]:
            with self.assertRaises(ValueError):
                list(live.checked_scores(jobs, data))

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "needs NumPy")
    def test_paired_difference_uses_minimum_of_means_and_keeps_agreements(self):
        a = {
            "game": 1,
            "turn": 1,
            "action": "take",
            "stage12": [False, False],
            "cash": [True, False],
            "stage11r": [True, True],
            "standalone": [True, False],
        }
        b = dict(a, turn=2, stage12=[True, True], action="pass", stage11r=[False, True])
        c = dict(a, game=2, stage12=[True, False])
        scores = {("live", 1, 1): [0.4, 0.8, 1], ("live", 1, 2): [0.7, 1.4, 1]}
        result = live.signed([a, b, c], scores)["paired"]
        self.assertEqual((result["games"], result["decisions"]), (2, 3))
        self.assertAlmostEqual(result["models"]["cash"]["delta_pr"], -200 / 3)
        self.assertAlmostEqual(result["models"]["stage11r"]["delta_pr"], -50 / 3)
        with self.assertRaises(ValueError):
            live.signed([a], {})
