# 2. Analysis

**Analysis** is the main workspace for reviewing imported and played matches move by move, comparing engines, running position rollouts, inspecting cube decisions, taking notes, and turning mistakes into flashcards.

[← Playing](playing.md) · [Next: Study & Flashcards →](study.md) · [Full Analysis reference](../reference/analysis.md)

---

## Opening a match

When no match is open, Analysis shows its welcome panel.

![The native Analysis welcome panel with a drop area for match files and folders](images/analysis-welcome.webp)

Drop one or more match files or a folder onto the panel, press **⌘O** to pick files, or open any match from the [Match database](library.md#match-database). See [Importing](library.md#importing) for supported formats.

---

## Screen layout

![The Analysis workspace with numbered areas](images/analysis-checker.webp)

| # | Area | Purpose |
| --- | --- | --- |
| 1 | **Match header** | Players, match ID, length, result, date, event (plus round and venue when present), PR per player when a complete native GNUbg analysis exists, and **Import notes** count if the import recorded irregularities. |
| 2 | **Displayed analysis** | Selects which saved analysis drives Checker, Cube, Statistics, move colors, and new flashcards. The trash icon deletes the selected analysis after confirmation. |
| 3 | **Game selector** | Jump to any game or step with the arrows (including cube-only games). Shows starting score, move count, and Crawford status. |
| 4 | **Analysis tabs** | **Checker**, **Cube**, **Statistics**, **Notes**, and **Study cards**. |
| 5 | **Analyze / Analysis options** | Run a new calculation for a game or the entire match; running progress and remaining time appear in the header. |
| 6 | **Move history** | Every checker move with notation, player marker, dice, and equity loss. Recorded doubles, takes, and passes appear between checker moves. |
| 7 | **Board views** | **Initial**, **Arrows**, and **Final** show the position before, during, and after the selected move. |
| 8 | **Save position / Search this position** | Bookmark the decision to [Positions](library.md#saved-positions) or search the library for the exact board. |
| 9 | **Evaluation pane** | **Candidate moves**, **Compare moves**, **Dice equity**, and **Game rolls** / **Match rolls**. |
| 10 | **Position ID** | GNUbg's 14-character code for the checker arrangement. |

### Navigating and resizing

- **Stepping through moves and errors:** Use the arrows above the board, or press **←** / **→** unconditionally (even while previewing a candidate) to step to the previous or next position. Press **E** / **Shift+E** to jump to the next or previous error across the match in **Checker** (`Match error i of N`) or across matching decisions in **Cube**.
- **Board & workspace shortcuts:** Press **V** or **Space** to cycle **Initial**, **Arrows**, and **Final** views (**[** and **]** jump directly to **Initial** and **Final**), **1**–**5** to switch between **Checker**, **Cube**, **Statistics**, **Notes**, and **Study cards**, **B** to toggle **Save position**, and **⌘S** to save a note draft.
- **Move history filters:** Combine severity filters (**All moves**, **All errors**, or a single severity grade) with the **All | White | Black** player filter without losing your board selection. A zero loss displays as `0.000`; a dash (`—`) means no evaluation is available. Hover any row for player name, grade, engine, and depth.
- **Context & game plan:** The strip above the board shows match score, away scores, Crawford status, and score situation without shifting the board layout; **Game plan** below the board classifies each side's structure (*Opening*, *Pure race*, *Racing (contact)*, *Attacking / blitz*, *Priming*, or *Anchoring*).
- **Resizing the board:** Drag the vertical divider beside the board (or focus it and use **Left**/**Right**, with **Shift** for larger steps, or **Home**/**End** for limits). Double-click the divider, press **Enter** on it, or choose **View → Reset Pane Widths** to restore the default width. Each Analysis tab remembers its own width.

Details: [Analysis workspace](../reference/analysis.md#analysis-workspace)

---

## Reviewing a match

Turn on **Loss timeline** and choose **Both**, **White**, or **Black**.
Changing players here leaves the board selection, move history and
**Mixed errors** navigation unchanged.

Each row shows the game and decision number, player, roll or cube action, played and
best decisions, grade and equity loss in EMG. Click anywhere on a row to see
the position on the board.

To work through both kinds of errors, choose **Mixed errors**. Filter
by player and severity in move history, then use **E** and **Shift+E** to
move between errors. **Test yourself** hides the answer until you choose a
play or select **Reveal**. Mark a decision reviewed, skip it or open **Study
cards** to save it. Your answers here leave the review schedule unchanged.

For more room, use **Compact history** or hide history with **Focus**.

## Checker

The **Checker** tab places move history on the left, the board in the center, and four evaluation sub-tabs on the right.

### Candidate moves

![Candidate moves table with equity, loss and win, gammon and backgammon chances](images/analysis-candidates.webp)

- The single-row action bar above the table shows the **engine**, **search depth** (for example *3-ply cubeful*), **equity unit**, and **player perspective**, alongside **EMG** / **MWC** unit switching in match play, **Hover preview**, **Rollout (N)** (when saved rollouts exist) / **Roll out selected moves**, quick flashcard save, and **Recalculate position**.
- Switch between **Played** and **Best** with **⌥B**. Read the changes from left to right. A higher win rate can still cost equity if the play loses more gammons. **Lose G+** includes backgammons.
- Scroll the five-row list or use **Expand**. Option-Up and Option-Down follow the selected sort order. **Probabilities** shows the detailed columns.
- **Equity** shows the value of each move. **Loss** shows the signed difference from the best move, with a badge for severity. In match play, hover over either unit for a reminder.
    - **EMG** (Equivalent Money Game) uses the current cube value as a unit. A single win is worth +1 and a single loss is worth −1. Higher equity is better.
    - **MWC** (Match Winning Chance) shows the probability of winning the whole match. If the best move gives 60% and another gives 58%, the second move shows a loss of −2 percentage points (pp).
- **Wins** and **Losses** show an inline win/loss proportion bar alongside total, gammon, and backgammon probabilities (total includes gammons and backgammons; gammon excludes backgammons).
- Click a candidate row, enable **Hover preview**, or press **Alt+↑** / **Alt+↓** to preview plays on the board. Press **V** / **Space** to cycle **Initial**, **Arrows**, and **Final** (**[** / **]** jump to **Initial** / **Final**); **Reset preview** returns to the recorded move.
- **What the plays do differently** tags the error with inline **Theme** and **Coach's note** badges and compares the best play and chosen play by counted board facts (hits, opponent shots and their pip cost, points held, primes, buried checkers, stacks, blots, and gammon `(G+BG)` chances). **Terms** explains equity, equity loss, PR, and ply.
- **Add to “[deck]”** saves the current checker decision as a flashcard while you keep inspecting alternatives.

> **Novice:** You don't need to read every column at first. Compare your move's **Loss** against the grade colors, switch to **Arrows**, and read **What the plays do differently**.

Details: [Candidate comparison and decision review](../reference/analysis.md#candidate-comparison-and-decision-review)

### Opening book

Expand **Opening book** inside **Candidate moves** to inspect an optional **BackgammonDB** or **XG Opening Book 3.70** reference alongside the engine evaluation. Book results never change match PR.

| Status | Meaning |
| --- | --- |
| **Available** | A configured book has an entry for this exact board and match context. |
| **No book entry** | The configured books have no matching entry for this position (for example, late-game or bear-off positions). |
| **Off** | Opening books are disabled in **Settings → Analysis → Manage opening books**. |
| **Book unavailable** | NeonDojo could not read an applicable configured book file. Click **Manage opening books** directly on the panel to fix the path. |

Details: [Imported analysis and opening books](../reference/analysis.md#imported-analysis-and-opening-books)

### Compare moves

![Compare moves aligns eXtreme Gammon, GNU Backgammon and NeonGammon candidates by their resulting position](images/analysis-compare.webp)

**Compare moves** aligns saved evaluations from **eXtreme Gammon**, **GNU Backgammon**, **NeonGammon**, **TachiAI**, and **PureTD** on the same position. Plays that reach the same resulting board share one row.

- Each engine column shows rank, equity (default **3 dec** with full 6-decimal tooltip; switch **3 dec** / **6 dec** in the toolbar), and actual search depth; a dash means that analysis omitted the move.
- Use a column header menu to pick a different saved analysis for that engine.
- Select a **Reference** engine. Use **Rank changes** to find shared moves ranked differently. **|Δ|** sorts by absolute equity difference from your reference. Arrows mark higher and lower ranks.
- Click any engine cell to preview that engine's move route on the board.

> **Pro:** Compare moves opens with the deepest saved analysis per engine. Equity differences to the reference are shown only when both analyses share a known, compatible unit.

### Trying two lines

Select **Played** in **Arrows** view and click **Pin A**. Select **Best** and
click **Pin B**. Open **Explore** and choose **All 21 rolls** on each board
to compare the opponent's replies. Choose the same dice on both boards to
play out a continuation. Try the score presets and **Evaluate roll** to
compare how the score changes the engine's choice. [Exploration details](../reference/analysis.md#exploring-alternatives)
cover the score and cube rules.

### Position rollouts

When two checker plays or a cube decision are close, run a local rollout or inspect an imported XG rollout:

- **Imported XG rollouts:** Click **Rollout details** beside a checker move or on a cube decision to inspect XG's saved trials, 95% uncertainty, probabilities, settings, and first-roll statistics directly from the stored file.
- **Checker rollouts:** In **Candidate moves** or **Compare moves**, click **Roll out selected moves**, pick two legal plays (even one omitted by the original analysis), choose **NeonGammon**, **TachiAI**, or **PureTD**, and click **Start rollout**.
  - Defaults: 1,296 full games per play at 2-ply (up to 20,736 trials; or disable **Full game** to truncate at 1–24 half-moves).
  - **Too close to call** means the approximate 95% interval for the difference includes zero.
- **Cube rollouts:** Select a decision in **Cube** and click **Roll out cube decision** (disabled when doubling is illegal, such as with a dead cube). Defaults: 360 trials, 5-ply truncation, 1-ply play (up to 1,296 trials).
- **Engine notes:**
  - **NeonGammon:** Runs cubeful rollouts using the bundled bearoff database.
  - **TachiAI:** Matches BGBlitz bit for bit (cubeless with variance reduction by default; enable **Cubeful trials** for cubeful play without VR). Requires a local BGBlitz install.
  - **PureTD:** Runs 36 × 36 stratified, variance-reduced cubeful and cubeless rollouts across all physical CPU cores.
- Close the inspector while a rollout runs and reopen **Saved rollouts** at the same decision to view progress, cancel, or compare previous runs.

Details: [Position rollouts](../reference/analysis.md#position-rollouts)

### Dice equity

Choose **Δ from mean** to see how far each roll lies above or below average.
**Percentile** gives the percentage of rolls with equal or lower equity. Use
**Win** or **Lose G+** when probability data is available.

![Dice equity grid with 36 cells, color-coded by the expected equity of each roll](images/analysis-dice.webp)

**Dice equity** evaluates the best play for every possible roll in the current position across a 6 × 6 grid (21 unordered pairs: doubles count 1/36, non-doubles count 2/36).

- **Ø** is the weighted mean equity across all 36 rolls; **σ** is the weighted standard deviation (position volatility).
- Cells are color-coded symmetrically around **Ø** (green above average, warm amber-red below average). Click **Worst** or **Best** chips to jump straight to the extreme rolls, or click any cell to preview its best play on the board.
- Opening **Dice equity** automatically uses a saved calculation from your active analysis engine or starts a new one at your profile depth. Use **Recalculate dice equity** to run at another depth or engine, or **Delete dice equity** beside **Ø** to remove a saved result.

> **Advanced:** Use Dice equity to see which rolls help or hurt you — especially when deciding between a safe play and a volatile attacking play.

### Game rolls

Choose **Game rolls** to inspect the actual observed dice frequencies in the current game, or **Match rolls** for totals across the match. Both views split White and Black roll counts per roll alongside an expected-frequency tick, a **Doubles** summary (`exp 16.7%`), and **Avg pips** (`exp 8.17`). These are recorded roll counts, not equity evaluations.

![Game rolls shows the distribution of rolls in the selected game](images/analysis-rolls.webp)

---

## Starting new analyses

![Analysis options with engine, depth, game or match scope, and Start](images/analysis-options.webp)

- **Game or match:** Open **Analysis options** (the gear beside **Analyze**), choose the engine (**NeonGammon** 1–4 ply, **GNUbg** 1–5 ply, **PureTD** 1–4 ply with 4-ply cube / 3-ply checker, or **TachiAI** 1–4 ply), set **Analysis scope** (current game or **Entire match**), and click **Start**.
- **Single position:** Open **Checker → Candidate moves → Recalculate position** (or **Recalculate dice equity** in **Dice equity**).
- **Multiple matches:** Select matches in the [Match database](library.md#bulk-actions) and use **Analyze selected matches …**.
- **Background jobs:** Jobs continue while you switch tabs or work elsewhere; progress and remaining-time estimates appear in the header, and **Cancel analysis** stops a queued or running job immediately while keeping already-completed games.

NeonDojo uses XG ply numbering for every engine: **1-ply** is the raw neural-network evaluation (what GNUbg calls `0-ply`), so NeonDojo's **3-ply** equals GNUbg's native `2-ply`.

> **Pro:** Every job snapshots its engine version, depth, thread count, and move filter when submitted, so changing Settings mid-run never contaminates an active job.

Details: [Analysis time estimates](../reference/analysis.md#analysis-time-estimates) · [Analysis jobs](../reference/analysis.md#analysis-jobs) · [Ply convention](../reference/settings.md#ply-convention)

---

## Displayed analysis and new calculations

A match can hold multiple saved analyses: imported XG, GNUbg SGF, BGBlitz, or HedgeHog evaluations alongside local NeonGammon, GNUbg, PureTD, or TachiAI runs at different depths. **Displayed analysis** chooses **one** of them for Checker, Cube, Statistics, move colors, and new flashcards.

```mermaid
flowchart TD
  C["Saved analyses of this match<br/>(imported XG / SGF / BGF / OGXM,<br/>local NeonGammon / GNUbg / PureTD / TachiAI)"] --> SEL{"Displayed analysis"}
  SEL -- "Automatic" --> AUTO["1. complete current whole-match analysis<br/>2. meaningful imported results<br/>3. completed partial analysis"]
  SEL -- "Explicit choice" --> EXP["that exact saved analysis,<br/>kept across reloads"]
  AUTO --> USE["Checker & Cube review, move colors,<br/>Statistics, new flashcards"]
  EXP --> USE
  NEW["Start a new calculation"] -. "stores result with its<br/>engine, depth and scope" .-> C
```

- Decisions missing from the chosen analysis stay **unavailable** (`—` / **Not evaluated**); NeonDojo never silently mixes results from another engine or analysis.
- **Load more analyses** reveals older saved results; **Delete analysis** permanently deletes a saved result (deleting imported analysis never touches the stored original match file).

Details: [Imported analysis and opening books](../reference/analysis.md#imported-analysis-and-opening-books)

---

## Statistics

![Statistics tab with decisions, normalized equity loss, native PR and an error breakdown per player](images/analysis-statistics.webp)

The **Statistics** tab summarizes the displayed analysis for each player:

- Rated **decisions** (split into checker and cube)
- **Normalized equity loss**
- **Native PR** (requires a complete native GNUbg analysis; partial analyses, such as a TachiAI or PureTD run that leaves a dead-cube double unevaluated, show **Partial coverage** with no PR)
- **Match luck** KPIs per player (click **Calculate luck** if luck has not been calculated for the match yet)
- **Error breakdown** by grade (**Total / Checker / Cube**) and a per-game breakdown with **Result**, **Moves**, **Luck W**, **Luck B**, and color-coded **PR**

Click any error count to jump straight to those decisions in **Checker** (jumping to the first matching game) or **Cube** (clicking inside a game row scopes to that game). Use **Compare saved analyses** to place any two saved analyses side by side without changing **Displayed analysis**.

> **Pro:** GNUbg counts decisions differently from XG, so compare PR values only within the same source.

Details: [Checker and cube error statistics](../reference/analysis.md#checker-and-cube-error-statistics)

---

## Cube

![Cube tab reviewing a doubling decision with the cube evaluation on the right](images/analysis-cube.webp)

The **Cube** tab focuses exclusively on doubling decisions (missed doubles, doubles, takes, and passes). Step through matching decisions with **Next error** (**E**) and **Previous error** (**Shift+E**). Filter by player, severity, game (or **All games in this analysis**), and **Inaccuracies only** in the compact two-row filter bar; click **Reset filters** to restore defaults. Long lists paginate with `Showing X of Y` and **Load more**.

Each decision displays:

- **Played** and **Best** actions, equity loss (`Loss (Δ)`), and analysis source (or **Not evaluated** if the engine left a dead-cube double unevaluated)
- **Cube context** in plain language: match length or money rules, away scores, Crawford status, match **score situation** (*Money game*, *DMP*, *Gammon-Go*, *Gammon-Save*, *Trailing*, *Even*, or *Leading*), cube value, and owner or pending offer
- **Cube outcomes** (*No double*, *Double / take*, *Double / pass*, or *Take* / *Pass*) with **Played** badges, an **EMG** / **MWC** unit toggle in match play, perspective, and labels such as *Too good to double*
- **Take point & gammon values**: 25% take point in money play, or Kazaross-XG2 take point plus **Doubler** and **Taker gammon values** in match play (up to 25-away)
- **Cubeless winning chances** (or **Calculate winning chances** for older analyses that didn't store them)
- **Cube details** for imported decisions, and **Back to the checker move** to return to the related checker play

> **Advanced:** Compare the taker's game winning chance against the take point as a starting benchmark, then check the engine equities to account for gammons and cube recube value.

Details: [Cube context, take point and move explanations](../reference/analysis.md#cube-context-take-point-and-move-explanations)

---

## Notes

![Notes tab with Match, Game and Position scopes, tags and a comment field](images/analysis-notes.webp)

Select **Match**, **Game**, or **Position** to attach tags (up to 30 per note, 64 characters each, using the unified tag input and filter cloud) and comments (up to 20,000 characters). Press **Enter** or **Add tag** after each tag, and click **Save notes** or press **⌘S** to commit.

- Drafts survive tab switches; quitting, closing the window, switching libraries, or restoring a backup with unsaved notes prompts to **Save**, **Don't Save**, or **Cancel**.
- **Cube and move notes** opens game notes and recorded actions (doubles, takes, passes, accepted resignations) with the board immediately before each action.
- **Import notes** appear read-only above match or game comments when an import recorded irregularities.
- Search all annotations from [Match database → Notes](library.md#search-and-filters).

Details: [Tags and comments](../reference/analysis.md#tags-and-comments)

---

## Study cards

![Study cards tab with deck controls, Add current position, Add match errors, and suggested positions](images/analysis-study-cards.webp)

Turn analyzed positions directly into spaced-repetition flashcards:

1. Select an existing deck or click **Create deck**.
2. Click **Add current position** to save the selected decision, or **Add match errors** to collect errors across the game/match.
3. Click **Suggest positions** to preview up to 10 decisions from the match — up to 3 from mistake groups that recur for that player in other matches, plus the largest losses — toggle **Hide already in deck** to skip duplicates, click **Open on board** to inspect any suggestion in context, and pick which ones to add.
4. Optionally add hierarchical **Topic tags** using `::` (for example `cube::take-point`).

A card is identified by its board, full match context, and question type. Adding the same decision to another deck reuses the card and preserves its FSRS review history.

Details: [Create and manage decks](../reference/study.md#create-and-manage-decks)

---

[← Playing](playing.md) · [Next: Study & Flashcards →](study.md)
