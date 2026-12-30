# Match library, positions and players

Start with [the library walkthrough](../user-guide/library.md) if you have
a file or a diagram. Three searches answer different questions.

| I am looking for… | Where to look |
| --- | --- |
| A recorded game | [Match database](#filtering-and-navigating-matches) searches recordings, including those without analysis. |
| A board I kept or created | [Saved positions](#saved-positions-bookmarked-collection) includes bookmarks and setups from the [position editor](#position-editor). |
| A decision I never bookmarked | [All analyzed decisions](#all-analyzed-decisions) searches evaluated games. Use [Similar positions](#similar-positions) for boards with a related structure. |

Keep both the checker layout and the game context when comparing positions.
The same board can call for different plays at different scores. If your
games appear under several names, [combine them in a virtual profile](#virtual-player-profiles).

Click a sortable column heading to sort, then click again to reverse the order. Drag the right edge of a heading to resize the column. Where available, use **Columns** to choose which columns to show. NeonDojo remembers column widths and sort orders locally on this Mac.

Use **Rows per page** below the match table, Player Directory, player match list, Saved Positions, or analyzed-decision results to choose **50**, **75**, or **100**. Each table starts at **50** and remembers its own setting on this Mac. Changing the size returns to page 1 with the current filters and any checked rows still selected.

---

## Choosing a library

An app in `/Applications` or `~/Applications` opens its saved library on startup.
Use **File → Library File…** to change it. Other builds show **Choose Library**
first, with **Development library** selected. Check the build and commit at
the top of the dialog, then check the path and schema beside each library.

- **Create and Open** creates a missing development library. **New Library…**
  lets you choose a new file elsewhere.
- **Open Other…** adds a file to the dialog for inspection. Select **Open** to
  switch. A newer schema needs a newer build. If the file is in use, the row
  shows the owning process ID. Quit that instance and choose **Refresh**.
- **Open a Copy…** saves a separate, verified SQLite file and switches to it.
  The copy includes committed changes in the active library, even when it is
  open. Later edits in the two files stay separate.
- **Remember my choice for this build** lets a local build reopen the selected
  file next time. Clear the checkbox and select **Open** to ask again. Local
  selections leave the installed app’s saved path alone. Each local build
  remembers its own choice, so switching checkouts preserves both defaults.

When a library needs a newer schema, **Upgrade and Open** changes the selected
file after saving a snapshot. Older builds may then be unable to open it.
Choose **Upgrade and Open Copy…** to change only a new copy. In automated
runs, `--main-library` selects a path for one launch and permits upgrades
without a prompt.

## Match databases

**Match database** organizes named collections inside the active SQLite library in a resizable left sidebar (persisted in `ui-state.json`, resettable via **View → Reset Pane Widths**) grouped into **All databases**, **Smart collections**, **Collections**, and **System**. Use **Toggle collections** to hide the sidebar. The bar beside each collection shows the share of matches with imported analysis values or a completed whole-match job. **Analyze N unanalyzed…** counts eligible matches. It excludes paused and unfinished competition matches, matches with imported checker or cube values, and those with a queued, running or completed whole-match job for the current source revision. With filters applied, **Analyze eligible results…** prepares the distinct eligible matches across all pages. Confirm the count, engine and depth before starting. The **Into:** destination selector beside **Import match** defaults to the active collection if importable, otherwise **Unsorted** (up to 4 collections show as radio buttons; 5+ use a searchable dropdown).

- **Single vs multi-file & folder import:**
  - Importing a single file opens the match directly in **Analysis** (importing a duplicate opens the existing match).
  - Multi-file and **Import folder** (⌘⇧O, or dropping a folder on the Library or Analysis welcome panel) scan folders recursively in the background in natural path order, skipping hidden files (such as macOS `._*`) and unsupported extensions, validating each file individually, and showing live per-file counts with **All**, **Failed**, **Warnings**, and **Duplicates** filter chips plus **Analyze imported (N)**. Empty databases show a direct **Import** call to action. **Stop import** finishes the current file and stops cleanly.
- **Smart collections:** Save the active filter set and database scope via **Save filter…** to create a named **Smart collection** in the sidebar (stored separately from Saved Positions and Decision Searches; click to apply or delete directly from the sidebar).
- **System databases (protected from deletion; editable descriptions):**
  - **Unsorted** — default import destination and Two Humans matches
  - **Bot Matches** — archived live matches played against an engine
  - **Paused Matches** — resumable paused play sessions
  - **Engine Duels** — archived completed engine-vs.-engine matches and cubeless money blocks. **Engine Duels** is read-only for membership: it cannot be chosen as an import, copy, or move destination, and **Copy** / **Move** are disabled for Engine Duels selections (while **Delete** and **Empty database** remain available).
- **Custom databases & Empty database:** Create, describe, rename, and delete custom collections freely. **Empty database** (available for *Unsorted*, *Bot Matches*, and *Engine Duels*) requires confirmation, rejects if any match has an active analysis job, and preserves bookmarked positions, notes, flashcards, and review history.
- **Returning to an older build.** Before saving a Smart collection, a Decision Search, or a position filter with an away score, use [Export backup](extras.md#database-backup) if you might return to a build without these features. These filters use new JSON fields in the existing SQLite schema. Older builds can fail to load the entire Saved Positions filter list when even one such filter exists. No automatic migration snapshot is created for this change. For rollback, keep a separate backup of your current work and restore the earlier snapshot. The earlier snapshot contains only changes made before its export.
- **Pre-upgrade library snapshots:** When opening an older main library schema for the first time, NeonDojo writes a `NeonDojo-before-v…-to-v…-….neondojo-sqlite` snapshot beside the file before migrating (aborting if the snapshot cannot be written). Older builds cannot open an upgraded library; open a separate copy of the pre-upgrade snapshot if you need to run an older build.

### Filtering and navigating matches

- Sorting applies across all matching rows before pagination. Names sort case-insensitively with Unicode folding. IDs, PR, scores, positions, games, rounds, net luck, and moves sort numerically. Missing values sort last.
- Quick search matches players, filenames, display names, events, rounds, tags, and comments. Expandable panels (**Filters**, **Notes**, **Position ID**, **Duplicates**) toggle cleanly while keeping inputs, and applied filters stay visible as removable chips. One-click quick toolbar pills filter immediately for **Not analysed**, **With warnings**, and **PR ≥ 8.0**. Unapplied filter edits show an **Unapplied changes** cue with inline validation for match-point and PR bounds until you run **Search matches**.
- **Advanced filters** (responsive grid) include player, match name, event, location, round, played or imported dates, tag, comment, match type, result, match-point range, **Analysis** status (*Not analysed*, *Imported*, *Partial*, *Completed*, *Failed*, *Active*), **Warnings** (*With warnings* / *No warnings*), **Format** (*XG*, *MAT*, *SGF*, *BGF*), and **Min PR** / **Max PR**. Enter a four-digit year with the month and day in `YYYY-MM-DD`, `M/D/YYYY` or `D.M.YYYY` format. Invalid dates show an inline note and are excluded from the search. A match with only a year recorded appears in played-date ranges that overlap that year.
- **Exact Position ID search:** Lists every occurrence as its own row with **Database**, **Game**, and **Move** columns (clicking the move number opens that exact occurrence; checkboxes still select the parent match once).
- **Keyboard shortcuts (`Match database`):** Outside text inputs and modals, **j** / **k** (or **↓** / **↑**) move row focus, **Space** toggles row selection, **Enter** (or double-click) opens the focused match in **Analysis**, **⌘A** selects the current page, **R** / **⌘R** refreshes, **I** toggles the **Match inspector**, and **Esc** closes open search panels or clears the selection.

### Review workflow

- Choose **My profile** to use the virtual profile configured as yours. Right-click a match and choose **Filter by player** for an exact catalogued player. The PR range applies to that player's side. **Player won** and **Player lost** require a completed result with a known score and exactly one side belonging to the profile. A saved collection retains the profile ID.
- Apply **Review**, a rolling import window of 7, 30 or 90 UTC calendar days, **Analysis engine**, **Minimum ply**, or **Min. decision loss**. Engine and depth refer to the selected native analysis. The loss filter uses recorded decisions from the decision index across both sides. Changing the page size leaves unapplied text edits intact.
- In the inspector, row menu or **Selection & study**, mark a match **New**, **Reviewing**, **Reviewed** or **Revisit**. Save a filtered collection to return to a review queue. Library schema v18 stores this state separately from notes and card schedules. Existing matches and new copies start as **New**. A move preserves the state.
- **Insights** summarizes the current search across all pages. Each match counts once, including in position searches. View analysis statuses, the six latest months with imports, and the five most frequent participant names. Under a player filter, only names on the opposing side count. This view does not average PR across engines or depths.
- **Selection & study** shows checked matches across pages with scores, PR, profiles, luck, analysis, tags and review state. Choose **Compare losses** to fetch coverage and checker and cube loss by player for the selected analyses. Only complete results contribute whole-match totals. Uncheck any row to remove it. Enter a name and choose **Create deck** to use the existing Study suggestions for both sides, up to 10 native mistakes per match at a normalized equity loss of at least 0.040. Existing cards share their review schedule. The deck is created first and can be empty. Check the added, skipped and failed counts after the operation.
- Stop preparation to discard a pending bulk preview. During submission, **Stop adding jobs** finishes the current request and leaves accepted jobs in the queue. Retry unsubmitted or failed matches from the dialog.

See the [Match database review](https://github.com/HendrikReh/neondojo/blob/main/docs/review/match-database.md) for the assessment and performance experiments.

### Duplicate match finder

**Duplicates** groups matches with identical played records across the selected database or **All databases** (excluding **Paused Matches** and deleted-source position contexts):

- **Definition:** Same match length and identical sequence of checker decisions (board, dice pair regardless of order, cube value/owner, Crawford, score from player-on-roll perspective) across every game — independent of format (MAT/SGF/XG), filename, player names, metadata, notes, or swapped White/Black labels.
- **Identical files** vs **Same moves:** Distinguishes byte-identical source files (e.g. across two databases) from differing files encoding the same match. Each copy displays its analysis status, PR, tags, comment, and import warnings so you can tell which copy to keep.
- **Cleanup:** Groups sort oldest-first by **ID** (50 groups per page, up to 50 matches per group). **Select copies** selects every match except the oldest in each listed group (up to 100); **Keep best copy** replaces the selection with the other copies on this page, up to 100. The **Keep** badge identifies the preferred copy by analysis status, then presence of tags or a comment, then absence of warnings, then original order. Other copies may also contain analysis and notes. Check **Selection & study** and the confirmation list before deleting.

### Table and metadata

- **Columns** saves **Custom**, **Review** and **Organize** layouts independently on this Mac, including order, widths, visibility and sort. The leading selection and ID columns stay pinned in the standard order. Default widths adapt to the available space. In the default layout, opening the inspector on a narrow table temporarily hides the secondary date, position count and tags. Sort fields and manually resized columns stay visible. Click **More columns** to restore the full set. Click **PR ≥** to cycle between 5, 8, 12 and off. **Luck bars** shows a signed bar per side, capped at one unit. The numbers retain their original values.
- The inspector shows each game's starting score and the recorded score after play. A dash means no result was recorded. **Cr** marks Crawford. A game's Δ gives combined normalized checker and cube loss for both sides when complete. The selected analysis supplies the engine, recorded depth and coverage. Whole-match losses require complete coverage. Click a game or one of the largest three errors to open the corresponding decision in Analysis.

- **Columns & layout.** The grid shows match IDs, clickable **White** and **Black** player links (opening exact player profiles in **Player database**; double-click, `#id`, or **Enter** opens the match in **Analysis**), PR (with analysis-profile tooltips), scores, match length, dates, positions, analysis status (with clickable **Study report** badges when a report exists), and tags. **Mode** is hidden by default and auto-shown in **Bot Matches** and **Paused Matches**. Enable optional **Match name**, **Games**, **Format**, **Round**, **Event**, **Location**, **Luck** (signed net luck per side), or **Comment** columns under **Columns**. Adjust column widths with `+` and `−` or use **Reset column widths**. Hover over clipped cells to read the full text. Live job updates refresh visible rows automatically. IDs survive moves and renames, and copies get new IDs.
- **Match inspector:** Toggle the resizable right-hand **Match inspector** from the toolbar or with **I** (persisted width, resettable via **View → Reset Pane Widths**) to view metadata, tags, full comment, PR profile, net luck, game-by-game score breakdown (**Games**), import warnings, and one-click actions without leaving the match list.
- **Analysis status.** **Completed** uses the success color, **Imported** is blue, and **Not analysed** is orange. A failed batch job takes priority and displays in the error color.
- **Edit match details** lets you change the match name, players, played date, event, round, location, result, scores, PR, comment, and tags. For **Played on**, enter a four-digit year such as `1998` or a full date in `YYYY-MM-DD` format. The tag editor uses the same searchable cloud as **Edit position tags**. Click tags to select or deselect them, type one tag per line, or use **Clear tags** to empty the field. **Save** checks the current versions of the match and its notes. Reopen the editor if either changed while you were editing. Finish live matches before editing their players or result. XG and BGF imports use the source event, played date, round, and location when supplied, and the score after the last completed game.
- **PR and Partial status.** Match database calculates **PR** from a complete whole-match analysis (`500 × normalized equity loss / (unforced checker decisions + close or actual cube decisions)`). **NeonDojo PR v1** counts distinct legal end boards before search pruning to identify unforced plays for NeonGammon and PureTD. A no-double counts if the best equity minus the lesser of double/take equity and 1 is below 0.16. GNUbg supplies its own statistics. Compare ratings within the same engine, depth and method. Game-only analyses, matches with skipped games or moves, and whole-match analyses with unevaluated decisions show **Partial** and have no calculated PR. For example, PureTD leaves doubles with a dead cube unevaluated.
- **White PR override** and **Black PR override** set the displayed PR on eligible matches. An asterisk and tooltip identify an override. Import warnings appear in the analysis column. Clear it to display calculated PR again. Player statistics continue to use rated analysis.

### Bulk actions and exports

Select matches with the checkboxes (or **Space** / **⌘A**) to show the docked bottom selection bar (leaving table row positions undisturbed). Select one match for **Open match**, **Resume match**, or **Edit match details**. With several matches selected, choose **Edit selected matches** to edit them together. Choose **Tags** in the selection bar to edit tags on their own. With one match selected, the tag editor starts with its current tags. With several matches selected, use the separate **Add tags** and **Remove tags** clouds.

- **Edit selected matches** applies the checked fields to every selected match. A blank checked field clears its value. Use the separate tag clouds for **Add tags** and **Remove tags**, or type one tag per line. **Save** applies the whole edit in one transaction.
- Most actions support up to 100 matches. Exports support up to 50 matches and 64 MiB of combined source data.
- **Analyze selected matches … & Bulk analysis queue:** Submits one background job per eligible match at a chosen engine and depth; single-match dialogs offer **Open match when finished** vs **Run in background**. Click **Bulk analysis** in the toolbar to open the **Bulk analysis queue** popover with per-job progress, error details, **Cancel job**, **Cancel all**, and **Retry** across restarts.
- **Copy, Move & Delete behavior:**
  - **Copy** creates independent IDs and retains PR overrides, tags, comments, and completed analyses. Active jobs and review history stay with the original match. A Competition match that is still being played cannot be copied; finish it first. Engine Duels matches cannot be copied or moved.
  - **Move** preserves IDs and skips duplicate hashes already present in the target collection without losing either copy. Engine Duels matches cannot be moved.
  - **Delete** requires confirmation, skips matches with active jobs, preserves bookmarked positions/flashcards, and closes the match cleanly in **Analysis** if open (moves and metadata edits update an open Analysis view in place).
  - **Per-match outcomes:** Copy, Move, Tags, and Delete commit per match; if an error interrupts a batch, completed items remain saved while failed and untouched items stay selected for retry.
- **Export (`Original files`, `SGF`, `XG`):** Available from Library or **File → Export Current Match…** in Analysis (multiple matches bundle into a ZIP). **XG** exports XG2 v30 moves, rules, scores, and metadata without analyses or notes (marking edited starts/setups as XG does); for imported XG matches, **Original files** returns the original file with its XG analysis. Use [Database backup](extras.md#database-backup) for complete library backups including notes and study history.

### Manage tags

Open **Manage Tags** above the Match database or Saved Positions table. Both use the same tag catalog. It starts with backgammon terms such as `holding game`, `bearoff`, `cube`, `rollout`, and `study`. Create tags here or enter them when editing a match or position. NeonDojo saves tag names in lowercase.

Search the tag cloud by name, sort by usage, or show unused tags. The number beside each tag counts the notes that use it. Click a tag to rename it or assign one of the eight colors. The color follows the tag across matches and positions and survives renames. **Rename tag** updates existing assignments. Right-click a tag in **Manage Tags** and choose **Delete tag**. The confirmation shows how many records use it. Confirm to remove the tag from the catalog and those records.

---

## Import formats

Each imported file has a **32 MiB** size limit (**16 MiB** for `.bgf` and `.ogxm`) and is deduplicated within a database by SHA-256 hash. Original file, canonical SGF, resolved import warnings, and normalized positions commit atomically in one SQLite write transaction.

| Format | Support |
| --- | --- |
| `.mat` | NeonDojo converts the transcript to SGF, normalizes resignation lines and expands compound bear-off moves, then replays and validates full history. Match date comes only from an `EventDate` header. |
| `.txt` | Plain-text MAT transcripts (optional leading title box supported); uses the `.mat` pipeline and stores as MAT. Non-MAT text files are rejected. |
| `.sgf` | Native Rust UTF-8 parser supporting multi-game files, setup positions, cube actions, Crawford/Jacoby, escapes, and move reconstruction (rejects ambiguous variation trees). |
| `.xg` | Native Rust XG2 decoder (versions 24–40) validating RichGame container, CRC, bounded Zlib decompression, compact notation, open money sessions, and full board replay. Retains source analyses and rollout streams. |
| `.bgf` | Native Rust BGBlitz BGF 1.0 decoder (JSON header + JSON/Smile payload, optional Gzip) preserving moves, forced passes, cube actions, capped cubes, cubeless games, and supported source analysis. |
| `.ogxm` | Native Rust HedgeHog OGXM v2 importer (validating CRC32/SHA-256 digests) preserving moves, metadata, and source evaluations (legacy zero placeholders show as **Not evaluated**). |

### Recoverable irregularities (Import notes)

- **XG:** Recovers from XG-marked illegal played moves (continuing from XG's stored post-move board without storing that move as a decision), games starting mid-game from a recorded setup position, and unfinished games followed by a new game header.
- **MAT / `.txt`:** Recovers from illegal/unreadable moves (ending that game before the bad move while keeping earlier moves and subsequent games), header score mismatches (adopting the header score), and unfinished games. Rejects files with no legal checker moves, unreadable headers, more than 20 errored games, or a recovery timeout of 60 seconds.
- All resolved issues save permanently as read-only **Import notes** on the match (visible in **Analysis → Notes**, counted in the header, and flagged beside PR in the Match database).
- **Strictly rejected:** XG1, mid-game XG edits, automatic/unanswered doubles, beavers/raccoons/variants, OGXM v1 / `.ogxms` streams, and unsupported BGF variants or custom setups. [Import fixtures and format references](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/README.md)

---

## Saved positions and searches

The **Positions** workspace hosts **Saved positions** (`1`), **All analyzed decisions** (`2`), and **Similar positions** (`3`) with **New position** (`N`) in the header bar, a shared draggable preview divider persisted locally in `ui-state.json` (resettable via double-click, **Enter**, or **View → Reset Pane Widths**), and live refresh on analysis, library, or annotation updates. Outside text inputs and modals, use **1** / **2** / **3** to switch sub-views, **j** / **k** / **↑** / **↓** / **Home** / **End** to move through rows, **Space** to toggle selection, **Enter** or double-click to open in **Analysis**, **R** / **⌘R** to refresh, **N** to open the Position editor, **B** to toggle the **Save position** bookmark, and **⌘F** to focus the active sub-view's search field.

### Review and practice controls

- **Hide answers** applies across all three tabs for the current session. It conceals played moves, best plays, equity losses, coaching, tags and notes. Saved positions use match order, decisions use move order and similar positions use distance order. **Reveal this decision** shows only the current preview. Moving to a different row hides the answer again. Your explicit filters still apply.
- **Pin** (**C**) keeps the highlighted position as a reference while you browse. Choose **Compare** to view both initial boards side by side. Rings mark changed points and bars on both boards. The text uses the mover’s numbering and includes changes in the bear-off tray. Compare the roll, away scores, cube value and cube owner separately. Use **Unpin** to clear the reference.
- **Practice one** (**P**) starts a drill for the highlighted decision, independent of checkboxes. Saved and similar positions need a checker roll. In **All analyzed decisions**, the decision must support practice.
- **Collections** opens saved searches from both Saved positions and All analyzed decisions. Each selection runs the saved criteria against the current library. Relative periods move with the date.
- **Review history** uses the position and match IDs, decision type and cube rules to find the shared study card across decks. It shows the due date, review count, FSRS stability and difficulty and up to ten recent ratings. Practice **score variants** on a cube card or choose **Edit score in a copy** for a stored checker position. Saving an edited position leaves the source intact.
- Check rows across pages to select up to 200 decisions. The toolbar reports how many checks are on other pages. Applying a different search clears the set. **Analyze selected** shows the number of distinct checker positions with a roll. Confirm the engine and depth, then choose **Start analysis**. The batch runs one job at a time and stops on failure. **Stop analysis** leaves completed results and independently started jobs in place.

### Saved positions (bookmarked collection)

Bookmark checker decisions with **Save position** (**B**) in Analysis. Bookmarked positions retain player, dice, score, cube, notes, and position analyses even if their source match or database is deleted (full match/game analysis and original-file export still require the source match).

- **Filters & Saved searches:** Compact single-row filter bar plus **More filters** covering text, player on roll, database, exact GNUbg Position ID, roll (one die matches either die; pair matches either order), **Raw score** / **Away score** toggle (**Player away** / **Opponent away**), Crawford, cube value, game plan, local analysis, tags/comments, and equity loss (press **Enter** in any filter input to apply). **Show played moves** starts off. Use **Hide answers** to conceal other solution hints too. Store filter + sort definitions under **Saved searches** (hidden when empty; **Undo** after delete).
- **Preview & bulk transfer:** Resizable right-hand preview displays board, loss, decks, tags, localized note scopes (**Match**, **Game**, **Position**), expandable source details, and a unified single-row action bar. Choose **Edit position tags** to toggle tags in the searchable tag cloud or enter new tags inline. Select up to 200 positions across pages to **Add to deck** (decks hold up to 1,000 cards; equivalent decisions share FSRS review history across decks) or **Remove from collection** (with **Undo**).

### Position editor

Use **New position** (**N**) in the **Positions** header bar to start with an empty board. Drag a checker to an empty point, a stack of the same color, its half of the bar, or its bear-off tray. Drag from the tray to put a checker back on the board. Choose **White** (**1** / **W**), **Black** (**2** / **B**), or **Remove** (**3** / **X**, or right-click) to edit points or the bar. Use **Starting position**, **Swap colors**, quick study **Templates** (**Bearoff**, **Holding**, **Backgame**), **Undo** (`⌘Z`), or **Redo** (`⌘⇧Z`) to build setups rapidly.

Set the player on roll, dice, match length and scores, and cube rules for the position. Enter `0` for the match length for money play. Leave the dice field blank for a position before the roll. **Save and open** adds the result to **Saved positions** and opens it in **Analysis**. **Save & stay** saves the entry and keeps the editor open for creating multiple setups.

To load or copy standard IDs, paste a 14-character **GNUbg Position ID** (choosing the player **On roll** first), a combined **`PositionID:MatchID`**, or an **`XGID=…`** string and click **Load board** or press **Enter**. **Copy GNUbg ID** and **Copy XGID** export the current setup in either format. **Undo** restores the previous board.

Choose **Edit position** in the saved-position or decision preview, or use the pencil button above the board in **Analysis**, to start from an existing position. **Save variant and open** gives the edited setup its own saved entry. Notes and analyses stay with their original position.

### All analyzed decisions

Search every checker and cube decision across displayed analyses — either for a single player or across **All players** — without bookmarking them first:

- Preselects and auto-searches **My player profile** when configured (or receives a search preset from **Players → Insights → Explore in Positions** and **Study → My recurring mistakes → Explore in Positions**, displaying every active criterion as a removable chip).
- Compact two-row filter bar combines database, player (**All players** or a specific player), coupled decision/error kind radios, quick equity-loss chips (**All ≥ 0**, **Error ≥ …**, **Blunder ≥ …**), and **More filters** (with an active-count badge) covering **Game plan**, **Theme** (including **Bearoff**), **Coach's note**, **Score situation**, **Cube stage** (*Initial double*, *Redouble*, *Initial take/pass*, *Redouble take/pass*), **Period**, **Crawford** (*Crawford* / *Non-Crawford*), **Only matches played without learning aids**, away scores, cube value, and cube owner. Press **Enter** or click **Search decisions** to run; save, update, or delete named presets under **Saved searches** (stored separately from Saved Positions searches).
- Results read from the maintained decision index in loss order by default (snapshot-consistent page + total, up to offset 1,000,000) with compact formatting (`G.D`, away scores, cube owner, engine/depth) and optional **Game plan**, **Theme**, and **Played on** columns under **Columns** (sortable by **Dice**, **Loss**, **Game plan**, **Theme**, and **Played on**).
- **Preview & actions:** The resizable preview shows interactive **Showing best** / **Showing played** board arrows alongside **Initial** / **Arrows** / **Final** views, theme and coach's-note pills, clickable player links, **Find similar positions**, and **Edit position**. Press **Enter** / double-click / **Open in Analysis** to jump straight to Checker or Cube. Select up to 200 rows (with checkboxes or **Space**) for **Practice selected (N)** and **Add selected (N)**, or use **Practice results** and **Add page to deck**. Practice takes up to 20 eligible decisions in selection order, or in page order with no checks.
- With the results table focused, use **←** for played, **→** for best and **V** to cycle initial, arrows and final views. The preview identifies the displayed source and depth. Choose **Changed points** to mark where the two resulting boards differ. The comparison shows best minus played for opponent hitting rolls out of 36, blots, made points, the longest block of consecutive made points, anchors on points 19–24 and home builders. The builder count includes spare checkers on made points within one die of an unmade home point containing at most one opposing checker. This geometric measure does not predict engine equity. The loss bar reaches its maximum at 0.200. The number gives the exact displayed loss.
- Choose one player and run the search to enable **Patterns**. It groups mistakes by game plan and error type and reports decisions, matches, summed loss and match coverage. It uses the applied database, player, minimum loss and assistance criteria over all dates. Selecting a group opens that search with the group’s criteria.

---

## Similar positions

Use **Find similar positions** (**S**) on a stored checker position or open **Similar positions** (**3**) and use **Search by ID**. Paste a 14-character GNUbg Position ID to search all available occurrences in the library, including ones without bookmarks. Paste `PositionID:MatchID` to require both IDs. Choose among repeated occurrences by match, game, move, dice, score and cube. **More occurrences** advances through the results.

If there is no occurrence, the pasted position becomes a temporary target. You can also choose **Pasted position** from the occurrence picker. Only a combined ID provides score and cube context. A dice filter needs an actual roll. Searching a temporary target leaves the library unchanged.

The nearest 50 checker boards appear 25 per page. Header sorting, arrow keys and practice follow the same order. **Change target** returns to the ID field. **Back** (**⌘[**) returns to the originating tab.

- **Distance metric:** Minimum checker-pip displacement needed to transform one board into the other (from the player-on-roll perspective, so color-reversed identical positions have distance `0`; bar and borne-off checkers count at full distance). Uses a pip-band index to return exact top-50 results without scanning the entire library.
- **Preview & navigation:** Step rows with **j** / **k** / **↑** / **↓**, double-click or press **Enter** to open in **Analysis**, resize the shared preview divider, toggle **Match** vs **Target** boards in the preview, toggle **Save position** (**B**), or click **Add to deck**.
- **Default exclusions:** Excludes the source match, its copies, byte-identical imports, and all unfinished Competition matches.
- **Combinable filter toggles:**

| Option | Effect |
| --- | --- |
| **Same dice** | Keeps occurrences with the same unordered dice pair. |
| **Same match score** | Keeps same match length, mover-perspective score, and Crawford state (becomes **Money games only** for money-game sources). |
| **Same cube value and owner** | Keeps same cube value and mover-relative cube ownership. |
| **Include current match** | Includes the source match and its copies. |

### Practice similar positions

Click **Practice results** to drill the checker positions with rolls in the current list order.

- Play a complete legal checker move and click **Check my move**. NeonDojo grades it with the configured analysis engine from **Settings → Analysis**, capped at **3-ply for GNUbg and PureTD** or **2-ply for NeonGammon** (failing closed if that engine is unavailable; forced passes require no engine). Scoring leaves displayed match analyses unchanged.
- **Reveal answer** displays the best play from the match's displayed analysis without scoring. After checking, switch **Your move** / **Best play** arrows on the board.
- **Next** / **Finish** advances (becomes **Skip position** while a check is running). At round end, **Retry missed moves** re-drills every scored move that lost equity.
- Rounds with at least one scored move save a summary (timestamp, positions, scored moves, losses, total loss, retry flag) under **Study → Practice history** with a rolling-average chart (5 / 10 / 20 rounds, excluding retries). If saving is interrupted, **Retry save** stays enabled to resubmit safely.

---

## Player database

Catalogues every player from imported matches and the human side of NeonDojo bot matches (platform `neondojo`; bot opponents have no profile).

Each **player profile** has a display name and may have several **aliases**. An alias pairs a name with its source platform. Matches linked to any of the profile's aliases appear together, and the same handle can identify different players on different platforms.

- **Sidebar, search & sort:** The resizable left sidebar (220–380 px, default 260 px, persisted on this Mac) lists players with search by display name or alias, sort by **Player**, **Matches**, or **Games** (default: most matches first), a **New virtual** action in its header, and pagination. Duplicate display names across platforms show their platform badges underneath. Drag the divider or focus it with Tab and use Left/Right (Shift for larger steps), Home/End, or Enter/double-click to reset.
- Use **Down** or **Enter** in search to open the first result and move into the list. Up, Down, Home and End then change selection. The sidebar settings button switches to compact rows showing match count, manual PR when available and the last played date. Missing dates use the local import date.
- **Favorites and recent players** searches pinned profiles and the last twelve profiles opened in this session. Use the bookmark beside a profile to pin or unpin it on this Mac. Pins store only IDs and resolve against the open library. The strip above the sidebar gives **My profile** priority. **Find virtual profile** searches the complete list when there are multiple groups.
- **Sticky detail header & shortcuts:** Pinned above scrolling content, row 1 holds **Back** / **Forward** selection history (`⌘[` / `⌘]`), the profile title and badges, match/game counts, and quick actions: **Refresh** (`R` / `⌘R`), **Edit**, **Merge …**, and (for unassigned real profiles when virtual profiles exist) **Add to virtual profile …**; virtual profiles show **Set as my profile**, **Add member …**, **Rename …**, and **Delete …**. Row 2 holds the **Profile**, **Stats**, and **Insights** tabs (`1` / `2` / `3`, or arrow keys, **Home**, and **End**).
- **Back** and **Forward** restore each visit's tab, report filters, focused Insights group, comparison group, Profile database, match page and scroll position when the content is available. If the page size changed, the page containing the previous first row opens. Clicking the selected player again preserves the current view.
- **Profile** shows aliases or members and one row per analysis profile. Read the rated and eligible match counts beside the total, checker and cube PR. The total is weighted by the decisions counted under the selected [PR calculation](settings.md#pr-calculation). A simple average of individual match PRs can therefore differ from the profile total. A dash means the split is unavailable. The manually entered PR appears with the profile details.
- **Comparison group** appears when the player has at least two analysis profiles. **All rated matches** shows each profile's own results. Choose **Shared matches** and check at least two profiles to compare them on the same matches. Every checked profile must have rated the same player side. The table shows the shared match count and each profile's own decision count. Total, checker and cube PR use unrounded losses and display two decimal places.
- With **XG-style PR**, turn on **Only common decisions** under **Shared matches** to compare the same checker plays and cube decisions. Each checked profile keeps its own losses for the decisions all of them count. The other decisions and their losses drop out of the comparison. A double and its response are separate decisions. The usual one-point match multiplier still applies.
- The comparison includes matches with at least one common decision. If the saved actions are incomplete or do not line up, the comparison skips that player side and shows how many sides it skipped. Clear **Only common decisions** to return to each profile’s own counts and losses.
- To compare eXtreme Gammon with local engines, select **XG-style PR**, then choose **Link XG folder…** in **Profile**. Select the folder containing the completed XG 2.10 (v30) point matches saved with 3-ply analysis. NeonDojo reads the `.xg` files directly in that folder and matches the replay, match length and both player names, even when the sides are reversed. **Unlink XG** removes the local folder preference. Linking leaves your library and displayed analyses unchanged.
- The **XG** row uses XG’s saved losses and forced-move flags. The depth note counts this player’s cube decisions at 2-ply and 3-ply across all linked matches. NeonDojo reads the depth XG used to calculate the cube equities (`DoubleD.Level`) for both the double and the response. A 3-ply request can include genuine 2-ply results. Missing evaluations, unsupported files and conflicting copies are excluded. The comparison includes only sides with a complete local XG-style rating.
- **Shared matches** also limits the Profile match list and CSV export. The database selector can narrow them further. Each match keeps its displayed analysis. Switching groups leaves Stats, Insights and bulk analysis unchanged.
- **Match details** adds opponent PR, PR Δ, event and PR source to the match history. The first five columns remain sortable. The difference is the player's PR minus the opponent's. A negative value favors the selected player. It stays blank when either PR or the analysis profile is missing, a side has a manual override, or both sides belong to the selected profile.
- **Export CSV** in the sticky header opens the macOS save panel. On Profile it exports all matching rows from one snapshot with the selected database and sorting, including match and database IDs, white and black scores, PR source and overrides. Stats and Insights export the loaded report as `role,metric,value` rows, including filters, coverage and any loaded Insights comparison. The Stats export includes the active PR chart profile, recent and career PR, change from the previous ten, spread and rated match count under `report.performance_rating`. Paths use zero-based indices for groups. Empty values represent missing data. Text starting with a spreadsheet formula marker receives a leading apostrophe.
- In **Edit profile**, choose a country by name or three-letter code. The directory and profile display its flag. You can also save a year of birth, a manually entered **Profile PR**, a comment, and tags (one per line). The same dialog edits display names and adds platform-scoped aliases.
- **Merge player profiles** moves the absorbed profile's aliases and match history to the retained profile and removes the absorbed entry. The retained profile fills missing country, birth year, **Profile PR**, and comment from the absorbed profile, and combines both sets of tags. The match files retain the original player names. Before confirming, check the aliases and platforms, membership, distinct match count, combined tags and values that would be lost. The retained profile keeps its virtual group, or inherits the other group if unassigned. If the preview changes, reload before confirming. For combined reporting with separate identities, create a virtual profile instead.
- **Entire profile · Analyze …** counts the actual match IDs offered in the dialog, across all databases. It skips assisted or running bot games, matches with a PR and matches with queued, running or completed whole-match analysis. The difference between rated and eligible counts may therefore exceed the number waiting for analysis.
- In Stats and Insights, **All displayed analyses** includes imported and native decisions. Choose an analysis profile beside the tabs to restrict the report to complete, displayed ratings with that exact engine version, depth and cube rules. The filter applies before the recent match limit. Selecting a profile leaves each match's displayed analysis unchanged.
- On the PR chart, choose a **Rolling average** of 5, 10, 25 or 50 rated points. Changing this window smooths the plotted lines without changing the report filters, selected analysis profile or underlying match list.
- **Cross-workspace links:** Click either player name under **Analysis → Match → Match details…**, either **White** or **Black** in **Match database**, either player name in the **Positions → All analyzed decisions** preview, or **Open player profile** in **Study → My recurring mistakes** to jump straight to that profile in **Player database**.

### Stats and Insights

Both tabs work for a player profile and a virtual profile and share a pinned filter bar:

- **Period:** **All time**, **12 months**, **90 days**, or **30 days**, counting matches by date played (or import date when none is recorded).
- **Only matches played without learning aids:** Keeps the sides that can enter a PR.
- **Database:** **All databases** or a single library collection.
- **Format:** **All formats**, **Match play**, or **Money game**.
- **Recent window:** **All**, **Last 25**, or **Last 50** most recent matches matching the other filters.
- **Mixed-sources indicator:** When the displayed analyses combine native and imported results, a warning badge shows `native/imported` match counts with a tooltip noting that engines or depths differ.
- **Preferences** on this Mac include the detail tab, sidebar width, analysis profile, period, eligibility, database, format, recent window, dice phase, luck mode, ranking mode and radar scale. Head-to-head and follow-up filters apply to the selected player. Use **Reset** to clear the selection.

[Read the Stats chart](../user-guide/reading-results.md#player-statistics) or [compare the three rankings in Insights](../user-guide/reading-results.md#choosing-a-practice-topic) using a worked example.

A **loss rate** is 500 times the average normalized equity loss per analyzed decision. It includes forced-looking checker plays, trivial cube turns and imported analysis. PR has its own eligibility and decision rules. A match between two members of a virtual profile counts in the record and has no opponent comparison.

**Stats**

- **Recent PR** uses the last ten rated matches in the selection, or the available sample if smaller. PR is weighted by decision count. The change compares those ten with the preceding ten in the same selection. A negative change indicates lower loss. Career PR uses all rated matches for that analysis profile. The spread is the population standard deviation of individual match PRs.
- **PR over time** includes only rated matches in the selected window. A last-25 selection with 14 rated matches plots 14 points. Choose the analysis profile, toggle trend lines, and use the arrow keys or a single click to pin a point. Press **Enter**, double-click a point or choose **Open match** for Analysis.
- **Results by match length** shows results, coverage and median per-match loss rates. Select a length to restrict both tabs to that format.
- **Rivals** shows the 25 most frequent opponents, pooled loss rates, recent results and a breakdown on hover. **All rivals** expands the list. Open a rival's profile, choose **Head-to-head** for shared matches or **Compare** for a profile comparison in Insights.
- **Analyze selection** in either report targets eligible matches in the selection only. The profile action covers the entire profile. Both open the batch dialog before starting analysis. The count of eligible unrated matches may differ from the difference between selected and analyzed matches.
- **Luck**: Four display modes (**Per match**, **Per game**, **Per 100 rolls**, **Cumulative**), summary chips (**Net luck per match**, **Per 100 rolls**, **Player luck per match**, **Matches with luck**, and **Skill vs. luck** showing how many paired analyzed-and-luck matches you outplayed your opponent in versus won), hover tooltips, and click-to-open-match on bars/points. The luck of a roll is NeonGammon Stage 13's 1-ply equity after the best play of the rolled dice minus the average over the 21 distinct rolls, doubles weighted once and other rolls twice; a blocked roll counts as a forced pass. An opening roll averages over the 15 non-doubles. Net luck is the player's summed luck minus the opponent's, in normalized equity. Luck is calculated once per match record (method `neongammon_6.0.0_1ply_v1`) and stored in the library; while the tab is open it calculates missing matches ten at a time and updates the card in place (**Stop** pauses it; **Continue calculating luck** resumes). Rolls at a rule NeonGammon does not support (such as cube-disabled match play or cube-disabled Jacoby money play) are left out and counted.
- **Dice** includes opening rolls won and lost. Phase selector (**All**, **Opening rolls**, **Contact**, **Race**), summary chips for **Player rolls** and **Opponent rolls** (count and average pips against the expected 8.17, or 7 for an opening roll), **Doubles rate** against expected, and **Pip difference (±SE)**, plus paired 21-roll bars with hover tooltips showing player, opponent, and expected shares and roll counts. A double counts its pips four times.

**Insights**

- **Compare with** offers recent and virtual profiles. Search the player sidebar for another name or alias and choose **Compare** on the desired result. With **Last 25** or **Last 50**, choose **Previous window** for the immediately preceding matches under the same filters. An incomplete earlier window has fewer matches. With no comparison chosen the reference is the pooled opponents in the current selection.
- **Decision groups** shows all six game plans and both cube categories. The circle and square show the two loss rates on a shared scale. The two counts and rates follow the legend order. A dash indicates missing data. An asterisk flags fewer than 30 decisions on either side.
- **By contribution** orders groups by total loss. Contribution equals 500 times group loss divided by all the player's analyzed decisions. **By loss rate** uses the group's own decision count as denominator. **By impact** weights the difference between player and reference rates by the player's share of decisions in the group. Positive impact indicates more loss than the reference. **Trend** compares the recent and earlier halves when at least four analyzed matches are available.
- **Radar** opens the optional pattern chart. Missing measurements break the outline. The radar and cube quadrant label the actual opponent and comparison series separately.
- **Checker themes**: Assigns each checker error one theme from how the best play differs from the one played, checked in this order:
  1. **Bearoff**: no contact before the play and all own checkers in home board `1..=6` (separated from **Race** in library schema v17).
  2. **Race**: no contact before the play with at least one own checker outside `1..=6`.
  3. **Hitting**: a different number of checkers sent to the bar.
  4. **Making points**: a different number of held points or different home-board points.
  5. **Back checkers**: a different number of checkers in the opponent's home board or on the bar.
  6. **Safety and risk**: at least four more or fewer hitting rolls for the opponent.
  7. **Flexibility and structure**: different stacked or buried checkers or longest prime.
  8. **Other**: none of the above.
  Rows show thresholded errors per 100 checker plays (**Player /100**, **Opponents /100** or comparison), **contribution**, `n`, and **Trend**.
- **Coach's notes**: Recurring patterns in checker errors (any number per error; **Race** and **Bearoff** errors carry no notes): **Missed hit**, **Missed loose hit** (best play hits loose on the opponent's blot point in the home board while the played move does not hit), **Needless hit**, **Missed point**, **Too bold** / **Too safe** (at least four more or fewer hitting rolls), **Ran too soon** / **Stayed back** (back checkers brought out), **Broke an anchor** (breaks an existing anchor kept by the best play), **Stacking** (at least two more stacked or buried checkers), and **Missed prime** (best play builds a longer effective prime of four or more points in front of an opponent checker). Each row displays its advice inline alongside `/100` rates, **contribution**, and **Trend**, with a footnote that a single error can match multiple patterns.
- **Match score situations**: Breaks down decisions across **Money game**, **DMP** (`1a–1a`), **Gammon-Go** (`2a` vs `>2a`), **Gammon-Save** (`>2a` vs `2a`), **Trailing**, **Even**, and **Leading**, showing `n`, **Checker play**, **Cube**, **Loss rate**, **contribution** (or **Impact**), and **Blunders** count.
- **Cube decisions**:
  - **Cube quadrant**: Plots equity-loss-weighted doubling bias `(wrong doubles loss − missed doubles loss) ÷ total doubling loss` horizontally from **Doubles late** to **Doubles early**, against taking bias `(wrong takes loss − wrong passes loss) ÷ total taking loss` vertically from **Passes too much** to **Takes too much**, with hover tooltips for exact coordinates.
  - **Error table**: Shows the share of **Missed double**, **Premature double**, **Wrong take**, and **Wrong pass** among opportunities, plus **contribution** and **Trend**.
  - **Cube stages**: Tiles for **Initial double** (centered cube offers), **Redouble** (owned cube offers), **Initial take/pass** (responses to a 2-cube), and **Redouble take/pass** (responses at cube ≥ 2), each showing its loss rate, error share, and opportunity count.
- **Decision inspector** docks when the remaining pane can hold both the report and board. A narrower pane opens the inspector over the report. Use **−** and **+** to adjust its width. Select a category, theme, note, score situation, cube error or cube stage to see up to 20 largest positive losses. Use **Clear focus** for all groups. The severity badge uses your configured thresholds.
- **Practice** uses playable decisions from that list. **Practice one per game** takes the largest playable loss in each represented game. **Add to deck** schedules study through the existing deck workflow. **Explore in Positions** carries the player identity, match window and group into a paginated search for all matching positive losses. **Open match** returns to the exact decision.
- **Save training view** stores one baseline per profile on this Mac, including the group, filters, comparison, contribution and decision count. **Recall view** reruns the selection with rolling dates. **Added since save** restricts the selection to matches added to this library after the snapshot. An older match imported later qualifies. Reanalyzing an existing match does not. The follow-up shows the group's contribution and the sample sizes before and after the save. A previous-window overlay is omitted for this follow-up. Changes in opponents, decision mix or analysis settings can also move the result.

Themes and coach's notes are derived with the decision index. Upgrading to library schema v17 rebuilds `decision_index` automatically on next use to populate the `bearoff` theme and refined coach's notes. The library keeps luck in `match_luck`, one row per match, and recalculates it when the match record changes.

### Virtual player profiles

A **virtual player profile** links one or more player profiles as members. Each member contributes all of its aliases. For example, a single member can already include your Galaxy, OpenGammon, and NeonDojo names.

- Each player profile belongs to at most one virtual profile. Members keep their own entries and display **Part of** links to the group. You can remove a member to exclude its matches from the combined view, or delete the virtual profile to remove the group and its membership links.
- The virtual profile shows a combined match list, PR per analysis profile, and the Stats and Insights of all members together. A match between two members appears once in the list and shows both sides.
- **Settings → General → My player profile** designates your personal virtual profile. It opens first in **Player database** and preselects your player scope in **Study**, **My recurring mistakes**, and **All analyzed decisions**. This selection applies to every configuration profile in the current library. [Configuration profiles](settings.md#configuration-profiles)
- **Bot-match PR eligibility:** Bot matches count toward PR (real or virtual) only when **completed** in **Competition** mode without hints or other learning aids. Assisted and running bot matches remain listed without contributing to PR or **Entire profile · Analyze …**.
