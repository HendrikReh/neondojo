"""Fit the Snake network through Stage 12's two-ply money-game search."""
import argparse
import hashlib
from pathlib import Path

import numpy as np

from . import snake_v4 as exp
from .snake_v3 import grades, jacoby

WEIGHTS = np.array([w for _, _, w in exp.ROLLS], dtype=np.float64) / 36


def owned(y, x):
    """Janowski money equity for a player who owns the cube, with derivatives."""
    p, gw, bw, gl, bl = y.T
    a, b = gw + bw, gl + bl
    dead = 2*p - 1 + a - b
    excess = 2.5*p + a - b - 2
    denominator = np.maximum(.5*p + a, 1e-12)
    ratio = a / denominator
    high = excess > 0
    live = 1 + excess * np.where(high, ratio, 1)
    dp = np.where(high, 2.5*ratio - .5*excess*ratio/denominator, 2.5)
    da = np.where(high, ratio + excess*(1-ratio)/denominator, 1)
    db = np.where(high, -ratio, -1)
    grad = np.stack([dp, da, da, db, db], axis=1)
    grad *= x[:, None]
    grad += (1-x[:, None]) * np.array([2, 1, 1, -1, -1], dtype=y.dtype)
    return dead + x*(live-dead), grad


def backup(post, x, mask):
    """Original mover equity and gradient for 21 selected opponent replies per play."""
    # The opponent just moved. We may double next, centered or after taking.
    reply = post * mask
    center, gc = jacoby(reply, x, np.ones_like(mask))
    theirs, gt = owned(reply, x)
    ours = reply[:, [0, 3, 4, 1, 2]]
    ours[:, 0] = 1 - ours[:, 0]
    own, go = owned(ours, x)
    go = go[:, [0, 3, 4, 1, 2]]
    go[:, 0] *= -1
    offer = np.minimum(1, -2*theirs)
    gd = np.where((offer < 1)[:, None], -2*gt, 0)
    # Back up our optimal action at each leaf, then the opponent's cube
    # choice before rolling. All values are in units of the original cube.
    weights = WEIGHTS.astype(post.dtype)
    nd = np.maximum(-center, offer).reshape(-1, 21) @ weights
    dt = 2 * (np.maximum(own, offer).reshape(-1, 21) @ weights)
    gnd = np.where((-center > offer)[:, None], -gc, gd)
    gdt = np.where((own > offer)[:, None], go, gd)
    take = np.repeat(dt > -1, 21)
    no_double = np.repeat(nd <= np.maximum(-1, dt), 21)
    grad = np.where(no_double[:, None], gnd, np.where(take[:, None], 2*gdt, 0))
    grad *= mask
    grad.reshape(-1, 21, 5)[:] *= weights[None, :, None]
    return np.minimum(nd, np.maximum(-1, dt)), grad


def features(boards):
    b = np.asarray(boards, np.int32)
    own = b[:, 1:25].clip(min=0)
    opp = (-b[:, 1:25]).clip(min=0)
    points = np.arange(1, 25)
    pips = own @ points + opp @ (25 - points) + 25 * (b[:, 0] + b[:, 25])
    race = ((b[:, 0] + b[:, 25] == 0) &
            (((own > 0) * points).max(1) < np.where(opp > 0, points, 25).min(1)))
    x = np.where(race, np.clip(.55 + .000625 * pips, .6, .7),
                 np.clip(.7625 + .00125 * (.5 * pips - 120), .5, 1))
    mask = np.ones((len(b), 5), np.float32)
    mask[own.sum(1) + b[:, 25] < 15, 3:5] = 0
    mask[opp.sum(1) + b[:, 0] < 15, 1:3] = 0
    mask[race & (opp[:, :6].sum(1) == 0), 2] = 0
    mask[race & (own[:, -6:].sum(1) == 0), 4] = 0
    return x.astype(np.float32), mask, race


