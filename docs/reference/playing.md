# Playing

For a first game, follow [the Tutor walkthrough](../user-guide/playing.md#starting-a-match).
NeonDojo supplies live rules, dice and scoring for Two Humans, NeonGammon and PureTD.
Only a GNUbg opponent needs GNU Backgammon with embedded Python. [Check your installation](../user-guide/settings-and-extras.md#engines-on-this-computer) if you choose it.

- Set **playing strength** to change how well the [opponent plays](#neongammon-difficulty-presets).
- Pick a [feedback mode](#playing-feedback-modes) to decide when you want advice.
  Start in **Competition** and stay unassisted to keep a bot match eligible for ratings.
- To try a different move with the current dice, use [Explore in Playing](#layout-and-practice-controls).
  For the opponent’s next roll, use [Explore in Analysis](analysis.md#exploring-alternatives).

---

## Playing against an engine

Choose **NeonGammon**, **GNUbg**, or **PureTD** as the bot engine.

| Engine | Playing depths / options | Notes |
| --- | --- | --- |
| **NeonGammon** *(default)* | 1-ply, 2-ply, **2-ply + Top-2 (10 mEq)**, or 4 difficulty presets | Built into the app (6.0.0 Stage 13 assets; requires Apple Silicon M2+). Switching to NeonGammon for a single match defaults to **2-ply**. |
| **GNUbg** | 1–3 ply (default 1-ply) | Runs its own game loop and requires embedded Python. |
| **PureTD** | 1–3 ply (native 0–2 ply; uses `play-2ply` at 3-ply) | Embedded in process (0.1.8). Evaluates checker plays, cube actions, and resignations while NeonDojo runs the game rules. |

- **2-ply + Top-2 (10 mEq):** Available for NeonGammon in **New match** (single match) or **Settings → Playing** (default for future matches, stored in the active configuration profile). In contact positions where the two leading checker plays are at most `0.010` equity apart at 2-ply, NeonGammon re-evaluates both at 3-ply and plays the better one. Races, wider gaps, and all cube decisions remain at 2-ply. Cannot be combined with a difficulty preset.
- A paused match retains the engine, depth, preset, or Top-2 setting it started with.

### NeonGammon difficulty presets

In **New match**, selecting **NeonGammon** exposes one-click radio choices for its supported depths and four calibrated **Difficulty presets** (unavailable if NeonGammon assets are missing):

| Preset | 5-point PR estimate | Behavior |
| --- | ---: | --- |
| **Beginner** | ~25.8 PR | Samples Stage 13 1-ply checker alternatives and close cube decisions |
| **Casual** | ~15.9 PR | Samples Stage 13 1-ply checker alternatives and close cube decisions |
| **Intermediate** | ~7.6 PR | Samples Stage 13 1-ply checker alternatives and close cube decisions |
| **Full Strength** | ~0.3 PR | Stage 13 at **3-ply checker moves** and **2-ply cube decisions** |

All four presets were recalibrated for NeonGammon 6.0.0 Stage 13 on 240 five-point matches against Stage 13 3-ply ([Five-point preset PR benchmark](../neongammon-native.md#five-point-preset-pr-benchmark)). When the selected match length is 5 points, the preset labels show these rounded PR estimates. Unfinished NeonGammon matches saved by NeonDojo 2.12.0 or earlier cannot be resumed in 3.0.0 or later; start them again.

### Start, resume, or end a match

Open **Playing** to start a 1–25-point match or a **Money game**. Setup opens as a dialog over the playing view while keeping the header active and any current board visible behind it. If the header still has keyboard focus when setup appears, press **⌘N** to focus the dialog. Press **⌘Enter** to start with the selected options, or **Close** / **Escape** to dismiss.

- **Matchup (`vs Bot` vs `Two Humans`):**
  - **vs Bot:** Player name, bot engine, playing strength, checker color (**White** = light, **Black** = dark on every board including BGBlitz themes), match length, play mode, and **Open training analysis automatically** start from **Settings → Playing** and override defaults for this match only.
  - **Two Humans:** Enter names for **White player** and **Black player**; bot engine, playing strength, and checker color are hidden. Play mode defaults to **Competition** (switchable to Training, Coach, or Tutor), the board keeps White at the bottom and Black at the top while point numbers follow the active player on roll, and the match archives to **Unsorted** with both players catalogued like imported matches.
- **Dice (`Automatic` vs `Manual`):**
  - With **Manual** dice (in either matchup), enter the opening roll and each turn's dice in the turn panel by clicking `1`–`6` or typing two digits (`1`–`6`, **Backspace** to clear) and pressing **Enter**.
  - In Human vs Bot matches with manual dice, the bot evaluates cube decisions before its turn and pauses at its roll so you can enter the bot's dice.
  - **Take back:** Available in **Two Humans** and **Manual** dice matches in the match bar and in cube/game/match result dialogs. Steps back one committed roll, move, cube action, resignation, forfeit, or next-game transition at a time while keeping the archived library match in sync.
- **Money games:** Use the Jacoby rule and ordinary doubling, with beavers disabled and no target score. Each completed money game automatically saves a learning review under [Study → Reports](study.md#reports). **Next game** carries the score forward and clears the live move history panel; **End session** permanently closes the session while keeping its games and reports.
- **Pause & resume:** **Pause match** in the match bar saves the last confirmed checkpoint (score, dice, pending decision, engine settings) and moves the match to **Match database → Paused Matches**. If unconfirmed checker steps exist, NeonDojo asks whether to continue or discard them. Resuming restores the match to its previous database (falling back to **Bot Matches**, then **Unsorted**).
- **Archiving & SGF:** Bot matches archive automatically in **Match database → Bot Matches**. Playing restores the last active session on reopen (paused matches require explicit **Resume match**). **Download SGF** exports the match at any time. NeonDojo automatically declines bot resignation offers so games play out to a cube drop or bear-off.
- **Engine snapshots & concurrency:** Each session pins its **Bot engine**, **Analysis engine**, and **Rules engine** (NeonDojo or GNUbg) versions, depths, and executable paths at creation. Starting a session while a benchmark holds or awaits exclusive engine access fails with a conflict. Playing and analysis use separate NeonGammon workers sharing the [host CPU budget](settings.md#settings-and-engines). Live NeonGammon and GNUbg turn actions enforce a 3-minute deadline; timeouts or engine errors preserve the last saved checkpoint for resumption.

### Rolls, checker moves, and the cube

- **Opening & turn rolls:** Every game opens with an automatic opening roll (tied rolls animate in sequence until decided). During play, both dice use the active player's color on that player's half of the board; mirroring swaps the halves.
- **Rolling & doubling:** Click the opponent's faded dice (or the gap between them) or press **Enter** to roll; click the cube or press **D** to double when allowed. Hovering lifts interactive dice or an eligible cube. Disabled **Double** controls explain why (Crawford, opponent cube ownership, or dead cube).
- **Moving checkers:** Your checkers sit at the bottom in bot matches, following your saved bear-off direction. Hover any checker to preview its legal steps as curved arrows (up to four chained arrows for doubles; color and opacity configurable under **Settings → Board**). Clicking moves one step (first die takes priority when either die is legal). Click the dice or press **Space** before moving to swap dice order.
- **Forced & partial bear-off rules:** A turn must use as many dice as any legal order allows (and the higher die when only one can be played). When only one legal turn exists, the action panel shows its notation. Bearing off the last checker ends the turn early only when no opposing blot is bypassed (matching GNUbg: with 5-2 and the last checker on the 3-point, `3/off` is legal only if no opponent blot sits on the 1-point; otherwise `3/1*/off` is required).
- **Undo, confirm & keyboard play:** **Z**, right-click, or **Undo step** reverses one unconfirmed step. **Confirm turn**, **Enter**, or clicking the dice completes a legal turn (or passes when blocked). For keyboard-only entry, tab to **Choose a checker move**, press **Return**, pick each step with arrow keys and **Return**, and use **Swap dice order** as needed. VoiceOver reads the board figure including mover, dice, cube, score, points, bar, and borne-off checkers.
- **Move history inspection:** Selecting any past move in the move history frames the board in the accent color and reveals **Initial**, **Arrows** (for checker moves), **Final**, and **Return to game** (**Escape**). Starting a new game clears the live move history panel while SGF export and Analysis keep all played games.
- **Collapsing the move history:** **Collapse move history** in the panel header shrinks it to a rail with the move count and the last notation, and the board takes the freed width. In windows narrower than 900 px, where the panel sits below the board, only its header row remains. **Expand move history** reopens it scrolled to the newest move unless you are reviewing an earlier one. The choice is saved in `ui-state.json` and restored on the next launch.

### Layout and practice controls

The match bar cycles through **Classic**, **Compact** and **Focus**. Classic is the default scoreboard. Compact puts scores on the player cards. Focus uses those cards and hides history. The layout, speeds, practice clock preset, legal source highlights and Coach focus are local preferences.

- **Moves** controls the local checker speed. **More actions → Bot moves** controls the opponent. Instant, Fast, Normal and Slow take 0, 100, 200 and 325 ms per local checker step, and 0, 200, 325 and 450 ms per bot step.
- **More actions → Practice clock** starts disabled. Presets give each local player 3, 10 or 20 minutes of reserve with 6, 12 or 12 seconds of delay respectively. Roll and move share a delay. Time pauses during animations, engine requests, history, exploration and when Playing is hidden. Overtime shows a warning and counts up. Play continues and scoring stays unchanged. Changing presets, switching sessions or restarting resets the in-memory balances.
- **More actions → Coach** cycles through All, Checker play, Cube and Races. Outside the selected category, the submitted choice continues automatically. Analysis and history still use the captured engine and thresholds. Races use the pure race classification.
- In learning modes the first preview arrow is strongest. Each landing shows the die, with an asterisk for a hit. **More actions → Legal sources** adds rings to playable checkers. **Explore** starts a separate draft for this roll. **Return to draft** or **Escape** restores your earlier steps and dice order. You cannot confirm from Explore.
- **Replay last turn** plays the latest checker turn in this game without sound. If history cannot load, **Retry history** requests that revision again and keeps the live draft intact.

### Reviewing turns and studying mistakes

Use **M** or **Mark for study** to flag a turn before confirming it or while inspecting it. Marks identify the session, game and history entry in local desktop preferences. A take-back clears marks on discarded turns. Marks do not request evaluations.

The history filter cycles through All, Errors, Blunders, Cube and Marked. Errors and Blunders include the original attempt, even after a correction. While Competition is live, grading filters and losses are hidden. **Up** and **Down** move between matching rows in review. Checker and cube decisions can share a row. A short bar shows the larger recorded loss, capped at 0.200 equity. **Final** updates pips and borne-off totals to the resulting position.

After a match or money game, **Learning review** lists up to three evaluated human decisions with the largest positive losses on played choices. First attempts remain separate. The review also lists your marks. **Open in Analysis** navigates to the recorded turn. Complete an analysis there to add supported decisions to a study deck. **Rematch** repeats the current session’s match settings. The color-swap option changes the human side or exchanges the two local players.

### Decision dialogs and hints

- **Modal decision dialogs:** Incoming cube offers, Training/Tutor feedback, and game/match results open centered over the board and require an explicit decision (Escape and outside clicks do not dismiss them). Drag the dialog title bar to inspect checkers underneath. Expand **Active mode** inside a dialog to change play mode or Tutor threshold.
- **Hint (H):** Opens a movable dialog with a read-only preview board (**Initial**, **Arrows**, **Final**) for checker suggestions (cube hints are text-only). **Close** or **Escape** returns to the game without disturbing dice order or unconfirmed steps.

### Resigning

- **Resign game:** Available under **More actions** before rolling and while moving (disabled while the bot acts or a decision dialog is pending). Choose **Single game**, **Gammon**, or **Backgammon** to preview awarded points and projected score. The bot engine decides whether to accept. The game awards points for an accepted resignation. Refusal or cancellation preserves the checkpoint and unconfirmed steps.
- **Forfeit match:** Available in the **⋯** menu, the resignation dialog, and the between-games dialog for unfinished point matches. Awards the bot the points needed to win the match, retains all completed games and moves, and records the conceding side in the `BTFORFEIT` SGF property.

### Animation and game sounds

- **Animation:** Opening rolls, bot turns, hits to the bar, bear-offs to the tray (stacks over five show a numeric count), and step undos animate smoothly with Core Video pacing on macOS. During a local checker flight, one click on a legal next source is queued. A queued step never confirms a turn. macOS Reduce Motion shortens playback. Use **S** or **Skip playback** to finish a bot animation or replay immediately.
- Toggle **Game sounds** in the match bar for immediate control. In [Settings → Sounds](settings.md#sounds), turn game audio on or off, preview dice and checker sounds and choose a pair with **Apply**. **Original** uses `Roll 2d12.wav` and `checkerMove.wav`. Bear-offs use the checker sound. Hits and cube offers have separate sounds. Loading checkpoints, hovering, undoing, and already-sounded confirmations stay silent. Audio errors never interrupt play.

### Session persistence and rules engine

Live play sessions run in process through [`BackendFacade`](../development/api.md) (`backend/src/play/`). NeonDojo restores the board, dice, score, cube and Crawford state from the saved checkpoint. The Rust rules library generates legal turns and validates the chosen move. A GNUbg opponent uses its own rules process. The session saves the updated SGF and snapshot atomically under an optimistic revision check. Engine calls run outside SQLite transactions. Complete legal checker paths with individual die steps are supplied directly to the interactive board.

---

## Game results in the move history

At the end of each completed game (in both Analysis and live Playing), the move history displays the winner, points won, calculation, and updated score — for example, **Gammon (2) × Cube 2 = 4 points**.

- Declined doubles use the cube value prior to the offer; resignations and recorded-only awards are labeled accordingly.
- When only the next game's starting score establishes points won, the line displays the score difference (such as **6 − 2 = 4 points**) without inventing an unsupported win type.

---

## Playing feedback modes

New matches default to **Coach** (configurable in **Settings → Playing** along with **Open training analysis automatically**) and capture the **Error** threshold from **Settings → Analysis** (`0.020` by default) for Coach feedback and as the initial Tutor warning threshold. Feedback analysis depth is captured independently of the bot's playing strength.

| Mode | Feedback during play |
| --- | --- |
| **Competition** | Hides analysis, pip counts, error markers, and PR until the match or money game ends. |
| **Training** | Shows full equities and win, gammon, and backgammon probabilities. When automatic analysis is off, use **Hint** on demand. |
| **Coach** *(default)* | Shows compact equity differences and move-history severity colors; intercepts moves/missed doubles at or above the Error threshold and all explicit cube actions. |
| **Tutor** | Warns before committing any checker or cube decision at or above the warning threshold (**Try again**, **Show solution**, **Play anyway**), preserving your first attempt. |

- **Fixed-width info column:** A fixed column beside the board keeps the board at constant size throughout the match, placing opponent and player cards aligned with the board edges and centering the scoreboard, turn status, and turn controls or Coach feedback between them. In Classic, the scoreboard shows both scores on large tiles around the match length, the points each player still needs, the game number, and the Crawford or post-Crawford game.
- **Live mode switching:** The match bar preserves your position, dice order and unconfirmed steps when you change modes. You can still switch a bot match to **Competition** before your first move, cube decision or hint, and it stays eligible for ratings. With manual dice, take-backs are possible, so choose **Competition** when you set up the match. After your first decision, leaving unassisted Competition requires confirmation, and a match that used a learning mode stays out of ratings even if you switch back. In Tutor mode, editing **Tutor warning threshold** rechecks any pending warning immediately.
- **Coach interaction flow:** When Coach intercepts a checker error or missed double, choose **Continue**, press **Enter**, or click your dice again to proceed — or use **Try again** (**R**) to change the decision. **Explain** (**E**) opens the alternatives. With the default **All** setting, each double, take and drop also shows Coach feedback (confirm with **Continue**, **Enter**, or clicking the cube). When a retry replaces an earlier choice, the move history records the first attempt and its loss underneath the played row.
- **Competition protections:** Ongoing Competition matches reopen in Playing rather than Analysis, hide pip counts, and clear cached analysis if switched into Competition mid-match. They become available for review once the match or money game finishes. Until then **Copy** is unavailable for the match in **Match database**, so no copy can be analyzed or rated ahead of it.
- **Learning review & first-attempt PR:** Learning reviews distinguish first attempts, retries, final choices, and assistance even across mixed-mode matches. First-attempt PR is `500 × original normalized equity loss / native-relevant decisions` over the positions actually reached, excluding forced checker plays and applying GNUbg's close-cube rule to no-double decisions. NeonGammon and PureTD use NeonDojo PR v1. GNUbg supplies its own statistics. Incomplete coverage or no eligible choices leaves the rating blank. The match database omits PR for any match that used learning aids.
