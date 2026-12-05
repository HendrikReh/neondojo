#!/usr/bin/env python3
"""Generate the stratified-dice fixture for the Rust NeonGammon port.

Builds `dice_reference.cpp` (NeonGammon 4.1.1's dice generator against
libc++, as the wheel links it) with clang++ and records its dice for a few
seeds, trial counts and game lengths, for example:

    python3 tools/neongammon-rs/generate_dice_fixtures.py \
        crates/neongammon-engine/tests/fixtures/dice-4.1.1.json

The rollout fixture checks the same dice against the wheel itself: every
trial's game depends on them.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys
import tempfile

# (seed, trials, half-moves): the stratified levels, the per-trial generator
# after 128 half-moves, an unsigned wrap of the trial seed, and enough trials
# for the third permutation level.
CASES = [(42, 40, 140), (20261207, 37, 135), (4294967295, 5, 210), (0, 1300, 3)]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("output")
    args = parser.parse_args()
    source = pathlib.Path(__file__).resolve().parent / "dice_reference.cpp"
    with tempfile.TemporaryDirectory() as tmp:
        binary = pathlib.Path(tmp) / "dice_reference"
        subprocess.run(["clang++", "-std=c++17", "-O2", "-o", str(binary), str(source)],
                       check=True)
        cases = []
        for seed, trials, moves in CASES:
            out = subprocess.run([str(binary), str(trials), str(moves), str(seed)],
                                 check=True, capture_output=True, text=True).stdout
            cases.append({"seed": seed, "trials": trials, "moves": moves,
                          "lines": out.split()})
    json.dump({"neongammon": "4.1.1", "cases": cases}, open(args.output, "w"),
              separators=(",", ":"))
    print(f"{len(cases)} dice cases")
    return 0


if __name__ == "__main__":
    sys.exit(main())