class Tree:
    """All legal candidate boards grouped by reply roll, including blocked rolls."""

    def __init__(self, path):
        from .train_snake_v2 import encode

        rows = exp.prior.read(path)
        self.pairs = {}
        boards, counts, race_probs = [], [], {}
        for r in rows:
            if len(r["turns"]) != 42 or len(r["plays"]) != 2 or r["seed"] in self.pairs:
                raise ValueError("Invalid training pair")
            self.pairs[r["seed"]] = r["plays"]
            for turn in r["turns"]:
                a, b = turn["dice"]
                key = (a, b, 1 if a == b else 2)
                if key not in exp.ROLLS or not turn["replies"]:
                    raise ValueError("Missing opponent response")
            for offset in (0, 21):
                by_roll = {tuple(t["dice"]): t for t in r["turns"][offset:offset+21]}
                for a, b, _ in exp.ROLLS:
                    t = by_roll[a, b]
                    for i, probs in t["races"]:
                        race_probs[len(boards)+i] = probs
                    boards.extend(t["replies"])
                    counts.append(len(t["replies"]))
        self.start = np.cumsum([0, *counts[:-1]])
        self.roll = np.repeat(np.arange(len(counts)), counts)
        self.x, self.mask, self.race = features(boards)
        if set(race_probs) != set(np.flatnonzero(self.race)):
            raise ValueError("Inconsistent frozen race values")
        self.race_probs = np.array([race_probs[i] for i in sorted(race_probs)], np.float32).reshape(-1, 5)
        self.inputs = encode(boards)
        print(path.parent.name, len(rows), "pairs,", len(counts), "rolls,", len(boards),
              "replies,", sum(self.race), "frozen race leaves", flush=True)

    def evaluate(self, model):
        from .train_snake_v2 import forward

        post = np.concatenate([forward(self.inputs[i:i+8192], model)[1]
                               for i in range(0, len(self.inputs), 8192)])
        post[self.race] = self.race_probs
        # Maximize the opponent's cubeful score on each roll. Break ties
        # within 1e-6 by cubeless equity and finally by move generation order.
        q = post * self.mask
        p, gw, bw, gl, bl = q.T
        dead = p + p - 1
        extra = gw + bw - gl - bl
        cf = dead + self.x * (np.clip((5*dead + 4*extra)/3, -1, 1) - dead)
        close = cf >= np.maximum.reduceat(cf, self.start)[self.roll] - 1e-6
        cl = np.where(close, dead + extra, -np.inf)
        best = cl == np.maximum.reduceat(cl, self.start)[self.roll]
        selected = np.minimum.reduceat(np.where(best, np.arange(len(cl)), len(cl)), self.start)
        value, grad = backup(post[selected], self.x[selected], self.mask[selected])
        grad[self.race[selected]] = 0
        return value.reshape(-1, 2), selected, grad


def labels(tree, run, v3, split):
    """Match both referees to the same legal endpoints in native play order."""
    if split not in ("train", "valid"):
        raise ValueError("Only train and validation labels may be fitted")
    gaps = {}
    paths = [run / split]
    if split == "train":
        paths.append(v3 / "train")
    for folder in paths:
        files = [exp.prior.read(folder / (k + ".jsonl"))
                 for k in ("roots", "choices", "neon", "puretd")]
        for root, choice, ng, pt in zip(*files, strict=True):
            seed = root["seed"]
            if seed not in tree.pairs:
                continue
            boards = tree.pairs[seed]
            if (seed in gaps or root["split"] != split or root != choice["root"]
                    or boards != choice["arms"][0]["plays"] or boards[0] == boards[1]
                    or root["cube_owner"] != "centered" or root["cube_value"] != 1
                    or root["beaver"]):
                raise ValueError("Invalid training pair")
            row = []
            for name, result in (("stage11r", ng), ("puretd", pt)):
                left, right = grades(root, boards, result, name)
                row.append(left - right)
            gaps[seed] = row
    if gaps.keys() != tree.pairs.keys():
        raise ValueError("Missing full-game rollout")
    return np.array([gaps[k] for k in tree.pairs], np.float32)


