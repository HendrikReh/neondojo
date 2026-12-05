#!/usr/bin/env python3
"""Writes the AnalysisOracle command files (deterministic).

  analysis_cmds.py <search-positions.txt> <positions-large.txt> <outdir>

positions.txt: `<category> <XGID>` (search port: contact/bar/race/bearoff)
plus generated short bearoffs (plays that end the game, cube life reduced
by JCube.a(Board)), blitzes with the opponent on the bar (the opponent's
double after the play matters) and a sample of positions-large.txt. Each
position gets random dice, cube states and scores.

Also writes cmds_order.txt: lists of (cubeful, cubeless) values for the
`order` command, which sorts them with BGBlitz's list comparator. A real
list reaches that comparator already ordered by cubeless value, so only
made-up values show how it orders plays of equal cubeful value.
"""
import math
import random
import sys

R = random.Random(20261205)


def xgid(board, turn):
    s = ''.join('-' if n == 0 else (chr(ord('A') + n - 1) if n > 0 else chr(ord('a') - n - 1)) for n in board)
    return f"XGID={s}:0:0:{turn}:00:0:0:0:0:10"


def spread(n, slots):
    out = [0] * slots
    for _ in range(n):
        out[R.randrange(slots)] += 1
    return out


def short_bearoff():
    b = [0] * 26
    w = spread(R.randint(1, 6), 6)
    k = spread(R.randint(1, 6), 6)
    for q in range(6):
        b[1 + q] = w[q]
        b[24 - q] = -k[q]
    return b


def blitz():
    """White on roll with a strong home board, Black with checkers on the bar."""
    b = [0] * 26
    pts = R.sample(range(1, 7), R.randint(4, 6))
    left = 15
    for p in pts:
        b[p] = 2
        left -= 2
    for _ in range(left):
        b[R.choice([6, 8, 9, 10, 13, 2, 3])] += 1
    on_bar = R.randint(1, 4)
    b[0] = -on_bar
    left = 15 - on_bar
    while left > 0:
        p = R.choice([12, 14, 16, 17, 19, 20, 21, 22, 23, 24])
        if b[p] > 0:
            continue
        b[p] -= 1
        left -= 1
    return b


def mirror(b):
    m = [0] * 26
    for i in range(26):
        m[25 - i] = -b[i]
    return m


def dice():
    return f"{R.randint(1, 6)} {R.randint(1, 6)}"


def results():
    return R.choice([1, 3, 5, 5, 10, 40])


MONEY = ["money 0 1 0", "money 1 1 0", "money 0 2 x", "money 0 2 o", "money 1 4 x", "money 1 4 o", "money 0 8 o"]


def money_state():
    return R.choice(MONEY)


def match_state():
    n = R.choice([1, 3, 5, 7, 7, 9, 11, 13, 15, 17, 21, 25])
    ax, ay = R.randint(1, n), R.randint(1, n)
    crawford = 0
    if (ax == 1) != (ay == 1):
        crawford = 1 if R.random() < 0.3 else 0
    if crawford:
        cube, owner = 1, '0'
    else:
        cube = R.choice([1, 1, 1, 2, 2, 4, 8])
        owner = '0' if cube == 1 else R.choice(['x', 'o'])
    return f"match {n} {ax} {ay} {crawford} {cube} {owner}"


def write(path, ids, state, cubeful, cubeless):
    with open(path, 'w') as f:
        for i, x in enumerate(ids):
            for _ in range(2):
                f.write(f"plays 1 {cubeful} {results()} {dice()} {x} {state()}\n")
            if i % 4 == 0:
                f.write(f"plays 1 {cubeless} {results()} {dice()} {x} {state()}\n")
            if i % 2 == 0:
                f.write(f"plays 2 {cubeful} {results()} {dice()} {x} {state()}\n")
            if i % 12 == 0:
                f.write(f"plays 3 {cubeful} {R.choice([1, 5])} {dice()} {x} {state()}\n")
            if i % 5 == 0:
                f.write(f"played 1 {cubeful} 3 {R.randint(0, 99)} {dice()} {x} {state()}\n")
                f.write(f"played 2 {cubeful} 2 {R.randint(0, 99)} {dice()} {x} {state()}\n")
            if i % 20 == 0:
                f.write(f"played 1 {cubeless} 3 {R.randint(0, 99)} {dice()} {x} {state()}\n")


def write_order(path):
    """Lists with few distinct cubeful values, so that most plays tie on
    it, and cubeless values that repeat (equal plays keep their order),
    differ by one unit in the last place or by the sign of zero."""
    rng = random.Random(20261206)
    with open(path, 'w') as f:
        for i in range(400):
            match = i % 2 == 1
            low, high = (0.0, 1.0) if match else (-3.0, 3.0)

            def value():
                x = rng.choice([rng.uniform(low, high), round(rng.uniform(low, high), 1)])
                kind = rng.random()
                if kind < 0.15:
                    x = math.nextafter(x, rng.choice([low, high]))
                elif kind < 0.2 and not match:
                    x = rng.choice([0.0, -0.0])
                return x

            cubeful = [value() for _ in range(rng.randint(1, 3))]
            cubeless = [value() for _ in range(rng.randint(1, 5))]
            k = rng.randint(2, 12)
            pairs = ' '.join(f"{rng.choice(cubeful)!r} {rng.choice(cubeless)!r}" for _ in range(k))
            f.write(f"order {'match' if match else 'money'} {k} {pairs}\n")


def main():
    search_pos, large, out = sys.argv[1], sys.argv[2], sys.argv[3]
    ids = [l.split()[1] for l in open(search_pos) if l.strip()]
    for _ in range(60):
        ids.append(xgid(short_bearoff(), R.choice([1, -1])))
    for i in range(40):
        b = blitz()
        ids.append(xgid(b, 1) if i % 2 == 0 else xgid(mirror(b), -1))
        # The side on the bar to play: its opponent doubles next.
        ids.append(xgid(b, -1) if i % 2 == 0 else xgid(mirror(b), 1))
    big = [l.split()[1] for l in open(large) if l.strip()]
    ids.extend(R.sample(big, 100))
    write(f"{out}/cmds_money.txt", ids, money_state, 1, 0)
    write(f"{out}/cmds_match.txt", ids, match_state, 5, 4)
    write_order(f"{out}/cmds_order.txt")


main()
