"""Tests for disjoint samples, paired labels and cubeful scoring."""
import unittest

from tools.neongammon import snake_v3 as exp


class SnakeV3Test(unittest.TestCase):
    def test_strata_are_balanced_across_splits(self):
        for split, count in exp.COUNTS.items():
            samples = [exp.stratum(i) for i in range(count)]
            self.assertEqual(samples.count("tight"), count * 2 // 5, split)
            self.assertEqual(samples.count("bar"), count // 5, split)
            self.assertEqual(samples.count("holder"), count * 3 // 10, split)
            self.assertEqual(samples.count("runner"), count // 10, split)

    def test_rollout_values_are_joined_by_board_not_rank(self):
        a, b = [1], [2]
        plays = [[b, 0.6, 0.05], [a, 0.1, 0.04]]
        self.assertEqual(exp.ordered([a, b], plays), [0.1, 0.6])
        for bad in (plays[:1], plays * 2, [plays[0], [a, float("nan"), .1]]):
            with self.assertRaises(ValueError):
                exp.ordered([a, b], bad)

    def test_only_matching_reference_runs_are_admitted(self):
        r = {"split": "train", "trials": 144}
        values = {"root":r, "plays":[[[1], .75, .1], [[2], .25, .1]],
                  "referee":"puretd", "trials":144}
        self.assertEqual(exp.grades(r, [[1], [2]], values, "puretd"), [.75, .25])
        for invalid in [dict(values, trials=0), dict(values, referee="stage11r"),
                        dict(values, root=dict(r, split="test"))]:
            with self.assertRaises(ValueError):
                exp.grades(r, [[1], [2]], invalid, "puretd")

    def test_held_out_path_cannot_be_fitted(self):
        from pathlib import Path
        with self.assertRaises(ValueError):
            list(exp.training_data(Path("unused"), "test"))

    def test_scoring_follows_actual_move_and_offer_not_grade_order(self):
        row = {"arms":[{"plays":[[a], [b]], "double": d, "take": True}
                       for a, b, d in [(1, 2, True), (2, 1, False), (2, 2, True)]]}
        ref = {"plays":[[[2], .4, .1], [[1], .1, .1]], "values":[.6, .35, 1.]}
        loss = exp.losses(row, ref)
        self.assertAlmostEqual(loss["checker1"][0], .3)
        self.assertEqual(loss["checker1"][1:], [0., 0.])
        self.assertEqual(loss["checker2"][2], 0.)
        self.assertEqual(loss["offer"], [.25, 0., .25])
        self.assertNotIn("take", loss)
        ref["values"] = [.12, 1.5, 1.]
        self.assertEqual(exp.losses(row, ref)["take"], [.5, .5, .5])
        ref["values"] = [.3, float("nan"), 1.]
        with self.assertRaises(ValueError):
            exp.losses(row, ref)

    def test_reuse_keeps_only_matching_reference_boards(self):
        row = {"split":"test", "trials":216}
        values = {"root":row, "plays":[[[1], .75, .1], [[2], .25, .1]],
                  "referee":"stage11r", "trials":216, "values":[.12, .3, 1.]}
        cached = exp.cached_plays(row, values)
        self.assertEqual(cached[(2,)], [[2], .25, .1])
        self.assertNotIn((3,), cached)
        with self.assertRaises(ValueError):
            exp.cached_plays(row, dict(values, referee="puretd"))

    def test_loss_uses_both_referees_and_is_invariant_to_swapping_moves(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("Training math needs NumPy")
        from tools.neongammon.train_snake_v3 import objective

        y = np.array([[.51, .1, .02, .10, .01], [.50, .1, .02, .10, .01]])
        cube = (np.array([.7, .7]), np.ones_like(y))
        gaps = np.array([[.04, -.12]])
        base, grad = objective(y, cube, gaps)
        swapped, reverse = objective(y[::-1], cube, -gaps)
        self.assertAlmostEqual(base, swapped)
        np.testing.assert_allclose(grad, reverse[::-1])
        self.assertGreater(grad[0, 0], 0.)
        self.assertLess(objective(y, cube, np.array([[.04, .04]]))[1][0, 0], 0.)
        self.assertAlmostEqual(objective(y, cube, gaps[:, ::-1])[0], base)

    def test_repeat_only_rerolls_disagreements_and_keeps_original_sample_size(self):
        base = {"root": {"seed": 10}, "models": ["one", "two", "three"],
                "arms": [{"plays": [[i], [2]]} for i in [1, 3, 1]]}
        changed = dict(base, root={"seed": 11},
                       arms=[{"plays": [[i], [2]]} for i in [1, 3, 4]])
        repeat, = exp.repeat_rows([base, changed])
        self.assertNotEqual(repeat["root"]["seed"], changed["root"]["seed"])
        self.assertEqual(repeat["models"], ["one", "three"])
        self.assertEqual(repeat["arms"], changed["arms"][::2])
        deltas = exp.repeat_deltas([base, changed], {11: [[.3, .7, .4], [.2, .4, .5]]})
        self.assertEqual(deltas[0], [[0., 0.], [0., 0.]])
        self.assertAlmostEqual(deltas[1][0][0], -.1)
        self.assertAlmostEqual(deltas[1][1][0], -.3)
        self.assertEqual(deltas[1][1][1], 0.)
        with self.assertRaises(ValueError):
            exp.repeat_deltas([base, changed], {})

    def test_jacoby_value_and_gradient(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("Training math needs NumPy")
        y = np.array([[.40, .1, .02, .25, .01],
                      [.95, .4, .04, .01, .001],
                      [.04, .02, .01, .6, .2]])
        x = np.array([.71, .60, .85])
        mask = np.ones_like(y)
        mask[-1, 2] = 0
        actual, gradient = exp.jacoby(y, x, mask)
        for i, (p, g, bg, loss, bgl) in enumerate(y * mask):
            w = 1 + (g + bg) / p
            l = 1 + (loss + bgl) / (1 - p)
            tp, cp = (l - .5) / (w + .5 + l), (l + 1) / (w + .5 + l)
            live = min(1., max(-1., 2 * (p - tp) / (cp - tp) - 1))
            self.assertAlmostEqual(actual[i], (1 - x[i]) * (2*p-1) + x[i] * live)
        for k in range(5):
            step = np.zeros_like(y)
            step[:, k] = 1e-6
            plus, _ = exp.jacoby(y + step, x, mask)
            minus, _ = exp.jacoby(y - step, x, mask)
            np.testing.assert_allclose(gradient[:, k], (plus - minus) / 2e-6, atol=1e-7)
