"""Test the specialist protocol without loading private assets or test positions."""

import importlib.util
import random
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import gnubg_stage12 as game
    import stage123_evaluate as evaluate
    import stage123_prepare as prepare
    import stage123_review as review
    from stage122_positions import SNAKE, key
    from stage122_review import cases_for, reviewed
finally:
    sys.path.pop(0)


START = game.START
LEFT = game.after(START, [(8, 5), (6, 5)])
RIGHT = game.after(START, [(13, 9)])


def root(slot=10):
    return {
        "board": START,
        "turn": 6,
        "game": 1101,
        "position": "4HPwATDgc/ABMA",
        "dice": [3, 1],
        "slot": slot,
        "candidates": [LEFT, RIGHT],
        "eq": [0.25, 0.125],
        "names": ["a", "b"],
        "stage11r": 1,
        "parent": 1,
        "prob5": 0 if slot == 22 else 1,
    }


def reply(slot, route, index=0):
    return {
        "slot": slot,
        "selected": index,
        "route": route,
        "board": [LEFT, RIGHT][index],
        "v3": 1 if slot == 22 else None,
    }


class Stage123Tests(unittest.TestCase):
    def test_rolls_are_distinct_and_repeatable_within_a_turn(self):
        def generate():
            return list(prepare.extra_rolls([root()], random.Random(3)))

        self.assertEqual(generate(), generate())
        dice = {tuple(r["dice"]) for r in generate()}
        self.assertEqual(len(dice), 3)
        self.assertNotIn((3, 1), dice)
        self.assertTrue(all(6 >= a >= b >= 1 for a, b in dice))

    def test_augmented_candidates_respect_flips_and_validation_priority(self):
        dev = {"valid": [dict(root(), game=850)], "train": [root()]}

        def responses(_, mode, batch):
            return [{"slot": 10, "candidates": [LEFT, RIGHT]} for _ in batch]

        with patch.object(prepare, "native", responses):
            self.assertFalse(list(prepare.augment(dev, None, {key(game.flip(RIGHT))})))
            rows = list(prepare.augment(dev, None, set()))
        self.assertEqual([r["split"] for r in rows], ["valid"])

    def test_trigger_is_independent_of_snake_generator_group(self):
        for group in SNAKE:
            r = dict(root(22), stratum=group)
            for route, idx in [("prob5", 0), ("snake_v3", 1)]:
                result = evaluate.route_scores(r, reply(22, route, idx))
                self.assertEqual(result["loss_meq"]["candidate"], idx * 125)
                self.assertEqual(result["picks"][route], result["picks"]["candidate"])
            with self.assertRaises(ValueError):
                evaluate.route_scores(r, reply(22, "prob5", 1))

    def test_priming_never_replaces_reverse_matchup_or_backgame(self):
        for slot in range(24):
            if slot in (10, 22):
                continue
            with self.assertRaises(ValueError):
                evaluate.route_scores(root(slot), reply(slot, "priming"), 0)
            valid = evaluate.route_scores(root(slot), reply(slot, "prob5", 1), 0)
            self.assertEqual(valid["picks"]["parent"], valid["picks"]["candidate"])
        result = evaluate.route_scores(root(), reply(10, "priming"), 1)
        self.assertEqual(
            result["loss_meq"], {"candidate": 0, "parent": 125, "broad": 125, "stage11r": 125}
        )

    def test_bad_indices_missing_comparators_and_boards_are_rejected(self):
        for answer, broad in [
            (reply(10, "priming"), None),
            (reply(10, "priming"), 2),
            (reply(10, "priming", -1), 0),
            (reply(7, "priming"), 0),
            (dict(reply(10, "priming"), board=RIGHT), 0),
        ]:
            with self.assertRaises(ValueError):
                evaluate.route_scores(root(), answer, broad)

    def test_deep_review_checks_move_alignment_and_ignores_stage11r(self):
        r = root()
        decision = evaluate.route_scores(r, reply(10, "priming"), 0)
        plays = list(evaluate.review_plays([r], [decision], False))
        self.assertNotIn("stage11r", plays[0]["picks"])
        records = list(review.join([decision], plays, False))
        self.assertEqual(len(list(cases_for(records))), 2)
        plays[0]["picks"]["candidate"] = "b"
        with self.assertRaises(ValueError):
            list(review.join([decision], plays, False))

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "bootstrap needs NumPy")
    def test_secondary_difference_keeps_unchanged_decisions_in_denominator(self):
        originals = [root(), dict(root(7), game=1201)]
        scored = [
            evaluate.route_scores(originals[0], reply(10, "priming"), 0),
            evaluate.route_scores(originals[1], reply(7, "prob5", 1), 1),
        ]
        records = list(review.join(scored, evaluate.review_plays(originals, scored, False), False))
        result = review.differences(list(reviewed(records, [0.25, 0.125])), False)
        self.assertEqual(result["priming"]["parent"]["delta_pr"], -62.5)
        self.assertEqual(result["priming"]["broad"]["delta_pr"], 0)
        self.assertEqual(result["all"]["parent"]["delta_pr"], -31.25)
        self.assertNotIn("pr", result["all"]["parent"])


if __name__ == "__main__":
    unittest.main()
