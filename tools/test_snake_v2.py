"""Tests for the Stage 12 experiment. No native engine or private assets needed."""
import random
import unittest

from tools.neongammon import snake_v2 as exp


class SnakeTest(unittest.TestCase):
    def test_excludes_flipped_children_and_old_roots(self):
        root = [0, -1] + [0] * 11 + [2, 2, 3, 3, 5] + [0] * 5 + [-14, 0, 0]
        child = root.copy()
        child[13], child[12] = 1, 1
        self.assertEqual(len(root), 26)
        mirror = [0, 0, 14] + [0] * 5 + [-5, -3, -3, -2, -1, -1] + [0] * 10 + [1, 0]
        seen = exp.states(root, [child])
        self.assertIn(exp.identity(mirror), seen)
        self.assertIn(exp.identity(root), seen)

    def test_scores_the_offer_and_response_separately(self):
        self.assertAlmostEqual(exp.offer_loss([0.6, 0.4, 1.0], True), 0.2)
        self.assertAlmostEqual(exp.offer_loss([0.3, 1.4, 1.0], False), 0.7)
        self.assertAlmostEqual(exp.offer_loss([0.3, 1.4, 1.0], True), 0)
        self.assertAlmostEqual(exp.take_loss([0.3, 1.4, 1.0], True), 0.4)
        self.assertAlmostEqual(exp.take_loss([0.3, 1.4, 1.0], False), 0)

    def test_root_split_excludes_shared_positions(self):
        def row(n, after):
            return {"board": [0, n] + [0] * 24,
                    "moves": [{"board": [0, after] + [0] * 24}]}
        train = [row(3, 4), row(1, 2), row(7, 8)]
        valid = [row(5, 4), row(8, 9)]
        self.assertEqual(exp.disjoint(train, valid), [train[1]])

    def test_paired_score_covers_both_plies_and_each_offer_policy(self):
        a, b, c = [1], [2], [3]
        row = {"arms": [
            {"plays": [a, b], "double": True, "take": True, "review": False},
            {"plays": [c, a], "double": False, "take": False, "review": None},
        ]}
        ref = {"plays": [[a, .6, .01], [b, .4, .01], [c, .5, .01]]}
        scores = exp.score(row, [.6, .4, 1.0], ref)
        self.assertAlmostEqual(scores["checker1"][1], .1)
        self.assertAlmostEqual(scores["checker2"][0], .2)
        self.assertAlmostEqual(scores["offer"][0], .2)
        self.assertEqual(scores["offer"][1:], [0., 0., 0.])
        self.assertNotIn("take", scores)
        self.assertEqual(exp.score(row, [.1, 1.5, 1.0], None)["take"], [.5, 0.])
        ref["plays"].pop()
        with self.assertRaises(ValueError):
            exp.score(row, [.6, .4, 1.0], ref)

    def test_blanket_control_rejects_only_eligible_offers(self):
        row = {"arms": [{"double": True, "review": True, "take": True},
                        {"double": True, "review": None, "take": True}]}
        result = exp.score(row, [0.25, 1.5, 1.0], None)
        self.assertEqual(result["blanket_v1"], [.75, 0.])
        self.assertEqual(result["blanket_v2"], [0., 0.])

    def test_bar_stress_keeps_fifteen_men_per_side_and_a_far_prime(self):
        rng = random.Random(3253)
        for count in (1, 2, 3, 4):
            for _ in range(10):
                board = exp.bar_stress(rng, count)
                self.assertEqual(board[0], count)
                self.assertEqual(sum(max(0, n) for n in board[1:]), 15)
                self.assertEqual(-sum(board[19:25]) + count, 15)
                self.assertTrue(any(min(board[i:i+4]) >= 2 for i in range(13, 16)))

    def test_bad_rollout_cannot_hide_behind_a_finite_best_move(self):
        row = {"arms": [{"plays": [[1], [1]], "double": False, "take": True, "review": None},
                        {"plays": [[1], [1]], "double": False, "take": True, "review": None}]}
        with self.assertRaises(ValueError):
            exp.score(row, [.2, .4, float("nan")], None)
        with self.assertRaises(ValueError):
            exp.score(row, [.2, .4, 1.0], {"plays": [[[1], float("nan"), .03]]})