def objective(values, targets):
    """Equal Huber losses for the two teachers, differentiated by root play."""
    residual = (values[:, 0] - values[:, 1])[:, None] - targets
    bounded = np.clip(residual, -.15, .15)
    loss = np.mean(bounded * (residual - .5 * bounded))
    gradient = bounded.mean(axis=1)
    return float(loss), np.stack((gradient, -gradient), axis=1)


def fit(train, valid, model):
    from .train_snake_v2 import adam_step, encode, forward

    tree, targets = train
    check, reference = valid
    # Keep the 1-ply move filter close to the parent. Weight the probability
    # penalty on the selected replies by their actual dice frequencies.
    roots = encode([b for pair in tree.pairs.values() for b in pair])
    root_prior = forward(roots, model)[1]
    prior = np.concatenate([forward(tree.inputs[i:i+8192], model)[1]
                            for i in range(0, len(tree.inputs), 8192)])
    weight = np.tile(WEIGHTS.astype(np.float32), len(roots))[:, None]
    m, v = [[np.zeros_like(p) for p in model] for _ in range(2)]
    best = float("inf")
    chosen = None
    print("epoch, train and validation two-ply gap loss")
    for epoch in range(121):
        values, selected, grad = tree.evaluate(model)
        loss, dvalue = objective(values, targets)
        if epoch % 5 == 0:
            metric, _ = objective(check.evaluate(model)[0], reference)
            print(epoch, loss, metric, flush=True)
            if epoch > 0 and metric < best:
                chosen = [p.copy() for p in model]
                step, best = epoch, metric
        if epoch == 120:
            break
        # The local derivative of each max goes only to the chosen response.
        # Race values come from the separate frozen network.
        x = np.concatenate((tree.inputs[selected], roots))
        h, y = forward(x, model)
        dy = grad * np.repeat(dvalue.ravel(), 21)[:, None]
        dy += 2 * weight * (y[:len(selected)] - prior[selected])
        dy[tree.race[selected]] = 0
        dy = np.concatenate((dy, 2 * (y[len(selected):] - root_prior)))
        adam_step(model, m, v, epoch + 1, x, h, y, dy, .0005, len(targets))
    if chosen is None:
        raise ValueError("No finite checkpoint")
    print("selected epoch", step)
    return chosen


def verify_search(tree, folder, models):
    """Check both network perspectives against native 2-ply scores before fitting."""
    choices = exp.prior.read(folder / "choices.jsonl")
    native = {r["root"]["seed"]: r["native"] for r in choices}
    indices = [i for i, seed in enumerate(tree.pairs) if seed in native]
    expected = np.array([native[seed] for seed in tree.pairs if seed in native])
    for i, model in enumerate(models):
        score = tree.evaluate(model)[0][indices]
        error = np.abs(score - expected[:, i, :]).max()
        print(folder.name, "native 2-ply max error", i, error, flush=True)
        if not error <= 2e-6:
            raise ValueError("Training search differs from native Stage 12")


def train(root, v3, run, target, *, make_labels=labels):
    from neongammon.sl_train import read_weights, write_weights
    from .train_snake_v2 import parent

    def batch(split):
        tree = Tree(run / split / "replies.jsonl")
        return tree, make_labels(tree, run, v3, split)

    train_rows, valid_rows = batch("train"), batch("valid")
    model = parent(root)
    previous = read_weights(v3 / "snake-v3.weights")
    for tree, split in [(train_rows[0], "train"), (valid_rows[0], "valid")]:
        verify_search(tree, run / split, (model, previous))
    layers = fit(train_rows, valid_rows, model)
    write_weights(target, *layers)
    if not all(np.array_equal(a, b) for a, b in zip(layers, read_weights(target), strict=True)):
        raise ValueError("Invalid checkpoint")
    print(hashlib.sha256(target.read_bytes()).hexdigest(), target)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("root", "v3", "run", "target"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    train(args.root, args.v3, args.run, args.target)
