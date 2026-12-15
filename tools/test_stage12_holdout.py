"""Protocol tests for the independent Stage 12.1 checker benchmark."""

import itertools
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import generate_stage12 as generator
    import gnubg_stage12 as referee
    import holdout_stage12 as scorer
    import recheck_stage12 as reviewer
    import stage12_archive as guard
finally:
    sys.path.pop(0)


START = referee.START
BEST = referee.after(START, [(8, 5), (6, 5)])
OTHER = referee.after(START, [(13, 9)])


def opening():
    return {
        "turn": 0,
        "position": "4HPwATDgc/ABMA",
        "board": START,
        "dice": (3, 1),
        "moves": [("8/5 6/5", BEST, 0.125), ("13/9", OTHER, 0.0)],
    }


def reply(slot=1):
    return {"slot": slot, "legal_count": 2, "race": slot == 0, "picks": [BEST, OTHER, OTHER]}


class ReferenceTests(unittest.TestCase):
    def test_opening_and_roller_perspective(self):
        side = tuple({6: 5, 8: 3, 13: 5, 24: 2}.get(i, 0) for i in range(1, 26))
        self.assertEqual(referee.native(START), (side, side))
        self.assertEqual(START, referee.flip(START))
        self.assertEqual(referee.flip(referee.flip(BEST)), BEST)
        self.assertEqual(referee.native(referee.flip(BEST))[1], side)

    def test_hit_from_bar_and_bearoff(self):
        b = [0] * 26
        b[25], b[22], b[1] = 1, -1, 2
        hit = referee.after(b, [(25, 22)])
        self.assertEqual((hit[0], hit[22], hit[25]), (1, 1, 0))
        self.assertEqual(referee.native(referee.flip(hit))[1][24], 1)
        b[25] = 0
        self.assertEqual(referee.after(b, [(1, 0), (1, 0)])[1], 0)
        b[25] = 1
        b[22] = -2
        with self.assertRaises(ValueError):
            referee.after(b, [(25, 22)])

    def test_independent_reproducible_rolls(self):
        def sample(i):
            return list(itertools.islice(referee.rolls(22, i), 50))

        self.assertEqual(sample(9), sample(9))
        self.assertNotEqual(sample(9), sample(10))
        self.assertTrue(all(sample(i)[0][0] > sample(i)[0][1] for i in range(20)))
        self.assertTrue(any(a == b for a, b in sample(9)))

    def test_reject_incomplete_or_corrupt_games(self):
        game = {"seed": 22, "game": 1, "rows": [opening()]}
        game["rows"][0]["dice"] = next(referee.rolls(22, 1))
        with self.assertRaisesRegex(ValueError, "missing game end"):
            guard.check_game(game, 22, 1)
        with self.assertRaisesRegex(ValueError, "identity"):
            guard.check_game(game, 23, 1)
        game["rows"][0]["position"] = "8DnwATDgc/ABMA"
        with self.assertRaisesRegex(ValueError, "opening"):
            guard.check_game(game, 22, 1)
        game["rows"][0]["position"] = "4HPwATDgc/ABMA"
        game["rows"][0]["turn"] = 2
        with self.assertRaisesRegex(ValueError, "sequence"):
            guard.check_game(game, 22, 1)

    def test_archive_rejects_changed_game_and_weaker_referee(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "generator.py.txt").write_bytes(generator.GENERATOR.read_bytes())
            cfg = {
                "protocol": "stage12.1",
                "seed": 1,
                "games": 1,
                "context": referee.CONTEXT,
                "generator_sha256": generator.digest(generator.GENERATOR),
            }
            generator.write_json(root / "config.json", cfg)
            generator.write_json(root / "manifest.json", {"config": cfg, "sha256": ["bad"]})
            (root / "0.json").write_text("{}")
            with self.assertRaisesRegex(ValueError, "Changed game"):
                list(guard.archive(root))
            cfg["context"] = dict(referee.CONTEXT, plies=0)
            generator.write_json(root / "config.json", cfg)
            generator.write_json(root / "manifest.json", {"config": cfg, "sha256": ["bad"]})
            with self.assertRaisesRegex(ValueError, "protocol"):
                list(guard.archive(root))


