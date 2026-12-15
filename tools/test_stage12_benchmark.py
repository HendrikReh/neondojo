import importlib.util
from pathlib import Path
import unittest

SCRIPT = Path(__file__).with_name("neongammon") / "benchmark_stage12.py"
spec = importlib.util.spec_from_file_location("benchmark_stage12", SCRIPT)
assert spec is not None and spec.loader is not None
benchmark = importlib.util.module_from_spec(spec)
spec.loader.exec_module(benchmark)


class Stage12BenchmarkTest(unittest.TestCase):
    def test_raw_picker_outside_the_reference_gets_the_worst_recorded_loss(self):
        table = benchmark.reference([[1], [2], [3]], [0.25, 0.5, 0.0])
        self.assertEqual(benchmark.score(table, [[2], [1], [4]]),
                         [(0.0, False), (125.0, False), (250.0, True)])

    def test_invalid_reference_is_rejected(self):
        for boards, equities in [
            ([[1], [1]], [1, 0]),
            ([[1], [2]], [1]),
            ([[1], [2]], [1, float("nan")]),
        ]:
            with self.assertRaises(ValueError):
                benchmark.reference(boards, equities)

    def test_doubler_and_receiver_are_separate_opposite_decisions(self):
        row = dict(has_double=True, has_take=True, equity_nd=0.25,
                   equity_dt=1.5, equity_dp=1.0)
        picks = [(True, True), (False, False)]
        self.assertEqual(list(benchmark.cube_errors(row, picks)), [[0, 0.75], [0.5, 0]])
        row.update(has_double=False, equity_dt=-0.5)
        self.assertEqual(list(benchmark.cube_errors(row, picks)), [[0, 1.5]])

    def test_bootstrap_keeps_whole_games_and_paired_differences(self):
        values = [(3, False), (1, True), (1, True)]
        rows = [(0, values), (0, [(5, False), (3, False), (3, False)])]
        result = benchmark.summarize(rows, bootstrap=True)
        self.assertEqual(result["games"], 1)
        self.assertEqual(result["stage12"]["ci95"], [2, 2])
        self.assertEqual(result["stage12"]["outside"], 1)
        self.assertEqual(result["stage12_minus_stage11r_ci95"], [-2, -2])
