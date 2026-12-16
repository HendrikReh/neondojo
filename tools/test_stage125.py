"""Stage 12.5 exercises pairing, data isolation, selection and XG coverage without assets."""

import importlib.util
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import stage125_evaluate as evaluate
    import stage125_expert as expert
    import stage125_prepare as prepare
    import stage125_review as review
    import stage125_xg as xg
    from gnubg_stage12 import START, after, flip
    from stage12_archive import key
finally:
    sys.path.pop(0)


def row(slot=1):
    return {
        "board": START,
        "game": 2900,
        "slot": slot,
        "turn": 1,
        "position": "start",
        "parent": 0,
        "names": ["a", "b"],
        "eq": [0.0, 0.03],
        "dice": [3, 1],
        "candidates": [after(START, [(8, 5), (6, 5)]), after(START, [(13, 9)])],
    }


class Stage125Test(unittest.TestCase):
    def test_only_selected_contacts_and_snake_can_change(self):
        old = {"parent": 1, "stage122": 1, "candidate": 0, "stage123": 1, "stage11r": 1}
        for slot in range(24):
            trial = 1 if slot in [1, 11] else None
            merged = evaluate.combine(slot, old, trial, [11])
            self.assertEqual(merged["combined"], int(slot == 22))
            self.assertEqual(merged["candidate"], int(slot in [11, 22]))
            self.assertEqual(merged["all_targets"], int(slot in [1, 11, 22]))
        with self.assertRaises(ValueError):
            evaluate.combine(22, old, 1, [1])

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "requires numpy")
    def test_validation_gain_required_per_slot(self):
        rows = [row(), row(11)]
        self.assertEqual(evaluate.select(rows, [0, 0], [1, 0])["slots"], [1])
        for bad in (dict(row(), game=0), dict(row(), parent=1), row(10)):
            with self.assertRaises(ValueError):
                evaluate.select([bad, row(11)], [0, 0], [1, 1])

    def test_training_uses_errors_and_both_contact_directions(self):
        rows = [dict(row(slot), eq=[0.01, 0], parent=1) for slot in [1, 1, 1, 11]]
        with patch.object(expert, "REVIEWS", 2):
            self.assertEqual([r["slot"] for r in expert.errors(rows)], [1, 11])
            with self.assertRaises(ValueError):
                expert.errors([dict(r, eq=[0.08, 0]) for r in rows])

    def test_archive_excludes_opposite_view_and_legal_successors(self):
        r = dict(row(), id="0")
        with (
            patch.object(
                prepare,
                "load",
                return_value={"frozen_positions_sha256": "a", "sample_size": 1},
            ),
            patch.object(prepare, "checked"),
            patch.object(prepare, "read", return_value=[r]),
            patch.object(prepare, "native", return_value=[r]),
        ):
            for b in [r["board"], *r["candidates"]]:
                blocked = {key(flip(b))}
                self.assertFalse(list(prepare.independent_xg(Path("."), None, blocked)))
                self.assertIn(key(r["board"]), blocked)
            self.assertEqual(list(prepare.independent_xg(Path("."), None, set())), [r])

    def test_priming_review_preserves_game_and_roll_weights(self):
        requests = list(review.rolls([row(11), row(10)]))
        self.assertEqual(len(requests), 21)
        self.assertEqual({q["seed"] for q in requests}, {2900})
        self.assertEqual(len(list(review.weighted("priming", requests))), 36)
        self.assertEqual(len(list(review.weighted("snake", requests))), 21)

    def test_zero_disagreement_makes_rollout_unnecessary(self):
        root = row(11)
        r = evaluate.record(root, {"stage124": 0, "candidate": 0}, root["eq"])
        pairs = review.record_set([root], [r], "priming", 5)
        self.assertIsNone(pairs[0][0]["query"])
        with self.assertRaises(ValueError):
            review.record_set([root], [dict(r, turn=9)], "priming", 5)

    def test_xg_probabilities_ignore_cubeful_equity_and_validate_nesting(self):
        self.assertAlmostEqual(xg.equity([0.01, 0.04, 0.4, 0.6, 0.1, 0.02, -0.8]), 0.27)
        for v in (
            [0, 0, 0.4, 0.2, 0, 0, 0],
            [0, 0, 0.4, 0.6, 0.1, 0.2, 0],
            [0, 0, 0.4, 0.6, 0.1, 0, float("nan")],
        ):
            with self.assertRaises(ValueError):
                xg.equity(v)

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "requires numpy")
    def test_xg_common_depth_missing_results_and_sign(self):
        rows = [
            {"id": i, "cluster": i, "picks": {"a": [1], "b": [2 if i != 2 else 1]}}
            for i in range(3)
        ]

        def move(i, level, p):
            return {"board": [i], "level": level, "eval": [0, 0, 1 - p, p, 0, 0, 0]}

        labels = {
            0: [move(1, 1002, 0.55), move(1, 3, 0.49), move(2, 3, 0.51)],
            1: [move(1, 3, 0.51), move(2, 2, 0.49)],
        }
        result = xg.compare(rows, labels, "a", "b")
        self.assertEqual(result["coverage"], {"4-ply": 1, "missing": 1, "agreement": 1})
        self.assertAlmostEqual(result["paired"]["models"]["a"]["delta_pr"], 10.0)
        self.assertNotIn("pr", result["paired"]["models"]["a"])


if __name__ == "__main__":
    unittest.main()
