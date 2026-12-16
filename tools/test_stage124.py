"""Stage 12.4 invariants without access to any engine assets."""

import importlib.util
import sys
import unittest
from collections import Counter
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import gnubg_stage12 as game
    import stage124_audit as audit
    import stage124_evaluate as evaluate
    import stage124_expert as expert
    import stage124_prepare as prepare
    import stage124_review as review
    from stage12_archive import key
    from stage122_contact import sample
finally:
    sys.path.pop(0)


START = game.START
LEFT = game.after(START, [(8, 5), (6, 5)])
RIGHT = game.after(START, [(13, 9)])
TURN = {
    "board": START,
    "dice": [3, 1],
    "position": "4HPwATDgc/ABMA",
    "turn": 0,
    "moves": [("left", LEFT, 0.1), ("right", RIGHT, -0.1)],
}
REPLY = {"legal_count": 2, "picks": [RIGHT, LEFT, LEFT], "slot": 8, "race": False}


def root():
    return sample(1, TURN, REPLY)


def choice():
    return evaluate.record(
        root(), {"parent": 0, "candidate": 1, "stage11r": 1}, root()["eq"]
    )


class Stage124Tests(unittest.TestCase):
    def test_audit_checks_source_scores_both_orientations_and_protected_moves(self):
        row, scores = root(), choice()
        audit.verify_turn(1, TURN, row, scores, set())
        with self.assertRaisesRegex(ValueError, "successor"):
            audit.verify_turn(1, TURN, row, scores, {key(game.flip(LEFT))})
        with self.assertRaisesRegex(ValueError, "grade"):
            audit.verify_turn(1, TURN, dict(row, eq=[0, 0]), scores, set())
        with self.assertRaisesRegex(ValueError, "loss"):
            audit.verify_turn(1, TURN, row, dict(scores, loss_meq={}), set())
        with self.assertRaisesRegex(ValueError, "protected"):
            audit.verify_turn(1, TURN, dict(row, slot=22), scores, set())

    def test_partitions_are_contiguous_and_independent(self):
        parts = prepare.PARTS
        self.assertEqual(list(parts), ["test", "valid", "train"])
        self.assertEqual(
            [g for pair in parts.values() for g in range(*pair)], list(range(5300))
        )
        self.assertEqual(len(set(prepare.indices(100000))), 8192)
        self.assertEqual(prepare.indices(100000), prepare.indices(100000))

    def test_even_filtered_test_turns_protect_both_successors_across_splits(self):
        known = {key(START)}
        stats = Counter()
        self.assertFalse(list(prepare.keep("test", [((1, TURN), REPLY)], known, stats)))
        self.assertEqual(stats["prior_root"], 1)
        self.assertTrue(all(key(game.flip(b)) in known for b in (LEFT, RIGHT)))
        flipped = {key(game.flip(RIGHT))}
        stats = Counter()
        self.assertFalse(
            list(prepare.keep("train", [((3300, TURN), REPLY)], flipped, stats))
        )
        self.assertEqual(stats["prior_successor"], 1)

    def test_excluded_categories_cannot_enter_development(self):
        for slot in (0, 17, 18, 19, 20, 21, 22, 23):
            reply = dict(REPLY, slot=slot, race=slot == 0)
            for partition in ("train", "valid"):
                stats = Counter()
                self.assertFalse(
                    list(prepare.keep(partition, [((1, TURN), reply)], set(), stats))
                )
                self.assertEqual(stats["other"], 1)

    def test_shortlist_keeps_missed_best_and_actual_parent(self):
        r = dict(
            root(),
            eq=[0, 3, 1, 4, 2],
            parent=0,
            prob5=0,
            names=list("abcde"),
            candidates=list(range(5)),
        )
        kept = expert.shortlist(r)
        self.assertEqual(kept["eq"], [4, 3, 2, 0])
        self.assertEqual(kept["candidates"], [3, 1, 4, 0])
        self.assertEqual(kept["names"][kept["parent"]], "a")
        self.assertEqual(kept["parent"], kept["prob5"])

    def test_next_roller_probabilities_have_the_opposite_sign(self):
        p = [0.4, 0.03, 0.01, 0.06, 0.02]
        expert.check_probs(p, 0.24)
        with self.assertRaises(ValueError):
            expert.check_probs(p, -0.24)
        with self.assertRaises(ValueError):
            expert.check_probs([0.4, 0.01, 0.03, 0.06, 0.02], 0.24)

    def test_gnubg_float_roundoff_preserves_the_grade(self):
        values = [-7.450580596923828e-09, 0.0, 0.0, 0.7245168685913086, 0.0]
        grade = 1.7245168685913086
        self.assertEqual(expert.check_probs(values, grade), [0, *values[1:]])
        for win in (-0.0001, float("nan")):
            with self.assertRaises(ValueError):
                expert.check_probs([win, *values[1:]], grade)
        with self.assertRaises(ValueError):
            expert.check_probs(values, grade + 2e-6)

    def test_candidate_only_replaces_the_ordinary_contact_network(self):
        def fake(_, mode, stream):
            batch = list(stream)
            if mode[0] == "stage123":
                return [
                    {
                        "slot": 22,
                        "selected": 0,
                        "board": root()["candidates"][0],
                        "route": "snake_v3",
                        "v3": 0,
                    }
                ]
            self.assertEqual(len(batch), 1)
            return [{"picks": [1], "slot": 8}]

        models = dict.fromkeys(("candidate", "priming", "broad", "v3"))
        rows = [dict(root(), slot=i, parent=0, prob5=0) for i in [8, 0, 21, 22]]
        with patch.object(evaluate, "native", fake):
            picks = list(evaluate.choices(rows, None, models))
        self.assertEqual([p["candidate"] for p in picks], [1, 0, 0, 0])
        self.assertEqual([p["stage122"] for p in picks], [1, 0, 0, 0])

    def test_missing_or_misaligned_secondary_scores_fail_closed(self):
        rows = [root()]
        refs = [{"index": 0, "game": 1, "turn": 0, "eq": [0.1, 0.0]}]
        with patch.object(evaluate, "indices", return_value=[0]):
            for ref in [[], [dict(refs[0], turn=2)], [dict(refs[0], eq=[0.1])]]:
                with self.assertRaises(ValueError):
                    list(evaluate.secondary_scores(rows, [{"parent": 0}], ref))

    def test_rollout_agreement_is_zero_without_a_simulation(self):
        q = review.query(
            dict(choice(), picks={"parent": "left", "candidate": "left"}),
            root(),
            False,
            8,
        )
        self.assertIsNone(q["query"])
        self.assertEqual(
            next(review.rollout_scores([q], []))["loss_meq"]["candidate"], 0
        )
        with self.assertRaises(ValueError):
            list(review.rollout_scores([q], [[0.1]]))

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "requires numpy")
    def test_rollout_reports_only_paired_differences(self):
        q = review.query(
            dict(choice(), picks={"candidate": "left", "parent": "right"}),
            root(),
            False,
            8,
        )
        with self.assertRaises(ValueError):
            list(review.rollout_scores([q], []))
        values = list(review.rollout_scores([q], [[0.05, 0.04]]))
        result = review.delta(values, "parent")["models"]["candidate"]
        self.assertAlmostEqual(result["delta_pr"], -5)
        self.assertNotIn("pr", result)


if __name__ == "__main__":
    unittest.main()
