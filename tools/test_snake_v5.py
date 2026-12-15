"""Regression tests for the reply specialist and first cube controls."""
import unittest

from tools.neongammon import snake_v5 as exp


class SnakeV5Test(unittest.TestCase):
    def test_seen_reply_and_reflection_disqualify_the_whole_root(self):
        board = [0] * 26
        board[11], board[23] = 15, -15
        hit = list(board)
        hit[11] -= 1
        hit[9] += 1
        known = {exp.prior.identity(exp.prior.flip(hit))}

        def generate(opponent, a, b):
            return [hit] if a == b == 6 else [opponent]

        audit = exp.Holdout(known, generate)
        self.assertFalse(audit([board]))
        self.assertEqual(audit.rejected, 1)
        self.assertEqual(audit.replies, 0)
        self.assertTrue(exp.Holdout(set(), generate)([board]))

    def test_only_changed_actions_get_replacements_in_pair_order(self):
        root = dict(seed=8, split="train", trials=144)
        boards = [[1], [2]]
        old = dict(root=root, plays=[[[2], .25, .02], [[1], -1, 0]],
                   referee="puretd", trials=144)
        record = dict(root=root, referee="puretd-critical", trials=144,
                      actions=[[[2], "nd", "dt", True, "nd"], [[1], "dp", "nd", True, "dt"]],
                      plays=[[[1], -.35, .01]])
        self.assertEqual(exp.revise(root, boards, old, record), [-.35, .25])
        for bad in (dict(record, plays=[]), dict(record, plays=old["plays"]),
                    dict(record, root=dict(root, seed=7)), dict(record, actions=record["actions"][:1])):
            with self.assertRaises(ValueError):
                exp.revise(root, boards, old, bad)

    def test_no_unreviewed_pass_or_spurious_change(self):
        root = dict(seed=8, split="valid", trials=216)
        old = dict(root=root, plays=[[[1], -1, 0]], referee="puretd", trials=216)
        for action in (["dp", "dp", False, "dp"], ["nd", "nd", False, "dt"],
                       ["nd", "dt", False, "dt"], ["nd", "bug", True, "nd"]):
            result = dict(root=root, plays=[], actions=[[[1], *action]],
                          referee="puretd-critical", trials=216)
            with self.assertRaises(ValueError):
                exp.revise(root, [[1]], old, result)

    def test_control_reuses_two_ply_action_only(self):
        r = dict(split="benchmark", trials=216, seed=7)
        old = dict(root=r, plays=[[[2], .25, .02], [[1], -.35, .01]],
                   actions=[[[1], "dp", "dt"], [[2], "nd", "dt"]],
                   referee="puretd-first-cube", trials=216)
        review = dict(root=r, actions=[[[1], "dp", "dt", True, "dt"],
                                      [[2], "nd", "dt", True, "nd"]],
                      plays=[[[2], .4, .01]], referee="puretd-control", trials=216)
        self.assertEqual(exp.revise(r, [[1], [2]], old, review), [-.35, .4])
        with self.assertRaises(ValueError):
            exp.revise(r, [[1], [2]], dict(old, referee="puretd"), review)

    def test_scoring_pairs_both_streams_with_unchanged_roots(self):
        rows = [dict(root={"seed": i}, arms=[{"plays": [[a]]} for a in picks])
                for i, picks in enumerate(((1, 2, 1), (2, 2, 2)))]
        s = {"stage11r": {0: {(1,): .5, (2,): .25}}, "puretd": {0: {(1,): .25, (2,): .75}}}
        t = {"stage11r": {0: {(1,): .75, (2,): .25}}, "puretd": {0: {(1,): .75, (2,): .25}}}
        try:
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("Paired resampling needs NumPy")
        changes = exp.aggregate(rows, s, t)
        self.assertEqual(changes["mean"]["n"], 2)
        self.assertEqual(changes["mean"]["pr"], {"original": 0., "v4": 46.875, "v5": 0.})
        self.assertEqual(changes["leave_one_out"]["v5 minus v4"],
                         {"min": -93.75, "max": 0., "most_influential_seed": 0})
        with self.assertRaises(ValueError):
            exp.aggregate(rows, s, dict(t, puretd={}))

    def test_review_joins_the_grade_on_the_input_board(self):
        r = dict(split="benchmark", trials=216, seed=7)
        row = dict(root=r, arms=[dict(plays=[[2], [1]])])
        ng = dict(root=r, plays=[[[2], .25, .02], [[1], -.35, .01]],
                  referee="stage11r", trials=216)
        pt = dict(ng, actions=[[[1], "dp", "dt"], [[2], "nd", "dt"]],
                  referee="puretd-first-cube")
        review = dict(root=r, actions=[[[1], "dp", "dt", True, "dt"],
                                      [[2], "nd", "dt", True, "nd"]],
                      plays=[[[2], .4, .01]], referee="puretd-control", trials=216)
        self.assertEqual(exp.graded(row, ng, pt, review),
                         {(1,): (-.35, -.35, -.35), (2,): (.25, .25, .4)})
        with self.assertRaises(ValueError):
            exp.graded(row, dict(ng, root=dict(r, seed=8)), pt, review)

    def test_test_roots_never_supply_training_pairs(self):
        with self.assertRaises(ValueError):
            exp.development(None, None, "benchmark")
