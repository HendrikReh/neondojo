# Analysis

To answer “Why was this move worse?”, start with the [illustrated 3–1 lesson](../user-guide/README.md#your-first-decision).
For help interpreting values, [work through two rows with real numbers](../user-guide/reading-results.md#one-move).
Then choose the kind of comparison you need.

| Question | Open |
| --- | --- |
| Which move was better with those dice? | [Candidate moves](#candidate-comparison-and-decision-review) |
| Could the opponent have hit me? | [Pin A, Pin B and Explore](#exploring-alternatives) |
| How good was my own roll? | [Dice equity](#dice-equity) |
| How much does a close decision depend on the calculation? | [Position rollouts](#position-rollouts) |
| Should I double, take or pass? | [Cube review](#cube-context-take-point-and-move-explanations) |
| Where did this evaluation come from? | [Displayed analysis](#displayed-analysis) |

---

## Analysis workspace

The macOS app opens on **Home** (click the NeonDojo logo or press **⌘0** to return there; **Quick start** resumes your last match, game, and move). The workspace header lists **Playing**, **Analysis**, **Study**, **Positions**, **Match database**, **Player database**, and **Extras**, followed by **Help** and **Settings**. Arrow keys and **Home**/**End** navigate both header tabs and Analysis detail tabs (**Checker**, **Cube**, **Statistics**, **Notes**, **Study cards**); inside Analysis outside text inputs and modals, **1**–**5** jump directly to those five tabs.

- **Match restoration & error recovery:** NeonDojo remembers the last match, game, and move locally. If a match was deleted, Analysis forgets it and returns to the welcome screen with a notice. If a match fails to load temporarily, Analysis keeps it selected and offers **Try again** and a close button. Switching tabs preserves filters, note drafts, and pending job tracking.
- **Match header & game picker:** Displays clickable player links (opening **Player database**), match ID, length, result, date, event (plus round, location, and **Import notes** count when present), and PR per player (one decimal, shown when **Displayed analysis** is a complete whole-match analysis of an eligible match). The game picker searches by game number, score, or Crawford status, and its arrows step through all games including cube-only games.
- **Checker layout & sub-tabs:** Places move history on the left, the board (with a score/away/Crawford/score-situation context strip and inline cube-action banner) in the center, and **Candidate moves**, **Compare moves**, **Dice equity**, and **Game rolls** / **Match rolls** on the right. For a bookmarked position whose source match was deleted, **Statistics** and **Cube** are hidden. The board and move history become interactive immediately while assessments load. **Game rolls** / **Match rolls** counts observed recorded rolls on demand (not equity evaluations), showing per-player White/Black roll splits, an expected-frequency tick, a **Doubles** summary (`exp 16.7%`), and **Avg pips** (`exp 8.17`).
- **Starting analyses:**
  - **Single position:** Open **Checker → Candidate moves → Recalculate position** (or **Recalculate dice equity** in **Dice equity**).
  - **Game or match:** Open **Analysis options** (gear beside **Analyze**), pick engine, depth, and scope (numbered game or **Entire match**), and click **Start** (or click **Analyze** to run the saved scope directly; when the current match is already completely analyzed, **Analyze** renders as a secondary action).
  - **Displayed analysis:** Choose a completed run in the header selector to switch Checker, Cube, Statistics, move colors, and new flashcards to that saved result. Engine labels omit internal build/SHA-256 fingerprints while keeping the full raw string in tooltips.
- **Keyboard shortcuts:** Outside text inputs and modals, **←** / **→** always step to the previous or next position, **E** / **Shift+E** step to the next or previous error (or decision in **Cube**), **V** or **Space** cycles board views (**Initial** / **Arrows** / **Final**), **[** and **]** jump directly to **Initial** and **Final**, **1**–**5** switch Analysis tabs, **B** toggles the **Save position** bookmark, and **⌘S** saves the active note draft (including while typing in **Notes**).

### Reviewing errors and testing yourself

**Review errors** combines checker and cube errors in match order. Set the player
and grade in move history. **E** and **Shift+E** cycle through those matching
decisions across games. A missed double and the subsequent checker play remain
separate. The move list scrolls to each decision. A missed double has no row of
its own, so the list shows the play it belongs to.

Opening a cube decision this way limits the list on the **Cube** tab to its game.
A list limited to one game follows when you open another game. **All games in
this analysis** stays selected.

Switching from **Cube** to **Checker** returns the board to the checker play the
cube decision belongs to. Switching back opens the same cube decision as long as
that play is still selected. **Statistics**, **Notes** and **Study cards** keep the
selected decision.

A zero means that the evaluated decisions contain no matching error. When the
number is unknown, **Review errors** shows **–** and cannot be selected. The counter
above the board and **Loss timeline** give the reason:

| Shown | Meaning |
| --- | --- |
| **Loading …** | The errors are still being read. |
| **Errors not loaded** | Reading them failed. Choose **Retry** below the toolbar. |
| **Not analyzed** | The match has no analysis yet. |
| **Partial** after the number | Some games or decisions have no evaluation, so there can be more errors. |

**Loss timeline** lists errors in match order. Choose **Both** (the default),
**White**, or **Black** above the list. The timeline shares the
severity filter with move history and has its own player filter.

Each row identifies the game, decision number and player. **C** marks the
Crawford game. A circle marks a checker play with its roll when available.
A diamond marks a cube decision. Compare the recorded play with the best play
and check the grade and equity loss. The bars stop at 0.200 EMG.
The number beside each bar shows
the full loss to three to six decimal places, including larger losses.
Scroll through the list or click a row to open the decision on the board.

**Test yourself** hides the recorded answer, candidate ranks and history. Choose
a legal checker play or a cube action to return to the analysis with your
answer. Different legal routes to the same board share an evaluation. A legal
choice outside the saved list has no saved grade. **Reveal** shows the recording
without an attempt. **Mark reviewed** and **Skip** update temporary progress.
The saved count tracks errors added to a deck in this session. Testing a
decision never submits a study rating.

The review tools sit beside the game selector, after the Analysis tabs. In a narrow
window both move to a row below the tabs. An open timeline, error queue or test appears in its own row below. Tools that are
switched on are highlighted; click one again to switch it off.

**Focus** hides history. **Compact history** shows a narrower list with indicators for notes, bookmarks,
checker cards in a deck and completed rollouts. Switch
back to the full history to change the player or grade filter. The board keeps
the last manually selected preview mode when stepping between checker decisions.

### Exploring alternatives

[Try the opening 3–1 example](../user-guide/analysis.md#trying-two-lines).
In **Analysis → Checker**, **Pin A** and **Pin B** each store one temporary
line from the selected decision. Choose a recorded checker turn and leave
any dice preview first. One pin makes **Explore** available. Clicking a pin
again replaces its contents with the current selection.

| View when pinning | Starting point in Explore | Useful for |
| --- | --- | --- |
| **Initial** | The recorded board and dice before the move | Test the same decision at different scores. |
| **Arrows** or **Final** | The board after the selected play, with the opponent on roll | Give the opponent the same roll after **Played** on A and **Best** on B. |

**Evaluate roll** evaluates the chosen dice. **All 21 rolls** evaluates
the full distribution on that board. Request each calculation separately
on each side. The selected engine and depth are shown with the result.
Check that the player on roll, dice, score, cube and analysis settings agree
before comparing two plays. Higher opponent equity favors the opponent.
Each grid centers its colors on its own weighted mean, so compare numbers
for the same roll. Click a cell to choose its dice.

**Away W/B** uses points remaining for White and Black. Presets of 2–4,
3–3 and 4–2 use non-Crawford rules and a match long enough for both scores.
They retain the cube value and owner. **Original score** restores the
recorded rules and score. Changing a line clears its result.

- Choose a legal continuation to advance one turn. **Undo** backs up one
  turn, including the move used to pin a resulting board.
- **Reset line** returns that board to the recorded decision before the move.
- **Back to analysis** closes the comparison. **Clear pins** discards both
  lines. Use [Notes](#tags-and-comments) to keep an observation.

These experiments leave the match, its PR, saved analyses and cards unchanged.
[Playing → Explore](playing.md#layout-and-practice-controls) has a different
purpose. It lets you try the current roll again before confirming a live turn.

### Dice equity

Opening **Checker → Dice equity** checks the selected position for a saved result or active job from the configured analysis engine (results from other engines are never substituted) and starts one at the active profile's depth if none exists.

- Switch the grid between equity, **Δ from mean**, and **Percentile**. The percentile counts ordered rolls at or below that equity, including ties. It requires all 21 distinct pairs. **Win** and **Lose G+** are available when the engine supplies probabilities. G+ includes backgammons. Missing values use a dash. The summary and extremes always refer to equity.
- Evaluates all 21 distinct rolls (6 doubles weighted `1/36`, 15 non-doubles weighted `2/36`) into a 6 × 6 diverging heatmap centered on the weighted mean **Ø** (emerald above **Ø**, warm amber-red below **Ø**, scaled symmetrically to the largest deviation). **σ** reports weighted volatility across all 36 ordered rolls. Blocked rolls evaluate as forced passes.
- GNUbg evaluates all 21 rolls in one validated batch. NeonGammon and PureTD evaluate rolls through their in-process engines. PureTD displays the checker depth actually used.
- Selecting any cell previews its best play on the board (**Reset preview** returns to the recorded move). Clickable **Worst** and **Best** chips jump to the extreme rolls.
- **Delete dice equity** beside **Ø** permanently deletes the displayed calculation after confirmation (disabled while queued or running). Deleting leaves the tab empty rather than auto-recalculating until you switch back or run **Recalculate dice equity**.

### Moves, errors, and statistics

- **Move history:** Shows all checker moves in the selected game by default with uniform row height and signed equity loss (`0.000` for zero loss, `—` when unevaluated). Combine severity filters (**All moves**, **All errors**, or a single grade) with the **All | White | Black** player filter without changing the board selection. Under **All moves**, recorded doubles, takes, and passes appear inline between checker moves (showing **Not evaluated** when unevaluated); clicking one opens its review in **Cube**.
- **Checker & Cube error stepping:** When the displayed analysis has matching errors, **Previous error** / **Next error** (**Shift+E** / **E**) step across the entire match (`Match error i of N`, jumping across games when needed) in **Checker** and across matching decisions (`Decision i of N`) in **Cube**.
- **Cube review filters & pagination:** A compact two-row filter bar provides **Inaccuracies** (starting at **Questionable**; toggle off for all cube decisions), player, severity, game (or **All games in this analysis**), and **Reset filters**. Long cube lists paginate with `Showing X of Y` and a **Load more** button. Opening **Cube** with no cube decision selected jumps to the next matching decision from the current board; **Back to the checker move** or the **Checker** tab returns to the checker position.
- **PR calculation** in [Settings → Analysis](settings.md#pr-calculation) switches between Classic and XG-style ratings for complete local analyses. The setting applies to both sides of a comparison.
- **Statistics drill-down, luck & comparison:** Clicking any count in **Statistics** opens **Checker** (jumping straight to the first matching game) or **Cube** filtered to that player, severity, and game scope. Statistics also displays match **Luck** KPIs per player (with on-demand **Calculate luck** when not yet computed) and per-game **Result**, **Moves**, **Luck W**, **Luck B**, and color-coded **PR** columns. **Compare saved analyses** places any two catalog entries side by side without altering **Displayed analysis**.
- **Engine rules & coverage edge cases:**
  - **Cube-disabled games (`RU[NoCube]`):** Evaluated cubelessly with zero cube decisions. GNUbg and PureTD support cubeless evaluation across match/money games; NeonGammon supports cubeless checker evaluation in money games without Jacoby and rejects other cube-disabled configurations. Cube-disabled checker flashcards keep their own identity and FSRS schedule separate from cube-enabled games.
  - **Away-score limits:** NeonGammon 6.0.0 (Stage 13) and GNUbg evaluate matches of any length (NeonGammon uses its analytic match equity table beyond 25-away). PureTD evaluates match play up to 25-away; you can still import longer matches and analyze supported games individually.
  - **Dead-cube doubles (PureTD).** If the doubler’s score plus the cube value already reaches the match length, PureTD leaves the recorded double and its take or drop **Not evaluated**. It still analyzes the rest of the game. Statistics shows **Partial coverage** and the Match database shows **Partial** with no PR.
  - **Graceful quit:** After confirming ⌘Q, **Quit NeonDojo**, Dock quit, or macOS logout/restart, the app hides immediately and waits up to 5 seconds for running analyses to return cleanly to the queue (preserving completed games without consuming retry attempts). Force-quits recover automatically once the 2-minute worker lease expires.

### Candidate comparison and decision review

**Played** and **Best** remain above the scrolling list, even if the recorded
move is far down the ranking. **⌥B** switches between them. The summary shows
changes from Played to Best in percentage points. **Lose G+** includes
backgammon losses. The table shows up to five rows at a time by default.
**Expand** increases that to fourteen. **Probabilities** shows the detailed
outcomes. Option-Up and Option-Down follow the current sort order. Severity
colors follow the active profile in normalized equity. A failed read offers
**Retry**. This repeats the read without starting a new analysis.

For a double, **Played** uses the recorded reply when available. **Best reply**
uses the evaluation. The offer is priced against the opponent’s best response.
The other response has no offer loss. Select the responder's decision to
inspect their loss.

- **Compact candidate layout:** Local, imported, and opening-book tables place a single-row action bar above the grid (**EMG** / **MWC** unit choice in match play, **Rollout (N)** / **Roll out selected moves**, quick flashcard add, and **Recalculate position**). The row below switches between the played and best move and turns **Probabilities** and **Hover preview** on or off. Rows mark **Best** and **Played** separately from **Preview**, show signed loss with severity pills, render an inline win/loss proportion bar, and display **Wins** and **Losses** (total, gammon, backgammon; total includes gammons/backgammons, gammon excludes backgammons) at one decimal place. Missing or inconsistent values appear as dashes. Equity differences require the same known unit; MWC differences use percentage points, and converted match-play values are labeled **converted**.
  - Hover over **EMG** or **MWC** to see how to read the table. **EMG** (Equivalent Money Game) uses +1 for a single win and −1 for a single loss at the current cube value. **MWC** (Match Winning Chance) estimates the chance of winning the whole match after the move. If the best move gives 55% and another gives 54%, **Loss** for the second move is −1 percentage point.
- **Hover preview & rollout badges:** Enable **Hover preview** to display board arrows while hovering over candidate rows (or step with **Alt+↑** / **Alt+↓**). Whenever saved local or imported rollouts exist for the current position, a clickable **Rollout (N)** badge opens **Saved rollouts** directly.
- **Compare moves** aligns plays reaching the same end board across saved **eXtreme Gammon**, **GNU Backgammon**, **NeonGammon**, and **PureTD** analyses with dynamic engine columns. Each column starts on its latest, deepest saved analysis (switchable via column header menus, with searchable dropdowns when 5+ analyses exist).
  - When you return to **Analysis** after running another engine in **Match database** or **Player database**, the comparison includes the newly saved results for the current move. An explicit **Displayed analysis** choice stays selected.
  - Values default to compact **3 dec** precision; use the **3 dec** / **6 dec** toggle to switch to full 6-decimal precision (hovering a cell shows the 6-decimal value in a tooltip).
  - Choose a **Reference** engine. **|Δ|** sorts another column by absolute equity difference from that reference. Deltas require compatible known units. Rank arrows show higher or lower rankings. **Rank changes** keeps shared moves with differing ranks. Agreement on the best board requires comparable readings from at least two engines. A rollout suggestion never starts a calculation. The latest completed local checker rollout displays its own two play labels, engine, unit and gap. A 95% interval spanning zero is marked **Too close to call**. When no interval was recorded, uncertainty stays unavailable.
  - Clicking a cell (or pressing **Enter**/**Space**) previews that engine's route on the board with **Arrows**, labeling engine, rank, and route.
- **Quick flashcard save & Study cards tab:** **Add to “[deck]”** in **Candidate moves** saves the original checker decision (even while previewing an alternative) and preserves existing review history if already in the collection. In **Analysis → Study cards**, choose a deck and use **Add current position** to save a checker play or an evaluated cube decision. Suggestions refresh when you switch the displayed analysis. Suggested positions include **Open on board** to jump directly to the decision and a **Hide already in deck** toggle to filter out cards already in the chosen deck.

### Position rollouts

#### Inspecting saved XG rollouts

Click **Rollout details** beside an imported XG checker move or cube decision to read XG's rollout record directly from the stored original match file: completed trials per line, equity, 95% uncertainty, win/gammon/backgammon chances, search/truncation/stopping/seed/VR settings, and first-roll statistics (in XG's recorded perspective and units).

#### Running local rollouts

- **Checker comparisons:** Choose **Roll out selected moves** in **Candidate moves** or **Compare moves**, pick two distinct legal plays (searchable by notation; even plays omitted from the original analysis), choose **NeonGammon** or **PureTD**, and start. Defaults: **1,296** full games per play at **2-ply** (min 36, max 20,736; toggle **Full game** off for 1–24 half-move truncation; seed 1).
- **Cube rollouts:** Choose **Roll out cube decision** in **Cube** (disabled with an explanatory tooltip where doubling is illegal, such as a dead cube). Defaults: **360** trials, 5-half-move truncation, **1-ply** play (min 36, max 1,296; seed 1).
- **Results & saved runs:** Checker tables report the equity difference and approximate 95% interval (**Too close to call** when it spans zero). NeonGammon combines independent standard errors. PureTD uses paired trial-by-trial differences on identical dice. In eligible money games, NeonGammon can surface a profitable immediate redouble (beaver) line. Reopen **Saved rollouts** at the same decision to inspect history or cancel active runs (a completed NeonGammon first checker line stays saved if cancelled during the second).
- **Rule requirements:** Local rollouts require known cube rules (money MAT files with unspecified beaver rules are rejected; cube-disabled NeonGammon rollouts require money play with Jacoby off). Rollouts are stored as separate evidence and never alter match PR or study grading.

#### PureTD rollouts

[PureTD](settings.md#puretd) runs deterministic stratified variance-reduced rollouts across all physical CPU cores (reduced in ascending trial order so results are bit-identical across thread counts):

- **Dice:** Per-trial Xoshiro256** streams with 36 × 36 opening stratification (every 36 trials covers all 36 first rolls; every 1,296 covers all 1,296 two-roll pairs).
- **Variance reduction:** Applies exact 1-ply luck control-variate variance reduction to both cubeful and cubeless checker and cube rollouts (across the full truncated horizon up to 12 half-moves, or the first 6 half-moves of full-game rollouts).
- **Checker & cube plays:** Paired dice across lines; games with a cube roll out cubefully (`cubeful_money` in money play, `cubeless_prob5` + Kazaross-XG2 MET + Janowski in match play); cube-disabled money games without Jacoby roll out cubelessly. Double/pass uses its exact rule value (`+1.0` / `-1.0`).
- **Rules & saving:** Always uses `bg_bearoff_c.bin`, enforces no custom cube limit, and has no beaver support. **Simulation depth** 1-ply / 2-ply maps to PureTD 0-ply / 1-ply playouts. Saves lines together on completion and cancels within milliseconds.

#### Combined cube review

In **Cube**, **Previous error** / **Next error** works across both saved local game checkpoints and validated imported evaluations (GNUbg SGF checker evaluations are supported; SGF cube records without unambiguous units/perspective stay visible in source view only). Derived decision lists are paginated and rebuilt automatically when analyses or match sources change; backups omit them and restore clears them.

### Cube context, take point and move explanations

- **Plain-language cube context:** Cube review, cube practice, flashcards, and Playing feedback summarize match length or money rules, away scores (e.g. `Alice 7-away, Bob 6-away`), Crawford/post-Crawford status, match **score situation** (*Money game*, *DMP*, *Gammon-Go*, *Gammon-Save*, *Trailing*, *Even*, or *Leading*), cube value/owner (showing a pending offer only on take/drop responses, not pre-double decisions), and all outcomes (**No double**, **Double / take**, **Double / pass**, or **Take** / **Pass**) with a **Played** badge, `Loss (Δ)`, **EMG** / **MWC** unit toggle in match play, perspective, and **Too good to double** flags.
- **Cubeless winning chances:** New native analyses save cubeless win/gammon/backgammon chances for cube decisions. For older analyses, **Calculate winning chances** evaluates that single decision on demand with the active analysis engine (capped at 3-ply for GNUbg/PureTD and 2-ply for NeonGammon) without altering the stored analysis.
- **Take point & gammon values:** Take point is 25% in money play and derived in match play (up to 25-away, non-Crawford) from the Kazaross-XG2 match equity table ([`met_kazaross_xg2.json`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/met_kazaross_xg2.json)), alongside **Doubler** and **Taker gammon values** (`Gammon values · Doubler … · Taker …`).
- **What the plays do differently:** Whenever the played/chosen checker move differs from the best move, compares the two resulting boards with inline **Theme** and **Coach's note** badges plus up to 3 facts under **Speaks for the best play** and up to 2 under **Speaks for the chosen play** (in priority order: win chance, opponent checkers hit, opponent shots and average pip cost back to the bar, points held, longest prime, checkers buried on 1–3 points during contact, stacks beyond 3, blots when shots tie, and gammon `(G+BG)` chances). Appears in Analysis, Coach/Tutor details, and checker practice results alongside **Terms**.

### Preview a move

**Initial**, **Arrows**, and **Final** show starting board, step-by-step route, and resulting board. Select any candidate (imported, book, or local) with click, **Hover preview**, **Alt+↑** / **Alt+↓**, or **Up**/**Down** and **Enter**/**Space**; **V** or **Space** cycles board views, **[** / **]** jump directly to **Initial** and **Final**, and **←** / **→** always step to the previous or next position in the game. **Reset preview** restores the played move. **Final** outlines destination checkers and shows changed points, pip changes and game plans for the resulting board. **Arrows** displays each die step explicitly (reconstructing a legal route if a source stores only endpoints). Analysis, notes, Position IDs, and study cards always refer to the pre-move decision.

### Search from the analysis board

The toolbar above the board pairs **Save position** with **Search this position** (magnifying glass). Selecting **Search this position** switches to **Match database**, selects **All databases**, clears other filters, and runs an exact GNUbg Position ID search for the current board.

### Desktop layout

- Drag the divider beside the board with the left mouse button. Release to keep the width or press **Escape** during the drag to restore the previous width. With the divider focused, use **Left**/**Right** to resize, **Shift** for larger steps and **Home**/**End** for limits. Press **Enter**, double-click or choose **View → Reset Pane Widths** to reset. Each Analysis tab (**Checker**, **Cube**, **Statistics**, **Notes**, **Study cards**) stores its own width locally up to 1,680 logical pixels wide.
- Designed for mouse and keyboard use across all [supported desktop resolutions](https://github.com/HendrikReh/neondojo/blob/main/README.md#supported-desktop-resolutions). Typography follows the shared native scale (`NeonTypographyExt`, [Typography](../typography.md)) and underlined text navigation ([UI navigation](../ui-navigation.md)).

---

## Imported analysis and opening books

### Displayed analysis

**Displayed analysis** is one persistent selection per match governing Checker, Cube, Statistics, move colors, and new flashcards.

- **Automatic** picks in priority order: (1) a complete current whole-match analysis, (2) meaningful imported analysis, (3) a completed scoped/partial analysis — breaking ties by time and identity, never cross-engine ply counts.
- Explicit choices survive reloads and profile switches. Gaps stay unavailable; other analyses never fill in missing positions.
- **Original source preservation:** Imported XG, GNUbg SGF, BGF, and OGXM analyses stay intact with original labels, units, and provenance (and survive match copies and original-file export).

### Opening books

Configure opening books under **Settings → Analysis → Manage opening books** (**Automatic**, a specific book, or **Off**). Book results remain optional references alongside engine analysis and never affect PR. The inspector displays **Available**, **No book entry**, **Off**, or **Book unavailable** (with a direct **Manage opening books** button).

| Book | Coverage & details | Source |
| --- | --- | --- |
| **BackgammonDB** | Local SQLite book: 4,230,443 decisions across 351 contexts (up to 8 ranked moves + pre-roll cube lookup; GNUbg 1.08.003 at NeonDojo 4-ply / GNUbg 3-ply; CC BY 4.0; no beaver contexts). | [Data & format](https://github.com/chalkstreamdev/bgdb-opening-book) · [Description](https://backgammondb.com/opening-book) |
| **XG Opening Book 3.70** | Official `OpeningbookV2.ob`: 53,210 pre-roll position evaluations with original engine/rollout provenance (free use with rollout-author attribution). | [Official download & terms](https://www.extremegammon.com/GetOb.aspx) |

Store downloaded book files outside Git (for example in `~/Library/Application Support/NeonDojo/`) and enter their paths in the opening-book dialog, which validates formats directly.

---

## Game plan

**Game plan** classifies White and Black independently from the board alone (no engine required) into **Opening** (both sides have ≤ 4 checkers off starting points, NeonDojo's addition), **Pure race**, **Racing (contact)**, **Attacking / blitz**, **Priming**, or **Anchoring**. **Initial** and **Arrows** classify the starting board; **Final** classifies the resulting board. Available even for bookmarked positions whose source match was deleted. Source and license attribution: [`game_plan_source.txt`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/game_plan_source.txt) and [`backend/licenses/`](https://github.com/HendrikReh/neondojo/tree/main/backend/licenses).

---

## Checker and cube error statistics

**Statistics** reports **Total / Checker / Cube** counts per player for **Inaccuracies** (all four grades combined), **Questionable**, **Error**, **Blunder**, and **Large Blunder**, computed from stored decisions of fully checkpointed games. Forced, unavailable, and zero-loss decisions are excluded. Clicking any count jumps directly to those filtered decisions in **Checker** or **Cube**.

---

## Tags and comments

Open **Analysis → Notes** and select **Match**, **Game**, or **Position** (or **Cube and move notes** for game notes and recorded doubles, takes, passes, and resignations across games, loaded on demand). With a double, take or pass selected, **Position** holds the note of that cube decision. A skipped double shares the note of the checker play after it. Press **⌘S** to save the current draft from anywhere in Analysis, including while typing in a Notes field.

- **Limits & tag picker:** Up to 30 normalized tags per note (64 chars each) using the shared tag input and filter cloud, and 20,000-character plain-text comments.
- **Draft safety:** Drafts persist across tabs during a session; quitting, closing the window, switching libraries, or restoring a backup prompts **Save**, **Don't Save**, or **Cancel** (optimistic version checks protect against overwriting concurrent edits).
- **Import notes:** Read-only import warnings appear above match/game comments when present ([Import formats](library.md#import-formats)).
- **Search:** Use **Match database → Notes** (free text 3–200 chars, exact tag, note type, database) or the regular match search bar.

---

## Analysis time estimates

### Before analysis

Before launching a game or match analysis, **Estimated analysis time: approx. …** multiplies checker moves in scope by the average time per move from the latest matching completed benchmark (matching hardware, engine, version, depth, thread count, and move filter). Estimates never start an engine worker; if no matching benchmark exists, the UI explains why while still letting you start.

### During analysis

While running, the header shows **Estimated time remaining: approx. …** using a monotonic clock (excluding queue/CPU wait time), switching from the benchmark baseline to actual measured per-move pace after the first completed game and counting down smoothly between games. Confirmed timing survives restarts and resumptions; if a game outlasts its estimate, the UI shows **Recalculating time remaining …**.

---

## Analysis jobs

Supported analysis depths: **NeonGammon** 1–4 ply, **GNUbg** 1–5 ply, and **PureTD** 1–4 ply (4-ply cube / 3-ply checker).

- **Lifecycle & deduplication:** Jobs progress `queued → running → completed|failed`. Active jobs deduplicate by target, scope, depth, engine, and pinned installation/version. Up to `1–8` simultaneous jobs run (default `1`, configured in **Settings → Engines**), sharing the host CPU budget with interactive playing/hints/Study reserved ahead of background batches.
- **Checkpointing & recovery:** Match analyses validate and checkpoint each completed game atomically in batches of 500 decisions so completed games survive cancellations or later failures. Workers renew a 120-second lease every 20 seconds (retrying transient errors); expired jobs reclaim automatically up to 3 attempts, resuming at the next incomplete game.
- **Time limits:** Limits begin only once the job acquires its CPU threads. GNUbg allows 90 s per position/dice roll and 600 s per game; NeonGammon allows 180 s per batch row/evaluation, 600 s per game, and 120 s for init/verification.
- **Cancellation & deletion:** **Cancel** terminates queued or running jobs immediately (ending as `failed` / `Cancelled by user`, shown as cancelled, while retaining finished games). **Delete analysis** under **Displayed analysis** permanently removes a saved analysis without touching the match or source file.
- **Saved candidates & forced passes:** New native game/match analyses persist ranked checker candidates, equities, probabilities, and actual depths (export cap 64 MiB for GNUbg SGF output). Forced passes record zero loss with no alternative equity (`forced`). Cube equities use the deciding player's perspective and pre-offer cube value.
