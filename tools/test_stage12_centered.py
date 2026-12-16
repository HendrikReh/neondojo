"""Boundaries of the offline centered-offer experiment. No engine assets required."""

import importlib.util
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent / "neongammon"))
try:
    import stage12_centered as study
finally:
    sys.path.pop(0)


class CenteredOfferTest(unittest.TestCase):
    def setUp(self):
        self.offer = {
            "key": [7, 8, "centered"],
            "picks": [[True, False], [False, False]],
            "stage12": [1.3, 1.6, 1.0],
            "puretd": [1.0, 1.6, 1.0],
            "native": [True, False],
            "candidate": [True, False],
        }
        self.expected = self.offer["key"], self.offer["picks"]

    def test_change_only_centered_offer_and_preserve_take(self):
        self.assertTrue(study.validate(self.offer, self.expected))
        owned = {**self.offer, "key": [7, 8, "player"]}
        with self.assertRaises(ValueError):
            study.validate(owned, (owned["key"], owned["picks"]))
        owned["candidate"] = [False, False]
        self.assertFalse(study.validate(owned, (owned["key"], owned["picks"])))
        with self.assertRaises(ValueError):
            study.validate({**self.offer, "candidate": [True, True]}, self.expected)

    def test_misalignment_cube_units_and_nonfinite_equities_fail(self):
        for update in [
            {"key": [7, 9, "centered"]},
            {"picks": [[False, False], [False, False]]},
            {"puretd": [1.0, 1.6, 2.0]},
            {"stage12": [float("nan"), 1.6, 1.0]},
        ]:
            with self.subTest(update=update), self.assertRaises(ValueError):
                study.validate({**self.offer, **update}, self.expected)

    def test_native_differences_are_measured_before_and_after(self):
        result = study.parity([self.offer])
        self.assertEqual(result["offer_disagreements"], 1)
        self.assertEqual(result["corrected_disagreements"], 0)
        self.assertEqual(result["response_disagreements"], 0)
        self.assertAlmostEqual(result["max_abs_equity_gap"][0], 0.3)
        self.assertEqual(result["above_one"], 1)
        self.assertEqual(result["max_bounded_gap"], 0)

    def test_missing_or_unexpected_results_are_not_agreements(self):
        for results in ({}, {7: {}, 8: {}}):
            with self.assertRaisesRegex(ValueError, "coverage"):
                study.summarize({7: []}, results)

    def test_incomplete_or_reordered_rollout_fails(self):
        valid = {
            "seed": study.seed(7),
            "trials": study.TRIALS,
            "marks": [1.1, 1.2, 1.0],
        }
        for update in [
            {"seed": study.seed(8)},
            {"trials": study.TRIALS - 1},
            {"marks": [0.8, 1.3, -1.0]},
            {"marks": [0.8, float("inf"), 1.0]},
        ]:
            with self.subTest(update=update), self.assertRaises(ValueError):
                study.compare([7], {7: {**valid, **update}})

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "bootstrap needs NumPy")
    def test_receiver_minimum_and_agreements_in_denominator(self):
        results = {
            7: {
                "seed": study.seed(7),
                "trials": study.TRIALS,
                "marks": [0.8, 1.3, 1.0],
            },
            8: {
                "seed": study.seed(8),
                "trials": study.TRIALS,
                "marks": [0.8, 0.7, 1.0],
            },
        }
        # The pass saves 0.2, the take costs 0.1. Two other offers agree.
        summary = study.compare([7, 8, 9, 10], results)
        self.assertEqual(summary["games"], 4)
        self.assertAlmostEqual(summary["models"]["cash"]["delta_pr"], -12.5)
