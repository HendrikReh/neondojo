# 2. Analysis

**Start with one move you would like to understand.** You will see what was played,
try a different move and give the opponent the same dice on both boards.
You can then save a question for your next study session.

[Open a game](#opening-a-match) · [Read the answer](#review) · [Pin A, Pin B and Explore](#trying-two-lines) · [Review a double](#cube) · [Make a card](#study-cards)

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

Read from left to right. **What went wrong?** lists the mistakes of the match,
the costliest first. The **board** shows the selected decision. The sentence above
it says who has to decide what, with the game, the move and the score. **Review** on
the right names the better move, what the played one cost and why.

The top row has the players, the result and the tabs **Review**, **Statistics** and
**Notes**. Everything else you can do with the match or the position on the board is
in the **Match** menu at its right end, for example a new analysis, **Test yourself**,
**Study report** or **Export match…**. **Match details…** there shows the date, the
event and the PR of both players. Click a player’s name there to open their profile.

[![White’s 3–1 selected on the left, its arrows on the board, the better move with its cost and reasons on the right and Add to “Openings” below them](images/analysis-checker.webp)](images/analysis-checker.webp)

### Navigating and resizing

- Click a mistake on the left, or press **E** for the next one. The arrows below
  the board do the same. **2 of 15** is the place in the list.
- **All moves of game 1** shows every move instead, with a picker for the other
  games. **Mistakes only** leads back.
- Use **←** and **→** to step through positions, even while previewing another
  move.
- Below the board, **Position** (**1**) shows the decision before the move,
  **Played** (**2**) the recorded move and **Best** (**3**) the better one.
  **Played** stays on for the next decision, **Best** does not.
  Press **]** to see where the checkers end up and **[** for the position again.
- **Match → Save position** (**B**) bookmarks this decision in
  [Saved positions](library.md#saved-positions). A ★ above the board marks it.
  **Match → Find a position** looks up the same checker arrangement. Check the dice
  and score before treating two occurrences as equivalent.
- Drag the divider to give the board or the table more space. Double-click it
  or use **View → Reset Pane Widths** to start over.

## Starting new analyses

Can you already see a better move on the right? An imported file may include an
evaluation. You can [read the answer now](#review). If both sides say
**Not analyzed**, the game is open and still needs an evaluation.

[![White’s roll is present but the right panel has no evaluation yet](images/analysis-empty.webp)](images/analysis-empty.webp)

1. Open **Match → Analyze…**. If the match already has an analysis, the entry says
   **Analyze again…**. The **Analyze** button on the left starts right away with the
   engine and depth shown below it.
2. Choose **NeonGammon** and **2-ply** for a quick first pass. **Ply** describes
   search depth. A deeper search examines more replies and usually takes longer.
3. Choose the numbered game for a quick review or **Entire match** to find
   mistakes across all games. For the practice file choose **Entire match**.
4. Click **Start**. Keep using the app while it works. A thin line below the top row
   shows the progress. When the job finishes, the mistakes appear on the left.

[![The Analyze window with NeonGammon, 2-ply and Entire match selected and the Start button](images/analysis-options.webp)](images/analysis-options.webp)

For just one roll, use **Engine data → Recalculate position** on the right. If the
roll has no evaluation yet, **Analyze position** is right there.
For a folder of games, use [bulk analysis](library.md#bulk-actions).
**Cancel** at the end of the progress line keeps completed games. The remaining coverage may be partial.

[How estimates work](../reference/analysis.md#analysis-time-estimates) · [Jobs and retries](../reference/analysis.md#analysis-jobs) · [Depth by engine](../reference/settings.md#ply-convention)

## Displayed analysis and new calculations

A match can hold several answers, including results imported from another app
and calculations you ran locally. **Match → Displayed analysis…** selects the source
for the board, colors, statistics and new cards. Selecting a result costs no
calculation time. **Match → Analyze again…** starts a calculation.

**Automatic** prefers a complete current whole-match result, then useful
imported results, then a completed partial result. A specific choice stays
selected across visits. If a new run seems to have made no difference, choose
it explicitly and check the engine and depth under **Engine data**.

A dash or **Not evaluated** means this source has no value here. It never means
zero loss. Use **Load more analyses** for older runs. The bin beside a result
permanently deletes it. You can switch results without deleting any of them.

[How NeonDojo chooses a saved result](../reference/analysis.md#displayed-analysis)

## Review

**Review** answers the decision you selected, from top to bottom: the better move,
what the played one cost, the chances of both, and what the better move does on the
board. There is nothing to choose first. Whether it is a checker move, a double or a
reply to one, the panel follows your selection.

A **checker decision** asks how to use the dice already rolled. In the example
select the row with **3–1**. The rows for **Double** and **Pass** ask different
questions, covered under [Cube](#cube).

1. Read the first two lines. `8/5 6/5` **was better**, and `13/10 6/5` cost 0.255.
   Read `13/10 6/5` as “move one checker from 13 to 10 and another from 6 to 5.”
   An asterisk marks a hit.
2. Click **Best** below the board. With the opening 3–1, `8/5 6/5` brings both
   checkers to the same point. Press **2** and **3** to switch between the two moves.
   Press **]** and look for a point you now block or a lone checker you now expose.
3. Under **What changes** compare the chances of both moves. Under **On the board**
   pick one line you can check yourself. In this example, how many opposing
   rolls could hit a single checker?
4. Click a move under **Other moves** to see it on the board. A second click
   returns to the recorded move.

[![The answer for 3–1 with its cost, the winning chances of both moves and the count of hitting rolls](images/analysis-candidates.webp)](images/analysis-candidates.webp)

In the pictured run, **18 of 36** opposing rolls can hit after White’s play.
After the recommended move **no roll** can. These are opportunities
to hit. Black can still choose a different legal move.

If the played move was right, the panel says so. If no single fact on the board
explains the difference, it says that too, and the difference is in the numbers.

### Candidate moves

Click **All … moves** at the bottom to see every move the engine considered. Two
links at the bottom open the rest of the panel, **All … moves** and **Engine data**.
Below them is the one filled button. It [saves the decision as a card](#study-cards)
and then leads to the next mistake.
**Back to the reasons** or **Escape** returns to the answer.

#### Read the numbers

| Column or label | How to use it |
| --- | --- |
| **Rank** and **Equity** | The engine puts its preferred play first. Higher equity is better for the named player. It accounts for the value of the outcomes, including games worth more than one point. |
| **Loss** | The cost relative to the best play. A row at −0.030 gives up 0.030 in the displayed unit. A gap of 0.003 is much smaller. Look at the size even if both rows have the same color. |
| **Win** and **Lose G+** | Compare the chance of winning with the risk of losing a gammon or backgammon. More wins can still be worth less if the losses cost more. |
| **EMG** | Equivalent money game equity. At a cube of 1 in money play, +0.200 means an expected gain of 0.2 points per game. It does not mean a 20% chance to win. |
| **MWC** | Chance of winning the whole match. Falling from 55% to 54% costs one percentage point. Compare differences in the same unit. |

Select any row to preview another route. **Hover preview** follows the pointer.
**Probabilities** separates the outcomes
and **Played** below the board returns to the recording. Use **⌥↑** and **⌥↓** to
step through the current sort order.

[Work through these two rows, including the 0.255 loss](reading-results.md#one-move) · [Candidate details and grading](../reference/analysis.md#candidate-comparison-and-decision-review) · [Error colors](settings-and-extras.md#error-grades)

### Trying two lines

**Pin A** and **Pin B** each keep a temporary board. **Explore** opens those
boards so you can choose dice and play on. One pin is enough. Use two when
you want to change just one thing and see what happens. You decide which
move goes in A and which goes in B.

In [Playing](playing.md#practise-and-review), **Explore** lets you try
another way to use the current roll.

#### Pin A, Pin B and Explore

1. Select the [practice game](README.md#your-first-decision), White’s **3–1**
   and **All … moves**.
2. Click **Played** (`13/10 6/5`) below the board, then **Pin A** above the table.
3. Click **Best** (`8/5 6/5`), then **Pin B**. Click **Explore**, which appears
   beside the pins after the first pin is set.

[![Pin A and Pin B are active above the table, with Explore immediately to their right](images/analysis-pins.webp)](images/analysis-pins.webp)

**Check the view before pinning.** With **Position**, you keep the position
*before* the move, with the original dice. With **Played** or **Best**,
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
about +0.203 on A and −0.183 on B. The larger value favors Black.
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

Look at the averages in the example. Black gets **+0.020** on A and
**−0.238** on B. The best move for White still looks better when we
consider all rolls. [Why 21 rolls cover 36 possible results](#dice-equity)

#### Change only the match score

Go **Back to analysis** and pin the same **Position** to A and B.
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

### Dice equity

**Which rolls would have helped the player about to move?** Open **Engine data →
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

Click a cell or **Worst** or **Best** to preview a move. **Position** below the
board returns to the recorded dice. **Recalculate dice equity** runs a new calculation.
[Read Ø, Δ, percentile and σ in this example](reading-results.md#dice-equity) · [How the grid is calculated](../reference/analysis.md#dice-equity)

### Game rolls

**What did we actually roll?** Open **Engine data → Game rolls**. Choose **Game
rolls** for this game or **Match rolls** for the whole recording. Compare each player’s counts with
the expected marks. A short game can show very uneven counts. To investigate
whether a particular roll helped, return to **Dice equity**.

[![Recorded rolls split by player with expected frequencies, doubles and average pips](images/analysis-rolls.webp)](images/analysis-rolls.webp)

### Opening book

Expand **Opening book** under **Engine data** to compare early moves with a published table.
**Available** means the book recognizes this board and context.
**No book entry** means it has no answer for this case. If the panel says
**Off** or **Book unavailable**, open **Settings → Analysis → Manage opening books**
and check the selection and file location. The exercise works without a book.
A book result leaves your performance rating alone.

[Supported books and setup](../reference/analysis.md#opening-books)

### Compare moves

**Do two engines prefer the same resulting board?** Choose a match that
already has an analysis, then [run another](#starting-new-analyses) with a
different engine. Open **Engine data → Compare moves**. Choose the saved result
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

1. In **All … moves** or **Compare moves**, click **Roll out selected moves**.
   Choose two different legal plays. For a cube question, select the double or
   the reply and start with **Engine data → Roll out cube decision**.
2. Select **NeonGammon** or **PureTD**. For a first run leave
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

Look for a decision you could recognize next time. The list on the left shows
what went wrong, the costliest mistake first. Choose your name above the list to
leave out your opponent’s mistakes. Each row shows the play, its cost, the game
and the move. Point at a row to read the better play.

[![The list of mistakes for the example game with White’s pass, Black’s double and White’s opening move, the costliest first](images/analysis-mistakes.webp)](images/analysis-mistakes.webp)

Press **E** to open the next mistake in the list and **Shift+E** to go back.
**In order** follows the match from the first game to the last. A quick review
is often enough: take the three costliest mistakes and ask what they have in common.

**Partial** after the number means that some decisions are not evaluated yet. If
the list says **Not analyzed**, click **Analyze** right there.

**Match → Test yourself** hides the answer and asks for it in its place.
Choose a legal play or a cube action, or **Reveal** if you are stuck. The panel then
shows your choice above the answer. A legal move absent from the saved results may
have no grade. **Exit test** or **Escape** stops without an answer. To schedule another
attempt, press **D** and [make a card](#study-cards).

## Statistics

[![Statistics for the practice file with two errors for Lesson White and one for Lesson Black](images/analysis-statistics.webp)](images/analysis-statistics.webp)

Open **Statistics** to decide where to spend your time. Compare **Checker** and
**Cube** for your player. Click a number to see its mistakes in the list on the
left. The label above the list shows this limit. Click the label to see all
mistakes again. **Open game 1** shows that game from its first move. **Inaccuracies** combines all four
[error grades](settings-and-extras.md#error-grades).

**PR** means performance rating. Lower means less equity lost per rated decision.
The lesson shows 397.0 for White and 175.6 for Black. Those figures come from
two decisions and one, so they say nothing about how well anyone plays.
For a PR, analyze the **Entire match** with any available engine.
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

[![Black’s double is selected. The answer says that waiting was better, what doubling cost and that White would have a take](images/analysis-cube.webp)](images/analysis-cube.webp)

1. Click **Double** by **Lesson Black** in the list on the left. **Review** says
   **Waiting was better** and what doubling cost. Black won a point because White
   passed. The engine judges Black’s offer assuming White chooses the best reply.
2. Under **Why**, read what doubling and waiting are worth and how the opponent
   should answer.
3. Select White’s **Pass** separately. **Taking was better**. The cost of the pass
   belongs to White. Use **Back to the checker move** at the bottom of the panel to
   revisit the move.
4. **Engine data** shows all three outcomes. **No double** keeps play going at the
   current stakes. **Double / take** continues at twice the stakes. **Double / pass**
   ends the game at the old value. Check the named perspective and the cube value.

Not doubling is a decision too, and it has no row in the moves of a game. Select the
checker move and click **Cube decision before this roll** at the bottom of the panel. The
link appears when the player could have doubled and the decision was evaluated.
A missed double also has its own row in the list of mistakes.

The **take point** is a break-even guide. In a simple money game with no
gammons or further doubles, winning one game in four suffices. Match score,
gammons and the chance to double again change the decision. Check the engine
outcomes as well as the raw winning chances. **Calculate winning chances**
under **Engine data** fills in missing probabilities on demand. **Too good to double** means
playing on is worth more than cashing in a pass.

[Why Black’s double cost 0.351 despite winning](reading-results.md#a-double-and-a-reply) · [Score and cube calculations](../reference/analysis.md#cube-context-take-point-and-move-explanations)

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

1. Select the recorded 3–1 again. The filled button at the bottom right makes a card
   of it. Checker moves, doubles and replies to a double all work the same way.
2. Without a deck the button says **Create deck**. Click it, type `Openings` and press
   **Enter**.
3. Click **Add to “Openings”** or press **D**. The question uses the original decision
   even if you previewed another move. The arrow beside the button saves in a different deck.
4. The same button now says **Next mistake**. Click it or press **E** to go on.

[![The filled button Next mistake with Added to “Openings” and Undo beside it](images/analysis-study-cards.webp)](images/analysis-study-cards.webp)

Saved the wrong decision? **Undo** takes the new card out of this deck again. It is
missing when the deck already had the card.

Open [Study → Overview](study.md#overview) and try the question. If you just
want to rehearse it once, use [Practice this card](study.md#organizing-and-searching-cards).

To save several decisions at once, open **Match → Collect cards…** at the top right.
**Add match errors** collects the mistakes of the match, and **Suggest
positions** lists up to ten recommendations. **Refresh** updates the
list. Choose **Open on board** to check a suggestion, **Hide already in deck**
to avoid repeats, then add your selection. Use topic tags such as
`cube::take-point` to group related cards. The same decision can appear in
several decks and still have just one review date.

[← Playing](playing.md) · [Next → Study & Flashcards](study.md) · [Analysis reference](../reference/analysis.md)
