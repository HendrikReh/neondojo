"""Fit one Stage 12 specialist to paired full-game cubeful equity differences."""
import argparse
import hashlib
from pathlib import Path
import random

import numpy as np

from . import snake_v3 as data


def cube_features(boards):
    # Same contact cube life, race efficiency and backgammon mask as
    # score_checker_1ply. These samples have all 15 men of each color in play.
    b = np.asarray(boards, dtype=np.int32)
    own = b[:, 1:25].clip(min=0)
    opp = (-b[:, 1:25]).clip(min=0)
    if (np.any(own.sum(1) + b[:, 25] != 15) or np.any(opp.sum(1) + b[:, 0] != 15)):
        raise ValueError("This objective requires all checkers on the board or bar")
    points = np.arange(1, 25)
    pips = own @ points + opp @ (25 - points) + 25 * (b[:, 0] + b[:, 25])
    our_back = ((own > 0) * points).max(1)
    their_back = np.where(opp > 0, points, 25).min(1)
    race = (b[:, 0] + b[:, 25] == 0) & (our_back < their_back)
    x = np.where(race, np.clip(.55 + .000625 * pips, .6, .7),
                 np.clip(.7375 + .00175 * (.5 * pips - 120), .5, 1))
    mask = np.ones((len(b), 5), np.float32)
    mask[race & (opp[:, :6].sum(1) == 0), 2] = 0
    mask[race & (own[:, -6:].sum(1) == 0), 4] = 0
    return x.astype(np.float32), mask


def pack(out, split):
    from .train_snake_v2 import encode

    pairs, labels = zip(*data.training_data(out, split), strict=True)
    boards = [b for pair in pairs for b in pair]
    values = np.asarray(labels, dtype=np.float32)
    return encode(boards), cube_features(boards), values[:, :, 0] - values[:, :, 1]


def objective(y, cube, gaps):
    # Average the two Huber losses. A single extreme game or disagreement
    # between referees has bounded influence on this move pair.
    equity, grad = data.jacoby(y, *cube)
    prediction = equity[::2] - equity[1::2]
    error = prediction[:, None] - gaps
    clipped = np.clip(error, -.15, .15)
    loss = np.mean(clipped * (error - .5 * clipped))
    derivative = clipped.mean(axis=1)
    grad[::2] *= derivative[:, None]
    grad[1::2] *= -derivative[:, None]
    return float(loss), grad


def fit(train, valid, anchors, model):
    from .train_snake_v2 import adam_step, forward

    features, cube, gaps = train
    vx, vcube, vgaps = valid
    x = np.concatenate((features, anchors))
    expected = forward(x, model)[1]
    m, v = [[np.zeros_like(p) for p in model] for _ in range(2)]
    best = float("inf")
    chosen = None
    n = len(features)
    print("epoch, training and validation paired Huber loss")
    for epoch in range(301):
        h, y = forward(x, model)
        loss, grad = objective(y[:n], cube, gaps)
        if epoch % 10 == 0:
            metric, _ = objective(forward(vx, model)[1], vcube, vgaps)
            print(epoch, loss, metric, flush=True)
            if epoch > 0 and metric < best:
                chosen = [p.copy() for p in model]
                step, best = epoch, metric
        if epoch < 300:
            # Regularize all five probabilities, also on the old Snake exits.
            dy = 2 * (y - expected)
            dy[:n] += grad
            adam_step(model, m, v, epoch + 1, x, h, y, dy, .0005, len(gaps))
    if chosen is None:
        raise ValueError("No finite validation checkpoint")
    print("selected epoch", step)
    return chosen


def train(root, out, target):
    from neongammon.sl_train import read_weights, write_weights
    from .train_snake_v2 import encode, parent

    rng = random.Random(15243030)
    anchors = []
    for family in ("snake", "snake-exit1"):
        rows = (root / "data" / f"s11-bg-{family}-data").read_text().splitlines()
        anchors.extend(list(map(int, row.split())) for row in rng.sample(rows, 2048))
    train_set, valid_set = pack(out, "train"), pack(out, "valid")
    layers = fit(train_set, valid_set, encode(anchors), parent(root))
    write_weights(target, *layers)
    if not all(np.array_equal(a, b) for a, b in zip(layers, read_weights(target), strict=True)):
        raise ValueError("Failed checkpoint round-trip")
    print(hashlib.sha256(target.read_bytes()).hexdigest(), target)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    train(args.root, args.out, args.target)
