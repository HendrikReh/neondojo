# 7. Reading numbers and reports

**Did I play well?** A win tells you the result. To find out how you played,
pick one choice and see what you gave up. To decide what to practice, look
for similar choices in other games. You can start with one row and skip
the calculations until you need them.

| My question | Where to look | Read first |
| --- | --- | --- |
| Why does the computer prefer that move? | Analysis → Review | [Win, equity and loss](#one-move) |
| Could my opponent punish it? | Analysis → Explore | [One reply or all rolls](#one-reply-or-all-rolls) |
| How good were my dice? | Dice equity, Game rolls or Stats | [Possible rolls](#dice-equity) or [actual rolls and luck](#luck-and-the-dice-chart) |
| Should I double or take? | Analysis → Review | [Three outcomes and a take point](#a-double-and-a-reply) |
| Do two evaluations disagree? | Compare moves, Statistics or Rollout | [Rank, difference and uncertainty](#comparing-analyses-and-rollouts) |
| Which matches count in this search? | Match database and Positions | [Coverage, patterns and distance](#comparing-groups-of-matches) |
| What did my biggest mistake cost? | Analysis → Statistics | [Counts and total loss](#one-match) |
| Did I find the answer before getting help? | Study → Reports | [Attempts and first-attempt PR](#reading-a-learning-report) |
| Am I improving over time? | Player database → Stats | [Results, PR and loss rate](#player-statistics) |
| Where should I spend ten minutes? | Player database → Insights | [Contribution, rate and impact](#choosing-a-practice-topic) |
| Is the practice working? | Study → Overview and Practice history | [Accuracy, recall and transfer](#measuring-practice) |

**Before reading a number**, check the player, the unit and the sample.
The **sample** is the set of games, rolls or answers the number describes.
For example, `1/1` and `100/100` both mean 100%, but the first tells you
about only one observation. A dash **—** means a value is missing or does
not apply. A zero is a measured value, sometimes rounded.

## One move

Open [the practice game](README.md#your-first-decision) and look at
[White’s candidate moves](analysis.md#candidate-moves). A **candidate** is
one legal way to use the dice. Read just these two rows first.

| White with 3–1 | Played `13/10 6/5` | Best `8/5 6/5` |
| --- | ---: | ---: |
| Rank | 2 | 1 |
| Equity | −0.018 | +0.237 |
| Loss in the table | −0.255 | 0.000 |
| Chance of winning this game | 49.9% | 55.4% |
| Chance of losing a gammon or worse | 14.4% | 11.9% |
| Opposing rolls that can hit | 18 of 36 | 0 of 36 |

These are the figures in the NeonGammon 2-ply example. Another engine or
depth can give different estimates.

**Win** asks how often White would win if the game continued from that
board. Think of 100 similar games. About 50 wins become about 55.
The change is **55.4 − 49.9 = 5.5 percentage points** (pp). **Lose G+**
drops by 2.5 percentage points. G+ includes backgammons. In the
detailed **Probabilities** table, Gammon and Backgammon are separate parts
of the total. Adding them to the total would count them twice.

**Equity** asks what those games are worth on average. Imagine ten games at
one point each, with no doubles or extra points. Six wins and four losses
leave you two points ahead, or **+0.200 per game**. In real play a gammon
can pay twice, a backgammon three times, and the cube can raise the stakes.
So a play can win slightly less often yet be worth more.

**Loss** measures the distance from the best choice. Subtract the played
value from the best value. Here `0.237 − (−0.018) = 0.255`. The move row
shows **−0.255** to mark a shortfall. Summaries can show its size as
**0.255**. The cost is in equity units. It is different from the change of
5.5 percentage points in game wins.

**What to take to the board.** Select **Best** and press **]**. On the better board White
has two checkers together on point 5. Black cannot land there. On the other
board Black has a chance to hit on half the ordinary dice results. That is
the part you can recognize next time.

### Units and labels

| Label | How to read it |
| --- | --- |
| **Rank**, **Played**, **Best**, **Preview** | Rank 1 leads the engine’s list. Played is the recording. Best is the recommendation. Preview identifies what you are looking at. |
| **Normalized** or **EMG** | The scale uses a single win at the current cube as +1 and a single loss as −1. In a match the app uses the score to express match chances on this scale. **10 mEq** means 0.010 equity. |
| **MWC** | Chance of winning the **whole match**. From 55% to 54% costs one percentage point. Keep both plays in the same unit. |
| **Cubeful**, **cubeless** | Cubeful considers future doubling. Cubeless leaves that out. Cubeless game chances alone may not predict the best cube action. |
| **Ply**, **source**, **coverage** | Ply is search depth. The source might be a saved file, an opening book or a local calculation. Coverage tells you which decisions have answers. Check all three before comparing. |

## One reply or all rolls

[Pin the two moves](analysis.md#trying-two-lines) and give Black 4–2. The
evaluation now belongs to **Black**. A higher number helps Black.

| What you ask | A after White’s recorded move | B after White’s best move |
| --- | ---: | ---: |
| What is Black’s best reply worth on 4–2? | +0.203 | −0.183 |
| What is Black’s average over all rolls? | +0.020 | −0.238 |

The 4–2 example shows **how** Black can hit. The average checks whether
the advantage persists across rolls. A is better for Black in both rows.
Compare numbers across the two boards. Each grid colors its own average
as the middle. These are fresh 3-ply estimates for Black, so there is no
reason to expect the exact negatives of White’s 2-ply numbers above.

### Dice equity

[Open Dice equity](analysis.md#dice-equity) on the recorded 3–1. Now you
are looking at White’s board **before** the move. The grid asks how good
each possible roll would be if played well.

- **36 rolls, 21 combinations.** Picture a red die and a blue die. Red 3,
  blue 1 and red 1, blue 3 both give 3–1. Its chance on an ordinary turn is
  2 out of 36, or 5.56%. A double like 6–6 appears once, or 2.78%.
  A roll with no legal play still counts. The player passes.
- **Ø** is the average, also called the mean. Give every square equal
  weight, so 3–1 counts twice. The pictured mean is +0.108.
  **Δ from mean** tells you how far above or below that average a roll lies.
  White’s +0.237 is about 0.13 higher. The app uses unrounded values, so
  the final digit may differ when you subtract what you see.
- **Percentile** counts the share of squares at or below this value.
  If 27 of 36 are at or below it, that is the 75th percentile. It says
  nothing directly about winning 75% of games.
- **σ** (standard deviation) describes how widely values vary around the
  average. A larger spread means the dice can change more. Click **Worst**
  and **Best** and look at the moves they allow. In this example 6–6
  appears in the grid because it models a regular turn. An actual opening
  roll cannot be a double.

## A double and a reply

Open [Black’s Double](analysis.md#cube) in the practice game. Read from
the player named above the table. The current cube is 1.

| Choice | Value for Black | Meaning |
| --- | ---: | --- |
| No double | +0.018 | Keep playing at the current stakes. |
| Double / take | −0.333 | White accepts. The cube becomes 2 and White owns it. |
| Double / pass | +1.000 | White gives up one point. This actually happened. |

**Why is a winning offer marked wrong?** White gets to choose after the
offer. A well-played reply gives Black −0.333. Keeping the cube where it
is gives +0.018. Black’s mistake therefore costs **0.351**. Now select
White’s **Pass**. White gave up a favorable game. The two decisions have
different owners. **Too good to double** describes another situation where
playing on is worth more than collecting a pass.

**Take point** is a break-even guide. Imagine four money games at cube 1
with no gammons or further doubles. Passing four offers costs four points.
Taking all four and winning one pays +2 once and costs −2 three times,
also −4 overall. One in four is **25%**. That is why a player can be an
underdog and still have a clear take. Check the actual outcome values when
gammons, another double or a match score matter.

**Gammon values** describe the extra benefit of a gammon over a single
win after a take, relative to the swing between a single win and a single
loss. In the example the cube would be 2 after a take. Winning a gammon
adds 2 more points to a single win. The swing from losing 2 to winning 2
is 4 points. The gammon value is therefore 2 ÷ 4 = **0.50**. In a match,
if either kind of win finishes the match, the extra benefit for that
side is zero. Read **Doubler** and **Taker** separately.

**Away** counts points still needed. At **DMP** (double match point) both
need one, so any win suffices. **Gammon-Go** highlights scores where you
need two and the opponent needs more. A gammon at cube 1 could finish the
match. **Gammon-Save** reverses those roles. Check the actual cube and
[Crawford rule](reference-and-help.md#score-and-cube) before acting.

## Comparing analyses and rollouts

| Tool | The question it answers | How to use the result |
| --- | --- | --- |
| **Displayed analysis** | Which saved answer am I seeing? | Select the run you want. Its colors and counts follow it. |
| **Opening book** | Has someone already studied this early position? | Check the score, source and recorded depth. A missing entry leaves the move open. |
| **Compare moves** | Which moves do different engines prefer here? | Compare the same end board in each column. Check the values as well as the ranks. |
| **Statistics → Compare saved analyses** | How do two runs describe this match? | Check the games covered, engines and depths before comparing losses and counts. A changed PR for the same recording reflects the analysis. |
| **Rollout** | How do two choices fare in many simulated continuations? | Inspect the difference, uncertainty and trial settings. |
| **Similar positions** | Where else can I test the idea? | Distance describes the checker arrangement. At distance zero, still check whose turn it is, the score, cube and dice. |

In the [Compare moves example](analysis.md#compare-moves), both engines
rank `24/18 13/11` first. On `13/5`, XG shows −0.026 and GNUbg −0.059.
With XG as **Reference**, **Δ** is −0.033. **|Δ|** ignores the sign for
sorting. This compares two engines on one move. **Loss** compares a move
with each engine’s favorite. Use **Rank changes** to find moves ordered
differently. A missing value leaves the comparison open. More decimal
places reveal rounding, without adding evidence.

### How certain is the difference?

A [rollout](analysis.md#position-rollouts) plays the position many times.
Each simulated continuation is a **trial**. A **full game** runs to the end.
A **truncated** trial stops early and asks an engine to estimate the rest.
The **seed** sets the dice sequence. Using matching dice for both plays can
make the difference easier to measure.

Suppose a rollout estimates A minus B at **+0.010** with an approximate
**95% interval from −0.006 to +0.026**. The interval includes zero. A small
edge for B and a small edge for A both fit the evidence. Treat **Too close
to call** as a reason to compare the plans or move on. An interval from
+0.004 to +0.016 would favor A under those settings.

The 95% describes the method. Over many repeated experiments, intervals
made this way should cover the underlying difference about 95 times out
of 100 under the model’s assumptions. It is unrelated to the chance of
winning a game. More trials usually narrow the interval. They cannot fix
a wrong starting score or a weakness shared by both simulated players.

**Reading a rollout detail panel.** **SE** is a standard error, an estimate of
how much the result varies because we simulated only a sample of games.
A **95% confidence half-width** of 0.016 means extend the estimate by
0.016 on either side. Use the interval for the **gap** to judge which
play leads. A line’s own interval describes that play alone. A missing
gap interval leaves uncertainty about the difference open.

**Variance reduction** uses information about the rolls to reduce random
noise. Check whether it was on when comparing runs. In an imported XG
rollout, first-roll rows group trials by the first dice. Sums combine all
trials for that roll. More trials can make a sum larger. Use the displayed
estimates and check XG’s player perspective and units before comparing.

## One match

Open [Analysis → Statistics](analysis.md#statistics) on the practice file.
Read White’s **Checker**, **Cube** and **Total** boxes. White gave up 0.255
on the checker move and 1.333 on the pass, for a total of 1.588 in normalized
equity. The recorded result is **one point** to Black. Adding the costs of
decisions answers a different question from counting points won.

The counts below tell you how often a grade occurred. At the [default
thresholds](settings-and-extras.md#error-grades), **?!** means Questionable,
**?** Error, **??** Blunder and **???** Large Blunder. **Inaccuracies**
combines all four grades. White has two large blunders, one in each column.
Click the cube count first. Even with equal counts the pass cost much more.

In the games table, **Score** is where the game started, **Result** is
what happened, and **Moves** counts checker moves. **PR White / Black**
needs a complete analysis. **Luck W / B** shows a dash until you choose
**Calculate luck**. **Partial coverage** warns
that some decisions have no evaluation. A short list of errors may simply
reflect missing games.

## Comparing groups of matches

These tools answer different questions even when they list the same player.

| Open | What is counted | What to check |
| --- | --- | --- |
| [Match database → Insights](library.md#search-and-filters) | Matches meeting the current search across all pages. Each match counts once. | Months refer to imports. Under a player filter, frequent names are opponents. |
| [Selection & study → Compare losses](library.md#bulk-actions) | Checker and cube loss by player in the selected results. Only complete results contribute whole-match totals. | If only two of five matches have full coverage, you cannot draw a conclusion about all five. Longer matches also offer more chances to make mistakes. |
| [Positions → Patterns](library.md#all-analyzed-decisions) | Mistakes grouped by game plan and error type for one player. | The applied database, minimum loss and assistance filters carry over. The pattern counts cover all dates. Click a group to inspect the decisions. |
| [Similar positions](library.md#similar-positions) | Distance measures the least total checker movement in pips needed to turn one board into the other, from the mover’s side. | A lower number means closer arrangements. Moving one checker one point can still uncover a hit. Try the decision before revealing it. |

## Reading a learning report

In [Study → Reports](study.md#reports), open a completed game from Playing.
This picture comes from a separate practice session. Your report will reflect
the moves you made there.

[![A three-ply learning report with two first attempts, zero retries and a costly pass where Take was best](images/report-decisions.webp)](images/report-decisions.webp)

1. **Attempts 2 (↻ 0)** means two first decisions and no retries. **3-ply**
   is the depth used for this review. A stronger bot and a deeper review
   are separate choices.
2. **Decision** reads **played → best**. `8/5 6/5 → 8/5 6/5` agrees.
   `Pass → Take` means the player passed and the engine preferred taking.
   The arrow does not say the player corrected the mistake.
3. **First-attempt equity loss** totals the cost of the original choices.
   Here the pass accounts for the whole 1.791. Where retries are available, expand
   **Attempts** to see how the player got to the final play. A corrected
   choice can look good in the recording while the initial try still cost value.
4. **First-attempt PR** needs complete analysis and eligible decisions.
   Here 447.9 rests on just two decisions, one of them very costly. Without
   enough data you see a dash. Either way, pick the costly row,
   cover the answer and explain what accepting would have changed.

A saved report describes the session as reviewed. A later analysis can use
other settings. An optional [AI assessment](../reference/study.md#ai-assessment)
adds a written interpretation. Check a suggested pattern against its linked
boards before making it a training goal. A topic with few opportunities
needs more examples.

## Player statistics

Look at the [Stats example](library.md#check-your-progress-in-stats). How
can **Win rate 100%**, **Recent PR 8.1** and **Loss rate 4.8** all be true?

| Label | What went into the number | What you can conclude |
| --- | --- | --- |
| **Won–lost**, **Win rate** | One match won, none lost | 1 out of 1 is 100%. You need more matches to estimate long-term results. |
| **Rated / selected**, **Analyzed matches** | Counts of usable matches for each calculation | A game can have analyzed moves without qualifying for a rating. Check these counts first. |
| **PR** (performance rating) | Average normalized loss per **rated** decision, multiplied by 500 | Lower means less value given up. For example, 1.000 total loss across 100 rated decisions gives PR 5. |
| **Loss rate** | The same scale, using **analyzed** decisions in the group | More decisions may count here, including easy choices and usable imports. The 4.8 and PR 8.1 describe different sets of decisions. |
| **Checker play** and **Cube** | Rates within each kind of decision | Compare each with its counterpart. Adding the rates will not give the overall rate. |

For a match PR, analyze an entire eligible match. **NeonDojo PR v1** uses
evaluations from NeonGammon or PureTD. GNUbg supplies its own
statistics. Both methods exclude forced checker plays and count actual cube
actions and close decisions to hold the cube. Assisted and unfinished bot
matches do not contribute. Compare results with the same rating method,
engine, depth and match format.

- **Recent PR** uses up to ten rated matches. Matches with more rated
  decisions count more. The change needs a preceding group of ten. A
  negative change means less loss. **Career PR** uses the rated history for
  that analysis profile. A single match cannot show a trend.
- **PR spread (SD)** describes how far individual match ratings typically
  vary. A larger spread means less consistent ratings. Open a high point
  on the chart and check the number of decisions and the largest mistake.
- **Results by match length** uses a median for loss rates. Sort 3, 4 and
  14 and the middle number is **4**. The mean is **7** because the high
  result pulls it up. **Rivals** pools decisions against an opponent.
  **Head-to-head** selects your meetings. **Compare** can compare two
  profiles across different matches.
- **Last 25** selects matches, including ones without ratings. **Previous
  window** looks at the matches immediately before them under the same
  filters. Compare the sample sizes, opponents and sources before calling a
  change an improvement.

### Luck and the dice chart

**Luck** asks how much the dice helped in that position. Imagine the best
play with your actual roll gives +0.300 and the average value before rolling
was +0.100. The roll contributed **+0.200** in luck. You could still make
a costly error using it. NeonDojo computes luck separately with NeonGammon
at 1-ply. The opening comparison uses only the 15 non-doubles. The regular
[Dice equity grid](#dice-equity) can use a different depth and all 21 pairs.

- **Player luck** adds your rolls. **Net luck** subtracts your opponent’s
  luck. In the Stats example player luck is −0.346 and the net is **+1.113**.
  The opponent’s luck was therefore about −1.459. Both sides rolled below
  average, the opponent more so. These are equity values.
- **Per match** and **Per game** divide by those counts. **Per 100 rolls**
  helps compare selections with different lengths. **Cumulative** adds
  results in sequence. Check **Matches with luck** for missing calculations.
- **Skill vs. luck** compares how often you had the lower loss rate with how
  often you won among matches with both measures. **0/1 · W 1/1** means you
  won the only match despite a higher loss rate. That one result cannot
  establish why you won.

[![Player Stats with 230 rolls per side, average pips 8.20 and 8.18 and a difference of +0.02 ± 0.38](images/stats-dice.webp)](images/stats-dice.webp)

The **Dice** chart counts what came up. `31` stands for either order of 3
and 1. Compare each side’s bar with the expected mark. **Opening rolls won
40% (4–6)** means four of ten opening contests. **Contact** covers positions
where checkers can still meet. In a **Race** the sides have passed each other.

**Average pips** measures rolled distance. A 3–1 gives four. A 3–3 gives
twelve because doubles play four times. Ordinary rolls average about 8.17
pips. Openings average seven and never start with doubles. That is why
the expected **Doubles rate** changes with the selection.

**Pip difference +0.02 ± 0.38** compares 8.20 with 8.18. The number after
± is one **standard error** (SE), a guide to how much a difference between
sample averages might fluctuate. Here the observed gap is tiny compared
with that uncertainty. There is little reason to read anything into the
difference. Look at **Luck** to see whether particular rolls helped.

## Choosing a practice topic

Open [Player database → Insights](library.md#choose-what-to-practice-in-insights).
Without a selected comparison, the other series represents your opponents.
Read the legend before comparing dots. The example covers one match.

[![Doubling leads by contribution with 145 player decisions. Taking has a much larger loss rate but only six decisions](images/insights-groups.webp)](images/insights-groups.webp)

**Try reading the Doubling row.** The player faced 145 doubling decisions
out of 360 analyzed decisions. The opponents faced 121. The first number
in each pair belongs to the player. There are three useful ways to sort.

| Sort | Calculation for Doubling | What it helps you decide |
| --- | --- | --- |
| **By loss rate** | 3.52 for the player, 2.12 for the opponents | How costly is a typical decision of this kind? Lower is better. |
| **By contribution** | 3.52 × 145 ÷ 360 ≈ **1.42** | How much does this group add to the overall rate of 4.8? Frequent decisions can matter a lot. |
| **By impact** | (3.52 − 2.12) × 145 ÷ 360 ≈ **+0.56** | Where is the player losing more than the comparison group? A negative number means the player lost less there. |

**Which would you practice?** Taking has a striking loss rate of 47.26,
but only six decisions. The asterisk warns that at least one side has fewer
than 30. Start with **Doubling** for its overall cost. Select the row and
try **Practice one per game**. Check **Racing (contact)** next if your goal
is to close the largest positive gap against these opponents. Repeat with
more matches before drawing a conclusion about your playing style.

### Reading the other Insights panels

- **Blunders / 100** counts costly mistakes per 100 analyzed decisions.
  **Blunder share** is the part of *total loss* caused by those mistakes.
  The example’s 68% means most of the cost came from blunders. It would be
  wrong to say 68% of all decisions were blunders.
- **Game plan** groups positions by structure. A **prime** is a row of
  blocked points. An **anchor** is a point you hold in the opponent’s home
  board. A **blitz** attacks exposed checkers. **Radar** plots group loss
  rates. Farther out means more loss. A gap means missing data. Compare
  using the same scale.
- **Checker themes** assigns one main theme per error. **Coach’s notes**
  can tag the same move several ways. A missed point might also be too
  bold. **Player /100** counts these errors per 100 checker plays. Adding
  all the notes can double-count a move.
- **Match score situations** separates money games and different [away
  scores](#a-double-and-a-reply). **Cube stages** separates an initial
  offer, a later redouble and the replies to each. Check the opportunity
  count before comparing rates.
- **Cube quadrant** shows which kind of mistake costs more. To the right,
  doubling too early costs more than missing doubles. Toward the top,
  taking too often costs more than passing too often. At the center,
  opposite mistakes can cancel. Inspect the error table and the actual
  decisions before changing your play.
- **Trend** compares the more recent and earlier halves when enough
  analyzed matches exist. Use **Save training view** and later **Added
  since save** to try the same comparison on newly added games. Older
  games imported today can be part of that selection.

## Measuring practice

### My recurring mistakes

[Study → My recurring mistakes](study.md#my-recurring-mistakes) groups
opportunities and mistakes differently from Player Insights. **By impact**
here sorts by **total loss**. **By contribution** here uses **loss per 100**
for groups with enough examples. These rows use your minimum-loss filter.

Suppose you made three mistakes above the cutoff in 60 relevant decisions
over four matches, costing 0.100, 0.200 and 0.300.

| Column | Read it this way |
| --- | --- |
| **Decisions**, **Occurrences**, **Matches** | 60 chances, 3 qualifying mistakes. The matches column counts distinct matches containing those mistakes. |
| **Error rate** | 3 ÷ 60 = **5%**. How often did this happen? |
| **Total normalized equity loss** | 0.100 + 0.200 + 0.300 = **0.600**. How costly were these mistakes together? |
| **Equity loss per 100 decisions** | 0.600 ÷ 60 × 100 = **1.000**. This compares groups of different sizes. There is no PR multiplier here. |
| **Earlier → recent** | Error rates for two chronological halves. Each needs at least ten relevant decisions. Compare both counts as well as percentages. |

In the [example with a wrong take](study.md#my-recurring-mistakes), **50%**
comes from one error in two chances. Open that position to learn from it.
Collect more examples before deciding that you generally take too often.

### Overview and Practice history

| Measure | How to use it |
| --- | --- |
| **Reviewed today**, activity squares and **Streak** | Track how regularly you submit ratings. Darker squares mean more ratings. Activity alone cannot tell you whether you chose good moves. |
| **Non-Again** | Share of ratings other than Again. Eight Hard, Good or Easy ratings in ten reviews give 80%. You can rate a revealed answer. |
| **Checked** | Accuracy among rated, evaluated decisions. Best, playable and forced answers count as correct. Revealing an answer gives no scored attempt. |
| **Mean loss** | Average cost of those evaluated decisions. Check this alongside accuracy. One costly miss can matter more than several small ones. |
| **Due**, **New**, forecast | A due card is scheduled for review. A new card awaits its first review. The forecast estimates 30 seconds per scheduled review and leaves out new cards and future retries. |
| **Sure** and **Unsure** | Compare confidence with correctness. Revisit confident misses to find ideas you may need to rethink. |
| **Practice avg loss**, **Original avg loss**, **Improvement** | Compare the same checked decisions. Dropping from 0.120 to 0.050 saves 0.070 per decision. A reveal cannot show improvement. |

**Review history** shows how many times you have rated a card. **FSRS
stability (days)** estimates how long the memory will last before recall
falls to about 90%. **Difficulty** estimates how hard this card is for
you to remember. Check **Due** for the actual review date. These estimates
describe memory, separately from the equity loss on the move.

**Rolling average** in similar-position practice combines recent rounds
and excludes retries. If you choose five rounds, the sixth replaces the
first in the calculation. A larger window smooths out individual results
and takes longer to reflect a change.

**Try a fair follow-up.** Repeat the drill and inspect [Practice history](study.md#practice-history).
A better result on the same board may mean you remember the answer.
Use [Transfer practice](study.md#practice-without-changing-review-dates) on
unseen decisions from the same topic, then compare again in 7–14 days.
Check the number of answers and average loss before changing your plan.

## Speed and engine comparisons

A [benchmark](settings-and-extras.md#benchmark) measures time. **Total**
covers the timed work. **Average per move** spreads it across 460 moves.
The **median** of three comparable runs is the middle time. The **range**
shows the fastest and slowest runs. For a live game look at turn latency,
the average wait across eleven sample turns. A millisecond is one thousandth
of a second. Faster analysis alone says little about playing strength.

An [engine duel](settings-and-extras.md#engine-duels) measures results.
A **pair** gives each engine each side of a dice sequence. A win each
counts as half for each. In money games, **points per game** accounts for
the extra value of gammons and backgammons. For uncertainty, check whether
the [interval](#how-certain-is-the-difference) still includes an even result,
50% wins or zero points per game. **CPU time** adds up processing work
across cores. **Elapsed time** is how long you waited.

[← Shortcuts and glossary](reference-and-help.md) · [Return to the first decision](README.md#your-first-decision) · [Calculation details](../index.md#feature-reference)
