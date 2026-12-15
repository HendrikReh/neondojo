"""Fine-tune the 244-400-5 Snake net. No test inputs or results enter selection."""
import argparse
import hashlib
from pathlib import Path
import random

import bgbot_cpp as cpp
import numpy as np
from neongammon.sl_train import read_weights, write_weights

if __package__:
    from .snake_v2 import archive, disjoint, identity
else:
    from snake_v2 import archive, disjoint, identity

EQUITY = np.array([2, 1, 1, -1, -1], dtype=np.float32)


def encode(boards):
    return cpp.encode_boards_batch(np.asarray(boards, dtype=np.int32), 244)


def pack(rows):
    boards, targets, groups = [], [], []
    for group, row in enumerate(rows):
        for move in row["moves"]:
            if move["eval_level"] == "Rollout":
                boards.append(move["board"])
                targets.append(move["probs"])
                groups.append(group)
    counts = np.bincount(groups)
    assert len(counts) == len(rows) and min(counts) >= 2
    return encode(boards), np.clip(np.array(targets, np.float32), 0, 1), np.array(groups), counts


def forward(x, layers):
    wh, bh, wo, bo = layers
    h = 1 / (1 + np.exp(-np.clip(x @ wh.T + bh, -60, 60)))
    return h, 1 / (1 + np.exp(-np.clip(h @ wo.T + bo, -60, 60)))


def residual(y, target, groups, counts):
    # Subtract each decision's mean error to fit differences between plays.
    err = (y - target) @ EQUITY
    mean = np.bincount(groups, weights=err) / counts
    return err - mean[groups].astype(np.float32)


def metric(batch, model):
    x, target, groups, counts = batch
    _, y = forward(x, model)
    gap = residual(y, target, groups, counts)
    return float(np.sqrt(np.sum(gap**2 / counts[groups]) / len(counts)))


def adam_step(model, m, v, t, x, h, y, dy, rate, n):
    dz = dy * y * (1 - y) / n
    dh = (dz @ model[2]) * h * (1 - h)
    grads = (dh.T @ x, dh.sum(axis=0), dz.T @ h, dz.sum(axis=0))
    for p, grad, a, b in zip(model, grads, m, v, strict=True):
        a[:] = .9 * a + .1 * grad
        b[:] = .999 * b + .001 * grad**2
        p -= rate * (a / (1 - .9**t)) / (np.sqrt(b / (1 - .999**t)) + 1e-8)


def fit(train, valid, anchors, model):
    x, target, groups, counts = train
    n = len(x)
    anchor_y = forward(anchors, model)[1]
    x = np.concatenate((x, anchors))
    target = np.concatenate((target, anchor_y))
    scale = (n / (len(counts) * counts[groups])).astype(np.float32)[:, None]
    m, v = [[np.zeros_like(p) for p in model] for _ in range(2)]
    best = float("inf")
    print("train/validation plays, anchors", n, len(valid[0]), len(anchors))
    print("epoch, training and validation within-decision equity RMSE")
    for epoch in range(401):
        if epoch % 20 == 0:
            score = metric(valid, model)
            print(epoch, metric(train, model), score, flush=True)
            if epoch and score < best:
                best = score
                chosen = [p.copy() for p in model]
                step = epoch
        if epoch == 400:
            break
        h, y = forward(x, model)
        # Keep all five probabilities calibrated, emphasize winning chances
        # and penalize drift from the parent on the old exits and replies.
        dy = y - target
        dy[:n, 0] *= 3
        gap = residual(y[:n], target[:n], groups, counts)
        dy[:n] += 2 * gap[:, None] * EQUITY
        dy[:n] *= scale
        dy[n:] *= 2
        adam_step(model, m, v, epoch + 1, x, h, y, dy, .001, n)
    print("selected epoch", step)
    return chosen


def parent(root):
    weights = root / "models/sl_s11r_bg_snake.weights.best"
    if hashlib.sha256(weights.read_bytes()).hexdigest() != (
            "2a2c0c60c3c5230bba5e3d5a21b1c43795b0e6183e261924dcefe3f0b798dd95"):
        raise ValueError("Unexpected parent network")
    return read_weights(weights)


def train(root, out):
    rows = [r for r in archive(root) if r["kind"] == "checker"]
    rng = random.Random(1990373)
    rng.shuffle(rows)
    valid = rows[:len(rows) // 5]
    train_rows = disjoint(rows[len(valid):], valid)
    protected = {identity(b) for r in valid for b in [r["board"], *(m["board"] for m in r["moves"])]}
    anchors = []
    for family in ["snake", "snake-exit1"]:
        path = root / "data" / f"s11-bg-{family}-data"
        with path.open() as source:
            boards = [list(map(int, line.split())) for line in source]
        anchors.extend(rng.sample([b for b in boards if identity(b) not in protected], 4096))
    print("train and validation decisions", len(train_rows), len(valid))
    layers = fit(pack(train_rows), pack(valid), encode(anchors), parent(root))
    write_weights(out, *layers)
    assert all(np.array_equal(a, b) for a, b in zip(layers, read_weights(out), strict=True))
    print(hashlib.sha256(out.read_bytes()).hexdigest(), out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    train(args.root, args.out)
