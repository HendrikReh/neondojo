"""Generate complete GNUbg money games with the cube active from the opening."""

import json
import math
import os
import sys
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, os.environ["HISTORY_TOOLS"])

from gnubg_stage12 import START, after, flip, native, rolls

CONTEXT = {"cubeful": 1, "plies": 1, "deterministic": 1, "prune": 1, "noise": 0.0}
SEED = 12620161216
GAMES = 512


def choice(marks):
    nd, dt, dp = marks
    if not all(map(math.isfinite, marks)) or dp != 1.0:
        raise ValueError("Invalid money cube equities")
    if min(dt, dp) <= nd:
        return "hold"
    return "take" if dt <= dp else "pass"


def play(gnubg, context, game):
    board, owner, value = START, None, 1
    stream = rolls(SEED, game)
    for turn in range(512):
        player = turn % 2
        # The board faces the mover. Keep absolute ownership in the saved game.
        relative = -1 if owner is None else int(owner != player)
        pair = native(board)
        row = {
            "game": game,
            "turn": turn,
            "player": player,
            "board": board,
            "owner": owner,
            "value": value,
        }
        action = "opening" if turn == 0 else "unavailable"
        if turn and relative != 1:
            info = gnubg.cubeinfo(value, relative, 0, 0, (0, 0), 0, 0)
            verify(info, relative, value)
            _, nd, dt, dp, *_ = gnubg.cfevaluate(pair, info, context)
            row["marks"] = [nd, dt, dp]
            action = choice(row["marks"])
        row["action"] = action
        if action == "pass":
            yield row
            return
        if action == "take":
            owner, relative, value = 1 - player, 1, value * 2
        dice = next(stream)
        gnubg.command("set board " + gnubg.positionid(pair))
        gnubg.command(
            "set cube center" if relative == -1 else f"set cube owner {relative}"
        )
        gnubg.command(f"set cube value {value}")
        gnubg.command(f"set dice {dice[0]} {dice[1]}")
        verify(gnubg.cubeinfo(), relative, value)
        if gnubg.board() != pair or gnubg.posinfo()["dice"] != dice:
            raise ValueError("Wrong checker position")
        hints = gnubg.hint(10000)
        if hints["hinttype"] != "chequer":
            raise ValueError("Missing checker analysis")
        moves = []
        for h in hints["hint"]:
            if (
                h["type"] != "eval"
                or h["context"] != CONTEXT
                or not math.isfinite(h["equity"])
            ):
                raise ValueError("Unexpected checker analysis")
            moves.append(after(board, gnubg.parsemove(h["move"])))
        gnubg.command("clear hint")
        # A blocked player consumes a turn and leaves the board unchanged.
        played = moves[0] if moves else board
        yield dict(row, dice=dice, played=played)
        if not any(n > 0 for n in played[1:]):
            return
        board = flip(played)
    raise RuntimeError("Incomplete history")


def verify(info, owner, value):
    fields = (
        "move",
        "matchto",
        "jacoby",
        "beavers",
        "cubeowner",
        "cube",
        "crawford",
        "score",
    )
    if tuple(info[k] for k in fields) != (0, 0, 1, 0, owner, value, 0, (0, 0)):
        raise ValueError("Unexpected GNUbg rules or cube")


def main():
    import gnubg

    for command in (
        "set player both human",
        "set automatic roll off",
        "set threads 1",
        "set jacoby on",
        "set beavers 0",
        "new session",
        "set turn 0",
        "set evaluation chequerplay evaluation plies 1",
        "set evaluation chequerplay evaluation cubeful on",
        "set evaluation movefilter 1 0 -1 0 0",
    ):
        gnubg.command(command)
    context = gnubg.evalcontext(1, 1, 1, 1, 0.0)
    if context != CONTEXT:
        raise ValueError("Unexpected cube evaluation")
    for game in json.loads(os.environ["HISTORY_IDS"]):
        rows = list(play(gnubg, context, game))
        with Path(f"{game}.json").open("x") as stream:
            json.dump(rows, stream, allow_nan=False, separators=(",", ":"))


if __name__ == "__main__":
    main()
