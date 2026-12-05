#!/usr/bin/env python3
"""Writes the CubeOracle command files (deterministic).

  gen_cmds.py <search-positions.txt> <positions-large.txt> <outdir>

positions.txt: `<category> <XGID>` (search port: contact/bar/race/bearoff)
plus generated short bearoffs (cube life reduced by JCube.a(Board)),
blitzes with the opponent on the bar (gammonish, too good) and a sample of
positions-large.txt.
"""
import random
import sys

R = random.Random(20261204)


def xgid(board, turn):
    s = ''.join('-' if n == 0 else (chr(ord('A') + n - 1) if n > 0 else chr(ord('a') - n - 1)) for n in board)
    return f"XGID={s}:0:0:{turn}:00:0:0:0:0:10"


def parse(x):
    s = x.split('=')[1].split(':')[0]
    return [0 if c == '-' else (ord(c) - ord('A') + 1 if c.isupper() else -(ord(c) - ord('a') + 1)) for c in s]


def spread(n, slots):
    out = [0] * slots
    for _ in range(n):
        out[R.randrange(slots)] += 1
    return out


def short_bearoff():
    b = [0] * 26
    w = spread(R.randint(1, 8), 6)
    k = spread(R.randint(1, 8), 6)
    for q in range(6):
        b[1 + q] = w[q]
        b[24 - q] = -k[q]
    return b


def blitz():
    """White on roll with a strong home board, Black with checkers on the bar."""
    b = [0] * 26
    closed = R.randint(4, 6)
    pts = R.sample(range(1, 7), closed)
    left = 15
    for p in pts:
        b[p] = 2
        left -= 2
    for _ in range(left):
        p = R.choice([6, 8, 9, 10, 13, 2, 3])
        b[p] += 1
    on_bar = R.randint(1, 4)
    b[0] = -on_bar
    left = 15 - on_bar
    off = R.randint(0, 3) if R.random() < 0.3 else 0
    left -= off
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


def main():
    search_pos, large, out = sys.argv[1], sys.argv[2], sys.argv[3]
    pos = [tuple(l.split()) for l in open(search_pos) if l.strip()]
    for _ in range(40):
        pos.append(('short', xgid(short_bearoff(), R.choice([1, -1]))))
    for i in range(40):
        b = blitz()
        pos.append(('blitz', xgid(b, 1) if i % 2 == 0 else xgid(mirror(b), -1)))
    big = [l.split()[1] for l in open(large) if l.strip()]
    for x in R.sample(big, 100):
        pos.append(('large', x))
    with open(f"{out}/positions.txt", 'w') as f:
        for c, x in pos:
            f.write(f"{c} {x}\n")
    ids = [x for _, x in pos]

    money_states = ["money 0 1 0", "money 1 1 0", "money 0 2 x", "money 0 2 o", "money 1 4 x", "money 0 8 o"]
    with open(f"{out}/cmds_money.txt", 'w') as f:
        f.write("model asym\n")
        for x in ids:
            for s in money_states:
                f.write(f"cube 1 {x} {s}\n")
        for x in ids:
            for s in money_states[:4]:
                f.write(f"cube 2 {x} {s}\n")
        for x in ids[::4]:
            for s in ["money 0 1 0", "money 0 2 x", "money 1 2 o"]:
                f.write(f"cube 3 {x} {s}\n")
        for x in ids[5::60]:
            f.write(f"cube 4 {x} money 0 1 0\n")
        f.write("model simple\n")
        for x in ids[::3]:
            for s in ["money 0 1 0", "money 1 1 0", "money 0 2 x", "money 0 2 o"]:
                f.write(f"cube 1 {x} {s}\n")
                f.write(f"cube 2 {x} {s}\n")
        f.write("model asym\n")

    def match_state():
        n = R.choice([1, 3, 5, 7, 7, 9, 11, 13, 15, 17, 21, 25])
        ax, ay = R.randint(1, n), R.randint(1, n)
        crawford = 0
        if ax == 1 or ay == 1:
            if ax == 1 and ay == 1:
                crawford = 0
            else:
                crawford = 1 if R.random() < 0.3 else 0
        if crawford:
            cube, owner = 1, '0'
        else:
            cube = R.choice([1, 1, 1, 2, 2, 4, 8])
            owner = '0' if cube == 1 else R.choice(['x', 'o'])
        return f"match {n} {ax} {ay} {crawford} {cube} {owner}"

    with open(f"{out}/cmds_match.txt", 'w') as f:
        f.write("model asym\n")
        for x in ids:
            for _ in range(3):
                f.write(f"cube 1 {x} {match_state()}\n")
            f.write(f"cube 2 {x} {match_state()}\n")
        for x in ids[::5]:
            f.write(f"cube 3 {x} {match_state()}\n")
        f.write("model simple\n")
        for x in ids[::4]:
            f.write(f"cube 1 {x} {match_state()}\n")
        f.write("model asym\n")

    def probs():
        kind = R.random()
        if kind < 0.05:
            w = R.choice([0.0, 1.0])
        elif kind < 0.5:
            w = R.uniform(0.6, 0.95)  # doubling window and beyond
        else:
            w = R.random()
        g = w * R.choice([0.0, R.uniform(0, 0.15), R.uniform(0, 0.6)])
        bg = g * R.choice([0.0, R.uniform(0, 0.1), R.uniform(0, 0.4)])
        lo = 1.0 - w
        gl = lo * R.choice([0.0, R.uniform(0, 0.15), R.uniform(0, 0.5)])
        bgl = gl * R.choice([0.0, R.uniform(0, 0.1)])
        eq = w + g + bg - lo - gl - bgl
        sd = R.choice([0.0, 0.0, R.uniform(0.02, 0.2), R.uniform(0.2, 0.8)])
        return eq, w, g, bg, lo, gl, bgl, sd

    boards = [x for c, x in pos if c in ('contact', 'short', 'bearoff', 'race')]
    with open(f"{out}/cmds_synth.txt", 'w') as f:
        for model in ["asym", "simple"]:
            f.write(f"model {model}\n")
            n = 2000 if model == "asym" else 600
            for i in range(n):
                x = R.choice(boards)
                p = ' '.join(repr(v) for v in probs())
                if i % 2 == 0:
                    s = R.choice(money_states)
                else:
                    s = match_state()
                f.write(f"cubeq {x} {s} {p}\n")
        f.write("model asym\n")


main()
