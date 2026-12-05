# Builds the match oracle's command files (cmds_*.txt, in the current
# directory) from a position list (`category XGID` per line):
#   python3 match_cmds.py [positions.txt]
import random
import sys
random.seed(20261204)
# (matchLength, score White(turn 1), score Black, crawford, cubeExp, owner)
SCEN = [
    (1,0,0,0,0,0),
    (3,0,0,0,0,0),(3,1,0,0,1,1),(3,0,1,0,1,-1),(3,2,1,1,0,0),(3,2,1,0,1,-1),(3,0,2,1,0,0),
    (5,0,0,0,0,0),(5,1,3,0,1,1),(5,3,1,0,1,-1),(5,4,2,1,0,0),(5,2,4,0,1,1),(5,3,3,0,0,0),(5,4,4,0,0,0),
    (7,0,0,0,0,0),(7,2,4,0,2,-1),(7,5,5,0,1,1),(7,6,3,1,0,0),(7,6,5,0,1,-1),(7,1,6,0,1,1),
    (9,4,7,0,1,1),
    (11,0,0,0,0,0),(11,3,8,0,1,-1),(11,9,9,0,0,0),(11,10,4,1,0,0),(11,10,9,0,1,-1),
    (15,0,0,0,0,0),(15,7,12,0,2,1),(15,13,14,0,1,-1),(15,14,0,1,0,0),
    (25,0,0,0,0,0),(25,10,20,0,1,1),(25,24,0,1,0,0),(25,3,22,0,2,-1),
    (31,0,0,0,0,0),(31,5,20,0,1,1),
    (55,0,0,0,0,0),(55,30,4,0,1,1),
    (0,0,0,0,0,0),(0,0,0,0,1,1),
]
MATCH = [s for s in SCEN if 0 < s[0] <= 25]
def xg(x, s):
    f = x.split(':')
    ml, a, b, cr, ce, ow = s
    f[1], f[2], f[5], f[6], f[7], f[8] = str(ce), str(ow), str(a), str(b), str(cr), str(ml)
    return ':'.join(f)
pos = [l.split() for l in open(sys.argv[1] if len(sys.argv) > 1 else 'positions.txt')]
def w(name, lines):
    open(name, 'w').write('\n'.join(lines) + '\n')
base = pos[0][1]
w('cmds_pos.txt', ['pos ' + xg(base.replace(':1:00:', ':%d:00:' % t) if False else base, s) for s in SCEN for t in (1,)] +
  ['pos ' + xg(pos[1][1], s) for s in SCEN])
mwc = []
for s in SCEN:
    if s[0] == 0: continue
    for k in range(16):
        for y in (1, -1):
            if k == 0: p = [1, 0, 0, 0, 0, 0]
            elif k == 1: p = [0, 0, 0, 1, 1, 1]
            elif k == 2: p = [0.5, 0, 0, 0.5, 0, 0]
            else:
                win = random.random()
                g = win * random.random() * (0.9 if k % 3 else 0.3)
                bg = g * random.random() * (0.5 if k % 4 == 0 else 0.1)
                lose = 1 - win
                lg = lose * random.random() * 0.6
                lb = lg * random.random() * 0.2
                p = [win, g, bg, lose, lg, lb]
            mwc.append('mwc %s %d %s' % (xg(base, s), y, ' '.join(repr(float(v)) for v in p)))
w('cmds_mwc.txt', mwc)
ev1 = []
for i, (cat, x) in enumerate(pos):
    for k in range(6):
        s = SCEN[(i * 7 + k * 5) % len(SCEN)]
        for v in ('same', 'flip'):
            ev1.append('eval 1 %s %s' % (v, xg(x, s)))
w('cmds_eval1.txt', ev1)
ev2 = []
for i, (cat, x) in enumerate(pos):
    if i % 3: continue
    for k in range(2):
        s = SCEN[(i * 3 + k * 11) % len(SCEN)]
        for v in ('same', 'flip'):
            ev2.append('eval 2 %s %s' % (v, xg(x, s)))