class HoldoutTests(unittest.TestCase):
    def test_guard_checks_successors_and_both_orientations_without_dice(self):
        seen = set()
        row = dict(opening(), board=BEST)
        self.assertEqual(guard.exclusion(row, {guard.key(referee.flip(BEST))}, seen), "prior_root")
        self.assertEqual(
            guard.exclusion(row, {guard.key(referee.flip(OTHER))}, seen), "prior_successor"
        )
        self.assertIsNone(guard.exclusion(row, set(), seen))
        self.assertEqual(
            guard.exclusion(dict(row, board=referee.flip(BEST), dice=(5, 5)), set(), seen),
            "duplicate_root",
        )

    def test_forced_and_pass_do_not_enter_pr(self):
        for moves, expected in [([], "pass"), (opening()["moves"][:1], "forced")]:
            row = dict(opening(), moves=moves)
            self.assertEqual(guard.exclusion(row, set(), set()), expected)
            self.assertIsNone(scorer.decision(0, row, {"excluded": "forced"}))
            self.assertEqual(scorer.engine_input(row)["candidates"], [BEST if moves else START])
            self.assertTrue(scorer.engine_input(row)["complete"])

    def test_missing_and_duplicate_moves_fail_closed(self):
        for change in (
            {"picks": [START] * 3},
            {"picks": [BEST]},
            {"legal_count": 3},
            {"race": True},
            {"slot": 24},
        ):
            with self.assertRaises(ValueError):
                scorer.decision(0, opening(), {**reply(), **change})
        with self.assertRaises(ValueError):
            scorer.decision(0, dict(opening(), moves=[opening()["moves"][0]] * 2), reply())

    def test_type_mapping_and_paired_game_statistics(self):
        self.assertEqual(len(set(scorer.SLOTS)), 24)
        self.assertEqual(scorer.SLOTS[7], "attacking vs priming")
        self.assertEqual(scorer.SLOTS[22], "snake")
        rows = [scorer.decision(g, opening(), reply(slot)) for g, slot in [(0, 7), (0, 7), (1, 0)]]
        report = scorer.analyze(rows, {"error": 0.02, "blunder": 0.08})
        self.assertEqual(report["all"]["stage12"]["ci95"], [62.5, 62.5])
        self.assertEqual(report["all"]["stage12_minus_stage11r_ci95"], [62.5, 62.5])
        self.assertEqual(report["contact"]["games"], 1)
        self.assertAlmostEqual(report["contact"]["loss_share_pct"], 200 / 3)
        self.assertNotIn("ci95", report["contact"]["stage12"])
        self.assertEqual(report["all"]["at_or_above"]["blunder"], 3)
        self.assertEqual(report["all"]["vs_prob5"]["delta_pr"], 0)
        self.assertEqual(report["by_type"]["snake"], {"games": 0, "decisions": 0})
        self.assertAlmostEqual(
            sum(s.get("contribution_pr", 0) for s in report["by_type"].values()), 62.5
        )

    def test_deeper_referee_can_reverse_a_blunder_without_changing_original_loss(self):
        row = scorer.decision(0, opening(), reply())
        scores = {BEST: (0.125, -0.02), OTHER: (0, 0.06)}
        result = reviewer.compare(row, opening()["moves"], scores.get)
        self.assertEqual(result["new_reference"], "13/9")
        self.assertEqual(result["native3_loss_meq"], 0)
        self.assertEqual(result["native2_loss_meq"], 125)
        self.assertEqual(row["stage12"]["loss_meq"], 125)
        scores[OTHER] = (0, -0.12)
        self.assertAlmostEqual(
            reviewer.compare(row, opening()["moves"], scores.get)["native3_loss_meq"], 100
        )

    def test_recheck_rejects_mismatched_referee_or_nonfinite_equity(self):
        row = scorer.decision(0, opening(), reply())
        for scores in [(-0.125, 0.2), (0.125, float("nan"))]:
            with self.assertRaisesRegex(ValueError, "Referee mismatch"):
                reviewer.compare(row, opening()["moves"], lambda _, value=scores: value)

    def test_small_sample_requires_pilot_and_never_overwrites(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "config.json").write_text(json.dumps({"seed": 22, "gnubg": "test", "games": 1}))
            (root / "manifest.json").write_text("{}")
            output = root / "report"
            with (
                patch.object(scorer, "known_positions", return_value=(set(), {})),
                patch.object(scorer, "archive", return_value=[(0, opening())]),
                patch.object(scorer, "evaluate", return_value=("model", [reply()])),
            ):
                args = (root, root, Path(__file__), output)
                with self.assertRaisesRegex(ValueError, "eligible"):
                    scorer.run(*args, False, [])
                self.assertFalse(output.exists())
                scorer.run(*args, True, [])
                self.assertIn("Pilot", (output / "report.md").read_text())
                self.assertTrue(json.loads((output / "protected.jsonl").read_text())["complete"])
                with self.assertRaises(FileExistsError):
                    scorer.run(*args, True, [])


if __name__ == "__main__":
    unittest.main()
