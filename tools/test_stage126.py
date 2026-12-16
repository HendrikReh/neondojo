"""Offline Snake routing and reference coverage tests, without engine assets."""

import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import stage124_reference as reference
    import stage126 as trial
    import stage126_money as money
    import stage126_xg as xg
    from stage122_positions import write
finally:
    sys.path.pop(0)


class Stage126Test(unittest.TestCase):
    def test_xg_audit_rejects_duplicate_play_with_correct_counts_and_hashes(self):
        with tempfile.TemporaryDirectory() as tmp:
            data = Path(tmp)
            folder = data / "xg"
            original = folder / "batch" / "game.xg"
            analyzed = data / "returned" / original.name
            sidecar = folder / (original.name + ".jsonl")
            original.parent.mkdir(parents=True)
            analyzed.parent.mkdir()
            original.write_bytes(b"input")
            analyzed.write_bytes(b"output")
            root = {"id": "0", "board": [0] * 26, "dice": [3, 1]}
            picks = {"candidate": [1] * 26, "parent": [2] * 26}
            write(sidecar, [{**root, "post": picks["candidate"]}] * 2)
            entry = {"original": xg.digest(original), "sidecar": xg.digest(sidecar)}
            xg.write_json(
                folder / "manifest.json",
                {
                    "files": {original.name: entry},
                    "positions": 1,
                    "records": 2,
                    "evaluation": "frozen",
                },
            )
            xg.write_json(
                folder / "results.json",
                {
                    "evaluation": "frozen",
                    "source": {original.name: xg.digest(analyzed)},
                },
            )
            with (
                patch.object(xg, "fresh", return_value={"0": []}),
                patch.object(
                    xg, "request_rows", return_value=[{**root, "picks": picks}]
                ),
                self.assertRaisesRegex(ValueError, "Incomplete XG coverage"),
            ):
                xg.audit(data, analyzed.parent)

    def test_long_rollouts_resume_only_matching_inputs_and_reject_corruption(self):
        query = [[], [3, 1], [[0], [1]], 23]
        with tempfile.TemporaryDirectory() as tmp:
            cache = Path(tmp)
            with (
                patch.object(
                    trial, "fingerprint", return_value={"binary": "ab"}
                ) as stamp,
                patch.object(trial, "judge", return_value=[[0.2, 0.3]]) as mock,
            ):

                def run():
                    return list(trial.long_rollouts("ref", [query], 1, cache))

                self.assertEqual(run(), [[0.2, 0.3]])
                self.assertEqual(run(), [[0.2, 0.3]])
                self.assertEqual(mock.call_count, 1)
                original = next(cache.glob("*.json"))
                stamp.return_value = {"binary": "cd"}
                run()
                query[-1] += 1
                run()
                self.assertEqual(mock.call_count, 3)
                stamp.return_value = {"binary": "ab"}
                query[-1] -= 1
                original.write_text('{"scores": [[0.2, 0.4]], "check": "bad"}')
                with self.assertRaises(ValueError):
                    run()

    def test_cash_rule_uses_the_engine_response_even_if_the_referee_disagrees(self):
        row = {"game": 2, "turn": 4, "cube_owner": "centered"}
        picks = [[False, True], [False, False]]
        offer, response = money.grade(row, [0.75, 1.1, 1], picks)
        self.assertEqual(money.cash_on_pass(offer)["loss_meq"]["cash"], 0)
        wrong = next(money.grade(row, [0.75, 0.5, 1], picks))
        self.assertEqual(money.cash_on_pass(wrong)["loss_meq"]["cash"], 250)
        picks[1] = [False, True]
        self.assertFalse(money.cash_on_pass(wrong)["changed"])
        with self.assertRaises(ValueError):
            money.cash_on_pass(response)
        with self.assertRaises(ValueError):
            money.cash_on_pass({**offer, "owner": "player"})

    def test_self_play_screen_keeps_game_identity_and_checks_legal_successors(self):
        root = {
            "board": [1] + [0] * 25,
            "slot": 22,
            "turn": 1,
            "candidates": [[0, 1] + [0] * 24, [0, 0, 1] + [0] * 23],
        }
        games = [{"game": i, "turns": 4, "roots": [root]} for i in range(2)]
        rows, summary = trial.screen(games, set(), 2)
        self.assertEqual([r["seed"] for r in rows], [0])
        self.assertEqual(summary["excluded"], 1)
        self.assertEqual(summary["routes"], 2)
        blocked = {trial.key(root["candidates"][1])}
        self.assertEqual(trial.screen(games, blocked, 2)[0], [])
        with self.assertRaises(ValueError):
            trial.screen(games, blocked, 3)

    def test_long_rollouts_are_opt_in_and_require_all_scores(self):
        query = [[], [3, 1], [[0], [1]], 23]
        with patch.object(reference, "native", return_value=[[0.2, 0.3]]) as mock:
            for enabled, flags in [(False, []), (True, ["--long"])]:
                self.assertEqual(
                    list(reference.judge("ref", [query], 1, long=enabled)), [[0.2, 0.3]]
                )
                mock.assert_called_with("ref", flags, [query])
            mock.return_value = [[0.2]]
            with self.assertRaises(ValueError):
                list(reference.judge("ref", [query], 1, long=True))

    def test_jacoby_control_uses_contact_once_per_game_for_both_owners(self):
        rows = [
            {"game": 0, "turn": 1, "slot": s, "board": [s]} for s in (22, 18, 0, 3, 5)
        ]
        points = list(money.cases(rows))
        self.assertEqual(len(points), 2)
        self.assertEqual(points[0]["board"], points[1]["board"])
        self.assertIn(points[0]["board"], ([3], [5]))
        self.assertEqual(
            [(r["cube_owner"], r["cube_value"], r["beaver"]) for r in points],
            [("centered", 1, False), ("player", 2, False)],
        )

    def test_offer_and_response_losses_have_opposite_perspectives(self):
        row = {"game": 1, "turn": 2, "cube_owner": "centered"}
        picks = [[False, False], [True, True]]
        offer, take = money.grade(row, [0.25, 0.75, 1.0], picks)
        self.assertEqual(offer["loss_meq"], {"stage11r": 500, "stage12": 0})
        self.assertEqual(take["loss_meq"], {"stage11r": 250, "stage12": 0})
        _, pass_ = money.grade(row, [0.75, 1.25, 1.0], picks)
        self.assertEqual(pass_["loss_meq"]["stage12"], 250)
        self.assertEqual(len(list(money.grade(row, [1.25, 1.5, 1.0], picks))), 1)
        with self.assertRaises(ValueError):
            list(money.grade(row, [0.0, 2.0, 2.0], picks))

    def test_only_the_opponents_bar_in_snake_changes_route(self):
        for slot in range(24):
            for opponent, player in [(0, 0), (1, 0), (4, 0), (0, 1), (2, 1)]:
                board = [opponent] + [0] * 24 + [player]
                expected = slot == 22 and opponent > 0 and player == 0
                self.assertEqual(trial.use_prob5(slot, board), expected)

    def test_selection_does_not_read_labels_or_dice(self):
        row = {"slot": 22, "board": [1] + [0] * 25, "parent": 0, "prob5": 1}
        self.assertEqual(trial.pick(row), 1)
        row.update(stratum="holder", dice=[4, 4], eq=[1.0, -1.0])
        self.assertEqual(trial.pick(row), 1)
        row["board"][0] = 0
        row["stratum"] = "bar"
        self.assertEqual(trial.pick(row), 0)

    def test_paired_jobs_include_all_distinct_picks_and_keep_agreements(self):
        row = {
            "board": [0] * 26,
            "dice": [1, 2],
            "candidates": [[4], [3]],
            "names": ["b", "a"],
            "eq": [0.1, 0.2],
            "game": 2,
            "turn": 0,
        }
        pairs = trial.review_pair(row, {"parent": "b", "selected": "a"}, 123)
        self.assertEqual(pairs[0]["query"], [row["board"], [1, 2], [[3], [4]], 123])
        tied = trial.review_pair(row, {"parent": "a", "selected": "a"}, 124)
        self.assertIsNone(tied[0]["query"])
        with self.assertRaises(ValueError):
            trial.review_pair(row, {"parent": "b", "selected": "absent"}, 125)
