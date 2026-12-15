"""Protocol tests for the raw Stage 12.2 checker experiment."""

import importlib.util
import random
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import gnubg_stage12 as game
    import stage122_benchmark as benchmark
    import stage122_contact as contact
    import stage122_positions as pos
    import stage122_prior as prior
    import stage122_referee as referee
    import stage122_review as review
finally:
    sys.path.pop(0)


START = game.START
BEST = game.after(START, [(8, 5), (6, 5)])
OTHER = game.after(START, [(13, 9)])
HAS_NUMPY = importlib.util.find_spec("numpy") is not None


def turn(index=0, board=START, slot=1):
    row = {
        "turn": 0,
        "position": "4HPwATDgc/ABMA",
        "board": board,
        "dice": [3, 1],
        "moves": [["8/5 6/5", BEST, 0.25], ["13/9", OTHER, 0.125]],
    }
    reply = {"picks": [OTHER, BEST, BEST], "slot": slot, "legal_count": 2, "race": slot == 0}
    return (index, row), reply


class SpecialistTests(unittest.TestCase):
    def test_seeded_generators_and_both_perspectives(self):
        for slot in pos.SPECIAL:
            rng = random.Random(12)
            for _ in range(25):
                board = pos.backgame(rng, slot, True)
                self.assertEqual(len(board), 26)
                self.assertEqual(sum(max(0, n) for n in board[1:]), 15)
                off = 15 - sum(max(0, -n) for n in board[1:25]) - board[0]
                self.assertTrue(3 <= off <= 8 if slot == 21 else off == 0)
            a = pos.backgame(random.Random(4), slot, True)
            b = pos.backgame(random.Random(4), slot, False)
            self.assertEqual(game.flip(a), tuple(b))
        for group in pos.SNAKE:
            self.assertEqual(
                list(pos.proposals(random.Random(6), group, 4)),
                list(pos.proposals(random.Random(6), group, 4)),
            )

    def test_specialist_roots_and_all_afterstates_are_protected(self):
        original = {"board": START, "candidates": [BEST, OTHER]}
        flipped = {"board": game.flip(START), "candidates": [game.flip(OTHER), game.flip(BEST)]}
        self.assertEqual(pos.identities(original), pos.identities(flipped))
        self.assertEqual(len(pos.identities(original)), 3)

    def test_rejects_bad_reference_sets_and_weak_labels(self):
        row = turn()[0][1]
        root = {"candidates": [OTHER, BEST]}
        moves = row["moves"]
        referee.validate(root, moves)
        for entries in [
            moves[:1],
            moves[::-1],
            moves[:1] * 2,
            [moves[0], ["bad", OTHER, float("nan")]],
            [moves[0], ["bad", START, 0.0]],
        ]:
            with self.assertRaises(ValueError):
                referee.validate(root, entries)

    def test_all_experts_score_the_same_legal_set(self):
        root = turn()[0][1]
        root.update(candidates=[OTHER, BEST], slot=22, group="holder")
        base = {"slot": 22, "picks": [OTHER, BEST, OTHER], "legal_count": 2}
        experts = {"slot": 22, "picks": [1, 0, 1, 1]}
        with patch.object(benchmark, "native", side_effect=[[base], [experts]]):
            (row,) = list(benchmark.snake_scores([root], Path("lab"), Path("snake")))
        self.assertEqual(row["loss_meq"]["stage12"], 125.0)
        self.assertEqual(row["loss_meq"]["snake_v2"], 0)
        self.assertEqual(len(row["loss_meq"]), 7)
        base["picks"][2] = BEST
        with (
            patch.object(benchmark, "native", side_effect=[[base], [experts]]),
            self.assertRaisesRegex(ValueError, "Snake route"),
        ):
            list(benchmark.snake_scores([root], Path("lab"), Path("snake")))

    def test_deeper_review_keeps_agreements_and_can_reverse_the_order(self):
        ref = turn()[0][1]
        rows = [
            ({"picks": {"a": "13/9", "b": "13/9"}}, ref),
            ({"picks": {"a": "8/5 6/5", "b": "13/9"}}, ref),
        ]
        self.assertEqual(list(review.cases_for(rows)), [[OTHER, 0.125], [BEST, 0.25]])
        agree, disagree = review.reviewed(rows, [0.25, 0.125])
        self.assertEqual(agree["loss_meq"], {"a": 0, "b": 0})
        self.assertEqual(disagree["loss_meq"], {"a": 125, "b": 0})
        for scores in [[0], [0, 0, 0], [0, float("nan")]]:
            with self.assertRaises(ValueError):
                list(review.reviewed(rows, scores))
        ref["moves"].append(ref["moves"][0])
        with self.assertRaisesRegex(ValueError, "Ambiguous"):
            list(review.cases_for(rows))

    def test_history_digest_and_record_width(self):
        with tempfile.TemporaryDirectory() as name:
            folder = Path(name)
            path = folder / "blocked.bin"
            path.write_bytes(b"partial")
            pos.write_json(folder / "history.json", {"count": 1, "sha256": pos.digest(path)})
            with self.assertRaises(ValueError):
                pos.blocked(folder)
            path.write_bytes(b"!" * 26)
            with self.assertRaisesRegex(ValueError, "Changed input"):
                pos.blocked(folder)

    @unittest.skipUnless(HAS_NUMPY, "extra PureTD feature audit requires NumPy")
    def test_decodes_both_bars_and_checkers_off(self):
        import numpy as np

        x = np.zeros(196)
        x[:4] = [1, 1, 1, 1.5]
        x[96] = 1
        x[97] = 7 / 15
        x[98 + 4 : 98 + 8] = [1, 1, 1, 3.5]
        x[194] = 0.5
        x[195] = 4 / 15
        self.assertEqual(prior.decode(x), [1, 6, -10] + [0] * 22 + [2])
        x[97] = 0
        with self.assertRaises(ValueError):
            prior.decode(x)


