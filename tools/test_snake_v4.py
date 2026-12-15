"""Tests for 2-ply training and the three-way held-out comparison."""
import unittest

from tools.neongammon import snake_v4 as exp


class SnakeV4Test(unittest.TestCase):
    def test_comparison_rejects_reordered_or_changed_baselines(self):
        root = dict(split="benchmark", seed=5)
        arms = [{"plays": [[n]]} for n in (1, 2, 3)]
        old = dict(root=root, arms=arms[:2], models=["a", "b"])
        new = dict(root=root, arms=arms, models=["a", "b", "c"])
        self.assertEqual(exp.uncached(root, old, new), [(3,)])
        with self.assertRaises(ValueError):
            exp.uncached(root, old, dict(new, arms=arms[::-1]))
        with self.assertRaises(ValueError):
            exp.uncached(root, old, dict(new, models=["b", "a", "c"]))
        with self.assertRaises(ValueError):
            exp.uncached(dict(root, seed=9), old, new)

    def test_initial_agreement_has_no_previous_rollouts(self):
        root = dict(split="benchmark", seed=7)
        arms = [{"plays": [[n]]} for n in (1, 1, 2)]
        old = dict(root=root, arms=arms[:2], models=["a", "b"])
        new = dict(root=root, arms=arms, models=["a", "b", "c"])
        self.assertEqual(exp.uncached(root, old, new), [(1,), (2,)])
        self.assertEqual(exp.uncached(root, old, dict(new, arms=[arms[0]] * 3)), [])

    def test_second_stream_changes_only_seed_and_pools_by_board(self):
        row = dict(root=dict(seed=123, split="benchmark"), arms=[{"plays": [[n]]} for n in (1, 2, 1)])
        again, = exp.reroll([row])
        self.assertEqual(again["root"], dict(seed=1000123, split="benchmark"))
        self.assertEqual(row["root"]["seed"], 123)
        first = {(1,): .25, (2,): .75}
        second = {(2,): .25, (1,): .75}
        self.assertEqual(exp.regret(row, exp.pooled(first, second)), [0.] * 3)
        with self.assertRaises(ValueError):
            exp.pooled(first, {(2,): .25})

    def test_overlap_audit_checks_opponent_replies_in_both_orientations(self):
        board = [0] * 26
        board[12], board[21] = 15, -15
        hit = list(board)
        hit[12] -= 1
        hit[4] += 1
        def generate(opponent, a, b):
            self.assertEqual(opponent, exp.prior.flip(board))
            return [hit] if a == b == 6 else []
        count, conflict = exp.reply_overlap([board], {exp.prior.identity(exp.prior.flip(hit))}, generate)
        self.assertEqual(count, 21)
        self.assertTrue(conflict)
        self.assertEqual(exp.reply_overlap([board], set(), generate), (21, False))

    def test_rolls_cover_all_ordered_results(self):
        dice = [(a, b) for a, b, weight in exp.ROLLS for _ in range(weight)]
        self.assertEqual(len(exp.ROLLS), 21)
        self.assertCountEqual(dice, [tuple(sorted((a, b)))
                                     for a in range(1, 7) for b in range(1, 7)])

    def test_disagreements_require_all_three_arms(self):
        row = {"arms": [{"plays":[[n]]} for n in (1, 1, 1)]}
        self.assertFalse(exp.needs_rollout(row))
        row["arms"][2]["plays"] = [[2]]
        self.assertTrue(exp.needs_rollout(row))
        row["arms"].pop()
        with self.assertRaises(ValueError):
            exp.needs_rollout(row)

    def test_loss_pulls_the_roll_weighted_values_toward_both_referees(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("Training math needs NumPy")
        from tools.neongammon.train_snake_v4 import objective

        values = np.array([[.4, .3], [-.7, -.5]])
        targets = np.array([[.35, .15], [-.3, .1]])
        loss, grad = objective(values, targets)
        swapped, reverse = objective(values[:, ::-1], -targets)
        self.assertAlmostEqual(loss, swapped)
        np.testing.assert_allclose(grad[:, ::-1], reverse)
        self.assertLess(grad[0, 0], 0)
        self.assertGreater(grad[0, 1], 0)
        self.assertEqual(objective(values, targets[:, ::-1])[0], loss)

    def test_common_moves_contribute_zero_and_referees_remain_paired(self):
        arms = [{"plays":[[a]]} for a in (1, 2, 1)]
        row = dict(root={"seed":1}, arms=arms)
        self.assertEqual(exp.regret(row, {(1,): .75, (2,): .5}), [0., .25, 0.])
        with self.assertRaises(ValueError):
            exp.regret(row, {(1,): .75})
        same = dict(root={"seed":2}, arms=[arms[0]] * 3)
        self.assertEqual(exp.regret(same, {}), [0.] * 3)

    def test_pairing_retains_agreements_and_weights_both_referees_once(self):
        rows = [dict(root={"seed": i}, arms=[{"plays": [[a]]} for a in picks])
                for i, picks in enumerate(((1, 2, 1), (2, 2, 2)))]
        first = {"stage11r": {0: {(1,): .5, (2,): .25}}, "puretd": {0: {(1,): .1, (2,): .6}}}
        avg = exp.average(exp.score(rows, first, first))
        self.assertEqual(avg, [[.25, .125, .25], [0., 0., 0.]])
        with self.assertRaises(ValueError):
            exp.score(rows, first, dict(first, puretd={}))

    def test_constant_losses_count_only_if_one_side_changes_outcome(self):
        rows = [dict(root={"seed": i}, arms=[{"plays": [[a]]} for a in picks])
                for i, picks in enumerate(((1, 2, 1), (2, 2, 1), (1, 2, 3)))]
        scores = [[0., .1, 0.], [.2, .2, 0.], [0., 0., .1]]
        flags = {(0, (1,)), (1, (2,)), (2, (1,)), (2, (3,))}
        result = exp.sensitivity(rows, scores, flags, 0)
        self.assertEqual(result["seeds"], [1])
        self.assertEqual(result["delta_without"], 25.)

    def test_deeper_referee_keeps_the_same_dice_and_perspective(self):
        old = {(1,): -1., (2,): .75}
        deep = {(1,): -.25, (2,): .75}
        actions = [[[1], "dp", "dt"], [[2], "dt", "dt"]]
        self.assertEqual(exp.check_cube_control(old, deep, actions), 1)
        with self.assertRaises(ValueError):
            exp.check_cube_control(old, {(1,): -.25, (2,): -.75}, actions)
        with self.assertRaises(ValueError):
            exp.check_cube_control(old, deep, actions[:1])

    def test_owner_equity_and_derivatives_on_either_side_of_cash_point(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("Training math needs NumPy")
        from tools.neongammon import train_snake_v4 as net
        q = np.array([[.4,.15,.02,.1,.02],[.91,.37,.09,.04,.01]])
        x = np.array([.78,.66])
        result, grad = net.owned(q, x)
        for i, (p, g, b, gl, bl) in enumerate(q):
            w, l = 1 + (g+b)/p, 1 + (gl+bl)/(1-p)
            cp = (l+1)/(l+w+.5)
            live = (l+1)*p/cp-l if p<cp else 1+(p-cp)*(w-1)/(1-cp)
            dead = 2*p-1+g+b-gl-bl
            self.assertAlmostEqual(result[i], dead + x[i]*(live-dead))
        for i in range(5):
            step = np.zeros_like(q)
            step[:, i] = 1e-6
            plus, _ = net.owned(q+step, x)
            minus, _ = net.owned(q-step, x)
            np.testing.assert_allclose(grad[:, i], (plus-minus)/2e-6, atol=1e-7)

    def test_two_ply_gradient_and_perspective_including_passes(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("Training math needs NumPy")
        from tools.neongammon import train_snake_v4 as net
        y = np.tile([.5,.1,.01,.1,.01], (21,1))
        x = np.full(21,.75)
        mask = np.ones_like(y)
        y[0,0] = .57
        y[6,0] = .57
        value, gradient = net.backup(y, x, mask)
        self.assertLess(float(value[0]), 0.)
        np.testing.assert_allclose(gradient[6], 2*gradient[0])
        for p in (.2,.43,.65,.95):
            y[:,0] = p
            _, gradient = net.backup(y, x, mask)
            for i in range(5):
                step = np.zeros_like(y)
                step[6,i] = 1e-6
                high, _ = net.backup(y+step, x, mask)
                low, _ = net.backup(y-step, x, mask)
                self.assertAlmostEqual(gradient[6,i], float((high-low)[0]/2e-6), places=6)
