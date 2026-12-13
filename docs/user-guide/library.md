# 4. Library, Positions & Players

Manage all your matches in **Match database**, bookmark or query individual decisions in **Positions**, and track performance trends across online accounts and bot games in **Player database**.

[← Study & Flashcards](study.md) · [Next: Extras, Profiles & Settings →](settings-and-extras.md) · [Full Library, Positions & Players reference](../reference/library.md)

---

## Positions

**Positions** offers two views at the top of the workspace: **Saved positions** and **All analyzed decisions**.

### Saved positions

![Saved positions with filters, the results table and a board preview](images/positions-saved.webp)

Your personal collection of bookmarked decisions added via **Save position** in Analysis. Bookmarked positions retain their full match context, notes, and position analyses even if you later delete the source match.

- **New position** opens the [position editor](../reference/library.md#position-editor) with an empty board. Use **Edit position** in the preview to save a variant of a position you already have.
- **Search & Saved searches:** Filter by text, player on roll, and database, or load a named search from **Saved searches** (use **⋯** to save, delete, or reload searches).
- **More filters:** Grouped into **Match**, **Position**, **Analysis**, and **Tags and comments** (position ID, dice — one die matches either die, a pair matches in either order — score, Crawford, cube, game plan, local analysis, and equity loss). Applied filters appear as removable chips.
- **Show played moves:** Off by default so recorded answers stay hidden while studying.
- **Preview & similar positions:** Select a row (or navigate with arrow keys) for a resizable preview with equity loss, decks, tags, and notes. Press **Enter**, double-click, or click **Open analysis** to jump to the exact occurrence. Click the **Find similar positions** icon beside it to search across your library for the 50 nearest checker boards and practice them with **Practice results** ([Similar positions](../reference/library.md#similar-positions)).
- **Batch actions:** Select up to 200 rows to **Add to deck** or **Remove from collection** (with **Undo**).

### All analyzed decisions

![All analyzed decisions for one player, sorted by equity loss, with a checker-play preview](images/positions-decisions.webp)

Search **every** checker and cube decision of one player across displayed analyses, whether or not you bookmarked the position:

1. Select a **Player** (pre-filled and searched immediately if **My player profile** is set in Settings). Combine database, decision type (checker or cube), error type, equity-loss range, and **More filters** (game plan, away scores, cube value, cube owner).
2. Click **Search decisions** to apply edits. Results start with the largest equity loss (click **Loss** to reverse).
3. Select a row to preview the board and cube context; press **Enter**, double-click, or click **Open in Analysis** to jump directly to the checker or cube decision.
4. Click **Practice results** to drill up to 20 errors from the current page, or **Add to deck** / **Add page to deck** to convert decisions (including cube decisions) into flashcards.

> **Pro:** Combine **More filters** with away scores (for example *2-away / 4-away*) and cube state to build focused drill decks for double-match-point, post-Crawford, or high-cube situations.

Details: [Saved positions and searches](../reference/library.md#saved-positions-and-searches)

---

## Match database

**Match database** stores your matches in named collections inside the active SQLite library.

![Match database with numbered areas](images/database-list.webp)

| # | Area | Purpose |
| --- | --- | --- |
| 1 | **Import match**, **Import folder** & destination | Import individual files or an entire directory tree recursively into the collection selected beside **Into:**. |
| 2 | **Databases** | Filter by collection or view **All databases**. Click **+** to create a new collection. |
| 3 | **Search** | Quick search by player, filename, display name, event, round, tags, or comments. |
| 4 | **Filters / Notes / Position ID / Duplicates** | Expandable panels for advanced filters, annotation search, exact GNUbg Position ID search, and duplicate detection. |
| 5 | **Actions** | Toolbar for single-match and bulk actions on selected rows. |
| 6 | **Match table** | Sortable, resizable, customizable columns showing PR, score, play mode, dates, event, analysis status, and tags. |

### System and custom databases

NeonDojo automatically provides four protected system databases:

| Database | Contents |
| --- | --- |
| **Unsorted** | Imports without another target, plus Two Humans matches |
| **Bot Matches** | Matches played against an engine in **Playing** |
| **Paused Matches** | Paused play sessions ready to resume |
| **Engine Duels** | Completed matches and cubeless money blocks from [Engine duels](settings-and-extras.md#engine-duels) |

Create, rename, describe, or delete your own databases freely. **Empty database** clears *Unsorted*, *Bot Matches*, or *Engine Duels* after confirmation while preserving bookmarked positions, flashcards, and review history.

### Importing

Import via **Import match**, **Import folder** (⌘⇧O, scans subfolders in the background), **⌘O**, or by dragging files/folders onto the Analysis welcome screen or Library window.

- **Supported formats** (up to 16 MiB per file): **XG** (eXtreme Gammon XG2 v24–40), **MAT** and `.txt` match transcripts (converted via GNUbg), **SGF** (GNUbg), **BGF** (BGBlitz 1.0), and **OGXM** (HedgeHog v2).
- **Imported analyses:** Existing XG, GNUbg SGF, BGBlitz, and OGXM evaluations are preserved as *imported analysis* with their original units and depths.
- **Irregularities & import notes:** Transcribed XG and MAT files with recoverable issues (such as a MAT illegal move, score mismatch, unfinished game, or mid-game XG start) are imported with read-only **Import notes** recorded on the match and a warning icon next to PR in the match list.

Details: [Import formats](../reference/library.md#import-formats)

### Search and filters

![Match database with the advanced filter panel expanded](images/database-filters.webp)

- **Filters:** Combine player, match name, event, round, played/import date range (`YYYY-MM-DD`, German `D.M.YYYY`, or English `M/D/YYYY`), tag, comment, match/money type, result, and match length range.
- **Notes:** Search tags and comments (free text 3–200 characters) across all notes, matches, or positions.
- **Position ID:** Lists every exact occurrence of a 14-character GNUbg Position ID with **Database**, **Game**, and **Move** columns. Click a move number to open that exact occurrence.
- **Duplicates:** Finds matches with the same played record across formats, filenames, or swapped colors (**Identical files** vs **Same moves**). **Select copies** selects all but the oldest match in each group (up to 100) for bulk cleanup.
- **Table customization:** Click column headers to sort, drag header edges to resize, and open **Columns** to show, hide, reorder, or reset column widths.

### Bulk actions

| Action | Selection | Notes |
| --- | --- | --- |
| **Open match** | 1 match | Opens in Analysis (**Enter** or double-click). |
| **Resume match** | 1 paused/unfinished bot match | Continues the match in Playing. |
| **Edit match details** | 1 match | Edit players, match name, played date, event, round, location, result, scores, PR, comment, and tags. |
| **Edit selected matches** | 2 to 100 matches | Check the fields you want to apply to every selected match. You can also add or remove tags. |
| **Analyze selected matches …** | 1 or more | Queues background analysis with one engine and depth; **Bulk analysis** tracks progress. |
| **Copy** / **Move** | up to 100 | Copies receive new IDs and retain notes and completed analyses; moves keep IDs. |
| **Tags** | up to 100 | Batch edit tags across selected matches. |
| **Export** | up to 50 | Export **Original files**, **SGF**, or **XG** (multiple matches download as a ZIP). |
| **Delete** | up to 100 | Skips matches with active analysis jobs; saved positions and flashcards survive. |

> **Novice:** After importing a match, select it and choose **Analyze selected matches …** at the default 3-ply. Keep the dialog open to jump straight to **Statistics** when it finishes, or close it to let it run in the background.
>
> **Pro:** The **ID** column is a stable match number that survives renames and moves. Combine **Position ID** search with **Database**, **Game**, and **Move** to check how often a reference position has appeared across your archive.

Details: [Match databases](../reference/library.md#match-databases) · [Bulk actions and exports](../reference/library.md#bulk-actions-and-exports)

---

## Player database

![Player database with the result table and a selected player profile](images/players.webp)

**Player database** catalogues players from your imported matches and the human side of NeonDojo bot matches. The **Profile** button in the header opens your saved settings presets. [Configuration profiles](settings-and-extras.md#configuration-profiles)

- **Resizable sidebar, search & sort.** Drag the vertical divider to resize the player list (NeonDojo remembers its width). Search by display name or alias, sort by **Player**, **Matches**, or **Games**, or click **New virtual** to create a virtual profile. Duplicate names across platforms display their platform badges underneath. Once you have at least one virtual profile, a **Virtual profiles** strip appears at the top for one-click access.
- **Sticky header & shortcuts:** The selected profile's header stays pinned while you scroll. Use **Back** / **Forward** (`⌘[` / `⌘]`) to revisit players you opened, `1` / `2` / `3` to switch between **Profile**, **Stats**, and **Insights**, and **Refresh** (`R` / `⌘R`) to reload. Quick actions let you click **Set as my profile** on a virtual profile or **Add to virtual profile …** on an unassigned real profile.
- **Profile tab:** Shows known aliases or included members, overall/checker/cube **PR** per analysis profile, and the paginated match history.
- **Jump from anywhere:** Click a player's name in the **Analysis** header, the **Black** column of **Match database**, the preview in **Positions → All analyzed decisions**, or **Open player profile** in **Study → My recurring mistakes** to open that player directly.
- In **Edit profile**, rename the player, choose a country by name or three-letter code, and enter a year of birth, **Profile PR**, comment, or tags (one per line). The country flag appears next to the player in the directory. Enter Profile PR manually.
- **Analyze unrated matches …:** Finds every eligible match of the player that still lacks a PR and opens the batch analysis dialog right inside **Player database**.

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
