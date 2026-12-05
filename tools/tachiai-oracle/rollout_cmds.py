#!/usr/bin/env python3
"""Writes the RolloutOracle command files (deterministic).

  rollout_cmds.py <search-positions.txt> <outdir>

positions.txt: `<category> <XGID>` (contact/bar/race/bearoff). Writes
cmds_dice.txt, cmds_money.txt and cmds_match.txt:

  rollout <trials> <ply> <seed> <truncated> <horizon> <vr> <cube> <ignoreScore> <XGID>

No command has a trial seed of 0 (seed + 3 * trial): BGBlitz seeds such a
trial from the clock.
"""
import random
import sys

R = random.Random(20261204)
# (matchLength, score White, score Black, crawford, cubeExp, owner)
MATCH = [
    (1, 0, 0, 0, 0, 0),
    (3, 0, 0, 0, 0, 0), (3, 1, 0, 0, 1, 1), (3, 0, 1, 0, 1, -1), (3, 2, 1, 1, 0, 0), (3, 2, 1, 0, 1, -1),
    (5, 0, 0, 0, 0, 0), (5, 1, 3, 0, 1, 1), (5, 3, 1, 0, 1, -1), (5, 4, 2, 1, 0, 0), (5, 2, 4, 0, 0, 0), (5, 4, 4, 0, 0, 0),
    (7, 0, 0, 0, 0, 0), (7, 2, 4, 0, 2, -1), (7, 5, 5, 0, 1, 1), (7, 6, 3, 1, 0, 0), (7, 1, 6, 0, 0, 0),
    (11, 3, 8, 0, 1, -1), (11, 9, 9, 0, 0, 0),
    (15, 7, 12, 0, 2, 1), (25, 10, 20, 0, 0, 0),
]


def fields(x, **kw):
    """An XGID with fields replaced: cube, owner, turn, dice, white, black, flag, length."""
    f = x.split(':')
    names = ['pos', 'cube', 'owner', 'turn', 'dice', 'white', 'black', 'flag', 'length', 'max']
    for k, v in kw.items():
        f[names.index(k)] = str(v)
    return ':'.join(f)


def scenario(x, s):
    ml, a, b, cr, ce, ow = s
    return fields(x, cube=ce, owner=ow, white=a, black=b, flag=cr, length=ml)


def dice():
    return f"{R.randint(1, 6)}{R.randint(1, 6)}"


def seed(trials):
    while True:
        s = R.randint(-2_000_000_000, 2_000_000_000)
        # No trial seed of 0, in Java's int arithmetic.
        if all(((s + 3 * t + 2**31) % 2**32) - 2**31 != 0 for t in range(trials)):
            return s


def cmd(x, trials=36, ply=1, trunc=0, horizon=7, vr=0, cube=0):
    return f"rollout {trials} {ply} {seed(trials)} {trunc} {horizon} {vr} {cube} 0 {x}"


