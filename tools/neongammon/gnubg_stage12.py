"""Generate complete cubeless games in GNUbg's embedded Python (no model under test)."""

import json
import math
import os
import random
from pathlib import Path

START = (0, -2, 0, 0, 0, 0, 5, 0, 3, 0, 0, 0, -5, 5, 0, 0, 0, -3, 0, -5, 0, 0, 0, 0, 2, 0)
CONTEXT = {"cubeful": 0, "plies": 2, "deterministic": 1, "prune": 1, "noise": 0.0}


def native(board):
    """GNUbg stores both sides in their own direction, roller second."""
    return (
        tuple(max(-n, 0) for n in board[24:0:-1]) + (board[0],),
        tuple(max(n, 0) for n in board[1:25]) + (board[25],),
    )


def flip(board):
    return (board[25], *(-n for n in board[24:0:-1]), board[0])


def after(board, steps):
    result = list(board)
    for start, end in steps:
        if not 0 <= end < start <= 25 or result[start] <= 0 or (end and result[end] < -1):
            raise ValueError(f"Bad move {steps} on {board}")
        result[start] -= 1
        if end:
            if result[end] == -1:
                result[0] += 1
                result[end] = 0
            result[end] += 1
    return tuple(result)


def rolls(seed, game):
    rng = random.Random(f"stage12.1/{seed}/{game}")
    opening = True
    while True:
        a, b = rng.randint(1, 6), rng.randint(1, 6)
        if opening and a == b:
            continue
        opening = False
        yield max(a, b), min(a, b)


def setup(gnubg):
    if flip(START) != START or gnubg.positionid(native(START)) != "4HPwATDgc/ABMA":
        raise RuntimeError("Invalid standard starting position")
    for command in (
        "set player both human",
        "set automatic roll off",
        "set threads 1",
        "set jacoby off",
        "new session",
        "set turn 0",
        "set evaluation chequerplay evaluation plies 2",
        "set evaluation chequerplay evaluation cubeful off",
        # No root move filter. Every alternative must have the same depth.
        "set evaluation movefilter 2 0 -1 0 0",
        "set evaluation movefilter 2 1 -1 0 0",
    ):
        gnubg.command(command)
    filters = [f["acceptmoves"] for f in gnubg.getevalhintfilter() if f["ply"] == 2]
    cube = gnubg.cubeinfo()
    if filters != [-1, -1] or cube["matchto"] or cube["jacoby"] or cube["move"]:
        raise RuntimeError("Unexpected GNUbg money settings or root filters")


def game_rows(gnubg, seed, game):
    board = START
    for turn, dice in enumerate(rolls(seed, game)):
        if turn >= 1024:
            raise RuntimeError(f"Game {game} did not finish")
        pair = native(board)
        pos = gnubg.positionid(pair)
        gnubg.command("set board " + pos)
        gnubg.command(f"set dice {dice[0]} {dice[1]}")
        info = gnubg.posinfo()
        if gnubg.board() != pair or info["turn"] or info["dice"] != dice:
            raise RuntimeError(f"GNUbg position mismatch at {pos} {dice}")
        hints = gnubg.hint(10000)
        if hints["hinttype"] != "chequer":
            raise RuntimeError(f"Expected checker hint at {pos} {dice}")
        moves = []
        for hint in hints["hint"]:
            if (
                hint["type"] != "eval"
                or hint["context"] != CONTEXT
                or not math.isfinite(hint["equity"])
            ):
                raise RuntimeError(f"Invalid referee result at {pos} {dice}: {hint}")
            notation = hint["move"]
            moves.append((notation, after(board, gnubg.parsemove(notation)), hint["equity"]))
        gnubg.command("clear hint")
        yield {"turn": turn, "position": pos, "board": board, "dice": dice, "moves": moves}
        # A blocked roll consumes the turn. GNUbg's first choice plays both sides.
        played = moves[0][1] if moves else board
        if not any(n > 0 for n in played[1:]):
            return
        board = flip(played)


def run():
    import gnubg

    setup(gnubg)
    seed = int(os.environ["STAGE12_SEED"])
    for game in json.loads(os.environ["STAGE12_GAMES"]):
        rows = list(game_rows(gnubg, seed, game))
        path = Path(f"{game}.json")
        tmp = path.with_suffix(".tmp")
        tmp.write_text(
            json.dumps(
                {"seed": seed, "game": game, "rows": rows}, allow_nan=False, separators=(",", ":")
            ),
            encoding="utf-8",
        )
        tmp.replace(path)


if __name__ == "__main__":
    run()
