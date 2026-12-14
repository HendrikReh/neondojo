# 2. Analysis

**Start with one move you would like to understand.** You will see what was played,
try a different move and give the opponent the same dice on both boards.
You can then save a question for your next study session.

[Open a game](#opening-a-match) · [Read a move](#candidate-moves) · [Pin A, Pin B and Explore](#trying-two-lines) · [Review a double](#cube) · [Make a card](#study-cards)

## Opening a match

- **No games yet?** Download the [practice game](first-game.sgf) and press
  **⌘O** to open it. [Your first decision](README.md#your-first-decision)
  walks through the opening roll.
- **Have a file?** Drop it on the welcome screen or press **⌘O**.
  See [Importing](library.md#importing) for formats and warnings.
- **Already played or imported it?** Open **Match database** and double-click
  the match row. For an unfinished Competition match, finish playing first.
- **Only have a diagram?** [Set it up in Positions](library.md#build-a-position-without-a-match).
  A standalone position has no match history to review.

[![The Analysis drop area for importing a match from Finder](images/analysis-welcome.webp)](images/analysis-welcome.webp)

## Screen layout

Read from left to right. In **move history**, choose the player and roll.
The **board** shows the selected decision. **Candidate moves** lists the ways
the engine considered playing it. The top row lets you change the game or run
an analysis.

[![White’s 3–1 selected on the left, its arrows on the board and ranked alternatives on the right](images/analysis-checker.webp)](images/analysis-checker.webp)

### Navigating and resizing

- Select a game above the history. Use **←** and **→** to step through
  positions, even while previewing another move. Select **Initial** to think
  before seeing the answer, **Arrows** to follow the steps and **Final** to
  inspect the resulting board. **V** or **Space** cycles through the views.
- Above the board, **Save position** (**B**) bookmarks this decision in
  [Saved positions](library.md#saved-positions). The search control looks up
  the same checker arrangement. Check the dice and score before treating two
  occurrences as equivalent.
- Drag the divider to give the board or the table more space. Double-click it
  or use **View → Reset Pane Widths** to start over. **Compact history** narrows
  the list. **Focus** hides it. Click again to bring it back.

## Starting new analyses

Can you already see ranked moves? An imported file may include an evaluation.
You can [read those moves now](#candidate-moves). If the right side says
**No candidate moves recorded**, the game is open and still needs an evaluation.

[![White’s roll is present but the right panel has no evaluation yet](images/analysis-empty.webp)](images/analysis-empty.webp)

1. Click the **Analysis options** gear beside **Analyze**. The gear at the far
   right of the app opens general settings instead.
2. Choose **NeonGammon** and **2-ply** for a quick first pass. **Ply** describes
   search depth. A deeper search examines more replies and usually takes longer.
3. Choose the numbered game for a quick review or **Entire match** to find
   mistakes across all games. For the practice file choose **Entire match**.
4. Click **Start**. Keep using the app while it works. When the job finishes,
   check the engine and depth shown in **Displayed analysis**.

[![The options row below Analyze with NeonGammon, 2-ply, Entire match and Start on the far right](images/analysis-options.webp)](images/analysis-options.webp)

For just one roll, use **Checker → Candidate moves → Recalculate position**.
For a folder of games, use [bulk analysis](library.md#bulk-actions).
**Cancel analysis** keeps completed games. The remaining coverage may be partial.

[How estimates work](../reference/analysis.md#analysis-time-estimates) · [Jobs and retries](../reference/analysis.md#analysis-jobs) · [Depth by engine](../reference/settings.md#ply-convention)

## Displayed analysis and new calculations

A match can hold several answers, including results imported from another app
and calculations you ran locally. **Displayed analysis** selects the source for
the board, colors, statistics and new cards. Selecting a result costs no calculation
time. **Analyze** starts a calculation.

**Automatic** prefers a complete current whole-match result, then useful
imported results, then a completed partial result. A specific choice stays
selected across visits. If a new run seems to have made no difference, choose
it explicitly and check the label above the candidates.

A dash or **Not evaluated** means this source has no value here. It never means
zero loss. Use **Load more analyses** for older runs. **Delete analysis** permanently
removes the selected result. You can switch results without deleting any of them.

[How NeonDojo chooses a saved result](../reference/analysis.md#displayed-analysis)

## Checker

A **checker decision** asks how to use the dice already rolled. In the example
select the row with **3–1**. The rows for **Double** and **Pass** ask different
questions, covered under [Cube](#cube).

### Candidate moves

1. Choose **Played** to see the recording. Read `13/10 6/5` as “move one
   checker from 13 to 10 and another from 6 to 5.” An asterisk marks a hit.
2. Choose **Best**. With the opening 3–1, `8/5 6/5` brings both checkers to
   the same point. Press **⌥B** to switch back and forth. With **Final**
   selected, look for a point you now block or a lone checker you now expose.
3. Return to **Played** and read **What the plays do differently** when available.
   Pick one line you can verify on the board. In this example, how many opposing
   rolls could hit a single checker?

[![Candidate moves for 3–1 with the two plays, equity gap, winning chances and the count of hitting rolls](images/analysis-candidates.webp)](images/analysis-candidates.webp)

In the pictured run, **18 of 36** opposing rolls can hit after White’s play.
After the recommended move the count is **0 of 36**. These are opportunities
to hit. Black can still choose a different legal move.

#### Read the numbers

| Column or label | How to use it |
| --- | --- |
| **Rank** and **Equity** | The engine puts its preferred play first. Higher equity is better for the named player. It accounts for the value of the outcomes, including games worth more than one point. |
| **Loss** | The cost relative to the best play. A row at −0.030 gives up 0.030 in the displayed unit. A gap of 0.003 is much smaller. Look at the size even if both rows have the same color. |
| **Win** and **Lose G+** | Compare the chance of winning with the risk of losing a gammon or backgammon. More wins can still be worth less if the losses cost more. |
| **EMG** | Equivalent money game equity. At a cube of 1 in money play, +0.200 means an expected gain of 0.2 points per game. It does not mean a 20% chance to win. |
| **MWC** | Chance of winning the whole match. Falling from 55% to 54% costs one percentage point. Compare differences in the same unit. |

Select any row to preview another route. **Hover preview** follows the pointer.
**Expand** shows up to fourteen rows, **Probabilities** separates the outcomes
and **Reset preview** returns to the recording. Use **⌥↑** and **⌥↓** to
step through the current sort order.

[Work through these two rows, including the 0.253 loss](reading-results.md#one-move) · [Candidate details and grading](../reference/analysis.md#candidate-comparison-and-decision-review) · [Error colors](settings-and-extras.md#error-grades)

### Trying two lines

**Pin A** and **Pin B** each keep a temporary board. **Explore** opens those
boards so you can choose dice and play on. One pin is enough. Use two when
you want to change just one thing and see what happens. In German look for
**Fixieren A**, **Fixieren B** and **Varianten**. The letters are labels.
You decide what goes in each slot. In [Playing](playing.md#practise-and-review),
Explore lets you try another way to use the current roll.

#### Pin A, Pin B and Explore

1. Select the [practice game](README.md#your-first-decision), White’s **3–1**
   and **Checker → Candidate moves**. Choose **Arrows** under the board.
2. Click **Played** (`13/10 6/5`), then **Pin A** above the history and board.
3. Click **Best** (`8/5 6/5`), then **Pin B**. Click **Explore**, which appears
   beside the pins after the first pin is set.

[![The toolbar with Pin A and Pin B active and Explore immediately to their right](images/analysis-pins.webp)](images/analysis-pins.webp)

**Check the view before pinning.** With **Initial**, you keep the position
*before* the move, with the original dice. With **Arrows** or **Final**,
you keep the position *after* the selected play. In the exercise, both
boards should now say **On roll · Lesson Black**. If they look identical,
choose **Back to analysis**, check the view and replace each pin by clicking
it again with the intended play selected.

#### Give Black the same roll

Choose **2–4** under **Choose next roll** on **each** board. That is the same
roll as 4–2. Click **Evaluate roll** on each side. Scroll inside a column
if its results are below the board.

[![Black has 2–4 on both Pelagic boards. White has one checker on Black’s 20-point on A and two on B](images/analysis-explore.webp)](images/analysis-explore.webp)

On A, read the first reply, **`24/20* 13/11`**. Black uses the 4 to hit
and the 2 to move from 13 to 11. On B, the first reply is **`8/4 6/4`**.
Black’s point 20 is White’s point 5 because each player counts in their own
direction. On B, White owns that point and Black cannot land there.

**Read the sign from Black’s side.** In this example the top reply is worth
about +0.182 on A and −0.168 on B. The larger value favors Black.
White gave Black a stronger reply on A. The example uses NeonGammon at
3-ply in Explore. This calculation can use a different depth from your saved
2-ply analysis.

**Play on if you like.** Choose a legal move from the buttons below the
evaluation to advance that board. You can now choose White’s next roll.
**Undo** that reply before comparing all of Black’s rolls.

#### Check all replies

Choose **All 21 rolls** separately on both boards. Compare the **numbers**
in the same cell and the average **Ø** above each grid. The colors on each
side use that side’s own average. Clicking a cell chooses its dice for the
next step. Changing a roll, move or score clears the old result.
The picture shows the first four rows. Scroll to see the rest.

[![Two independently centered grids showing the highlighted 2–4 and 4–2 replies and Black’s average equity](images/analysis-replies.webp)](images/analysis-replies.webp)

Look at the averages in the example. Black gets **+0.021** on A and
**−0.220** on B. The best move for White still looks better when we
consider all rolls. [Why 21 rolls cover 36 possible results](#dice-equity)

#### Change only the match score

Go **Back to analysis** and pin the **same Initial position** to A and B.
In **Explore**, pick **2–4** and **4–2** in the **Away W/B** row, leaving
the dice alone. Here the numbers mean points still needed by White and Black.
On A White needs two points, on B White needs four. Click **Evaluate roll**
on each side. Did the preferred play change, or just its value? Try a close
decision from your own games if both sides still make the 5-point.

| To… | Choose |
| --- | --- |
| Back up one play on one board | **Undo**. The move used to pin a resulting board counts as a play. |
| Keep the moves and restore the recorded score | **Original score** |
| Return one board to the recorded decision before the move | **Reset line**. This also resets its score and dice. |
| Leave the boards available while reviewing the position | **Back to analysis** |
| Discard both experiments | **Clear pins** |

These experiments leave the match, its saved evaluations, performance rating
and flashcards unchanged. Keep your conclusion in [Notes](#notes) or save a
[separate position](library.md#build-a-position-without-a-match) for later.
[Score presets and engine behavior](../reference/analysis.md#exploring-alternatives)

**Using the German interface?** Start in **Analyse → Checkerzug →
Zugkandidaten**. Choose **Pfeile**, then **Gespielt → Fixieren A** and
**Bester → Fixieren B**. In **Varianten**, use **Nächsten Wurf wählen**
and **Wurf bewerten** on each board. **Alle 21 Würfe** compares the
full range of rolls. **Zur Analyse** takes you back. **Fixierungen löschen**
discards both lines.

### Dice equity

**Which rolls would have helped the player about to move?** Open **Checker →
Dice equity**. The app looks for a saved calculation from the configured engine
and starts one if needed. This grid uses the position before the selected move.
For the opponent’s replies after a move, use [Explore](#trying-two-lines).

[![Dice equity for White before the opening move with both orders of 3–1 outlined and the mean shown above](images/analysis-dice.webp)](images/analysis-dice.webp)

Find the outlined roll, then compare it with **Ø**, the average. Select
**Δ from mean** to see how far above or below average it falls. **Percentile**
counts the share of rolls at least as poor as this one, including ties.
**Win** and **Lose G+** show chances when available. **σ** is the spread of
values. A larger spread means the roll makes more difference.

There are 36 equally likely ordered dice results but just 21 distinct pairs.
Each non-double occurs twice, each double once. The grid evaluates all of
them, including forced passes. It models an ordinary roll even when you use
the starting board. An actual opening roll cannot be a double.

Click a cell or **Worst** or **Best** to preview a move. **Reset preview**
returns to the recorded dice. **Recalculate dice equity** runs a new calculation.
[Read Ø, Δ, percentile and σ in this example](reading-results.md#dice-equity) · [How the grid is calculated](../reference/analysis.md#dice-equity)

### Game rolls

**What did we actually roll?** Choose **Game rolls** for this game or
**Match rolls** for the whole recording. Compare each player’s counts with
the expected marks. A short game can show very uneven counts. To investigate
whether a particular roll helped, return to **Dice equity**.

[![Recorded rolls split by player with expected frequencies, doubles and average pips](images/analysis-rolls.webp)](images/analysis-rolls.webp)

### Opening book

Expand **Opening book** to compare early moves with a published table.
**Available** means the book recognizes this board and context.
**No book entry** means it has no answer for this case. If the panel says
**Off** or **Book unavailable**, open **Settings → Analysis → Manage opening books**
and check the selection and file location. The exercise works without a book.
A book result leaves your performance rating alone.

[Supported books and setup](../reference/analysis.md#opening-books)

### Compare moves

**Do two engines prefer the same resulting board?** Choose a match that
already has an analysis, then [run another](#starting-new-analyses) with a
different engine. Open **Checker → Compare moves**. Choose the saved result
at the top of each column and read across the first row.

[![Compare moves lines up the same resulting board across saved engine columns](images/analysis-compare.webp)](images/analysis-compare.webp)

Different routes to the same board share a row. A dash means that result
omitted the move. Choose a **Reference** engine, sort by **|Δ|** to find
large differences in comparable units, or use **Rank changes** to look for
disagreements about order. Click a value to see the route. Two engines
can swap the first two moves while differing very little in value.
Check the gap before spending time on a rollout.

### Position rollouts

A rollout plays out a position many times with different dice. Try one when
two moves look close and you want to test how often each succeeds.

1. In **Candidate moves** or **Compare moves**, click **Roll out selected moves**.
   Choose two different legal plays. For a cube question, start with
   **Roll out cube decision** on the **Cube** tab.
2. Select **NeonGammon**, **TachiAI** or **PureTD**. For a first run leave
   the proposed settings alone. Checker trials normally play to the end.
   A truncated trial stops early and evaluates the remaining position.
3. Click **Start rollout**. You can close the panel and return via the
   **Rollout** badge or **Saved rollouts**. Compare the equity gap and its
   95% interval. If the interval includes zero, the trials have not clearly
   separated the choices. **Too close to call** is a useful result.

Imported XG trials open via **Rollout details**. Local trials require known
cube rules. Rollouts stay separate from the match rating and card grades.
[Compare ranks and read a 95% interval](reading-results.md#comparing-analyses-and-rollouts) · [Trial limits, engines and saved results](../reference/analysis.md#position-rollouts)

## Reviewing a match

Look for a decision you could recognize next time. Use **Loss timeline** to
see the mistakes in order. Select your side beside the timeline. A circle marks a
checker play and a diamond marks a cube decision. Click a row to inspect it.
Bars stop growing at 0.200. Read the number for larger errors.

[![Loss timeline separating White’s checker play, Black’s double and White’s pass in the example game](images/analysis-timeline.webp)](images/analysis-timeline.webp)

Choose **Mixed errors** to step through both kinds of decision with **E**
and **Shift+E**. These use the player and severity filters in move history.
The timeline has its own player selector. If you get no matches, start with
both players and a wider range of grades.

**Test yourself** hides the recording and rankings. Choose a legal play or
a cube action, or **Reveal** if you are stuck. A legal move absent from the
saved results may have no grade. **Mark reviewed** and **Skip** track this
review session. To schedule another attempt, [make a card](#study-cards).

## Statistics

[![Statistics for the practice file with two errors for Lesson White and one for Lesson Black](images/analysis-statistics.webp)](images/analysis-statistics.webp)

Open **Statistics** to decide where to spend your time. Compare **Checker** and
**Cube** for your player. Click a nonzero error count to go to those decisions.
A game row narrows the review to that game. **Inaccuracies** combines all four
[error grades](settings-and-extras.md#error-grades).

**PR** means performance rating. Lower means less equity lost per rated decision.
In the lesson you can see individual losses even though the PR field is blank.
A calculated native PR requires a complete GNU Backgammon whole-match analysis.
**Partial coverage** means some decisions are missing. Check coverage before
comparing totals. [Why a PR can be missing](reference-and-help.md#troubleshooting)

**Calculate luck** estimates how favorable the rolls were. Separate this from
how well you used them. **Compare saved analyses** lets you inspect two runs
side by side while leaving the displayed result in place.

[Read the two losses in the picture](reading-results.md#one-match) · [How PR works](reading-results.md#player-statistics) · [What Luck measures](reading-results.md#luck-and-the-dice-chart)

## Cube

A double creates **two decisions**. Should the player offer it? If offered,
should the opponent accept it? The [practice game](first-game.sgf) shows
why both players can make a mistake even when one wins.

[![Black doubled and White passed. The best offer decision was No double and the best response was Take](images/analysis-cube.webp)](images/analysis-cube.webp)

1. Select **Lesson Black · Double** in the history. Check the named perspective
   and the cube value. **No double** keeps play going at the current stakes.
   **Double / take** continues at twice the stakes. **Double / pass** ends
   the game at the old value.
2. Compare **Played** with **Best**. Black won a point because White passed.
   The engine evaluates Black’s offer assuming White chooses the best reply.
   In this example it recommends **No double**.
3. Select White’s **Pass** separately. White could have chosen **Take**.
   The cost of the pass belongs to White. Use **Back to the checker move**
   to revisit the board.

For another match, turn off **Inaccuracies only** to include good decisions.
Use the player, game and grade filters, **E** and **Shift+E**, **Load more**
or **Reset filters** to work through the list.

The **take point** is a break-even guide. In a simple money game with no
gammons or further doubles, winning one game in four suffices. Match score,
gammons and the chance to double again change the decision. Check the engine
outcomes as well as the raw winning chances. **Calculate winning chances**
fills in missing probabilities on demand. **Too good to double** means
playing on is worth more than cashing in a pass.

[Why Black’s double cost 0.398 despite winning](reading-results.md#a-double-and-a-reply) · [Score and cube calculations](../reference/analysis.md#cube-context-take-point-and-move-explanations)

## Notes

[![A question saved on the position so it can be found during the next review](images/analysis-notes.webp)](images/analysis-notes.webp)

Select the decision first. Open **Notes → Position** and write a question
such as “Which reply hits my loose checker on point 5?” Add a tag such as
`opening` with **Enter** or **Add tag**, then click **Save notes** or press
**⌘S**. To find it later, search for `loose checker` under
[Match database → Notes](library.md#search-and-filters).

Use **Game** for an idea spanning several turns or **Match** for a general
reminder. **Cube and move notes** shows the board before recorded actions.
**Import notes** are read-only warnings from the importer.
Drafts survive tab switches. Save before changing libraries or quitting.
[Limits and draft recovery](../reference/analysis.md#tags-and-comments)

## Study cards

A bookmark takes you back to a position. A card asks you to solve it again.

1. In **Checker**, select the recorded 3–1 again. Open **Study cards**.
   For a cube card, select the evaluated offer or reply you want to practice first.
2. Type `Openings` into **New deck name** and click **Create deck**, or select
   an existing deck. Check the game, move and dice above **Choose deck**.
3. Click **Add current position**. Look for the confirmation and the new card
   count. The question uses the original decision even if you previewed an alternative.

[![The Openings deck now contains one card and Added to “Openings” confirms the save](images/analysis-study-cards.webp)](images/analysis-study-cards.webp)

Open [Study → Overview](study.md#overview) and try the question. If you just
want to rehearse it once, use [Practice this card](study.md#organizing-and-searching-cards).

Later, use **Add match errors** to collect several mistakes or **Suggest
positions** to inspect up to ten recommendations. **Refresh** updates the
list. Choose **Open on board** to check a suggestion, **Hide already in deck**
to avoid repeats, then add your selection. Use topic tags such as
`cube::take-point` to group related cards. The same decision can appear in
several decks and still have just one review date.

[← Playing](playing.md) · [Next → Study & Flashcards](study.md) · [Analysis reference](../reference/analysis.md)