def main():
    positions = [l.split() for l in open(sys.argv[1]) if l.strip()]
    out = sys.argv[2]
    by = {}
    for cat, x in positions:
        by.setdefault(cat, []).append(x)
    pick = lambda cat, n: R.sample(by[cat], n)
    mixed = lambda n: pick('contact', n) + pick('bar', max(1, n // 2)) + pick('race', max(1, n // 2)) + pick('bearoff', max(1, n // 3))
    opening = "XGID=-b----E-C---eE---c-e----B-:0:0:1:00:0:0:0:0:10"
    # White bears its last three checkers off with any double from 2-2 up:
    # some games end on their first roll.
    short = "XGID=-AB-------------------bc--:0:0:1:00:0:0:0:0:10"

    open(f"{out}/cmds_dice.txt", 'w').write('\n'.join([
        'dice 36 7 40 6', 'dice 5 7 5 6', 'dice 1296 -4 80 5', 'dice 108 2147483647 40 4',
        'dice 7 -5 6 30', 'dice 2592 123456789 100 4', 'dice 72 -2147483648 72 3',
    ]) + '\n')

    money = []
    # Cubeless position rollouts, with and without truncation.
    for x in [opening] + mixed(6):
        money += [cmd(x), cmd(x, trials=5), cmd(x, trials=1), cmd(x, trunc=1), cmd(x, trials=7, trunc=1, horizon=3),
                  cmd(x, trials=36, trunc=1, horizon=1)]
    # Checker plays.
    for x in [opening] + mixed(5):
        d = dice()
        money += [cmd(fields(x, dice=d)), cmd(fields(x, dice=d), trials=5, trunc=1, horizon=4)]
    money += [cmd(fields(opening, dice=d)) for d in ('31', '13', '66', '21')]
    # A roll without a legal play: White on the bar against a closed board.
    money += [cmd("XGID=-a----------------bbbbbbbA:0:0:1:63:0:0:0:0:10"), cmd("XGID=-a----------------bbbbbbbA:0:0:1:00:0:0:0:0:10", trials=5)]
    # Variance reduction.
    for x in [opening] + mixed(3):
        money += [cmd(x, vr=1), cmd(x, trials=5, vr=1, trunc=1, horizon=5), cmd(fields(x, dice=dice()), trials=5, vr=1)]
    # The cube: decisions (centred, owned), cubeful games (no access) and Jacoby.
    for x in [opening] + mixed(6):
        own = 1 if fields(x).split(':')[3] == '1' else -1
        money += [cmd(x, cube=1), cmd(x, trials=5, cube=1, trunc=1, horizon=6),
                  cmd(fields(x, cube=1, owner=own), cube=1), cmd(fields(x, cube=1, owner=-own), cube=1),
                  cmd(fields(x, flag=1), cube=1), cmd(fields(x, cube=2, owner=own, flag=1), trials=7, cube=1),
                  cmd(fields(x, dice=dice()), trials=12, cube=1), cmd(fields(x, dice=dice(), cube=1, owner=-own), trials=5, cube=1)]
    # Games that can end on their first roll, in every stratification.
    money += [cmd(short, trials=t, cube=c) for t in (5, 36, 72, 1296) for c in (0, 1)]
    money += [cmd(short, trials=1296, trunc=1, horizon=1)]
    # The first two rolls from the table.
    money += [cmd(opening, trials=1296), cmd(pick('race', 1)[0], trials=1296, cube=1)]
    # Deeper play.
    money += [cmd(opening, ply=2), cmd(pick('contact', 1)[0], ply=2, cube=1, trials=12),
              cmd(fields(pick('contact', 1)[0], dice=dice()), ply=2, trials=5, trunc=1, horizon=5),
              cmd(pick('race', 1)[0], ply=2, trials=12, vr=1), cmd(opening, ply=3, trials=3, trunc=1, horizon=4)]
    open(f"{out}/cmds_money.txt", 'w').write('\n'.join(money) + '\n')

    match = []
    for s in MATCH:
        for x in [opening] + pick('contact', 1) + pick('race', 1):
            x = scenario(x, s)
            match += [cmd(x), cmd(x, trials=5, trunc=1, horizon=6), cmd(x, cube=1), cmd(x, trials=7, cube=1, trunc=1, horizon=8),
                      cmd(fields(x, dice=dice()), trials=5), cmd(fields(x, dice=dice()), trials=5, cube=1), cmd(x, trials=5, vr=1)]
    match += [cmd(scenario(short, s), trials=36, cube=1) for s in MATCH[:8]]
    match += [cmd(scenario(opening, MATCH[6]), ply=2, trials=5, cube=1), cmd(scenario(opening, MATCH[7]), ply=2, trials=5)]
    open(f"{out}/cmds_match.txt", 'w').write('\n'.join(match) + '\n')
    print(f"dice 7, money {len(money)}, match {len(match)}")


if __name__ == '__main__':
    main()
