# 1. Playing

**Playing** lets you play point matches or money sessions against **NeonGammon**, **GNU Backgammon (GNUbg)**, **PureTD**, or **TachiAI** — or play **Two Humans** on the same Mac (with optional **Manual** dice for transcribing live games). Depending on the play mode, NeonDojo stays silent, explains errors afterwards, or stops you before you commit a mistake.

[← Overview](README.md) · [Next: Analysis →](analysis.md) · [Full Playing reference](../reference/playing.md)

---

## Starting a match

![The New match form with color, match length and play mode](images/playing-setup.webp)

Press **⌘N** or click **New match** to open setup over the board (any current match remains visible behind it).

1. **Matchup:** Choose **vs Bot** or **Two Humans**.
   - In **Two Humans**, enter names for **White player** and **Black player**. The board keeps White at the bottom and Black at the top while point numbers follow the player on roll, and the match archives to **Unsorted**.
2. **Dice:** Choose **Automatic** or **Manual**.
   - With **Manual** dice, enter the opening roll and each turn's dice in the turn panel (click `1`–`6` or type two digits and press **Enter**; **Backspace** clears). In Human vs Bot matches, the bot evaluates cube decisions before its turn and pauses so you can enter its dice.
   - In **Two Humans** and **Manual** dice matches, **Take back** in the match bar steps back one committed roll, move, cube action, resignation, forfeit, or next-game transition at a time.
3. **Bot engine and playing strength** *(vs Bot)*: Starts from your saved defaults in **Settings → Playing** and applies only to this match.
   - **NeonGammon:** 1-ply, 2-ply (default when switching to NeonGammon), **2-ply + Top-2 (10 mEq)**, or four calibrated **Difficulty presets** (**Beginner** ≈ 20.3 PR, **Casual** ≈ 15.8 PR, **Intermediate** ≈ 9.3 PR, **Full Strength** ≈ 1.0 PR on 5-point matches). Full Strength plays 3-ply checker moves and 2-ply cube decisions. **2-ply + Top-2** re-evaluates the top two checker plays at 3-ply in contact positions when they are within 0.010 equity at 2-ply.
   - **GNUbg:** 1–3 ply.
   - **PureTD:** 1–3 ply (embedded Apple Silicon self-play engine).
   - **TachiAI:** 1–4 ply (requires a local BGBlitz install in `/Applications/BGBlitz`).
4. **Your checkers:** Choose **White** (light checkers) or **Black** (dark checkers). Your checkers always appear at the bottom of the board in bot matches.
5. **Match length:** Choose **Money game** or a match of 1, 3, 5, 7, 9, 11, 15, 21, or 25 points.
6. **Play mode:** Choose **Competition**, **Training**, **Coach**, or **Tutor** (see below).
7. Click **Start match** or press **⌘Enter**.

The line above **Start match** shows the active **Analysis engine** (for hints and feedback) and **Rules engine** (GNUbg runs legal moves, dice, and scoring). Click the gear beside it to change saved defaults in **Settings → Playing**. A match keeps the engine settings it started with.

**Paused Matches** in setup, above the empty board, or in the **⋯** menu opens paused sessions in the Match database so you can resume any of them.