class ContactTests(unittest.TestCase):
    def test_game_boundaries(self):
        self.assertEqual(
            [contact.partition(i) for i in [0, 849, 850, 1099, 1100, 2599]],
            ["test", "test", "valid", "valid", "train", "train"],
        )
        for i in [-1, 2600]:
            with self.assertRaises(ValueError):
                contact.partition(i)

    def test_test_successor_protects_later_partitions_even_when_flipped(self):
        summary = {}
        unique = game.after(START, [(24, 23)])
        turns = [turn(), turn(1), turn(850, game.flip(BEST)), turn(1100, unique)]
        kept = list(contact.split(turns, set(), summary))
        self.assertEqual(len(kept), 1)
        self.assertEqual(summary["test"]["duplicate_root"], 1)
        self.assertEqual(summary["valid"]["prior_root"], 1)
        self.assertEqual(summary["train"]["prior_successor"], 1)

    def test_excluded_turns_and_validation_off_target_still_protect_boards(self):
        forced, _ = turn()
        forced[1]["moves"] = forced[1]["moves"][:1]
        summary = {}
        turns = [(forced, {"excluded": "forced"}), turn(850, slot=0), turn(1100, game.flip(OTHER))]
        protected = set()
        self.assertEqual(list(contact.split(turns, protected, summary)), [])
        self.assertEqual(summary["test"]["forced"], 1)
        self.assertEqual(summary["valid"]["outside_target"], 1)
        self.assertEqual(summary["train"]["prior_root"], 1)
        self.assertIn(pos.key(BEST), protected)

    def test_deeper_contact_review_ignores_stage11r_and_checks_join_keys(self):
        (_, raw), reply = turn()
        data = contact.sample(0, raw, reply)
        picks = {"slot": 1, "picks": [data["prob5"]]}
        result = contact.score(data, picks, picks)
        pairs = list(review.review_rows([result], [data], True))
        self.assertEqual(list(review.cases_for(pairs)), [])
        result["turn"] += 1
        with self.assertRaisesRegex(ValueError, "Misaligned"):
            list(review.review_rows([result], [data], True))

    def test_rollout_order_cannot_decide_neural_ties(self):
        (_, r), reply = turn()
        data = contact.sample(0, r, reply)
        r["moves"].reverse()
        self.assertEqual(data, contact.sample(0, r, reply))
        self.assertEqual(data["eq"][data["prob5"]], 0.25)

    def test_candidate_cannot_replace_specialists_or_race(self):
        for slot in [0, 1, 2, 8, 10, 13, 14, 17, 18, 19, 20, 21, 22, 23]:
            (_, r), reply = turn(slot=slot)
            data = contact.sample(0, r, reply)
            baseline = {"slot": slot, "picks": [data["prob5"]]}
            trial = {"slot": slot, "picks": [data["stage11r"]]}
            scored = contact.score(data, baseline, trial)
            self.assertEqual(scored["loss_meq"]["contact"], 125 if slot in contact.TARGETS else 0)
            with self.assertRaisesRegex(ValueError, "parent pick"):
                contact.score(data, trial, trial)
            with self.assertRaises(ValueError):
                contact.score(data, baseline, {"slot": slot, "picks": [-1]})

    @unittest.skipUnless(HAS_NUMPY, "paired bootstrap requires NumPy")
    def test_bootstrap_retains_game_clusters_and_strata(self):
        rows = [
            {"stratum": s, "cluster": g, "loss_meq": {"parent": v, "candidate": v + 2}}
            for s in ("a", "b")
            for g, v in [(0, 2), (0, 6), (1, 10)]
        ]
        report = benchmark.paired(rows, "parent", draws=500)
        self.assertEqual(report["clusters"], 4)
        self.assertEqual(report["models"]["candidate"]["delta_ci95"], [1, 1])
        self.assertEqual(report["models"]["parent"]["pr"], 3)
        rows[1]["loss_meq"]["parent"] = -1
        with self.assertRaises(ValueError):
            benchmark.paired(rows, "parent", draws=5)


if __name__ == "__main__":
    unittest.main()
