# 4. Library, Positions & Players

Manage all your matches in **Match database**, bookmark or query individual decisions in **Positions**, and track performance trends across online accounts and bot games in **Player database**.

[← Study & Flashcards](study.md) · [Next: Extras, Profiles & Settings →](settings-and-extras.md) · [Full Library, Positions & Players reference](../reference/library.md)

---

## Positions

**Positions** offers three sub-views at the top of the workspace — **Saved positions** (`1`), **All analyzed decisions** (`2`), and **Similar positions** (`3`) — with **New position** (`N`) in the header bar and a shared draggable right-hand preview splitter (persisted locally and resettable via **View → Reset Pane Widths**). Navigate rows with **j** / **k** or **↑** / **↓**, toggle row selection with **Space**, open in **Analysis** with **Enter** or double-click, bookmark with **B**, and refresh with **R** / **⌘R**.

### Saved positions

![Saved positions with filters, the results table and a board preview](images/positions-saved.webp)

Your personal collection of bookmarked decisions added via **Save position** (**B**) in Analysis. Bookmarked positions retain their full match context, notes, and position analyses even if you later delete the source match.

- **New position (`N`) & Position editor:** Opens the [position editor](../reference/library.md#position-editor) with an empty board. Paste a 14-character **GNUbg Position ID**, **`PositionID:MatchID`**, or **`XGID=…`** (and **Copy GNUbg ID** / **Copy XGID**), use **Undo** (`⌘Z`) / **Redo** (`⌘⇧Z`), tool hotkeys (**1**/**W** White, **2**/**B** Black, **3**/**X** Remove), **Swap colors**, quick **Templates** (**Bearoff**, **Holding**, **Backgame**), and **Save & stay** or **Save & open**. Use **Edit position** in any preview to save a variant.
- **Search & Saved searches:** Compact single-row filter bar for text, player on roll, database, and **Saved searches** (hidden when empty; use **⋯** to save, delete, or reload searches; press **Enter** to apply).
- **More filters:** Grouped into **Match**, **Position**, **Analysis**, and **Tags and comments** (position ID, dice — one die matches either die, a pair matches in either order — **Raw score** / **Away score** toggle with **Player away** / **Opponent away**, Crawford, cube, game plan, local analysis, and equity loss). Applied filters appear as removable chips.
- **Show played moves:** Off by default so recorded answers stay hidden while studying.
- **Preview & similar positions:** Select a row for a resizable preview with equity loss, decks, inline **Edit position tags**, and notes (with localized **Match** / **Game** / **Position** scopes). Press **Enter**, double-click, or click **Open analysis** to jump to the exact occurrence. Click **Find similar positions** (or open **Similar positions** directly and paste a 14-character GNUbg Position ID via **Paste Position ID**) to browse the 50 nearest checker boards, toggle **Match** / **Target** in the preview, bookmark or **Add to deck**, and drill them with **Practice results** ([Similar positions](../reference/library.md#similar-positions)).
- **Batch actions:** Select up to 200 rows (with checkboxes or **Space**) to **Add to deck** or **Remove from collection** (with **Undo**).

### All analyzed decisions

![All analyzed decisions for one player, sorted by equity loss, with a checker-play preview](images/positions-decisions.webp)

Search **every** checker and cube decision across displayed analyses — for a specific player or **All players** — whether or not you bookmarked the position:

1. Select a **Player** (pre-filled and searched immediately if **My player profile** is set in Settings, or leave on **All players**; jumping from **Players → Insights** or **Study → My recurring mistakes** carries every active filter across automatically). Combine database, decision/error kind, quick equity-loss chips (**All ≥ 0**, **Error ≥ …**, **Blunder ≥ …**), and **More filters** (**Game plan**, **Theme** including **Bearoff**, **Coach's note**, **Score situation**, **Cube stage**, **Period**, **Crawford**, **Only matches played without learning aids**, away scores, cube value, and cube owner).
2. Press **Enter** or click **Search decisions** to apply edits, and save reusable filter sets under **Saved searches**. Results start with the largest equity loss (click **Loss**, **Game plan**, **Theme**, or **Played on** to sort; toggle optional columns under **Columns**).
3. Select a row to inspect the board with **Showing best** / **Showing played** arrows, **Initial** / **Arrows** / **Final** views, theme/coach's-note badges, **Find similar positions**, and **Edit position**; press **Enter**, double-click, or click **Open in Analysis** to jump directly to the checker or cube decision.
4. Select up to 200 rows for **Practice selected (N)** or **Add selected (N)**, or use **Practice results** (up to 20 errors on the page) and **Add page to deck** to convert decisions (including cube decisions) into flashcards.

> **Pro:** Combine **More filters** with away scores (for example *2-away / 4-away*) and cube state to build focused drill decks for double-match-point, post-Crawford, or high-cube situations.

Details: [Saved positions and searches](../reference/library.md#saved-positions-and-searches)

---

## Match database

**Match database** stores your matches in named collections inside the active SQLite library.

![Match database with numbered areas](images/database-list.webp)

| # | Area | Purpose |
| --- | --- | --- |
| 1 | **Import match**, **Import folder** & destination | Import individual files or an entire directory tree recursively into the collection selected beside **Into:**, or launch **Analyze N unanalyzed…** for the active database. |
| 2 | **Databases sidebar** | Resizable grouped sidebar (**All databases**, **Smart collections**, **Collections**, **System**) with `analyzed/total` cues. Click **+** to create a new collection. |
| 3 | **Search & quick filters** | Quick search by player, filename, display name, event, round, tags, or comments, plus one-click pills (**Not analysed**, **With warnings**, **PR ≥ 8.0**) and **Save filter…** for Smart collections. |
| 4 | **Filters / Notes / Position ID / Duplicates** | Expandable panels for advanced filters, annotation search, exact GNUbg Position ID search, and duplicate detection. |
| 5 | **Toolbar & Match inspector** | Column chooser, **Manage Tags**, **Bulk analysis** queue popover, and the toggleable right-hand **Match inspector** (**I**). Selection batch actions dock cleanly at the bottom of the list. |
| 6 | **Match table** | Sortable, resizable, customizable columns with clickable **White** and **Black** player links, PR with profile tooltips, scores, dates, analysis status, **Study report** badges, optional **Format** / **Round** / **Games** / **Match name** / **Luck**, and tags. |

### System and custom databases

NeonDojo automatically provides four protected system databases under **System** in the sidebar:

| Database | Contents |
| --- | --- |
| **Unsorted** | Imports without another target, plus Two Humans matches |
| **Bot Matches** | Matches played against an engine in **Playing** |
| **Paused Matches** | Paused play sessions ready to resume |
| **Engine Duels** | Completed matches and cubeless money blocks from [Engine duels](settings-and-extras.md#engine-duels) (read-only membership: matches cannot be imported, copied, or moved in or out, though **Delete** and **Empty database** remain available) |

Create, rename, describe, or delete your own databases under **Collections**, or save reusable filter views under **Smart collections** (**Save filter…**). **Empty database** clears *Unsorted*, *Bot Matches*, or *Engine Duels* after confirmation while preserving bookmarked positions, flashcards, and review history.

### Importing

Import via **Import match**, **Import folder** (⌘⇧O, scans subfolders in the background), **⌘O**, an empty database's **Import** button, or by dragging files/folders onto the Analysis welcome screen or Library window. After multi-file imports, filter results with **All**, **Failed**, **Warnings**, or **Duplicates** and click **Analyze imported (N)** to queue analysis immediately.

- **Supported formats** (up to 16 MiB per file): **XG** (eXtreme Gammon XG2 v24–40), **MAT** and `.txt` match transcripts (converted via GNUbg), **SGF** (GNUbg), **BGF** (BGBlitz 1.0), and **OGXM** (HedgeHog v2).
- **Imported analyses:** Existing XG, GNUbg SGF, BGBlitz, and OGXM evaluations are preserved as *imported analysis* with their original units and depths.
- **Irregularities & import notes:** Transcribed XG and MAT files with recoverable issues (such as a MAT illegal move, score mismatch, unfinished game, or mid-game XG start) are imported with read-only **Import notes** recorded on the match and a warning icon next to PR in the match list.

Details: [Import formats](../reference/library.md#import-formats)

### Search and filters

![Match database with the advanced filter panel expanded](images/database-filters.webp)

- **Quick pills & Filters:** Toggle **Not analysed**, **With warnings**, or **PR ≥ 8.0** right in the toolbar, or expand **Filters** to combine player, match name, event, round, played/import date range (`YYYY-MM-DD`, German `D.M.YYYY`, or English `M/D/YYYY`), tag, comment, match/money type, result, match length range, **Analysis** status, **Warnings**, **Format** (`XG` / `MAT` / `SGF` / `BGF`), and **Min PR** / **Max PR**. Unapplied edits show an **Unapplied changes** badge until you click **Search matches**; click **Save filter…** to pin the filter as a **Smart collection**.
- **Notes:** Search tags and comments (free text 3–200 characters) across all notes, matches, or positions.
- **Position ID:** Lists every exact occurrence of a 14-character GNUbg Position ID with **Database**, **Game**, and **Move** columns. Click a move number to open that exact occurrence.
- **Duplicates:** Finds matches with the same played record across formats, filenames, or swapped colors (**Identical files** vs **Same moves**), showing each copy's analysis status, PR, tags, comment, and warnings. Use **Select copies** (keeps oldest) or **Select unanalyzed copies** (keeps the best analyzed and annotated copy in each group) for bulk cleanup.
- **Table customization & Match inspector:** Click column headers to sort, drag header edges to resize, and open **Columns** to toggle optional **Match name**, **Games**, **Format**, **Round**, **Event**, **Location**, **Luck**, **Mode**, or **Comment** columns. Press **I** (or click **Match inspector**) to toggle the resizable right-hand inspector showing metadata, tags, full comment, PR profile, net luck, game-by-game scores, import warnings, and quick actions.
- **Keyboard navigation:** Outside text inputs and modals, use **j** / **k** (or **↓** / **↑**) to focus rows, **Space** to select, **Enter** or double-click to open a match, **⌘A** to select the page, **R** / **⌘R** to refresh, **I** to toggle **Match inspector**, and **Esc** to close panels or clear selection.

### Bulk actions

| Action | Selection | Notes |
| --- | --- | --- |
| **Open match** | 1 match | Opens in Analysis (**Enter**, double-click, or clicking `#id`). |
| **Resume match** | 1 paused/unfinished bot match | Continues the match in Playing. |
| **Edit match details** | 1 match | Edit players, match name, played date, event, round, location, result, scores, PR, comment, and tags. |
| **Edit selected matches** | 2 to 100 matches | Check the fields you want to apply to every selected match. You can also add or remove tags. |
| **Analyze selected matches …** | 1 or more | Queues background analysis with one engine and depth (single-match dialogs offer **Open match when finished** vs **Run in background**); click **Bulk analysis** to open the queue popover with progress, errors, **Cancel job**, **Cancel all**, and **Retry**. |
| **Copy** / **Move** | up to 100 | Copies receive new IDs and retain notes and completed analyses; moves keep IDs (disabled for Engine Duels matches). |
| **Tags** | up to 100 | Batch edit tags across selected matches. |
| **Export** | up to 50 | Export **Original files**, **SGF**, or **XG** (multiple matches download as a ZIP). |
| **Delete** | up to 100 | Skips matches with active analysis jobs; saved positions and flashcards survive. |

> **Novice:** After importing a match, click **Analyze imported (N)** (or **Analyze N unanalyzed…** in the database header) at the default 3-ply. For a single match, choose **Open match when finished** to jump straight to **Statistics**, or **Run in background** and watch progress in the **Bulk analysis** queue popover.
>
> **Pro:** The **ID** column is a stable match number that survives renames and moves. Combine **Position ID** search with **Database**, **Game**, and **Move** to check how often a reference position has appeared across your archive.

Details: [Match databases](../reference/library.md#match-databases) · [Bulk actions and exports](../reference/library.md#bulk-actions-and-exports)

---

## Player database

![Player database with the result table and a selected player profile](images/players.webp)

**Player database** catalogues players from your imported matches and the human side of NeonDojo bot matches. The **Profile** button in the header opens your saved settings presets. [Configuration profiles](settings-and-extras.md#configuration-profiles)

- **Resizable sidebar, search & sort.** Drag the vertical divider to resize the player list (NeonDojo remembers its width). Search by display name or alias, sort by **Player**, **Matches**, or **Games**, or click **New virtual** to create a virtual profile. Duplicate names across platforms display their platform badges underneath. Press Down or Enter in search to open the first result. The sidebar settings button switches to compact rows with last activity and manual PR. The strip at the top keeps **My profile** handy and lets you search additional virtual profiles.
- **Favorites and recent players.** Use the bookmark beside a profile to add it to your favorites. The menu above search also lists the last twelve profiles opened in this session.
- **Sticky header & shortcuts:** The selected profile's header stays pinned while you scroll. Use **Back** / **Forward** (`⌘[` / `⌘]`) to revisit players you opened, `1` / `2` / `3` to switch between **Profile**, **Stats**, and **Insights**, and **Refresh** (`R` / `⌘R`) to reload. Quick actions let you click **Set as my profile** on a virtual profile or **Add to virtual profile …** on an unassigned real profile.
- **Profile** shows aliases or members, rated and eligible match counts, and total, checker and cube PR for each analysis profile. Use **Match details** to compare opponent PR, check the difference and see the event and analysis source. A lower PR is better. Back and Forward remember the tab, filters and page you were using.
- **Export CSV** saves the entire filtered match list on Profile. From Stats or Insights it saves the active report and filters, including the comparison when one is loaded.
- **Merge player profiles** shows which aliases, fields, tags and virtual membership will survive. Check the two platforms and distinct match count before confirming. Use a virtual profile to study several players together while retaining separate identities.
- **Jump from anywhere:** Click either player's name in the **Analysis** header, either **White** or **Black** in **Match database**, either player in the preview in **Positions → All analyzed decisions**, or **Open player profile** in **Study → My recurring mistakes** to open that player directly.
- In **Edit profile**, rename the player, choose a country by name or three-letter code, and enter a year of birth, **Profile PR**, comment, or tags (one per line). The country flag appears next to the player in the directory. Enter Profile PR manually.
- **Entire profile · Analyze …** opens a batch dialog for the eligible matches across all databases. The number excludes queued, running and completed analyses. Check the selection before starting.
- Use **All displayed analyses** next to the tabs to choose an engine and depth for both reports. Only matches with a complete displayed rating for that analysis profile qualify. Switch back to **All displayed analyses** to include imported results.
- Choose **Rolling average** on the PR chart to smooth the lines over 5, 10, 25 or 50 rated points. This preserves the report filters.

### Stats and Insights

![Stats for one player with the record, PR over time, results by match length, rivals, luck and dice](images/players-stats.webp)

![Insights with the radar of loss rates against opponents and the strengths and weaknesses list](images/players-insights.webp)

Open a player or virtual profile and choose **Stats** (`2`) or **Insights** (`3`). Both tabs share one filter bar — **period** (**All time**, **12 months**, **90 days**, **30 days**), **Only matches played without learning aids**, **Database**, **Format** (**All formats**, **Match play**, **Money game**), and **All** / **Last 25** / **Last 50** matches — and remember your choices on this Mac. If the displayed analyses mix native and imported results, a warning badge shows the native/imported split.

- **Stats** uses a two-column desktop layout:
  - **KPIs & PR over time:** Record, win rate, opening rolls won, and **Recent form** (last 10 rated matches vs. career PR), above a single **PR over time** chart with an analysis-profile selector. Click any point (or press **Enter**) to open that match in **Analysis**.
  - **Results by match length & Rivals:** Length rows include an **Analyzed** count alongside record and median loss rates. **Rivals** lists up to 25 frequent opponents with hover tooltips for checker/cube rates and net luck; click a rival to open their profile or click **Compare** (`⇄`) to jump straight into **Insights** comparing against them.
  - **Luck & Dice:** Switch **Luck** between **Per match**, **Per game**, **Per 100 rolls**, and **Cumulative**, check the **Skill vs. luck** outplayed summary, and click any bar to open that match. Luck calculates in the background while the tab is open (**Stop** pauses and keeps saved results). **Dice** lets you view **All**, **Opening rolls**, **Contact**, or **Race**, with **Doubles rate**, **Pip difference (±SE)**, and hover tooltips on all 21 rolls.
- **Insights** pairs scrollable analytics on the left with a live **Decision inspector** docked on the right:
  - **KPIs & Compare with:** Compare overall, checker, and cube loss rates against opponents alongside **Blunder rate** (and blunder share of loss), **Win rate**, **Net luck per match** (with inline **Calculate luck**), and **Analyzed matches**. **Compare with** searches the entire player directory to overlay any other profile across the page.
  - **Hero Radar & Strengths and weaknesses:** The radar covers all six game plans plus **Doubling** and **Taking** (switch between **Capped scale** and **True scale**, and click any spoke to focus). **Strengths and weaknesses** lists all eight categories **By loss rate** (sorted by **PR cost**) or **By impact**, with earlier-vs-recent **Trend** deltas and dimmed `n < 30` small-sample cues.
  - **Checker themes, Coach's notes, Score situations & Cube:** **Checker themes** (including **Bearoff**) and **Coach's notes** show `/100` rates, **PR cost**, and **Trend**. **Match score situations** breaks play down across **Money game**, **DMP**, **Gammon-Go**, **Gammon-Save**, **Trailing**, **Even**, and **Leading**. **Cube decisions** pairs the equity-loss **Cube quadrant** and error table with **Cube stages** (**Initial double**, **Redouble**, **Initial take/pass**, **Redouble take/pass**).
  - **Sticky Decision inspector:** Click any spoke, category, theme, coach's note, or cube error to browse its `#1`–`#20` largest errors on a live board with pip counts, toggle **Showing played** / **Showing best** arrows, open a match, click **Practice**, **Add to deck …**, or **Explore in Positions**.

Loss rates use the PR scale but count every analyzed decision, so they are not the same number as your PR. Insights need analyzed matches; use **Analyze unrated matches …** on the **Profile** tab or the **Analyzed matches** tile first. [Definitions](../reference/library.md#stats-and-insights)

### Aliases, merges, and virtual profiles

A **player profile** is one entry in the player list. It can hold several **aliases**, each with a name and a platform. A **virtual player profile** groups whole player entries and shows their combined match history and performance rating (PR).

The **Aliases** section of a player profile shows the name and platform for each alias. On a virtual profile, **Included player profiles** shows each member with its own aliases underneath.

- Use **Edit profile → Add alias** to register a name and platform for that player. For bot matches, use the NeonDojo platform and the name you play under. If an alias already belongs to another player entry, merge the two entries or add both to a virtual profile.
- Use **Edit profile → Merge player profiles** when two entries should become one. The profile you keep receives the other entry's aliases and matches.
- Use **New virtual profile … → Add member …** to group player entries. Add a player profile once to include all its aliases. If your accounts have separate player entries, you can add each of them as a member. A member's **Part of** link opens its virtual profile.

### A worked example

Alex Rivera is a fictional player. Alex already has one player profile, one virtual player profile, and two saved configuration profiles in the same library.

#### One player entry with three aliases

The player list has an entry named **Alex Rivera**. Its aliases identify the names used in individual matches.

| Platform | Alias | Matches in Alex's library |
|---|---|---:|
| NeonDojo | `Alex` | 0 |
| OpenGammon | `rivera24` | 21 |
| BackgammonGalaxy | `rivera24` | 62 |
| **Total** | | **83** |

Alex uses the same spelling, `rivera24`, on both sites. NeonDojo uses the name and the platform together, so an imported OpenGammon match goes under the OpenGammon alias and a Galaxy match goes under the Galaxy alias. Both aliases point to the same **Alex Rivera** player entry. The **NeonDojo** alias is already registered for future games against the bot. It currently has zero matches.

#### A virtual profile with the same name

The **Virtual profiles** section has another entry named **Alex Rivera**. Its member list contains just one player profile, also called **Alex Rivera**. That member brings all three aliases with it, so both entries show the same **83 matches**. The regular entry shows the aliases and has a **Part of** link. The virtual entry shows the member and has the **My profile** badge because Alex selected it under **Settings → General → My player profile**.

#### The settings preset named Alex

The **Profile** button in the header shows **Alex**, the active configuration preset. In this example, the library has these two presets.

| Configuration profile | Default **Player name** | Analysis engine and depth | Bot engine and depth |
|---|---|---|---|
| **Alex** (active) | `Alex` | GNUbg, 3-ply | NeonGammon, 1-ply |
| **Standard** | Blank | GNUbg, 3-ply | GNUbg, 1-ply |

Under **Alex**, new games start with `Alex` as the default human name. A bot match played with that name is catalogued under the **NeonDojo** alias `Alex` and appears in both **Alex Rivera** entries. The **My player profile** selection is shared by the two presets. With either preset, **My recurring mistakes** in Study and **All analyzed decisions** in Positions preselect the virtual **Alex Rivera**.

### Set My player profile

Select your virtual profile under **Settings → General → My player profile**. Its included players and aliases appear below the choices so you can check the group before clicking **Apply**. The Player database opens the saved virtual profile first, and Study, **My recurring mistakes**, and **All analyzed decisions** start with your player selected.

Completed bot matches count toward PR when played in **Competition** mode without learning aids.

[Player database reference](../reference/library.md#player-database) · [Virtual player profiles reference](../reference/library.md#virtual-player-profiles)

---

[← Study & Flashcards](study.md) · [Next: Extras, Profiles & Settings →](settings-and-extras.md)
