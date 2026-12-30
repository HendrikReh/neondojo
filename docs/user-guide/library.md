# 4. Library, Positions & Players

Where did that interesting roll go? Start with what you remember.

| I remember… | Open |
| --- | --- |
| A filename, opponent, tournament or note | [Match database](#match-database) |
| The board I bookmarked | [Saved positions](#saved-positions) |
| Making a mistake but forgetting to save it | [All analyzed decisions](#all-analyzed-decisions) |
| A position from a diagram | [Position editor](#build-a-position-without-a-match) |
| The shape of a similar board | [Similar positions](#similar-positions) |
| An online name I used | [Player database](#player-database) |

A **library** is the file containing your work. The **databases** in the sidebar
are collections inside that file. You can organize games into collections
without switching libraries.

## Match database

Press **⌘5**. Choose **All databases** on the left. If you did the
[opening exercise](README.md#your-first-decision), type `Lesson White` in
the search box and press **Enter**. Double-click the row or click its match
number to reopen it. Clicking a **player name** opens that person’s history.

[![Match database with the import result at the top, collections on the left and the practice game in the table](images/database-list.webp)](images/database-list.webp)

Select a row and press **I** to see the **Match inspector**. Check the game
scores, import warnings and analysis status. Select a game or one of the
listed mistakes to open that decision. Press **I** again to free up space.

### System and custom databases

| Look in… | For… |
| --- | --- |
| **Unsorted** | Imports without a different destination and local Two Humans games |
| **Bot Matches** | Games against the computer |
| **Paused Matches** | Sessions waiting for **Resume match** |
| **Engine Duels** | Archived games between engines. You cannot import, copy or move games into or out of this collection. |

To organize a season, click **+** and create a collection such as `Club games`.
Choose it beside **Into** before importing. If you only need a changing
list of games that need attention, [save a filter](#search-and-filters).

### Importing

1. Try **Import match** with one file. Confirm the players, first roll and
   score in Analysis before importing a large folder.
2. Return to **Match database**. Check the destination, then use **Import
   folder** (**⌘⇧O**). Subfolders are included. You can keep working while
   NeonDojo scans. **Stop import** finishes the current file.
3. Check **Failed**, **Warnings** and **Duplicates** in the results. A warning
   means the game was accepted with something to inspect. Read **Analysis →
   Notes → Import notes** for issues such as an unfinished game or a
   transcription error.
4. Choose **Analyze imported** if you want to calculate results for these
   games. Where an imported evaluation already exists, you can inspect it
   first under **Analysis → Match → Displayed analysis…**.

| File | What to know before opening |
| --- | --- |
| `.sgf` | A GNU Backgammon recording. The example uses this format. |
| `.mat` or `.txt` | A match transcript. NeonDojo reads it directly. A plain text note is not a match transcript. |
| `.xg` | eXtreme Gammon XG2, versions 24–40. The importer can keep evaluations and rollouts. |
| `.bgf` | BGBlitz 1.0, including supported saved evaluations. |
| `.ogxm` | HedgeHog v2. Stream files with the `.ogxms` extension are unsupported. |

The file limit is 32 MiB per match (16 MiB for `.bgf` and `.ogxm`). A
byte-for-byte repeat in the same collection opens the existing match on
single import. Different exports of the same game can still create copies. [Formats and recoverable errors](../reference/library.md#import-formats)

### Search and filters

[![The filter panel for narrowing results by player, event, dates, status and other criteria](images/database-filters.webp)](images/database-filters.webp)

**Build a list to review later.** Select a match, open its inspector and mark
it **Revisit**. Set **Review** to **Revisit** in the filters. Run **Search
matches** and choose **Save filter…**. Name it `Weekend review`. Find it under
**Smart collections**. When you change a match to **Reviewed**, run the
saved filter again and it drops out of the list.

- **Quick search** accepts a name, filename, event, tag or comment.
  **Filters** also covers dates, match length, result, analysis, rating and
  warnings. Use dates such as `2026-03-15`. **Unapplied changes** means you
  still need **Search matches**. Remove filter chips to widen the results.
- **Notes** searches annotations by exact tag or 3–200 characters of text.
  **Manage Tags** maintains the shared catalog used for matches and positions.
- **Position ID** takes a 14-character checker arrangement such as
  `4HPwATDgc/ABMA`, the starting board. Each game may have its own result.
  Click the move number to reopen the exact occurrence. The same board can
  occur with completely different dice and stakes.
- **Insights** summarizes the full search, even if the table has several
  pages. Use **Columns** to show dates, format, comments or luck. Click a
  heading to sort, drag its edge to resize it and use **Rows per page** to
  change how many results you see.

### Check duplicates before removing anything

Open **Duplicates**. **Identical files** means the bytes match. **Same moves**
can mean two formats or opposite color labels describe the same play.
Compare notes, warnings and analysis on each copy. **Select copies** leaves
the oldest unchecked. **Keep best copy** selects the *other* copies on the
current page. Neither action combines their notes.

Review the checked rows under **Selection & study**. If in doubt, keep both.
[Export a backup](settings-and-extras.md#database-backup) before removing
unique work. **Empty database** deletes the matches in that collection.
To see an unfiltered table, clear the filters instead.

### Bulk actions

Check a box or press **Space** on a row. **⌘A** selects the page. Verify the
count across pages before using the action bar.

| Task | Steps and result |
| --- | --- |
| Analyze a few games | **Analyze selected matches …** → choose one engine and depth. Follow progress under **Bulk analysis**. Use **Retry** on failed jobs. **Cancel job** stops a job. |
| Find games that still need analysis | **Analyze N unanalyzed…** or **Analyze eligible results…** prepares eligible matches across pages. Check the count. Imported evaluations and jobs already in progress can explain exclusions. |
| Compare a group | **Selection & study → Compare losses** shows which results have complete coverage. Enter a new deck name and use **Create deck** to collect eligible mistakes from both players. Check the added and skipped counts. A new deck can be empty. |
| Correct metadata | **Edit match details** changes one match. **Edit selected matches** applies checked fields to 2–100 matches. A checked blank field clears the value. **Tags** adds or removes tags in bulk. |
| Reorganize games | **Move** keeps the ID. **Copy** gives an independent ID and keeps notes and completed analyses. Check up to 100 matches. |
| Share games | **Export** supports up to 50 matches and 64 MiB combined. **Original files** preserves original data. **SGF** is useful for replay. A new **XG** export omits analysis and notes. Multiple files form a ZIP. |
| Delete unwanted copies | **Delete** asks for confirmation, skips active jobs and handles up to 100 matches. Bookmarks and cards survive. The full recording and original export require the source. |

[Queue rules, exports and recovery after an interruption](../reference/library.md#bulk-actions-and-exports)

## Positions

Press **⌘4**. Start with **Saved positions** (1), **All analyzed decisions**
(2) or **Similar positions** (3). Use **↑** and **↓** to change the preview.
**Enter** opens the selected occurrence in Analysis. Drag the divider to
enlarge the preview.

### Saved positions

1. In **Analysis**, select the 3–1 and choose **Match → Save position**
   or press **B**. If a ★ is already above the board, leave it on.
2. Open **Positions → Saved positions** and select `first-game.sgf`.
   Check the dice, deck and any notes in the preview.
3. Turn on **Hide answers** before solving it. **Reveal this decision**
   shows one answer. Change rows to hide it again. **Practice one** (**P**)
   starts a drill for the highlighted decision.
4. Open **Review history** to see whether you have rated this question,
   when it is due and how previous reviews went. A bookmark alone has no schedule.

[![The bookmarked opening with a preview of the board, Openings deck and saved question](images/positions-saved.webp)](images/positions-saved.webp)

**More filters** can narrow the list by dice, player, cube, game plan, loss
and notes. A single die matches either die. A pair matches in either order.
**Raw score** means points already earned. **Away score** means points still
needed. At 3–1 in a five-point match the same players are 2-away and 4-away.

Save a search you use often. **Collections** reopens searches from saved
positions or analyzed decisions. Check multiple rows to **Add to deck** or
**Remove from collection**. The latter offers **Undo**. A saved decision
retains its position details and notes if you later remove the source match.

### Build a position without a match

1. Open **Positions → New position** (**N**). Choose **Starting position**,
   **White** under **On roll** and enter `3 1` in **Dice**.
2. To reproduce the exercise, choose **Money**, scores 0–0, cube enabled
   at 1 and centered, with Jacoby on. For a position from a book, copy its
   actual scores, cube owner and dice. Leave dice blank for a pre-roll board.
3. Name the position and choose **Save and open**. In **Analysis**
   choose **Analyze position** on the right. Look for `8/5 6/5` in the results. Since
   you created a position, there is no recorded opponent reply.
4. To keep the original and change just the score, choose **Edit position**
   in the preview or the pencil in Analysis. Use **Save variant and open**.

[![Edit position with the starting board, 3 1 dice and money settings. Save variant and open keeps the source](images/positions-editor.webp)](images/positions-editor.webp)

To set up another board, choose a **Template** such as **Bearoff**, then drag
checkers among points, the bar and the tray. Choose **White**, **Black** or
**Remove** to edit by clicking. **⌘Z** undoes a change, **⌘⇧Z** restores it.
**Save & stay** keeps the editor open for another setup.

**Have an ID?** Select the player on roll before loading a GNUbg Position ID.
A combined `PositionID:MatchID` or an `XGID=…` can also set the dice, score
and cube. Paste it and choose **Load board**. Check the result before saving.
Use **Copy GNUbg ID** or **Copy XGID** to share the setup.

### All analyzed decisions

Find a decision even if you never saved it. Start with a simple search.

1. Choose **All players** or your name. Select **Checker play** and an
   **Error** loss cutoff. Click **Search decisions**. Each match contributes
   its selected analysis. If there are no results, widen the cutoff to
   **All**, clear filters and check that the match has been analyzed.
2. Choose a row. Compare **Showing played** and **Showing best**. Use
   **Changed points** to see where checkers moved. **Hide answers** lets
   you try the next one without seeing its evaluation.
3. Try **More filters → Theme → Making points** to find moves like the
   opening exercise. For cube practice, choose a cube decision and filter
   by score situation, cube stage or ownership instead. Run the search again.
4. Use **Practice results** for up to 20 eligible decisions, or check rows
   for **Practice selected** or **Add selected**. **Patterns** becomes
   available after you run a search for one player. [Read the pattern counts](reading-results.md#comparing-groups-of-matches).

[![Analyzed checker and cube decisions in loss order with their sources and the selected board on the right](images/positions-decisions.webp)](images/positions-decisions.webp)

Check up to 200 rows across pages. Changing the search clears that selection.
**Analyze selected** counts distinct checker positions with a roll. Confirm
the engine and depth. **Stop analysis** leaves completed results available.

### Similar positions

Select the saved opening and use **Find similar positions** (**S**).
With other matches in the library, the first few results may look identical
because many games start from the same board. **Distance 0** describes the
checker arrangement from the mover’s side. Compare dice, score and cube separately.

[![Several games start from the same board. The rolls and scores vary despite a distance of zero](images/positions-similar.webp)](images/positions-similar.webp)

Select **Same dice** to hold the roll constant. Add **Same match score** or
**Same cube value and owner** one at a time. If nothing remains, remove a
filter or try **Include current match**. The source and its copies are
normally excluded. **Search by ID** also accepts a target you have never
saved. **Practice results** lets you try eligible rolls among the nearest
50 boards. Check at least one move to record a practice summary.

**Compare two starting boards.** Select a row, choose **Pin** (**C**), then
select a different row in any Positions tab. Choose **Compare**. Rings mark
changed points. Check the context under the boards, then use **Unpin** to
clear the reference. To play out different replies from one decision,
use [Analysis → Explore](analysis.md#trying-two-lines).

[![Compare marks changes between the pinned opening and another decision while listing dice and score separately](images/positions-compare.webp)](images/positions-compare.webp)

[How similarity works](../reference/library.md#similar-positions) · [Practice and review controls](../reference/library.md#review-and-practice-controls)

## Player database

Click your name in a match or press **⌘6** and search for it. Open **Profile**
and check the aliases and matches. You can use a single player entry
immediately. A name from a bot match appears under **NeonDojo**. The bot
itself has no personal profile.

Press **Down** or **Enter** in search to open the first result. Use the
bookmark beside a profile to pin it. **Favorites and recent players**
also lists the last twelve profiles you opened this session. **Back** and
**Forward** return to the tab, filters and page you were using.

[![A player profile with its alias, separate checker and cube ratings and the match that contributed them](images/players.webp)](images/players.webp)

Choose **Match details** to see your opponent’s PR, the event and the
rating source. **PR Δ** subtracts your opponent’s rating from yours.
A negative number means your PR was lower. A blank means the ratings
cannot be compared.

Use **Export CSV** on **Profile** to save every page of the filtered match
list in the current order. On **Stats** or **Insights**, the same button
saves the report, its filters and any loaded comparison.

### Aliases, merges, and virtual profiles

| Situation | What to do |
| --- | --- |
| One player also uses another name | **Edit → Add alias** records the name and its platform. |
| You already have several player entries and want a combined view | **New virtual** creates a group. Use **Add member …** to include the entries. They remain individually accessible. |
| You confirmed that two entries represent the same person and want a single permanent entry | Back up first. Open the entry to keep and use **Merge …**. Check both platforms, the distinct match count and which fields will be kept. Confirming moves the aliases and history to the retained player and removes the other entry. |
| You want to store biographical details | **Edit** can set a display name, country, birth year, tags, comments and a manual **Profile PR**. This entered rating is separate from calculated match ratings. |

### A worked example

Alex uses `Alex` against the NeonDojo bot and `rivera24` on both OpenGammon
and BackgammonGalaxy. A name and platform together form an alias. Check the
platform before grouping names that happen to match.

#### One player entry with three aliases

If all three aliases already appear in the same **Profile**, check the
match list there. You can group that single entry to make it selectable
under **My player profile**. If the names belong to separate player entries,
you can group those without merging anything.

#### A virtual profile with the same name

The virtual profile can have the same display name as a member. Look at
the list of members to identify the group.

1. Search for `Alex` and confirm which entry contains the bot match.
2. Choose **New virtual**, name it `Alex Rivera` and click **Create**.
   An empty group initially has no games. Use **Add member …** to add Alex.
3. Check **Included player profiles**. If the two online aliases already
   belong to one member, add that member once. If they belong to separate
   entries, add both. For 21 OpenGammon matches and 62 distinct Galaxy
   matches you would see 83 online matches, plus the bot games.

[![Alex Rivera is a virtual group. The first member Alex brings a NeonDojo alias and one bot match](images/players-virtual.webp)](images/players-virtual.webp)

Each player can belong to one virtual profile at a time. Follow **Part of**
to find its group. Removing a member changes the combined view and leaves
that player’s own matches intact.

#### The settings preset named Alex

Suppose the header also says **Alex**. That is a saved set of preferences.
Changing its board or analysis depth leaves the group’s membership alone.

### Set My player profile

Open **Settings → General → My player profile**, select the virtual profile,
check its included names and click **Apply**. Alternatively use **Set as my
profile** on the virtual profile. Look for your name the next time you open
**Study → My recurring mistakes** or **Positions → All analyzed decisions**.

This selection is shared by the library’s configuration profiles.
**Player name** fills in the name for new games. **Profile** in the main
header [switches settings](settings-and-extras.md#configuration-profiles).

### Stats and Insights

#### Check your progress in Stats

[Why PR 8.1 and loss rate 4.8 both appear here](reading-results.md#player-statistics) · [Read the Luck and Dice charts](reading-results.md#luck-and-the-dice-chart)

Choose **Stats → Last 25**. Read the count of rated matches first. If only
14 have ratings, there are 14 points in the chart. The example below has a
single rated match, enough to inspect a result but too little to show a trend.

[![Stats shows one rated match, its result by length, the opponent, luck and dice](images/players-stats.webp)](images/players-stats.webp)

- To compare matches analyzed at the same depth, open **All displayed
  analyses** beside the tabs and choose an analysis profile. Both tabs
  apply this filter before selecting the last 25 matches. Switch back to
  **All displayed analyses** to include imported results.
- Choose a **Rolling average** of 5, 10, 25 or 50 rated matches to smooth
  the chart. The match selection stays the same. **Recent PR** weights up to
  ten rated matches by decision count. With 20 you can compare two groups
  of ten. A lower PR means less value lost per rated decision.
- Click a chart point to highlight it, then **Enter** or double-click to
  open the match. Choose a match length or **Head-to-head** for a rival
  to narrow both tabs. Check luck coverage and separate opening rolls
  from ordinary dice before comparing them.
- Use **Analyze selection** for the filtered group. On **Profile**, choose
  **Entire profile · Analyze …** to find eligible matches across all
  databases. Check the count in the dialog before starting. For a calculated
  PR choose the whole match and wait for complete coverage.
  Assisted or running bot games still appear in the list without contributing to PR.

#### Choose what to practice in Insights

[Work through the Doubling row](reading-results.md#choosing-a-practice-topic) · [Read the radar, themes and cube chart](reading-results.md#reading-the-other-insights-panels)

[![Decision groups ordered by contribution, with checker themes and an inspector for the largest losses](images/players-insights.webp)](images/players-insights.webp)

1. Choose **By contribution** to see which groups account for the most
   loss. **By loss rate** compares cost per analyzed decision within each
   group. **By impact** compares against a reference and accounts for how
   often the group occurs. A star warns of a small sample.
2. Select a group, theme or coach’s note such as **Missed point**. Inspect
   a few of the largest mistakes. Press **Space** to compare checker plays.
   Try **Practice one per game** for variety or **Explore in Positions**
   to see all matching losses.
3. Choose **Save training view**. After importing more matches, select
   **Added since save**. Compare counts and contribution before drawing
   conclusions. Reanalyzing an existing game does not add a new match.
4. Use **Recall view** to return to the saved filters. Saving again replaces
   that player’s baseline. **Previous window** compares consecutive groups
   of 25 or 50. To compare another player instead, use **Compare** beside
   their name and inspect the **Radar** chart.

[← Study](study.md) · [Next → Extras, Profiles & Settings](settings-and-extras.md) · [Library reference](../reference/library.md)
