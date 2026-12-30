# Navigation style

The native macOS app uses `TextNavBar` for header and workspace tabs. Add native keyboard actions in `keybindings.rs` and connect them to the owning workspace. [Native text navigation](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/ui/text_nav.rs) · [Native keyboard actions](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/keybindings.rs) · [Keyboard reference](user-guide/reference-and-help.md#keyboard-reference)

NeonDojo uses the same text-navigation language in its workspaces, analysis
subviews, board views, sources, opening books, decision kinds, note scopes,
settings categories and database collections.

Navigation has a transparent background, muted inactive text and no rounded
button frame. The current item uses the theme accent, semibold text and a 2 px
underline. On hover the background stays transparent; an inactive item turns
the accent color over a subtle underline. Keyboard focus has a visible accent
outline. Disabled choices keep native disabled behavior and reduced opacity.
The settings appearance preview shows the same navigation.

In the match database sidebar, system databases use a database-with-gear icon
in the theme's accent color. The underline identifies the selected database.

The NeonDojo logo opens Home. Home offers the current analysis position, match import, computer play, position search and available study cards. Tab from the logo reaches Playing, the first workspace. Opening Home preserves the selected game and move.

The main header retains its 20 px gap; other horizontal groups use 16 px.
The header orders its workspaces as Playing, Analysis, Study, Positions,
Match database, Player database, and Extras. Rendering and keyboard navigation
share `WorkspaceId::ALL` in `crates/neondojo-desktop/src/shell.rs`: Left/Right move
through it and wrap, and Home/End select the first and last workspace.
The **Help** dropdown follows **Extras** and contains the two manual links.
Tab reaches **Help** from the selected workspace tab. Enter opens the dropdown
and Escape closes it and returns focus to **Help**.

Action buttons, field controls, bookmarks, sortable table headers, selected rows,
error badges, candidate previews and artwork/theme tiles retain their existing
visual roles. This keeps navigation, actions and content selection recognizable.

Controls in a toolbar share one height and show what they do by how they look:

- **Choice of one:** options sit side by side in a shared track, with the current
  one framed in the accent color (`ChoiceGroup`). A label in front names the
  setting where the options alone do not. Arrow keys move between options.
- **Switch:** plain text while off, highlighted while on (`ActionButton::toggle`).
  Hover preview and Pin A work this way.
- **Main action:** filled with the accent color. Other actions use the neutral
  surface, and links to another view stay plain.

## Search results

Result lists with multiple pages use the same underlined navigation. The
numbered buttons show up to five nearby pages. **First** and **Last** jump
directly to the ends of the current result set. A new filter or sort starts at
page 1. Match, saved position and flashcard selections can span pages.
In Positions, moving to another page previews its first result as soon as the
page loads. Checkbox selections carry across pages.

The match database uses a resizable grouped left sidebar (**All databases**, **Smart collections**, **Collections**, and **System**, with `analyzed/total` cues and **Analyze N unanalyzed…** in the database header; persisted in `ui-state.json` and resettable via **View → Reset Pane Widths**). Selection batch actions dock cleanly at the bottom of the match list when rows are checked so table rows never shift. Opening, editing, and resuming apply to one match; **Resume** requires a paused or unfinished play session, and **Engine Duels** selections disable **Copy** and **Move** while keeping **Delete** available. Both **White** and **Black** cells link directly to exact profiles in **Player database**, while double-click, `#id`, or **Enter** opens the match in **Analysis**.
**Filters**, **Notes**, **Position ID**, and **Duplicates** toggle the expandable search panels above the table alongside one-click quick pills (**Not analysed**, **With warnings**, **PR ≥ 8.0**), an **Unapplied changes** cue, and **Save filter…** for **Smart collections**. **Duplicates** groups matches with the same played record in the selected database (or across **All databases**), separates **Identical files** from **Same moves**, displays each copy's analysis status, PR, tags, comment, and import warnings, and offers **Select copies** (keeps oldest) and **Select unanalyzed copies** (keeps the best analyzed and annotated copy in each group, up to 100 matches). A warning icon next to PR marks matches with saved import notes, and a clickable **Study report** badge opens saved learning reviews. Toggle the resizable right-hand **Match inspector** from the toolbar or with **I** to inspect metadata, tags, full comment, PR profile, net luck, game-by-game scores, and import warnings alongside the table.

The player database uses a resizable sidebar on the left (220–380 px, default
260 px, persisted in `ui-state.json`) and the selected profile on the right.
Drag the vertical divider or focus it with Tab to resize with Left/Right (Shift
for larger steps), Home/End, or Enter/double-click to reset; Escape cancels an
active drag. Click a row or use the arrow keys, **Home**, and **End** to change
the profile. The sort buttons order the list by **Player**, **Matches**, or
**Games** (default: most matches first), and the sidebar header keeps a **New
virtual** button ready even when no virtual profiles exist yet.

The detail pane pins a two-row sticky header above scrolling content: row 1
carries **Back** and **Forward** selection history (`⌘[` / `⌘]`), title, badges,
counts, and actions (**Refresh**, **Edit**, **Merge …**, and **Add to virtual
profile …** for unassigned real profiles; **Set as my profile**, **Add member
…**, **Rename …**, and **Delete …** for virtual profiles). Row 2 holds the
**Profile**, **Stats**, and **Insights** tabs, an inline text tab bar reachable
with `1` / `2` / `3`, arrow keys, **Home**, **End**, or the Command Palette.
**Profile** shows the PR per analysis profile and the match list below it. Click
a match row or press Enter on it to open the match; the opponent's name switches
to that player's profile. **Entire profile · Analyze …** opens the bulk
analysis dialog in place. **Export CSV** saves the filtered match list
or the active report.

**Stats** and **Insights** share one filter bar (**Period**, **Only matches
played without learning aids**, **Database**, **Format**, and **All** / **Last
25** / **Last 50**), persisting filter and chart-mode choices locally. In
**Stats**, clicking a match point in **PR over time** or a bar in **Luck** opens
that match in **Analysis**, clicking a rival opens their profile, and **Compare**
(`⇄`) switches to **Insights** comparing against that rival. In **Insights**,
the right-hand **Decision inspector** docks beside the scrollable analytics pane
on wide windows (≥ 1,120 px) and stacks on narrower views. Clicking any radar
spoke, category, checker theme, coach's note, or cube error focuses the
inspector on its `#1`–`#20` largest errors; clicking it again or **Clear focus
×** returns to **All decisions**, and **Explore in Positions** opens
**Positions → All analyzed decisions** pre-filled with the matching filters. The
database filter and page controls sit outside the scrollable table. Edit and
merge actions open dialogs and return focus to their trigger when closed. The
merge dialog focuses its search field, and the merge search has its own page
controls.

**Virtual profiles** appears as a compact strip above the sidebar and detail
pane only once at least one virtual profile exists. Its pills select a virtual
profile in place of a real one, and **My player profile** opens first when one
is chosen. A virtual profile's member names switch to that member's profile.
**Add member …**, **Rename …**, **Delete …**, and **New virtual profile …** open
dialogs that return focus to their trigger; the member and name dialogs focus
their field.

Other workspaces link directly into **Player database**: click either player
name under **Analysis → Match → Match details…**, either **White** or **Black** in
**Match database**, either player name in the **Positions → All analyzed decisions**
preview, **Players → Insights** in **Study → Overview**, or **Open player
profile** in **Study → My recurring mistakes**.

## Positions

**Saved positions** (`1`), **All analyzed decisions** (`2`), and **Similar
positions** (`3`) switch the Positions workspace between the bookmarked
collection, a search over analyzed decisions, and nearest-board search, with
**New position** (`N`) in the workspace header bar. All three sub-views share a
draggable right-hand preview divider persisted in `ui-state.json` (resettable
via double-click, **Enter**, or **View → Reset Pane Widths**).

In **Saved positions**, the header checkbox selects the current page and the
selection actions appear in the toolbar above the table, so the rows keep
their place. The remove icon of a row shows for the hovered, focused or
previewed row. Removing positions or deleting a
saved search offers **Undo**. **More filters** groups its fields by match,
position (with a **Raw score** / **Away score** toggle), analysis, and tags and
comments. Missing values show as a dash.

The page title carries the result count. **Saved searches** appears in the
search row once at least one saved search exists: choosing a search loads it,
and the three-dot button beside it holds save, delete and reload. The preview
has no heading of its own, scales with the divider, and shows equity loss,
decks, tags, inline **Edit position tags**, and notes (with localized
**Match** / **Game** / **Position** scopes) below the board; only the source
details stay collapsed. Deck choice and Anki export belong to Study; after
adding positions to a deck, **Study this deck** appears beside the transfer
outcome.

**All analyzed decisions** keeps its filters, results, and chosen row across
sub-view switches and accepts lossless 12-field filter presets from
**Players → Insights → Explore in Positions** and **Study → My recurring
mistakes → Explore in Positions**. When **My player profile** fills in the
player, the first visit searches at once; you can also search **All players**
or pick a player by hand and press **Enter** or click **Search decisions**.
**More filters** adds **Theme** (including **Bearoff**), **Coach's note**,
**Score situation**, **Cube stage**, **Period**, **Crawford**, and **Only
matches played without learning aids**, and named filter sets save under
**Saved searches**. Select rows with checkboxes or **Space** for **Practice
selected (N)** and **Add selected (N)**, or use **Practice results** and **Add
page to deck**. The preview provides interactive **Showing best** / **Showing
played** board arrows, theme/coach's-note pills, **Find similar positions**,
and **Edit position**. Step rows with **j**/**k** or arrow keys; **Enter** or a
double-click opens the decision in Analysis.

**Similar positions** can be launched from **Find similar positions** or opened
directly with **Paste Position ID** / **Search by ID**; its preview switches
between **Match** and **Target** boards and offers **Save position** (**B**)
and **Add to deck**.

## Keyboard shortcuts in practice and review

Buttons that have a shortcut show it as a keycap badge (↵ for Enter, Esc,
⇧E for Shift+E), name it in their tooltip, for example `Undo step (Z)`.
In the narrow Playing panel the
badge sits on the button's top corner so labels keep one line; icon-only
buttons keep the key in the tooltip only.

- **Analysis** (outside text inputs and modals): **←** / **→** unconditionally step to the previous or next position, **E** / **Shift+E** open the next or previous mistake in the list on the left, **1**, **2** and **3** show the position, the played move and the best move, **V** or **Space** cycles through position, arrows and final position, **[** and **]** jump directly to the position and the final position, **Alt+↑** / **Alt+↓** step through the moves of the decision, **⌥B** switches between the played and the best move, **Esc** ends a test or returns from **All N moves** and **Engine data** to the answer, **⌥1**–**⌥3** switch **Review**, **Statistics**, and **Notes**, **D** adds the decision to the deck named on the button, **B** toggles **Save position**, and **⌘S** saves the active note draft (even while focused in a **Notes** text field).
- **Study & Practice:** **N**, **D**, **T**, and **P** choose a cube action, **Z** undoes a checker step, **Enter** checks an answer and continues, **A** shows the answer, **Space** toggles your move vs. best play in Mistake Practice, and **1**–**4** rate a flashcard. In **Flashcards & Anki**, **j** / **k** or **↑** / **↓** move through rows and **R** / **⌘R** refreshes.
- **Positions** (outside text inputs and modals): **1**, **2**, and **3** switch **Saved positions**, **All analyzed decisions**, and **Similar positions**, **j** / **k** / **↑** / **↓** / **Home** / **End** navigate rows, **Space** toggles row selection, **Enter** or double-click opens in **Analysis**, **R** / **⌘R** refreshes, **N** opens **New position**, and **B** toggles **Save position**. Inside the **Position editor**, **1**/**W**, **2**/**B**, and **3**/**X** pick White, Black, or Remove tools, and **⌘Z** / **⌘⇧Z** undo/redo edits.
- **Match database** (outside text inputs and modals): **j** / **k** or **↓** / **↑** move row focus, **Space** toggles row selection, **Enter** or double-click opens the focused match, **⌘A** selects the current page, **R** / **⌘R** refreshes, **I** toggles **Match inspector**, and **Esc** closes open search panels or clears the selection.
- **Playing:** **Enter** rolls, confirms a complete turn or passes (also after a Coach or Tutor warning, and continues Training and Tutor feedback), **D** doubles, **H** requests a hint, **Z** undoes a checker step, and **Escape** returns from a reviewed move to the game.
- **Player database** (outside text inputs and modals): **1**, **2**, and **3** switch **Profile**, **Stats**, and **Insights**, **⌘[** and **⌘]** step Back and Forward through recently selected profiles, and **R** or **⌘R** refreshes the workspace.

The shortcuts are declared on the button
(`crates/neondojo-desktop/src/ui/action_button.rs`). Only visible, enabled buttons
respond. Shortcuts are ignored in text fields (except **⌘S** in **Analysis**), and **Enter** is left to a
focused button, link, tab or row. An open dialog confines them to its own
buttons.

Table rows that open or select something are tab stops: the reports and
learning-review decisions in **Study → Reports**, the entries in **Study →
History**, the hits in **Similar positions**, the rivals of a player in
**Player database** and the alternatives in Playing's move feedback. Tab
reaches each row, **Enter** or **Space** opens or selects it, and the focused
row shows an accent border.

**Edit → Find…** (⌘F) focuses the search field in **Study**, **Positions**
(keeping **Similar positions** on its own sub-view), **Match database**, and
**Player database**. In Home, **Playing**, **Analysis**, and **Extras** the
menu item is disabled and the command palette does not offer it. **View → Reset
Pane Widths** restores the default pane widths in **Analysis**, **Study**,
**Positions**, and **Match database** and is disabled elsewhere (in **Player
database**, reset the sidebar divider directly with Enter or double-click).

The **Analysis** menu and **Edit → GNUbg position ID** are enabled only while
**Analysis** shows a match; on the Analysis welcome screen and in every other
view they are disabled. **Profile → Show changes…** is enabled only while the
active profile has unsaved changes.

Left and Right have separate handlers. In **Analysis**, outside controls and
text inputs, **←** and **→** always step to the previous or next position of
the game (even while a candidate or dice-grid preview is active; use **V** /
**Space** to cycle through position, arrows and final position or **[** / **]**
for the position and the final position). In **Playing** and **Study** board reviews, **←** and
**→** show the **Initial** and **Final** board.

## Match analysis

One header row has the players, the result, **Review**, **Statistics** and **Notes**,
and the **Match** menu. The menu holds **Match details…** with the links to the
players, **Displayed analysis…**, **Analyze…** (**Analyze again…** with an
analysis), **Test yourself**, **Collect cards…**, **Study report**, the tools for the
position on the board, **Import match…** and **Export match…**. The first three open a
window. A running analysis has one line below the header with a thin progress bar and
**Cancel**. A bookmarked position without its match and import notes have a label
beside the result. The header has no filled button: **Analyze** is in the list on the
left while the match has no analysis, and **Add to “[deck]”** or **Next mistake** is
in **Review** afterwards.

**Review** beside the board shows one answer to the selected decision, checker play
or cube decision: the better move, cost and grade, the chances of both moves, at most
two board facts and one for the played move, and two other moves. **All N moves**
opens the candidate table and the pins. **Engine data** holds **Evaluation**,
**Compare moves**, **Dice equity**, and **Game rolls**, with the opening book, game
plan and IDs under **Evaluation**. **Back to the reasons** or **Esc** returns.
**Cube decision before this roll** leads from a checker play to an evaluated cube
decision, and **Back to the checker move** leads back.
Above the board, one sentence names the decision, with game, move and score below it.
Below the board are **Position**, **Played** and **Best**, the name of the move shown
and the arrows through the mistakes. Both rows keep their height, so the board stays
in place from one decision to the next.
**Match → Test yourself** hides the answer in the same panel.
**Game rolls** loads the selected game's recorded roll frequencies on demand
when opened, splitting White and Black counts with an expected-frequency tick,
doubles rate, and average pips; failed requests offer **Try again**. The left pane asks
**What went wrong?** and lists all mistakes of the match with cost, game, move and
player, **By cost** or **In order**, for **Both** or one player. **E** and
**Shift+E** follow exactly this list. **All moves of game N** switches the pane to
every move of one game with the game picker; **Mistakes only** leads back. An empty
list names the reason (**Loading …**, **Mistakes not loaded**, **Not analyzed** with
**Analyze**), and **Partial** marks a number that can still grow. A match opens at
its costliest mistake unless a link or the restored selection names a decision.
Native match and
game statistics — including match **Luck** KPIs and per-game **Result**,
**Moves**, **Luck W**, **Luck B**, and color-coded **PR** — are available in **Statistics**. Clicking a count
limits the list on the left to those mistakes and shows that as a removable label. Matches imported with
irregularities show their **Import notes** count beside the result and
list the read-only **Import notes** above the match or game comment in **Notes** (saved via **⌘S**).
**Match → Displayed analysis…** chooses one saved result for checker and
cube review, move marks, statistics and new learning cards. Each entry has
engine and evaluation depth, followed by scope and coverage. A choice closes the window.
The choice persists per match and is independent of calculation preferences.
Missing results remain explicitly unavailable. Older results are paginated;
**Load more analyses** adds them to the list. The table under
**All N moves** has the **EMG** / **MWC** toggle in match play, the clickable
**Rollout (N)** badge, **Probabilities**, **Hover preview** and **Pin A** / **Pin B**
above it. It shows rank, equity, signed loss with severity
pills, an inline win/loss proportion bar and outcome probabilities for imported and
local analyses. **What the plays do differently** has the **Theme** and **Coach's
note** badges. Imported XG checker moves are ranked by descending
equity and show the original depth on every row. Older game and match results may
only show the played and best moves. Recalculate the game or match to save its
candidates.
Open **Engine data → Compare moves** to see **eXtreme Gammon**, **GNU Backgammon**,
**NeonGammon** and **PureTD** for the current position across
dynamic engine columns. The table aligns moves by their ending
boards and shows rank, equity (default **3 dec** with a **3 dec** / **6 dec**
toggle and 6-decimal tooltip), and actual depth per candidate. The XG column
shows the rank by equity when the saved values are comparable. Choose a
different saved analysis in a column when available. The comparison starts with the deepest loaded result per engine and prefers the
latest result at that depth. The local columns show their equity minus XG
equity for candidates with comparable saved values. Rank arrows compare each
local rank with the XG rank by equity. A dash indicates a missing value. Select
**|Δ|** in a local engine’s Equity column to sort by the largest absolute
differences to XG, with missing differences at the bottom. Select the active
sort button again to restore the original order.
Select a move row, enable **Hover preview**, or press **Alt+↑** / **Alt+↓** to show the route on the board
with arrows.
Select a cell in an engine column to preview that engine's move. Each engine's
rank button also works with Enter or Space.
Use **Delete analysis** beside an entry to permanently remove that
result after confirming its details. The choice returns to **Automatic** if
the explicitly selected result is deleted. Deleting imported analysis values
preserves the original match file.
**Opening book** is an expandable reference beneath the selected result.
Opening **Dice equity** displays the saved calculation or starts a missing one.
**Recalculate position** and **Recalculate dice equity** under **Engine data** start
explicit calculations for one position.

**Match → Analyze…** has the engine, the depth, the scope (one game or **Entire
match**) and the estimated time. In the **Match database**,
select matches with the checkboxes (or **Space** / **⌘A**) and use **Analyze selected matches …** in
the docked bottom selection bar (or **Analyze N unanalyzed…** in the database header). **Open match**, **Resume match** and **Edit match
details** are disabled for multiple selected matches. For a single match, the
analysis dialog shows the engine, depth, estimated time, and an **Open match when finished** vs **Run in background** option. When **Open match when finished** completes with the dialog open, NeonDojo opens **Statistics** for the whole match and
selects the completed analysis. If you run in the background or close the dialog during the
run, the analysis continues in the background. Open the dialog again and
choose **Show results** to view a saved analysis.
For multiple matches, the dialog uses the same engine and depth for each
available match and adds their jobs to the background queue. It reports
rejected submissions and allows you to retry them from the dialog.
**Bulk analysis** in the toolbar opens the **Bulk analysis queue** popover showing per-job progress, error details, **Cancel job**, **Cancel all**, and **Retry** across restarts. **All databases** shows the combined progress.
The match list refreshes as tracked analyses complete.
The **Analysis** column shows queued and running whole-match jobs before the
first game result is saved. Any previous match PR remains visible during a rerun.
Reloading the Match database during a bulk analysis reopens the list and
refreshes the progress from the saved jobs.
Analysis jobs use the selected engine and depth. A profile conflict
does not block these jobs; pending changes
remain available for recovery in **Profiles**. Progress and job controls monitor
calculations without choosing a displayed source. **Compare saved analyses**
lets the user select any two catalog entries side by side without changing the
match's displayed analysis.

The checker candidate table grows with its pane, with room to expand beyond
1280 logical pixels on wide displays. Its text and row spacing increase as
more space becomes available.
Engine labels show the name and the recorded version when available. Hover
over the label or focus it with Tab to see the recorded details, such as search
depth, evaluation method, build, model, and thread count. The same labels are
used for local and imported analyses, in Playing, and in Study.
In every desktop analysis tab, a focusable separator resizes the board. Left/Right
changes its width, Shift uses larger steps, and Home/End select the available
limits. End maximizes the board. Double-click or press Enter to restore the
default width. Escape cancels a drag. NeonDojo stores a separate board width
for each tab. On wide screens the
board and the list grow. The choices above the list stay visible while the
rows scroll. **Statistics** places the player summaries side by side when
their pane is wide enough. The comment field in **Notes** grows with the
available height. The one filled button of **Review** stays at the bottom of the
pane: it saves the decision as a card and then leads to the next mistake. The tools
for the position on the board and **Collect cards…** are in the **Match**
menu. **Collect cards…** opens the decks and the suggested positions with their board
previews in a window. The board scales
to the available height between the sentence and the row of views in every
analysis tab. The default width grows
with the window and leaves room for the analysis pane. A saved manual width
controls the board column within the current window's limits.

## Playing

On large desktop windows, the board grows and the move history uses the height
of the playing area. The history scrolls independently and follows the latest
move. The layout leaves room for the action panel beside the board. The panel
names the current step, always shows its primary action (**Roll dice**,
**Confirm turn** or **Pass**) and carries the instructions for that step. The
dice pair and the cube on the board remain a second way to trigger the same
actions.

During a match, one bar above the board replaces the page title. It shows the
score, format, engine and turn status, then the play mode, **Resign game**,
**Pause match** and the **More actions** menu with **Forfeit match**, **New
match** and **Paused Matches**. After a finished money game, the result dialog
offers **Next game**, **Pause match** and **End session**. Escape closes the
**More actions** menu and returns focus to its button.

The **New match** form is a dialog over the playing view, anchored to the
board like the other play dialogs. It makes the playing view behind it inert
but leaves the app header usable. Opened from **New match** it takes the
focus; opened automatically when Playing has no match, the focus stays in the
header so keyboard navigation across the workspaces continues. Name, bot
engine and strength come first, followed by color, match length and play mode.
When **NeonGammon** is selected as the bot engine, **Playing strength** groups
**Difficulty presets** (**Beginner**, **Casual**, **Intermediate**, and
**Full Strength · 3-ply checkers / 2-ply cube**, annotated with approximate
5-point PR labels when **Match length** is 5 points) above the fixed depths
(`1-ply`, `2-ply`) and **2-ply + Top-2 (10 mEq)**. Switching to NeonGammon for
a match starts at `2-ply`. Color and play mode are
radio choices, **Start match** is the primary button, and the gear beside the
analysis and rules engine line opens **Settings → Playing**. When a match is
already open, **Back to match** (or **Resume match** if paused) appears beside
**Start match** and **Paused Matches**. **Close** and
Escape dismiss the dialog; without a match, **New match** above the empty
board reopens it.

While a move from the history is reviewed, an accent frame around the board
and the primary **Return to game** button mark that the board does not show
the live position.

## Study areas

**Reports** filters saved reviews by **All**, **Point matches**, **Money**, and
**Assessed**, badges evaluated point matches with **AI assessed**, and explains
`—` PR values in a tooltip. **Reports → Open report** opens a saved point match in a dedicated view.
**AI assessment** and **Decisions and attempts** use the same underlined
navigation. Left/Right switches tabs, Home/End selects the first/last tab,
and Escape returns to the archive. Focus returns to the report opener.
The match-end action in **Playing** opens **AI assessment** directly.
**Create AI assessment** opens the [prompt menu](user-guide/study.md#choosing-an-ai-assessment).
Choosing a prompt starts one request. The buttons beside the menu switch
between saved results and show the progress of other requests, which continue
while you switch views. Select a decision reference to open its original
position next to the report and use the same board controls as in learning review.

The **Study** tab uses the interface language selected in **Settings → General**.

Study opens on Overview, followed by Flashcards & Anki, Reports, My recurring
mistakes, and Practice history. Left/Right wrap between all five tabs. Home
selects Overview and End selects Practice history. Opening a deck from another
workspace still selects Flashcards & Anki.

Overview counts each due card once across its decks, shows a compact FSRS
strip (**Reviewed today**, **7-day retention**, **Streak**, and **Upcoming
reviews (7 days)**) alongside inline **New cards per day**, **Recent reports**,
**Recent practice**, **Practice top leak**, and **Players → Insights**, and can
start the oldest due card directly. When no cards are due, it recommends the
selected player's eligible mistake group with the highest equity loss per 100
decisions, if available. Recommendations require at least 30 evaluable
decisions and errors in at least two matches. The existing practice dialog
opens from the recommendation or the group table and returns focus to the
button on close. Overview also shows the next scheduled card when the due list
is empty.

In Flashcards & Anki, **Manage decks** opens a list searchable by deck name.
**Deck actions → Import deck package** accepts several `.apkg`, `.colpkg` or
`.ndeck` files and merges them into the current library. Use **Import deck package
with learning progress** to include saved review progress. The import shows
progress and lists failed files by name. To add multiple Anki-compatible NeonDojo
packages to the selected deck, use **Import NeonDojo Anki deck**.
In **Manage decks**, create, open, rename or delete a deck. When a specific deck
is selected, its study and export actions appear below the search.
**Send to Anki** transfers the selected native deck to local Anki Desktop
through AnkiConnect.
**Sync Anki reviews** exchanges missing reviews for the selected native deck
with the active Anki profile. The result shows how many cards matched and how
many reviews each application received.
Enable **Sync reviews automatically** to run the same exchange in the
background when the linked Anki profile is open. The deck shows the linked
profile and the last successful sync. Enable it again after restoring a backup.
Open **Anki sync** above the card filters to see each linked deck's last
successful sync, transfers in both directions, and pause or error reasons.
**Sync now** runs once with the linked profile. In the native app, turn
**Background sync** off to pause future runs or on to resume at the next check.
Open **History** in a deck row to see the last 100 attempts with their time,
sent and received reviews, and any error details.
Use **Failed runs only** for all failures and **Open errors only** for unresolved
ones. **Retry sync** starts a fresh exchange and adds a history entry. A successful
retry marks the selected error as **Resolved** and keeps its details available.
Select the **Open errors** count in a deck row to open its history with
**Open errors only** already selected.
**Decks with open errors only** filters the overview. Decks disappear from that
view when their last error is resolved.
**Retry all open errors** runs one exchange per affected deck and resolves its
open errors on success. Its results show each deck's status, sent and received
reviews for the attempt, and remaining open errors.
On wide windows, drag the divider between the card list and the preview; the
preview board scales proportionally with the preview pane. The
Left and Right arrow keys move the focused divider, Shift uses larger steps,
and Home/End select the limits. Double-click it, press Enter, or choose
**View → Reset Pane Widths** to restore the default width; Escape cancels a drag.
FSRS card reviews (**Study now**) and **Practice results** rounds place the same
focusable vertical divider between the board and the controls panel, saving a
shared Study board width in `ui-state.json`.
The results have selection checkboxes and actions above the table. Cards can be added to a deck or deleted
from the collection after confirmation. Select a deck to move cards or remove
its memberships, or choose **Without a deck** to find unassigned cards. **Find duplicates**
shows shared deck memberships and duplicate records, with confirmation before
removing a membership or deleting a copy.

In Flashcards & Anki, each deck shows `{today} today / {total}` counts, and the
scannable five-column table displays decoded position summaries (with game plan
and FSRS stability), color-coded due status (**New**, **Due**, **In
<interval>**), **Reviews**, and merged card + source **Tags** (sortable by
column header, navigable with **j**/**k** or **↑**/**↓**, refreshable with
**R** / **⌘R**). The preview displays the match/away/cube context strip, decks,
merged tags, comment excerpt, **Review card**, and **Open in Analysis**.
**Study now** opens the next due card with the decoded match/away/cube context
header. Checker cards accept a
complete turn on the board, with **Z** to undo a step before submission. Cube cards use separate
offer and response choices and show the offered cube on response cards. Check
the answer to see your choice, the best answer, a subtle **Suggested rating**
hint, inline **Edit tags**, **Open in Analysis**, and the analysis source, or use
Show answer for self-assessment. A checked answer reopens at the review step
after a reload. The four FSRS buttons schedule the next review.

**Practice (20)** / **Practice results** starts a shuffled round from the applied card filters.
After an answer, **Mark for review** adds that card to the optional second
pass alongside incorrect answers. **Resume practice** reopens the latest
round. Practice rounds leave FSRS reviews and due dates untouched.

**Transfer practice and saved topics**, folded between the search and the
results, holds both tools. **Saved topics** restores applied card filters
and their deck or **Without a deck** scope. Edit
**Card tags** from selected rows or after revealing a solution. Use the
transfer panel for baseline and follow-up sessions. Select one card for pip
count practice, or a cube card for score variants. The timed preview uses
the current search and has separate question and answer durations.

My recurring mistakes requires a player selection and offers database,
game-plan, **Theme** (including **Bearoff**), **Score situation**, and
minimum-loss filters, plus a **By impact** / **By loss rate** toggle. Players in
the selected database remain selectable before their matches are analyzed. The
view reports when the current filters yield no evaluable decisions. The table
shows **Decisions**, error rate, **Total normalized equity loss**, earlier →
recent trend, and equity loss per 100 decisions, with per-row **Explore in
Positions** and **Add to deck** actions; smaller samples (`n < 30`) dim with a
tooltip and remain available for practice. Selecting a row opens the sticky
right-hand **Group Inspector** (docked on windows ≥ 1,120 px, stacked below on
narrower views) showing `#1`–`#20` decisions on a live board with match context,
**Showing best** / **Showing played**, **Practice**, **Add to deck**, and
**Explore in Positions**.
Practice opens a modal from the selected group with full keyboard shortcuts
(**Enter**, **A**, **Z**, **N**/**D**/**T**/**P**, **Space**), inline move
explanations, **Add to deck**, **Open in Analysis**, and a **Session summary**
screen at round end. Missed-double rounds can include
correct rolls. Wrong-take rounds can include correct takes, and wrong-pass rounds
can include correct passes. These rounds use saved examples from the selected
player, database, and game plan and present them in shuffled order.
Play a checker move on the original board or choose a cube action and check it.
The evaluation and the original decision are shown together. Reveal is also
available. Next hides the solution again.
**Practice history** pairs a segmented chart switcher (**Mistakes**, **Practice
similar positions**, **Transfer practice**) with player/group filters, hover
tooltips, **Practice again**, and a 6-column Transfer table.
Drag the vertical divider between the board and the controls panel to resize the
board proportionally within the window's width and height limits; the centered
dialog scales with the board and shares its saved width with Study card reviews,
practice rounds, and the **Practice** dialog from **Positions → All analyzed decisions**.
Left/Right (Shift for larger steps), Home/End,
Enter, double-click reset, and **View → Reset Pane Widths** work the same way.
Escape during a drag cancels the resize without closing the dialog; otherwise
Escape closes practice and returns focus to its trigger. Leaving the area or
changing its filters dismisses practice and cancels outstanding requests.
Each match uses its selected catalog analysis. Comparable imported XG, GNUbg SGF
and BGBlitz decisions are available through the same selection. Missing scopes
remain absent; decisions from different analyses are never combined implicitly.

## Settings

With focus in the settings sidebar, **Up Arrow** and **Down Arrow** switch to
the previous or next category. **Home** and **End** open the first or last
category. Switching to **Profiles** with a draft opens the same confirmation as
clicking the category.

On desktop, **Appearance** and **Board** put the selection on the left and
the preview on the right. Opening **Board** brings the selected tile into
view. You can then scroll the gallery independently of the preview. The
chosen board has a strong outline and a **✓ Selected** label on its thumbnail.
Both previews update as you select options and apply to the rest of the app
when you choose **Apply**.

Analysis shows the engine and default depth side by side, followed by four
editable error thresholds, the configured opening-book source, and the link to
**Benchmark**. The thresholds classify normalized equity loss in error review,
move history and statistics. In new matches, the Error threshold sets when
Coach pauses for checker errors and missed doubles, and sets the initial Tutor
warning threshold.

**Engines** (**Engines on this computer**) is a dedicated category showing
availability for GNUbg and NeonGammon, the GNUbg executable path and
**Check installation**, the per-engine thread limits with explicit default counts
(**Default (1)**, **Default (4)**, **Default (2)**), and **Simultaneous analysis
jobs**.

Closing **Opening books** returns to **Analysis** in Settings and restores focus
to **Manage opening books**.

**Playing** puts the engine and strength for new matches side by side. With
NeonGammon selected, **Strength for future games** includes
**2-ply + Top-2 (10 mEq)** in addition to fixed depths, saved in the active
configuration profile. The next group contains the default play mode and
automatic training analysis. Checker color, match length and bear-off
direction are grouped below them.

**Sounds** follows **Playing** in the sidebar. The **Game sounds** switch
controls game audio. Each dice and checker pair has a **Preview** button
that works even when muted. **Apply** saves the selected pair for this Mac.

Closing Settings or opening Profiles, Opening books, or Benchmark with an
unapplied draft asks whether to apply it, discard it, or keep editing. Escape
in the confirmation returns to the draft. **Apply** appears for a changed draft
and names the affected save destinations. If a newer configuration was saved
in another window, **Apply** retries the changed settings against that version.
**Apply** saves the draft and keeps the current category open. Board theme
changes appear immediately on the open board. Choose **Close** to return to
the workspace. If an earlier automatic save is in conflict, unrelated
edits remain available for recovery in **Profiles**.

## Profiles in navigation

The global header contains the profile switcher with the active name, change marker, and save status. Warnings and a failed switch collapse into one warning badge beside it, which opens a popover with the details, so the header keeps a single row. Switching from a modified profile offers **Save and switch** as the primary choice. **Manage profiles** opens the **Profiles** category directly in the Settings dialog.

The profile category shows the active profile and the number of changes from the saved profile at the top. The selected profile determines the comparison with the current configuration. The full saved configuration can be expanded below. Timestamps in the profile list follow the app language.

**Save in profile** shows the selected target profile. **Save as new profile** sits next to it. The pencil and bin icons **Rename** and **Delete** a profile. **Reset all changes** applies the active profile's saved values after confirmation. In the comparison, columns keep their width and long values wrap within their cell.

On a profile conflict, the notice appears in the app language directly below **Active profile**, before the profile list and the save actions. There you can choose **Load server settings** or **Save local changes as a new profile**.

**Apply** adopts the current settings. Named profiles are saved in the **Profiles** category. If loading fails, the profile controls and profile management offer **Retry**. Playing and analysis use the last confirmed settings or the built-in defaults. Running jobs keep the settings captured when they started.

## Extras

**Extras** contains **Benchmark**, **Engine duels**, **Database backup**, and
**Versions**. Use Left/Right or Home/End to switch tabs. NeonDojo remembers the
last chosen tab. The link in Settings opens **Benchmark**.
The selected tab names the tool, so the tools show no separate page title; each
keeps its heading for assistive technology.

Benchmark uses one engine selector for **Match analysis** and **Play-turn
latency**, which use compact text navigation below it. Each engine keeps its own
depth selections while the app is open.
The selected measurement type determines the setup, result columns and
comparison. Active runs remain visible across both measurement types.
The comparison table lists the median and range of the three most recent
matching runs for each engine and depth. History shows total times of one
second or more in seconds, minutes, or hours, with the exact milliseconds in the
tooltip, and shows progress counts only for runs that did not complete.
History headings (**Date**, **Engine**, **Ply**, **Total analysis time**,
**Ø analysis time / move** or **Ø play-turn latency**, and **Status**) sort the
table and reverse on a second click. Finished runs (completed, failed, or
cancelled) can be deleted permanently after an inline confirmation.
Reference methodology and per-run technical data can be expanded on demand.

Engine duels lists series beside the selected result on wide desktop windows.
**New series** sits above the series list and opens setup, with the optional
seed under **Advanced**. Series continue when leaving the tool. Results show
progress and both match win rates in one card with a share bar. When the sample
supports a confidence interval, a note says whether it includes 50%. Paired
matches are grouped by pair. Each result row offers **Analysis**, which opens
the match in the Analysis workspace, and an SGF download. **Repeat series …**
reopens setup with the settings and seed of the selected series. A series that
stopped without a counted match shows its status and diagnostic without empty
result tables.

Database backup shows the scope of a restore before file selection. NeonDojo
automatically checks each selected archive and compares its schema with the
destination. The preview shows the creation time and counts for matches, saved
positions, and flashcards. For older archives without a stored creation time,
a valid NeonDojo filename supplies the time, marked **from filename**. Only
a compatible archive enables **Review database replacement**.
The confirmation dialog shows the creation time and compares the backup counts
with the destination counts fetched when the dialog opens.
The **Difference** column shows the expected change in each count after
replacement. Increases are green with a plus sign, decreases are red with a
minus sign, and zero uses the regular text color.
After **Replace database**, the backend checks the archive again and validates
the rows during the restore transaction. Reload NeonDojo after success.

**NeonDojo → About NeonDojo** shows the build, copyright, license and engine availability. **Technical details** gives access
to the full commit, the engine version output, and the source commit of the
bundled NeonGammon release. **Copy version information** copies the report.

## Dice equity

Selecting **Dice equity** in the position evaluation loads the latest saved
calculation for the current position from the active analysis engine. If one
is still running, the tab waits for it. A missing calculation starts with the active engine and profile depth
and evaluates the 21 dice pairs used by the 36-cell grid.
Changing position requests missing results while this tab is visible.
Running jobs keep their captured depth and configuration.
The grid starts on the roll shown on the board and outlines it. Selecting a
cell previews that roll's best play on the board with its dice; **Reset
preview**, **V** / **Space**, and **[** / **]** work as for candidate previews
while **←** / **→** continue stepping positions.
After a submission or engine failure, selecting **Dice equity** again retries
once. Use **Recalculate dice equity** to run it again. **Delete dice equity** removes the displayed finished
calculation after a confirmation and does not start a new one until
**Dice equity** is selected again.
