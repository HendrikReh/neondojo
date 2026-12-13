# Study

Detailed behavior for the **Study** workspace (German: **Lernen**), learning reports, optional AI assessments, recurring-mistake analysis, FSRS flashcards, `.ndeck` exports, third-party Anki packages, and AnkiConnect review sync. For a guided overview, see the [Study & Flashcards user guide](../user-guide/study.md).

---

## Study

**Study** opens on **Overview**, followed by **Flashcards & Anki**, **Reports**, **My recurring mistakes**, and **Practice history** (switch tabs with **Left**/**Right** and **Home**/**End**).

- **Shared due counts & retention forecast:** Overview counts each due flashcard belonging to at least one deck once, even across shared deck memberships. **Review due cards** opens the deck holding the oldest due card and resumes any pending checked answer. A compact FSRS status strip reports **Reviewed today**, **7-day retention**, **Streak**, and **Upcoming reviews (7 days)** alongside inline **New cards per day** (default `10`, saved only when modified) and a **Recent reports** / **Recent practice** strip.
- **Mistake recommendations:** Preselects **My player profile** (or the active profile's player name), highlights up to three recurring mistake groups occurring across at least two matches, and links directly to **Players → Insights**. When no flashcards are due (or directly from the hero action **Practice top leak**), **Practice mistake group** opens the highest-cost group with ≥ 30 evaluable decisions (smaller groups remain playable from their rows).
- **Live refresh & error resilience:** Returning to Study or completing library/analysis mutations triggers stale-while-revalidate refreshes automatically. Failed loads in decks, topics, tags, practice history, or Anki sync history display an explicit error with **Retry** while preserving already-loaded items instead of showing empty lists.

---

## Reports

Each completed learning review is stored in the SQLite library as an immutable snapshot with its archived SGF — remaining accessible even if the corresponding library match is deleted.

- **Grouping & filters:** Point-match reports list individually; completed money games group under their session header (showing cumulative score and **Ongoing** / **Ended** status). Filter the archive with **All**, **Point matches**, **Money**, and **Assessed**. Each entry shows date, match name, score/format (with money games labeled cleanly rather than `0 pt`), play mode, learning aids, analysis depth, first-attempt PR (with an explanatory tooltip on `—` for assisted/unrated matches), and an **AI assessed** badge when an AI assessment is saved.
- **Inspecting a report:** Open via **Open report** (or **Tab** + **Enter**/**Space**). Point-match reports open in Study with **AI assessment** and **Decisions and attempts** tabs (**Left**/**Right** switches tabs, **⌘F** searches report text, **⌘C** copies selected text, **Escape** returns to the archive). Money-game reports open in a movable dialog.
- **Decision previews:** Selecting any decision renders the archived board in your active theme with **Initial**, **Arrows**, and **Final** views — requiring neither a library entry nor an engine run.

### AI assessment

Optional point-match coaching report covering an overall summary, ten backgammon topics (including observed hit-vs-nonhit comparisons, backgame anchor candidates, and 3-ply opening coverage), up to three key decisions linked to their archived boards, and practice tasks.

- **Starting & persistence:** Triggered explicitly via **Create AI assessment** at match end or inside **Study → Reports → Open report → AI assessment**. Stored per report version and interface language; reopening reads from the library. Transient database outages keep unsubmitted jobs queued and retry saving completed billed results for up to 2 minutes.
- **Configuration (`Settings → AI provider`):**
  - **OpenAI (default):** Uses the Responses API with default model `gpt-6.2-sol` and configurable **Reasoning effort** (`low`, `medium`, `high` [default], `xhigh`, `max`). Requests time out after 10 minutes.
  - **Compatible providers:** Enter any HTTPS Chat Completions base URL (e.g. `https://provider.example/v1`) and model ID (reasoning effort is omitted).
  - **Credential storage:** Saved in plaintext with owner-only permissions (`0600`) at `~/Library/Application Support/NeonDojo/assessment-provider.json` (excluded from database backups). **Remove saved key** reverts to environment fallback (`OPENAI_API_KEY`, `NEONDOJO_ASSESSMENT_MODEL`, `NEONDOJO_ASSESSMENT_REASONING_EFFORT` in `~/Library/Application Support/NeonDojo/.env` or process environment).
- **Privacy:** Sends only the game and decision data needed for the report; omits personal player names, free-text notes, and raw SGF. Diagnostic logs omit API keys, match data, and response text.

---

## My recurring mistakes

Groups a selected player's errors by **game plan** and **decision type** (*Checker play*, *Missed double*, *Premature double*, *Wrong take*, *Wrong pass*, and unclassified cube errors), combining database, game plan, **Theme** (including **Bearoff**), **Score situation**, and minimum-loss filters (defaulting to the **Blunder** threshold `0.080`, live-debounced with an applied filter chip when changed).

- **Player scope:** Matches full player names (case- and whitespace-insensitive, both colors), folding aliases of a real profile and all member aliases of a [virtual player profile](library.md#virtual-player-profiles) (including NeonDojo bot matches under platform `neondojo`). A note below coverage counts unanalyzed matches (showing `and N more` beyond 30) and links directly to **Player database → Analyze unrated matches …**.
- **Displayed analysis & source rules:** Each match contributes only decisions from its **Displayed analysis** (completed native analyses plus validated imported XG, BGBlitz, and GNUbg SGF checker results with comparable normalized/EMG units; MWC, unknown units, placeholders like `-99`, forced moves, deleted matches, and ongoing Competition games are excluded).
- **Metrics, ranking & Sticky Group Inspector:** Reports **Decisions** (`N`), error count, distinct matches, error rate, **Total normalized equity loss**, loss per 100 evaluable decisions, and **Earlier → recent** error-rate comparison (once each chronological half has ≥ 10 evaluable decisions; matches without a played date fall back to their local import calendar date). Switch ranking between **By impact** and **By loss rate**; small samples (`n < 30`) dim with a caution tooltip. Selecting any group populates the sticky right-hand **Group Inspector** (~360 px on windows ≥ 1,120 px, stacked below on narrower views) with its `#1`–`#20` decisions, live board, match/away/cube context strip, **Showing best** / **Showing played**, **Practice**, **Add to deck**, and **Explore in Positions**. Each table row also provides **Explore in Positions** and **Add to deck**.
- **Independent-matches filter:** Tick **Only matches played without learning aids** (shared between Overview and My recurring mistakes) to include only imported matches and Competition bot matches played without hints.
- **Decision index:** Backed by a maintained derived SQLite index refreshed transactionally as analyses, metadata, or player profiles change (omitted from backups and rebuilt automatically on restore).
- **Drilling a group:** **Practice** opens up to 20 distinct positions (largest losses first) with the match/away/cube context header and full keyboard shortcuts (**Enter** check/continue, **A** reveal answer, **Z** undo checker step, **N**/**D**/**T**/**P** cube actions, **Space** toggle your move / best play). Missed-double, wrong-take, and wrong-pass rounds mix in up to 10 correct decisions (capped at the error count) from the same scope so answers cannot be guessed from the group name.
  - Grading uses saved comparable evaluations or falls back to the configured analysis engine (capped at **3-ply for GNUbg and PureTD**, **2-ply for NeonGammon and TachiAI**). Feedback displays **What the plays do differently**, cube details, **Add to deck**, and **Open in Analysis**.
  - Finishing a round shows a **Session summary** with accuracy, **Practice avg loss** vs **Original avg loss**, **Improvement** (all three use the same set of graded attempts and exclude revealed answers), and one-click **Add N missed positions to deck**.
  - Practice does not create flashcards or alter FSRS schedules; checked answers log under **Study → Practice history** with a segmented chart switcher (**Mistakes**, **Practice similar positions**, **Transfer practice** — auto-selecting a populated mode), player/group filters, tooltips, **Practice again**, and a 6-column Transfer table.
  - Drag the vertical divider beside the board (or use keyboard arrows / double-click / **View → Reset Pane Widths**) to resize the practice board smoothly (width shared across Study reviews and practice dialogs in `ui-state.json`).

---

## Flashcards and Anki

### Create and manage decks

- **Adding cards from Analysis:** In **Analysis → Study cards**, add the current decision, collect game/match errors above the configured **Error** threshold (`0.020` default), or run **Suggest positions** (up to 10 decisions: up to 3 from recurring mistake groups plus largest losses). Supports checker, double/no-double, and take/pass questions.
- **Card identity & limits:** Identity is the board, full match context, and question type. A card can belong to multiple decks while sharing one FSRS schedule and review history. Each deck holds up to **1,000 cards**.
- **Deck management:** Open **Deck actions → Manage decks** to create, rename, or delete decks (deleting removes deck memberships while preserving cards, positions, and review history). **Find duplicates** detects shared or duplicated cards so you can consolidate memberships and pick which copy's review history to keep.

### Find and preview cards

- **Scannable table, sorting & deck counts:** Each deck lists today's due count alongside its total (`{today} today / {total}`, tracking due reviews and new cards separately). The five-column Flashcards table displays the decoded position summary (with game plan and FSRS stability subtitle), color-coded status (**New**, **Due**, or **In <interval>**), **Reviews**, and merged **Tags** (combining card tags and source position tags). Sort by question, due date, review count, creation date, or tags; navigate rows with **j**/**k** or **↑**/**↓** and refresh with **R** / **⌘R**. Use **Rows per page** below the table to choose **50**, **75**, or **100** (persisted locally on this Mac; changing size returns to page 1 with active filters and checked cards preserved).
- **Preview & filters:** Search across **All flashcards**, **Without a deck**, or a specific deck by text, player on roll, exact tag, comment text (reads live source notes including retained notes after match deletion), exact GNUbg Position ID, **Filters** (card type, **Game plan**, and **Review status**: **New**, **Due**, **Reviewed**), pressing **Enter** to submit inputs. The resizable preview shows the match/away/cube context strip, board, deck memberships, merged tags, comment excerpt, FSRS stability, **Review card**, and **Open in Analysis**.
- **Bulk operations (up to 200 cards across pages):** **Add to deck**, **Move cards**, **Remove from this deck** (all preserve review history), and **Delete permanently** (confirmed; deletes cards and review history).
- **Topic tags & Saved topics:** Hierarchical tags use `::` (e.g. `cube::take-point`), matching descendants by segment. Store filter + deck sets as **Saved topics** (applying a saved topic restores its deck or **Without a deck** scope alongside filters; deletion prompts for confirmation).
- **Extra study tools:**
  - **Practice (20)** / **Practice results:** Shuffled 10- or 20-card extra round across current filters without touching FSRS schedules (**Mark for review**, **Retry errors and marked cards**, **Resume practice**), showing match context, move explanations, **Add to deck**, and **Open in Analysis**.
  - **Transfer practice:** Baseline and follow-up rounds (repeat after 7–14 days) drawing up to 10 unseen analyzed decisions outside flashcard matches, with match context, optional confidence (**Sure** / **Unsure**), cause diagnosis, and personal takeaway.
  - **Pip count practice**, **Cube score variants** (money + two match scores), and **Timed preview** (adjustable question/answer timers).

### Review cards and export to Anki

#### Native card review and FSRS scheduling

- Every native card displays a decoded match/away/cube context strip (`Match to N (Xa / Ya)` or `Money`, Crawford/Jacoby/Beaver, cube value/owner, and dice) above the interactive board. Play checker moves (same GNUbg legal-step and last-checker bear-off rules as Playing; **Z** undoes a step) or pick cube actions (**N**/**D**/**T**/**P**). Press **Enter** to check (or **A** to reveal for self-assessment), toggle **Best decision** / **Your answer** on checker cards, edit tags inline (**Edit tags**) or jump via **Open in Analysis**, then rate **Again** (**1**), **Hard** (**2**), **Good** (**3**), or **Easy** (**4**). After checking, a subtle **Suggested rating based on your answer** hint appears without overriding your choice.
- **Grading threshold:** Legal answers with equity loss below the **Error** threshold in **Settings → Analysis** (`0.020` by default) count as **playable**; losses at or above it count as errors. Analysis provenance displays the exact engine name (**GNU Backgammon**, **NeonGammon**, **TachiAI**, or **PureTD**). When grading requires live evaluation, NeonDojo uses the configured analysis engine capped at **3-ply (GNUbg, PureTD)** or **2-ply (NeonGammon, TachiAI)**.
- **FSRS scheduling:** Native cards use Rust `fsrs` at **90% target retention** (**Again** = 60 seconds; first **Hard** without prior reviews = 10 minutes; later intervals in whole days with `Hard ≤ Good < Easy`).
- **Daily limits:** Native cards default to **10 new cards per local day** (configurable `0`–`1,000` in **Study → Overview**; due reviews have no cap). Imported Anki cards follow their Anki home deck's preset and day boundary.

#### Portable NeonDojo decks (`.ndeck`)

Choose **Deck actions → Export NeonDojo deck (.ndeck)** to write a versioned ZIP containing a SQLite database and packaged media (with optional learning progress, and optional all-source-media mode for JavaScript templates). Open `.ndeck` files from Finder or via **Import deck package** / **Import deck package with learning progress**. Reimporting merges cards by identity and respects **Deck actions → Existing Anki notes** (**Update from newer notes** [default], **Keep my notes**, or **Merge note types**).

#### Third-party Anki packages (`.apkg` / `.colpkg`)

NeonDojo reads Anki packages natively in Rust (no Python required), supporting legacy (`collection.anki2`, `anki21`) and modern zstd-compressed (`anki21b`) decks and whole collections:

- **Size limits (per package):** Up to **1 GiB** per file, 200 decks, 1 GiB decoded media (32 MiB per media file), 1 GiB expanded ZIP budget, 512 MiB combined rendered faces/CSS (2 MiB per face, 1 MiB per model CSS), and 1 MiB per protobuf preset. Packages exceeding limits roll back cleanly while remaining selected files continue.
- **Full-fidelity rendering:** Preserves source notes, fields, templates, CSS, tags, media, and deck option presets (FSRS and SM-2, including learning/relearning steps, interval fuzz, suspended/buried states, and full review logs when imported via **Import deck package with learning progress**). Supports standard/reversed cards, conditionals, text/hint/Japanese ruby filters, nested cloze, image occlusion, typed answers, and ordered `[sound:filename]` playback (WAV, MP3, AAC, M4A, AIFF, FLAC, Ogg Vorbis/Opus via WebKit) inside isolated reviewer frames.
- **XG2Anki interactive board:** Recognized XG2Anki **Backgammon Position** notes open directly on NeonDojo's interactive board using the note's XGID and best action (**Show original Anki card** switches back to the original template, including square-bracket display options and multiple-choice answers). Use NeonGammon when an imported money/match XGID sets an explicit cube cap or beaver rule.

#### Anki-compatible export and AnkiConnect sync

- **Anki-compatible copy (`.apkg`):** Writes a self-contained `.apkg` in Rust with stable note GUIDs, SVG diagrams, localized labels (including German cube labels), answers, tags, and comments — no external dependencies. **Import NeonDojo Anki deck** imports structured NeonDojo `.apkg` packages back (collection ≤ 32 MiB decompressed). To validate an exported `.apkg` against Anki Desktop, see [Verifying exported Anki packages](../testing/README.md#verifying-exported-anki-apkg-packages).
- **AnkiConnect live sync (`127.0.0.1:8765`):** With Anki Desktop open and AnkiConnect installed (set `NEONDOJO_ANKI_CONNECT_KEY` if an API key is configured):
  - **Send to Anki** imports a native NeonDojo deck into Anki using stable GUIDs.
  - **Sync Anki reviews** exchanges missing rated reviews bidirectionally by decision identity (even if moved in Anki). Until NeonDojo rates a card itself, each sync replays its Anki review history through FSRS so the first NeonDojo rating continues seamlessly from Anki's memory state; once NeonDojo rates it, each app keeps its own due dates.
  - **Sync reviews automatically** polls every ~10 seconds (retrying linked decks ~1 minute apart) while NeonDojo is running; switching Anki profiles pauses sync safely. After a database restore, re-enable automatic sync per deck.
  - **Anki sync** lists linked decks, statuses, last 100 sync runs (**History**), filters (**Failed runs only**, **Open errors only**, **Decks with open errors only**), and **Retry sync** / **Retry all open errors**.

Inspired by [Dirk Schiemann's Anki method](https://www.dirk-schiemann.de/the-anki-method.html), [XG2Anki](https://xg2anki.de/), and [AnkiGammon](https://ankigammon.com/). See the [Anki manual](https://docs.ankiweb.net/manual/importing/packaged-decks) and [`fsrs`](https://docs.rs/fsrs/latest/fsrs/) for upstream specifications.