w('cmds_eval2.txt', ev2)
ev3 = []
for i, (cat, x) in enumerate(pos):
    if i % 10: continue
    s = MATCH[(i // 10 * 5) % len(MATCH)]
    for v in ('same', 'flip'):
        ev3.append('eval 3 %s %s' % (v, xg(x, s)))
w('cmds_eval3.txt', ev3)
ch = []
for i, (cat, x) in enumerate(pos):
    if i % 4: continue
    s = MATCH[(i // 4 * 3) % len(MATCH)]
    d1, d2 = random.randint(1, 6), random.randint(1, 6)
    for v in ('same', 'flip'):
        ch.append('choose1 5 %s %d %d %s' % (v, d1, d2, xg(x, s)))
        ch.append('choose 1 10 %s %d %d %s' % (v, d1, d2, xg(x, s)))
        ch.append('choose 2 3 %s %d %d %s' % (v, d1, d2, xg(x, s)))
        if i % 8 == 0:
            ch.append('choose 3 1 %s %d %d %s' % (v, d1, d2, xg(x, s)))
    if i % 20 == 0:
        s2 = SCEN[(i // 20 * 5 + 2) % len(SCEN)]
        ch.append('choose 2 0 same %d %d %s' % (d1, d2, xg(x, s2)))
w('cmds_choose.txt', ch)
# 4-ply: evaluate on a few positions, chooseMove on races / bear-offs.
p4 = []
races = [x for c, x in pos if c in ('race', 'bearoff')]
cont = [x for c, x in pos if c not in ('race', 'bearoff')]
for k, x in enumerate(cont[:3]):
    p4.append('eval 4 same %s' % xg(x, MATCH[(k * 7 + 3) % len(MATCH)]))
for k, x in enumerate(races[:6]):
    s = MATCH[(k * 5 + 1) % len(MATCH)]
    p4.append('eval 4 %s %s' % ('same' if k % 2 else 'flip', xg(x, s)))
    p4.append('choose 4 2 %s %d %d %s' % ('flip' if k % 2 else 'same', 1 + k % 6, 1 + (k * 5) % 6, xg(x, s)))
w('cmds_ply4.txt', p4)
# Targeted chooseMove rows: DMP and post-Crawford (exact MWC ties -> the 1e-6
# pass), gammonish match scores (EMG pruning) and a 55-point match (away > 50:
# matchFlag false, pruning in money equity, ranking still by match equity).
TARGET = [(1,0,0,0,0,0),(5,4,4,0,0,0),(7,6,5,0,1,-1),(7,1,6,0,1,1),(3,2,1,1,0,0),(11,10,4,1,0,0),
          (55,0,0,0,0,0),(55,30,4,0,1,1),(5,3,1,0,1,-1),(9,4,7,0,1,1),(25,3,22,0,2,-1),(0,0,0,0,0,0)]
tg = []
for i, (cat, x) in enumerate(pos):
    if i % 6 != 1: continue
    s = TARGET[(i // 6) % len(TARGET)]
    d1, d2 = random.randint(1, 6), random.randint(1, 6)
    for v in ('same', 'flip'):
        tg.append('choose 2 1 %s %d %d %s' % (v, d1, d2, xg(x, s)))
        tg.append('choose1 8 %s %d %d %s' % (v, d1, d2, xg(x, s)))
    tg.append('choose 3 2 same %d %d %s' % (d1, d2, xg(x, s)))
w('cmds_target.txt', tg)
# Other tables through the same MEC: metuse <TYPE> (MEC(v, b, d, e, c, i)).
om = []
TYPES = ['CUBELESS', 'KAZAROSS_XG2', 'XG', 'ROCKWELL_KAZAROSS', 'GNUBG_11', 'PR2', 'SNOWIE', 'TUDOSE', 'WOOLSEY', 'FRIEDMAN', 'SZABO', 'JACOBS', 'DYNAMIC']
for t, typ in enumerate(TYPES):
    om.append('metuse ' + typ)
    for k in range(24):
        s = MATCH[(k * 5 + t) % len(MATCH)]
        win = random.random(); g = win * random.random() * 0.8; bg = g * random.random() * 0.2
        lg = (1 - win) * random.random() * 0.6; lb = lg * random.random() * 0.2
        om.append('mwc %s %d %s' % (xg(base, s), 1 if k % 2 else -1, ' '.join(repr(v) for v in [win, g, bg, 1 - win, lg, lb])))
    for k in range(20):
        i = (k * 13 + t * 7) % len(pos)
        s = MATCH[(k * 3 + t) % len(MATCH)]
        om.append('eval 1 %s %s' % ('same' if k % 2 else 'flip', xg(pos[i][1], s)))
    for k in range(4):
        i = (k * 31 + t * 11) % len(pos)
        s = MATCH[(k * 7 + t) % len(MATCH)]
        om.append('eval 2 %s %s' % ('same' if k % 2 else 'flip', xg(pos[i][1], s)))
    for k in range(3):
        i = (k * 17 + t * 5) % len(pos)
        s = MATCH[(k * 7 + t * 2) % len(MATCH)]
        om.append('choose 2 2 %s %d %d %s' % ('same' if k % 2 else 'flip', 1 + k, 6 - k, xg(pos[i][1], s)))
om.append('metuse default')
w('cmds_othermet.txt', om)