Details: [NeonGammon difficulty presets](../reference/playing.md#neongammon-difficulty-presets) · [Starting, resuming, or ending a match](../reference/playing.md#start-resume-or-end-a-match)

---

## Play modes

| Mode | Feedback during the game | Best for |
| --- | --- | --- |
| **Competition** | Hides analysis, pip counts, error marks, and PR until the match or money game ends. | Testing yourself under realistic conditions. |
| **Training** | Shows full equities and win, gammon, and backgammon chances after decisions. | Studying why one play outperforms another. |
| **Coach** *(default)* | Compact feedback with equity differences and move-history severity colors. | Everyday practice. |
| **Tutor** | Warns **before** you commit a checker or cube decision at or above the warning threshold. | Novices, and anyone drilling a specific weakness. |

Each new match captures the **Error** threshold from **Settings → Analysis** (`0.020` by default). Coach uses it for checker moves and missed doubles; by default your own doubles, takes and passes receive Coach feedback. Tutor uses it as the starting **Tutor warning threshold**, which you can adjust live beside **Play mode** in the match bar. You can also switch modes mid-match without losing your position or unconfirmed steps.

```mermaid
flowchart TD
  D["You choose a move<br/>or a cube action"] --> Q{"Equity loss at or above<br/>the threshold?"}
  Q -- "No" --> OK["Played immediately<br/>and rated in the move history"]
  Q -- "Yes, Coach" --> C["Feedback appears beside the board.<br/>Click your dice again or press Enter to play it,<br/>or choose Try again to change it."]
  Q -- "Yes, Tutor" --> T["Warning dialog:<br/>Try again · Show solution · Play anyway"]
  T --> K["Your first attempt is kept<br/>for the learning review"]
  C --> K
```

> **Novice:** Start with **Tutor** in short 3- or 5-point matches. Every warning is an immediate lesson, and the learning review preserves your first attempt alongside the best play.
>
> **Advanced:** Use **Coach** for regular practice and play occasional **Competition** matches. Enable **Only matches played without learning aids** in Study to measure yourself on unassisted games alone.

Details: [Playing feedback modes](../reference/playing.md#playing-feedback-modes)

---

## The match screen

![A match in progress in Coach mode with the match bar, move history, board and action panel](images/playing-match.webp)

- **Match bar (top):** Choose **Play mode**, **Moves**, **Layout**, **Game sounds** and **Pause match**. The **⋯** menu includes practice controls, resignation, forfeiting and **New match**. Switching an unassisted bot match out of Competition prompts you before it loses rating eligibility.
- **Move history (left):** Recorded moves with notation, dice, and severity colors. Click any past move to inspect it (**Initial**, **Arrows**, **Final**) — an accent frame and **Return to game** show that you are viewing history. **Download SGF** exports the match at any time. **Collapse move history** (beside the move count) shrinks the panel to a slim rail with the count and latest move; **Expand move history** brings it back at the newest move. NeonDojo remembers your choice.
- **Board (center):** Your checkers sit at the bottom. Hover a checker to preview its legal steps as curved arrows (color and opacity are configurable in **Settings → Board**).
- **Info & action column (right):** Fixed width beside the board so the board never resizes mid-game. The opponent's card sits at the top and yours at the bottom (showing checker color, name, pip count, and borne-off count; pip counts hide in Competition). In Classic, the scoreboard between the cards shows your score on the left and the opponent's on the right, with the match length in the middle (**Match to**). Under each score, **needs** tells how many points that player still lacks to win the match. The game number and a **Crawford game** or **Post-Crawford** badge appear underneath. In a money game the middle reads **Money game** and the tiles count points won. Turn controls (**Roll dice**, **Confirm turn**, **Pass**, **Double**, **Hint**, **Undo step**) or Coach feedback sit centered between the cards.

### Set up your view

**Layout** starts on **Classic**. Click once for **Compact** scores on the player cards, twice for **Focus** without history, and again to restore Classic.

Use **Moves** to change your checker speed and **⋯ → Bot moves** for your opponent. You can click the next legal checker while the current one is moving. Press **S** to skip playback.

The optional **Practice clock** gives each local player a reserve and a delay per turn. If the reserve runs out, an overtime warning appears and you keep playing. The clock never changes the score. See [presets and pause behavior](../reference/playing.md#layout-and-practice-controls).

### Moving checkers

1. Click the dice (or the gap between them) or press **Enter** to roll.
2. Hover a checker to preview its move, then click to move one step. When both dice can move that checker, the first die goes first. Click the dice before moving — or press **Space** — to swap dice order.
3. Press **Z** (or right-click the board, or click **Undo step**) to undo one unconfirmed step.
4. Click **Confirm turn**, press **Enter**, or click the dice pair to finish the turn. If you have no legal move, click **Pass** or press **Enter**.
5. **Keyboard-only play:** Tab to **Choose a checker move**, press **Return**, pick each step with the arrow keys and **Return**, then confirm the turn.

### Practise and review

- In learning modes, numbered arrows show the die used at each step. An asterisk marks a hit. Turn on **Legal sources** in **⋯** to highlight playable checkers.
- Try **⋯ → Explore** to play out a different move. Press **Escape** to restore your original draft. Use **Replay last turn** to watch the previous checker play.
- In Coach, press **Enter** to continue, **R** to try again or **E** to explain. Use **⋯ → Coach** to focus interruptions on checker moves, cube decisions or races.
- Press **M** to mark a turn for later. Cycle the history filter to **Marked**, select a turn, then use **Up** and **Down** to review. Press **Escape** to return to play.

### The doubling cube

- Click the cube, or click **Double** (**D**), before rolling when doubling is legal (an eligible cube lifts on hover). When doubling is unavailable, **Double** stays visible and explains why (Crawford, opponent ownership, or dead cube).
- When the bot doubles, a movable dialog asks you to **Take double** or **Pass double** (drag its title bar to inspect the board underneath).

### Hints, resigning, pausing, and forfeiting

- **Hint (H):** Opens a movable dialog with ranked suggestions and a read-only preview board (**Initial**, **Arrows**, **Final**). Unavailable in Competition mode; requesting a hint marks the match as using learning aids.
- **⋯ → Resign game** lets you offer a **Single game**, **Gammon**, or **Backgammon** resignation before rolling or while moving. The dialog previews the points awarded and resulting score; the bot engine decides whether to accept.
- **Pause match:** Saves the last confirmed checkpoint and moves the match to **Match database → Paused Matches** so you can resume later.
- **Forfeit match** *(in the **⋯** menu)*: Concedes an unfinished point match after confirmation.

### After a game or match

- A result dialog shows the winner, points won, and the calculation (for example, *Gammon (2) × Cube 2 = 4 points*).
- In a **money session**, each completed game automatically saves a learning review under [Study → Reports](study.md#reports). Choose **Next game**, **Pause match**, or **End session**.
- Open **Learning review** for the three largest evaluated losses and your marked turns. **Open in Analysis** takes you to the recorded play for further analysis. Use [Study cards → Add current position](analysis.md#study-cards) after analyzing it. Choose **Rematch** to play again with the same settings or swap colors.
- Every bot match is automatically archived in **Match database → Bot Matches**, where you can analyze, tag, export, or copy it like any imported match.

> **Pro:** The bot's playing strength is independent of the analysis depth used for feedback. Learning reviews compute a *first-attempt PR* from your original choices at the positions actually reached; this requires GNUbg as the analysis engine because it uses GNUbg's decision statistics.

---

[← Overview](README.md) · [Next: Analysis →](analysis.md)
