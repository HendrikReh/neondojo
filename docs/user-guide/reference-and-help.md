# 6. Learning Paths, Shortcuts & Help

[Pick an exercise](#learning-paths-by-level) · [Look up a key](#keyboard-reference) · [Get unstuck](#troubleshooting) · [Read a move](#reading-a-move) · [Understand a term](#glossary) · [Read a report](reading-results.md)

## Learning paths by level

### Novice: learn by playing

**First session, even before you play.** Open the [practice game](README.md#your-first-decision).
Find two ways to use the 1 in White’s 3–1. Now [give Black 4–2](analysis.md#trying-two-lines).
If you can explain why Black can hit on just one board, you have finished
the exercise. Save that question as [your first card](analysis.md#study-cards).

**Next session.** Open **Study → Overview**. Review the card if it is due,
or use **Practice this card**. Say the reason for your move before checking.
Then [play three points in Tutor](playing.md#starting-a-match). On the first
warning, use **Try again**. When the match ends, open **Learning review**.
Find your first try and your final play in [Decisions and attempts](study.md#reports).

### Advanced: find and fix your leaks

**This week, work on one recurring decision.**

1. [Group your accounts](library.md#a-worked-example), then analyze some
   finished matches. In **Study → My recurring mistakes**, find a costly
   group that appears in several matches. A single costly error can distort
   a small sample.
2. [Practice the group](study.md#my-recurring-mistakes). Before checking each
   answer, ask what you would do if you had to decide at the board today.
   Save the ones you miss.
3. At the end, compare practice loss with the original loss for those
   decisions. Write one concrete reminder, such as “Check which replies hit
   both loose checkers.”
4. Play a new match. Use **Competition** from the start for an unassisted
   test. Return to the group after several matches and check **Earlier →
   recent**. Compare similar opponents, settings and sample sizes.

### Professional: precise preparation

**Check a close call before teaching it to yourself.** Open [Compare moves](analysis.md#compare-moves).
Find two engines that prefer different plays on the same board. Compare
the point of view, score, depth, unit and which plays each engine actually
evaluated. Run a [position rollout](analysis.md#position-rollouts) on the
leading alternatives. If the uncertainty is large compared with the
difference, save the question as an open one in **Notes**.

Find [related decisions](library.md#all-analyzed-decisions) at the same
away score and cube value. Build a small topic deck and use
[Transfer practice](study.md#practice-without-changing-review-dates) to see
whether you recognize the idea in games you have yet to study.

## Keyboard reference

**⌘** means Command, **⇧** means Shift and **⌥** means Option. **Enter**
also means Return. Press combined keys together. Single letters act in the
current workspace. If a key types into a search box, click the workspace
first. A focused button can take Enter and a focused table can take the arrows.

### Getting around

| Keys | Action |
| --- | --- |
| **⌘0** | Home |
| **⌘1**, **⌘2**, **⌘3**, **⌘4** | Playing, Analysis, Study, Positions |
| **⌘5**, **⌘6**, **⌘7** | Match database, Player database, Extras |
| **⌘O**, **⌘⇧O** | Import match files, import a folder |
| **⌘N**, **⌘Enter** | Open match setup, start the configured match |
| **⌘K**, **⌘,**, **⌘F** | Command palette, Settings, Find where available |
| **←** / **→**, **Home** / **End** | With a tab row focused, move between tabs or to either end |
| **↑** / **↓**, **Home** / **End** | Change categories in Settings |
| **Escape** | Dismiss a menu or dialog, or leave the current review |

### Playing and reviewing

| Where | Keys | Action |
| --- | --- | --- |
| Playing | **Enter**, **Space**, **Z** | Roll, confirm or pass as offered. Space swaps dice before moving. Z undoes one unconfirmed step. |
| Playing | **D**, **H**, **S** | Offer a double, ask for a hint when available, skip playback |
| Playing history | **←** / **→**, **Escape** | View the initial or final board, return to the live game |
| Analysis | **←** / **→**, **E** / **⇧E** | Step through moves, open the next or previous mistake in the list |
| Analysis | **1**, **2**, **3** | Show the position, the played move, the best move |
| Analysis | **⌥1** to **⌥3** | Review, Statistics, Notes |
| Analysis | **D** | Add the decision to the deck named on the button |
| Analysis | **V** or **Space**, **[** / **]** | Cycle through position, arrows and final position, jump to the position or the final position |
| Analysis | **B**, **⌘S** | Toggle a bookmark, save a note draft |
| Candidate table | **↑** / **↓**, **Enter** or **Space** | Select a candidate and preview it. **⌥↑** and **⌥↓** also select alternatives. |
| Board divider | **←** / **→**, **⇧** with an arrow, **Home** / **End**, **Enter** | Resize, take larger steps, jump to a limit, restore width |
| Positions | **N**, **C** | Create a position, pin a reference for comparison |
| Position editor | **⌘Z**, **⌘⇧Z** | Undo, redo |

### Studying

| Where | Keys | Action |
| --- | --- | --- |
| Practice or cards | **Z**, **Enter**, **A** | Undo a step, check a move, reveal the answer without a scored attempt |
| Cube questions | **N**, **D**, **T**, **P** | No double, Double, Take, Pass |
| Checked checker card | **Space** | Switch between the best play and your answer |
| Scheduled review | **1**, **2**, **3**, **4** | Rate Again, Hard, Good, Easy. The rating changes the next review date. |
| Point-match report | **←** / **→**, **⌘F**, **Escape** | Switch tabs, search, return to the archive |

## Troubleshooting

### I cannot start or find my games

| What you see | Try this |
| --- | --- |
| An empty library after a move or restart | Check **File → Library File…** and select the library you used before. Clear filters in **Match database**. A profile change alone leaves the library in place. |
| **Cannot open SQLite library** | Reconnect the local drive and close any second copy of NeonDojo using that file. Reopen the existing library from **File → Library File…**. Keep the original file safe. |
| **Could not read bootstrap.json** | Choose the library for this session with **File → Library File…**. NeonDojo keeps the damaged settings file. Once file access or the malformed settings file has been repaired, choose the library again to save your choice. |
| The example opens as text in a browser | Go back and save [first-game.sgf](first-game.sgf) using the link’s context menu. Keep the `.sgf` extension. Open it in NeonDojo with **⌘O**. |
| An import is rejected | Read the file name and reason in the import result. Check the [format and per-file limit](library.md#importing) (32 MiB, or 16 MiB for `.bgf` and `.ogxm`). A duplicate may already be in the collection. |
| A board looks frozen | In Playing, press **Escape** to leave history. Check whose turn it is and whether a checker must enter from the bar. [When a checker will not move](playing.md#when-a-checker-will-not-move) |
| The settings changed elsewhere | Note the changes you want to keep, reload the latest settings, reapply those edits and click **Apply**. |

### I cannot see the answer or rating

| What you see | Try this |
| --- | --- |
| **—** or **Not evaluated** | Check **Match → Displayed analysis…**. The chosen run may cover just one game. Analyze the missing game or select a complete result. Some engines skip irrelevant cube decisions. A dash means no value is available. |
| **Explore** is missing | Select a recorded checker turn in **Analysis** and open **All … moves**. Leave any alternative dice preview with **Position** below the board, select a play and click **Pin A**. [Compare two lines](analysis.md#trying-two-lines) |
| Both pinned boards show the same player and position | Use **Back to analysis**, pin **Played** on one side and **Best** on the other. With **Position**, both pins can hold the same starting board. |
| A better move seems to give the opponent a higher number | Check whose turn the evaluation describes, which dice are selected and whether both scores match. In Explore a higher equity for Black favors Black. Compare the averages as well as that roll. |
| The PR field is empty | For a calculated native rating, finish an eligible match, choose an available engine, run **Entire match** and select the completed result. Assisted and ongoing bot matches do not count. A saved imported rating has its own source. |
| **My recurring mistakes** is empty | Check the player, database and minimum loss. **Only matches played without learning aids** can exclude Tutor matches. [Choose a practice group](study.md#my-recurring-mistakes) |
| A card returns immediately | In a scheduled review, check the answer and then choose a rating. A new card rated **Again** comes back soon. A practice round leaves review dates alone. [Study a card](study.md#studying-a-card) |
| A card appears in two decks | One native card can belong to both. Rate it once. It has one shared schedule. [Organize cards](study.md#organizing-and-searching-cards) |

### An engine is unavailable or slow

Open **NeonDojo → About NeonDojo**. Check the engine name, then click the
indicator at the bottom of the main window to open **Settings → Engines**.

| Engine or symptom | What to check |
| --- | --- |
| GNU Backgammon (GNUbg) | Optional. If you choose GNUbg, click [**Check installation**](settings-and-extras.md#engines-on-this-computer). If the check passes but a game against GNUbg fails to start, verify that GNUbg includes embedded Python. |
| NeonGammon | Requires **Apple Silicon M2 or later** (`ARMv8.6-A i8mm`; Apple M1 is unsupported — stay on NeonDojo 2.12.0). Open a complete copy of **NeonDojo.app** with its bundled Stage 13 engine file (`sl_s13_cubeful.dcfn`). For a source build see [bundled assets](../neongammon-native.md#bundled-assets). |
| PureTD | Check the [three required files and their location](../reference/settings.md#puretd). |
| All engine work is waiting | Finish or cancel the current [benchmark](settings-and-extras.md#benchmark). For a long analysis, check progress and scope before starting another job. |

If the problem persists, record the steps, the exact message and the version
from [About NeonDojo](settings-and-extras.md#about-neondojo-versions).
Try to reproduce it with the practice game so you can describe it without
sharing a private match.

## Glossary

### Reading a move

| What you see | How to read it |
| --- | --- |
| **Checker**, **point** | A checker is one of your 15 pieces. A point is one of the 24 numbered triangles. Each player counts from 24 toward 1 in their own direction. |
| **On roll** | The player whose turn it is. Check this before reading an evaluation. |
| `3–1` then `8/5 6/5` | The dice are 3 and 1. Move one checker from 8 to 5 and another from 6 to 5. Two or more of your checkers make a point the opponent cannot land on. |
| **Blot**, `24/20*` | A blot is a checker alone on a point. The star means the move hits a blot and sends it to the bar. |
| **Bar**, **off** | Re-enter a hit checker from the center bar before moving others. Bearing off removes a checker from the board once all yours are home. |
| **Pip count** | Total distance still to travel. A checker on the bar counts 25. |
| **Double** | On the dice, two equal numbers give four steps. A cube offer doubles the stakes if accepted. [Cube example](playing.md#the-doubling-cube) |
| **Gammon**, **backgammon** | If the loser has borne off nothing, a gammon normally pays twice the cube. If they also have a checker on the bar or in the winner’s home board, a backgammon normally pays three times. |

### Score and cube

| Term | Meaning |
| --- | --- |
| **Game**, **match**, **money game** | A match is a series of games to a target score. In money play, points accumulate without a target. |
| **Away** | Points still needed to win. A player with three points in a five-point match is two away. |
| **Take point** | The chance of winning the game at which accepting a double breaks even with passing, under the stated assumptions. The score can change it. |
| **Crawford game** | The first game after a player reaches one point from winning a match. Neither side can double in that game. |
| **Jacoby rule** | In money play with this rule, gammons and backgammons count as single wins until the cube has been turned. |
| **Cubeful**, **cubeless** | Whether the calculation allows for future use of the cube. |

### Evaluations and study

| Term | What to do with it |
| --- | --- |
| **Candidate**, **Played**, **Best** | A candidate is a possible move. Compare the recorded play with the engine’s first choice. |
| **Equity** | Expected value for the indicated player. In money play at cube 1, `+0.200` means an average gain of 0.2 points under the model. Read the unit before comparing numbers. |
| **Equity loss**, **EMG**, **mEq** | The gap from the best choice. EMG expresses a match result on a money-like scale. 20 mEq equals 0.020 equity. Use [error grades](settings-and-extras.md#error-grades) to find costly choices. |
| **MWC** | Chance of winning the whole match. A game win may still leave both players short of the target. |
| **PR** | Performance rating. Multiply the average normalized loss per rated decision by 500. A loss of 0.010 per decision gives PR 5. Lower is better. Compare ratings from the same method. |
| **Ply** | Search depth. In NeonDojo, 1-ply is a direct evaluation. More plies look further ahead. Native GNUbg calls the first level 0-ply. |
| **Rollout** | A comparison using many simulated continuations. Look at uncertainty alongside the result. |
| **Displayed analysis** | The saved result currently used for the match, its colors, statistics and new cards. |
| **Position ID**, **Match ID** | The first identifies the checker layout. The second supplies context such as score, cube and dice. Keep both and the game and turn to find a particular decision. |
| **Game plan** | A description of the structure, such as a race or an attack. Use it to find positions with similar problems. |
| **FSRS** | Free Spaced Repetition Scheduler. It uses your review history and ratings to decide when to show a card again. |

[← Extras, Profiles & Settings](settings-and-extras.md) · [Next → Reading Numbers and Reports](reading-results.md) · [Back to the practice game](README.md#your-first-decision) · [Feature reference](../index.md#feature-reference)
