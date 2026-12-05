# Porting the main NeonDojo app from PostgreSQL to SQLite

**3 December 2026 · branch `claude/sqlite-main-port` · baseline `6c90ae37`**

Decisions taken on 3 December 2026: the main app moves to embedded SQLite and PostgreSQL is removed at cutover; an existing PostgreSQL library is carried over by a one-way transfer; the REST API on port 8787 is retired and its integration tests move to `BackendFacade`. This plan supersedes the product-decision sections of the [standalone plan](2026-12-01-standalone-mac-sqlite.md). Its [port contracts](2026-12-01-standalone-mac-sqlite.md#3-sqlite-implementation-if-selected) and [backup rules](2026-12-01-standalone-mac-sqlite.md#4-sqlite-native-backup-and-recovery) stay in force.

## Where the port stands

| | On SQLite | Still on PostgreSQL |
| --- | --- | --- |
| App | **NeonDojo Standalone**: XG import, decision and cube review, decision list, error search, practice results, match library, match edits and deletion, saved positions, backup, restore and library switch. [Workflows](../../../README.md#standalone-sqlite-decision-review) | The main app: every workspace behind `BackendFacade` |
| Code | `backend/src/decision_library/`, about 5,000 lines, 13 tables, schema version 8 | 926 SQL statements in 118 files, about 230 facade operations |
| Schema | Its own simplified match and decision model | 64 tables, 5 views, 23 triggers, 25 functions, 182 indexes, 179 check constraints |
| Tests | 21 plain tests on temporary files | 597 `#[sqlx::test]` cases; 516 of them drive the HTTP router |

The standalone library and the main schema model matches differently. The main library therefore gets its own schema that mirrors the PostgreSQL tables, and the standalone library is imported into it at the end ([step 8](#8-backup-standalone-libraries-and-first-launch)).

## How the code moves

**Storage.** [`sqlite_store`](../../../backend/src/sqlite_store/mod.rs) owns one writer thread and four read-only connections. A write is a closure that runs inside `BEGIN IMMEDIATE` and commits when it returns `Ok`. A read is a closure inside one snapshot. Nothing holds a transaction across an `.await`. Engine calls, parsing and file work happen between closures: read a versioned snapshot, compute, then compare and commit in one write.

**One function per storage operation, twice until cutover.** A ported module keeps its PostgreSQL functions and gains `<module>/sqlite.rs` with the same operations over `&Store`. `AppState` carries the active storage: `AppState::library()` returns the `Store` on a library, and a ported service function starts with `if let Some(library) = state.library()`. On a library `AppState.pool` is closed, so an operation that is not ported yet fails at once with HTTP 503 and `api::STORE_CLOSED`. At cutover the PostgreSQL arm and `AppState.pool` are deleted, and the compiler lists every leftover.

**Tests.** A ported area writes its behavior as scenarios over `BackendFacade` and runs them through the [parity harness](#runtime-as-built), on a library alone and against PostgreSQL. The same recorded answers from both stores are the parity check the area needs before it switches. The router-driven test files keep testing the REST API on PostgreSQL until it is retired at cutover.

### PostgreSQL constructs and their SQLite form

| PostgreSQL | Uses | SQLite form |
| --- | --- | --- |
| `FOR UPDATE`, `FOR SHARE`, `SKIP LOCKED`, `NOWAIT`, advisory locks | 60 + 23 + 6 + 3 + 25 | Removed. The write closure already holds the only write lock. Leases stay for crash recovery. |
| `now()`, `clock_timestamp()`, intervals | 111 + 17 + 43 | `WriteTx::now()` bound as microseconds; arithmetic in Rust |
| `= ANY($1)`, `unnest(...)` | 76 + 28 | `IN (SELECT value FROM json_each(?1))`, or chunked statements for bulk writes |
| `jsonb` operators `->`, `->>` | 141 | Same operators on JSON text |
| `#>`, `#>>` | 57 | `->>'$.a.b'` paths |
| `jsonb_build_object`, `jsonb_agg`, `jsonb_set`, `jsonb_array_elements` | 83 | `json_object`, `json_group_array`, `json_set`, `json_each` |
| `LATERAL` | 30 | Correlated subqueries or window functions; compare plans with `EXPLAIN QUERY PLAN` |
| `DISTINCT ON` | 3 | `row_number() OVER` |
| Data-modifying CTEs | 7 | Ordered statements in the same write closure |
| `lower(...)` search and unique keys, `COLLATE "C"` | 90 + 12 | `nd_lower(...)`, a deterministic Unicode lowercase registered on every connection, so expression indexes and generated columns keep their shape; `BINARY` collation |
| Trigram GIN indexes | 8 | FTS5 trigram index for three or more characters, scoped scan for shorter terms |
| Array columns (`board`, `dice`, `tags`) | 7 columns | `board` as a 26-byte BLOB, `dice` as two integers, tags as JSON text plus an indexed tag table |
| Triggers and PL/pgSQL functions | 23 + 25 | Pure functions used by the schema become registered SQL functions: `nd_lower` in [`sqlite_store::functions`](../../../backend/src/sqlite_store/functions.rs), `nd_match_context`, `nd_checker_pips` and `nd_analysis_has_values` in [`library::functions`](../../../backend/src/library/functions.rs). Row triggers with plain SQL bodies stay triggers. Statement-level work (fingerprints, analysis revisions, player catalog) runs in Rust inside the same write closure. [Objects owed by the area ports](#schema-objects-owed-by-the-area-ports) |
| Sequences | 4 | `job_events.id` and `move_analyses.id` are `AUTOINCREMENT` rowids. `matches.match_no` and `benchmark_runs.queue_no` draw from the `counters` table inside the write closure. |
| `LISTEN`/`NOTIFY` | 2 channels | `WriteTx::after_commit` publishing to in-process broadcast channels |
| `COPY`, `pg_dump`-style archive | backup | `.neondojo-sqlite` snapshots and generations from `decision_library/sqlite/backup.rs` |
| `sum` of `double precision` | | SQLite's `sum` of `REAL` compensates for rounding, PostgreSQL's does not, and neither fixes the order it adds in. Where an answer shows a sum of values saved at fixed precision, round the sum to that precision in code both stores share, as `analysis_statistics::summed_loss` does. |

`FILTER (WHERE …)`, window functions, `RETURNING`, `ON CONFLICT`, `UPDATE … FROM`, `IS DISTINCT FROM`, `NULLS FIRST|LAST` and row-value comparisons work unchanged.

### Column codecs

[`sqlite_store::codec`](../../../backend/src/sqlite_store/codec.rs) fixes one encoding per type: UUIDs as 16-byte BLOBs, instants as signed UTC microseconds, booleans as checked 0 or 1, JSON as text with SQL `NULL` kept apart from JSON `null`, boards as 26 signed bytes. Non-finite numbers are refused before they reach a `REAL` column.

### SQLite version

Shipped builds must link SQLite 3.51.3 or later. `sqlx-sqlite` 0.8.6 in the lockfile pins `libsqlite3-sys` 0.30, which bundles 3.46.0. Until SQLx is removed, a build that opens a library links the pinned archive through [`with_standalone_sqlite.sh`](../../../tools/with_standalone_sqlite.sh) and calls `sqlite_store::ensure_supported_sqlite()` before it opens one: the Standalone build at startup, the main app when it is started with `--main-library`. The main packaged build gets the wrapper when the library becomes its default ([step 9](#9-cutover)). After cutover, `rusqlite` moves to 0.39 with its bundled 3.51.3 and the wrapper is deleted.

## Steps

Each step lands as its own pull requests on `main`. Steps 3 to 7 can run in parallel once step 2 is in, one worktree per area.

### 1. Storage foundation

- [x] `sqlite_store`: writer thread with foreground and background lanes, snapshot reads, interruption of cancelled reads, rollback on error, panic and cancellation, post-commit hooks, passive checkpoints, schema versions with atomic upgrade and refusal of foreign or newer files.
- [x] Column codecs.
- [x] Schema functions registered on every connection, starting with `nd_lower`. A file that uses them cannot be written by a connection without them.
- [x] Main schema version 1 in [`library/schema_v1.sql`](../../../backend/src/library/schema_v1.sql): all 64 tables with their columns, keys, check constraints, generated columns and 87 B-tree indexes (93 since the library actions added six for foreign-key lookups), the `counters` table, and the rows a new PostgreSQL database starts with. Tests compare tables, columns, types, nullability, generated columns and sequences with the PostgreSQL catalog, and the three ported functions with their PL/pgSQL originals. Version 1 stays editable until the cutover release; from then on released versions are immutable. Until then opening a library compares its schema objects with what `schema_v1.sql` builds now and refuses a file from an earlier draft with the objects that differ. Views, triggers and search indexes follow with [their areas](#schema-objects-owed-by-the-area-ports).
- [x] [One-way transfer](#transfer-from-postgresql) from a PostgreSQL database inside one `REPEATABLE READ READ ONLY` snapshot into a new SQLite file, with row counts and a content hash per table. Rehearsed on the real library.

#### Schema objects owed by the area ports

Version 1 holds tables and B-tree indexes. Each area adds the objects below to version 1 together with the code that depends on them, as a trigger, a view, or Rust in the write closure.

| Object | PostgreSQL | Step |
| --- | --- | --- |
| Job event notification | `job_events_notify`: none, every job write already notifies in Rust after its commit (done) | 4 |
| Player catalog and source platform | `catalog_match_players` and `set_match_player_platform` as Rust in [`library::derived`](../../../backend/src/library/derived.rs) (done); views `player_match_sides`, `virtual_player_sides` (done) | 3 |
| Played-record fingerprint | `positions_played_record_insert`, `_update`, `_delete`; Rust in `library::derived`, written by the import (done) and by every later write to positions | 3 |
| System collections | `databases_protect_system`: two SQLite triggers (done) | 3 |
| Note search text | `annotations_search_text`: Rust in `library::derived`, written by every note save and copy (done) | 3 |
| Name and note search | 8 trigram indexes on `matches` and `annotations`: a `LIKE` scan (done; [timings](#notes-bookmarks-and-saved-filters-as-built)) | 3 |
| Tag lookup | `annotations_tags`: `json_each` over the tag array (done); `learning_cards_tags` | 3 and 5 |
| Either-die filter | `positions_browser_dice_any`: none, the browse checks both dice of each saved row (done) | 3 |
| Job source revision and progress pruning | `jobs_source_revision`, `jobs_prune_finished_progress`, `jobs_revision_update`: Rust in [`jobs::sqlite`](../../../backend/src/jobs/sqlite.rs), written by every job write (done) | 4 |
| Analysis revisions and review hits | `imported_analyses_revision_*` (the import's insert done in `library::derived`), `imported_analyses_drop_review_hits`, `match_analysis_games_revision_*` and `move_analyses_revision_*` (inserts done in [`match_jobs::sqlite`](../../../backend/src/match_jobs/sqlite.rs); deleting a job deletes its revision row with it; nothing updates them; the imported delete done in [`analysis_catalog::sqlite`](../../../backend/src/analysis_catalog/sqlite.rs)), `move_analyses_drop_review_hits` (none: nothing updates a saved decision) | 4 |
| Decision index invalidation | `matches_invalidate_decision_index`: Rust in `library::derived`, written by the metadata edit (done) and by later writes to players or import instants | 3 and 4 |
| Analysis catalog | views `primary_imported_analyses`, `analysis_catalog_sources`, `effective_analysis_selections` (done, for the browse) | 3 |

The transfer writes rows as they are: it drops every trigger of the new file before it loads and recreates them before it verifies.

#### Transfer from PostgreSQL

```sh
DATABASE_URL=postgres://user:password@host:port/database \
    tools/with_standalone_sqlite.sh cargo run --release --locked -p neondojo \
    --example transfer_postgres_library -- /path/to/library.sqlite3
```

[`library::transfer`](../../../backend/src/library/transfer.rs) reads PostgreSQL only. It refuses a database at another migration than the build's, and a schema that differs from `schema_v1.sql` in any table or column. All 64 tables are copied, derived ones included, so the SQLite library starts in the state PostgreSQL was in. Sequence positions carry over: a deleted match number or event id is not handed out again. JSON keeps the text PostgreSQL prints.

The destination appears only after reconciliation: PostgreSQL's row count, the rows it delivered and the rows SQLite stores agree for every table; an order-independent SHA-256 content hash of the delivered rows equals the hash of the rows read back; generated columns computed by SQLite equal PostgreSQL's; `foreign_key_check` and `integrity_check` pass; and the file opens as a library. A failed transfer leaves no file.

Rehearsal on 3 December 2026 against the live library (PostgreSQL 17, 1,271 MB, migration 108, Mac mini M4 Pro, SQLite 3.51.3):

| | |
| --- | --- |
| Tables and rows | 64 tables, 595,126 rows, all reconciled |
| Largest tables | `decision_index` 143,016 · `match_moves` 138,950 · `positions` 136,859 · `imported_analyses` 116,682 · `move_analyses` 47,092 |
| Time | 12.4 s copy, 7.1 s verification, 19.7 s wall clock |
| Peak memory | 832 MB |
| File | 1,486 MiB. PostgreSQL compresses large JSON and SGF values; SQLite stores them as text. |
| Sequences | `matches.match_no` 330, `benchmark_runs.queue_no` 39, `job_events.id` 2,936, `move_analyses.id` 52,149 |

Aggregates computed separately on both sides agree: reviewable imported analyses (114,410), pip sums, dice sums, decoded match contexts, source bytes, first and last import instant, and the summed equity loss.

### 2. Runtime on SQLite

- [x] `AppState` storage dispatch and `CoreRuntime` start on a library file (`--main-library <path>` during the port; `--sqlite-library` already starts the Standalone review).
- [x] One process owns the library: a lock on the sibling file `<library>.lock`, refusal of network volumes, complete shutdown before the lock is released.
- [x] Notifications leave a library from `after_commit`. They already travel over in-process broadcast channels since the issue 440 refactor. The job writes that publish them move in step 4, the restore in step 8.
- [x] Settings, configuration profiles, engine installations and opening-book settings. The core starts and the desktop reads and saves its configuration on SQLite.

#### Runtime as built

**Start.** `CoreConfig::on_library(path)` starts the core on a library file; `CoreConfig::new(options)` still starts it on PostgreSQL. The desktop takes the path from `--main-library <path>` and refuses a build that links SQLite older than 3.51.3:

```sh
tools/with_standalone_sqlite.sh cargo run --locked -p neondojo-desktop -- \
    --main-library /path/to/library.sqlite3
```

**Dispatch.** `AppState::library()` returns the `Store` when the state runs on a library. A ported service function starts with `if let Some(library) = state.library() { return sqlite::…(…).await; }`. On a library `AppState.pool` is a closed pool, so an operation that still needs PostgreSQL fails at once with HTTP 503 and "The PostgreSQL store is closed: the app is shutting down, or this operation has not moved to the SQLite library yet." No worker starts on a library until its area has moved; recovery of interrupted work moves with it.

**Ownership.** [`library::Library`](../../../backend/src/library/mod.rs) opens the file for one process: it resolves the folder, refuses a volume without `MNT_LOCAL`, and takes an exclusive lock on `<library>.lock`. A second start on the same file, from the same or another process, fails with "already open". `CoreRuntime::shutdown` drains workers and engine sidecars, closes every connection and only then releases the lock. The transfer and the unit tests open a file through `library::open`, which takes no lock. The lock is the POSIX record lock (`fcntl`) of [`sqlite_store::lock`](../../../backend/src/sqlite_store/lock.rs), shared with the Standalone library: a child process never inherits it, and an in-process registry refuses a second open in the same process.

**Checks between snapshot and commit.** PostgreSQL held a transaction and an advisory lock across the engine and book checks of a configuration write. On a library such an operation reads a snapshot, checks without a transaction, and commits only if the state revision and the settings version are still the ones it read; otherwise it answers with the usual `revision_conflict`. A settings save that lands during another operation's engine check therefore costs that operation a reload, where PostgreSQL made it wait.

**Notifications.** A ported write clones the `AppState` into `WriteTx::after_commit` and calls the existing `notify_job_status`, `notify_job_progress` or `notify_database_restored` there. Subscribers hear about a change after its commit and never about a rolled-back write.

**Parity harness.** [`library::parity`](../../../backend/src/library/parity.rs) runs one scenario through `BackendFacade` on PostgreSQL and on a new library and compares the recorded answers step by step, with new ids numbered by first appearance and times blanked. The same scenario runs on a library alone without a database server. The settings area has three scenarios in [`configuration/sqlite_tests.rs`](../../../backend/src/configuration/sqlite_tests.rs): initialization, saves and checks with a GNUbg that cannot start; the profile lifecycle with the checks skipped; and what a settings save and an installation check store. A fourth, opt-in scenario repeats the profile lifecycle and a settings save with the real GNUbg checks. The router-driven tests of the area stay as they are until the REST API is retired.

**Known differences.** Profile name keys are NFC-normalized and lowercased in Rust (`unicode-normalization`, `str::to_lowercase`) instead of by PostgreSQL's `normalize` and `lower`. Both stores order profiles by the bytes of that key.

### 3. Library

Match import for all formats, collections, browse and search, match edits, deletion and retention, duplicates, annotations, saved positions and bookmarks, position browser and filters, player directory, profiles and virtual players. About 240 statements in `store`, `databases`, `position_retention`, `annotations`, `position_browser`, `position_bookmarks`, `player_directory`, `player_scope`, `profiles`, `duplicate_matches`, `move_catalog`. It lands in slices, each a pull request:

- [x] **Collections and import.** List, create and rename collections; delete or empty a collection without matches. Import of every format with positions, game and move catalogs, imported analyses, the player catalog, the source platform, the played-record fingerprint and the analysis revision. The match summary and the competition review guard.
- [x] **Library browse and metadata.** `search_matches` with every filter, sort, numbered page and cursor; name and note search; the match row with analysis status, performance rating, notes and play session; reading and editing match metadata; the Library's analysis status of visible rows. The analysis catalog and player side views.
- [x] **Library actions.** Copy, move, delete with retention, tags, emptying and deleting collections with matches, duplicates, export, and the progress of tracked whole-match jobs. Copying carries completed jobs, checkpoints, move analyses and job events, so this slice also writes the job and analysis revision rows PostgreSQL derives in triggers.
- [x] **Notes, saved positions and bookmarks.** Annotations with tags and search text, saved positions, bookmarks and saved searches.
- [x] **Position browser.** Filters, the either-die filter, the move catalog reads.
- [x] **Players.** Player directory, merges and aliases, virtual profiles, `player_match_sides` and `virtual_player_sides`, `player_scope`.

#### Collections and import as built

**Derived rows.** PostgreSQL derives the player catalog, the source platform, the played-record fingerprint and the analysis revision in triggers. [`library::derived`](../../../backend/src/library/derived.rs) writes the same rows in Rust, called by the write that changes their source, inside its transaction. A port that writes `matches`, `positions` or `imported_analyses` calls the matching function after the statement that would have fired the trigger.

**Import.** [`store::matches::sqlite`](../../../backend/src/store/matches/sqlite.rs) writes a prepared import in one write: the collection check, the duplicate check on `(database_id, sha256)`, `match_no` from `counters`, the match, its player catalog, positions and fingerprint, games, moves and analyses. Conversion and parsing stay outside the write, as on PostgreSQL. Two imports of one file store it once.

**Parity.** [`library/import_tests.rs`](../../../backend/src/library/import_tests.rs) runs a collections-and-import scenario through the facade on both stores and compares every row an import writes, derived rows included, for eight XG, BGF, SGF and OpenGammon sources, and opt-in two `.mat` sources through GNUbg. The source platform rule and the competition review guard are compared with PostgreSQL's own trigger function and SQL expression.

#### Browse and metadata as built

**Views.** `schema_v1.sql` holds `primary_imported_analyses`, `analysis_catalog_sources`, `effective_analysis_selections`, `player_match_sides` and `virtual_player_sides`. They keep PostgreSQL's rules, with changes forced by SQLite: lateral joins become correlated subqueries, `primary_imported_analyses` keeps a record when no record of the same decision ranks before it ([why](#position-browser-as-built)), and the effective selection returns the chosen analysis id and derives the job id and source from it instead of a composite value. The catalog is three views, `analysis_catalog_match_jobs`, `analysis_catalog_position_jobs` and `analysis_catalog_imported`, and `analysis_catalog_sources` is their union: SQLite does not push a correlated `match_id` into a compound view, so a lookup through the union built the catalog of every match. The selection and the browse status look up each branch and pick the newest entry by a fixed-width text key. Every `->>` that PostgreSQL compares as text is cast to text.

**Column order.** `original` and `sgf` are the last columns of `matches`, `result` of `jobs`, and `state` and `sgf` of `play_sessions`. Reading a column stored after a large value walks the row's overflow pages; before the move, the occurrences of one position took 2 s on the real library because each one read its match's source file to reach `database_id`. The transfer maps columns by name, so the order is free.

**Browse.** [`databases/browse/sqlite.rs`](../../../backend/src/databases/browse/sqlite.rs) builds the same filters, sorts and pages. The plan, cursor checks and page assembly are shared with PostgreSQL. A cursor carries the sort value as PostgreSQL prints it, so both stores accept the same keys; the library binds it back as the stored type (microseconds, a packed score pair, a real). Without lateral joins, materialized CTEs choose a row's analysis once: per row of the page, and per matching row when the page is sorted by performance rating or analysis status.

**Metadata.** Reading the match row and editing metadata run on the library. An edit that changes the played date drops the match from the decision search's index, as `matches_invalidate_decision_index` does.

**Known differences.** Text sorts compare by code point; PostgreSQL compares by its database collation (`en_US.utf8` on the test server), which orders spaces, punctuation and accents differently. Name and note search scan with `LIKE` where PostgreSQL uses trigram indexes.

**Timings.** On the real library (230 matches, 595,126 rows, transferred from PostgreSQL), facade calls in one process, database execution plus row decoding:

| Case | SQLite | PostgreSQL |
| --- | --- | --- |
| Newest first, first page of 50 | 21 ms | 48 ms |
| By name | 21 ms | 28 ms |
| By White's performance rating | 21 ms | 167 ms |
| By analysis status | 19 ms | 208 ms |
| By tags | 11 ms | 20 ms |
| Page 3 with total | 3 ms | 15 ms |
| Text search | 3 ms | 15 ms |
| 50 of the 2,716 occurrences of the most frequent position | 30 ms | 49 ms |
| Analysis status of 50 rows | 10 ms | 15 ms |
| One match row | 1 ms | 11 ms |

`library::browse_tests::timings_on_a_library_file` measures them; it is ignored and needs `NEONDOJO_LIBRARY`, and with `NEONDOJO_POSTGRES` it also reads the source database.

**Parity.** [`library/browse_tests.rs`](../../../backend/src/library/browse_tests.rs) seeds PostgreSQL with eight imports, whole-match, game and position analyses in every state, two rated performance ratings, a stored and a stale analysis choice, four play sessions, match and position notes, edited metadata and a virtual profile, transfers it into a library, and runs one facade scenario on both: every sort in both directions walked by cursor, player and occurrence sorts, every filter, numbered pages, refusals, a cursor whose anchor left the filter, metadata reads and edits, and analysis statuses. A second test compares every row of the five views.

#### Library actions as built

**Actions.** [`databases/actions/sqlite.rs`](../../../backend/src/databases/actions/sqlite.rs) copies, moves, deletes and tags one match per write, as PostgreSQL uses one transaction per match. The library has one writer, so the duplicate check before a copy or move is final and the row locks PostgreSQL takes against concurrent copies, imports, note saves and job submissions are not needed. A copy takes the next `match_no` from `counters` and copies positions, games, imported analyses, moves, notes on every target, completed jobs with their checkpoints, saved decisions and a `completed` job event, and the analysis choice, mapping each id to its copy. Each table is copied in one statement that joins the id pairs, bound as one JSON parameter ([`IdPairs`](../../../backend/src/sqlite_store/codec.rs)). The job copy is built from the columns of `jobs`, as PostgreSQL's `jsonb_populate_record` copy is.

**Retention.** [`position_retention/sqlite.rs`](../../../backend/src/position_retention/sqlite.rs) moves the saved positions of a deleted match to a saved-position host before the delete, in the same order as PostgreSQL: the game catalog of a match imported before it existed, the rollout rules read from the stored file, the host match and the games of its positions, game and match notes, retained moves, imported analyses, rollouts of retained occurrences, whole-match jobs with decisions on retained positions (their performance rating cleared, their other decisions and checkpoints dropped), the positions and the analysis choice. Deleting or emptying a collection retains the saved positions of each of its matches.

**Derived rows.** Besides the rows of the earlier slices, these writes produce what PostgreSQL derives in triggers: `native_analysis_revisions` for jobs whose saved decisions or checkpoints change ([`derived::mark_native_analysis_rows`](../../../backend/src/library/derived.rs)), the imported analysis revision and dropped review hits when retention moves imported analyses, the player catalog of a copy and of a moved match, the platform of a host, and the search text of a note whose tags change or that is copied.

**Duplicates, export and job progress.** The duplicate finder groups by match length and played record with `row_number()` and lists the first 50 members of a group, read from `matches_played_record_idx`. Export reads the sources from one snapshot. The progress of tracked whole-match jobs keeps the competition review guard. When the Library follows the analysis status of its rows and tracked jobs together, `databases::library_job_statuses_in` reads both in one library read, as PostgreSQL reads them in one snapshot; the parity scenario takes the first snapshot `follow_library_jobs` sends.

**Parity.** [`library/actions_tests.rs`](../../../backend/src/library/actions_tests.rs) adds to the browse seed saved positions in four matches, notes on every target, rollouts of a retained position, a retained move and a dropped position, analysis choices of a job and of imported analyses, a match without a game catalog or rollout rules whose place names a source platform, a whole-match analysis of a running competition, and matches in Paused Matches and Engine Duels. It transfers the seed into a library and runs one scenario on both stores: tags with every outcome, copies and moves with every outcome and refusal, duplicates walked by cursor, job progress, exports of every format, deletions that are busy, retain context or recover a game catalog, refused and permitted collection deletions, and emptying Engine Duels. It then compares 17 tables row by row, with new ids numbered by first appearance and each store's revision tokens named `kept` or `new`. Mutations of the SQLite code were caught in 24 of 25 cases. The survivor copies a note's search text instead of deriving it; both give the same text.

**Indexes for foreign keys.** SQLite finds the children of a deleted row by the foreign key alone, and uses an index only if it leads with the key and its condition is at most `key IS NOT NULL`. `jobs.match_uuid`, `jobs.position_uuid` and `move_analyses.position_uuid` had only indexes with a `kind` condition, so deleting a match scanned both tables once per position: 40 s for the largest match, 136 s for a collection of 20 matches. Version 1 adds `key IS NOT NULL` indexes for them and for the three smaller tables with the same gap; `library::tests::every_foreign_key_leads_an_index_its_lookups_can_use` keeps every foreign key covered.

**Timings.** On the real library (230 matches, transferred from PostgreSQL), facade calls in one process. PostgreSQL ran only the read-only cases, since the live database is not written to:

| Case | SQLite | PostgreSQL |
| --- | --- | --- |
| Duplicates, first page (2 groups, 4 matches) | 4 ms | 42 ms |
| Progress of 50 whole-match jobs | 14 ms | 12 ms |
| Export 10 matches as SGF | 101 ms | 134 ms |
| Tag 20 matches | 76 ms | |
| Copy the largest match (5,735 positions) | 679 ms | |
| Copy 20 matches | 2.96 s | |
| Delete the copy of the largest match | 163 ms | |
| Delete a collection with its 20 matches | 823 ms | |
| Delete the largest match, retaining 100 saved positions | 201 ms | |

`library::actions_tests::action_timings_on_a_library_file` measures them on a clone of `NEONDOJO_LIBRARY` with this build's indexes; it is ignored, and with `NEONDOJO_POSTGRES` it also reads the source database.

#### Notes, bookmarks and saved filters as built

**Notes.** [`annotations/sqlite.rs`](../../../backend/src/annotations/sqlite.rs) reads, saves and searches notes. A checker move's note is its position's note, as on PostgreSQL. A save at version 0 inserts and gives way to a note saved first (`ON CONFLICT DO NOTHING`, then a conflict); a later save updates at the expected version. Both write the search text with [`derived::annotation_search_text`](../../../backend/src/library/derived.rs), as the `annotations_search_text` trigger does. The library has one writer, so the row lock PostgreSQL takes on the target during a save is not needed. The notes of a game keep the competition review guard.

**Search and tags.** The note search scans `search_text` with `LIKE … ESCAPE '\'` on the pattern [`literal_pattern`](../../../backend/src/annotations.rs) builds for PostgreSQL, filters a tag with `EXISTS (… json_each(a.tags) …)` and pages by id, after a cursor or at an offset with a total. There is no tag table and no FTS5 index: with 5,000 notes every search stays under 8 ms. [`sqlite_store::sql::Sql`](../../../backend/src/sqlite_store/sql.rs), shared with the browse, assembles the optional filters with numbered parameters.

**Saved positions.** [`position_bookmarks/sqlite.rs`](../../../backend/src/position_bookmarks/sqlite.rs) saves a position and, in the same write, its game plan ([`position_game_plans/sqlite.rs`](../../../backend/src/position_game_plans/sqlite.rs)) and the projection of its imported checker analysis ([`imported_analysis/projections/sqlite.rs`](../../../backend/src/imported_analysis/projections/sqlite.rs)). Saving it again keeps its time. A position of a match imported before the move and analysis catalogs existed first gets them from the stored source ([`ensure_source_catalogs`](../../../backend/src/store/matches/sqlite.rs)): parsed outside the write, written only if still missing, and logged and skipped on failure, as PostgreSQL does. The projection finds the position's primary record through `imported_analyses_position`.

**Saved filters.** [`position_browser/sqlite.rs`](../../../backend/src/position_browser/sqlite.rs) lists, creates, renames and deletes saved position filters with the same limit of 200, version checks and refusal of a missing collection. A unique violation on the name is the same conflict. The single writer replaces PostgreSQL's advisory lock around the count.

**Known differences.** Filter names sort by `nd_lower` and then by code point, and tags by code point; PostgreSQL uses its database collation.

**Parity.** [`library/notes_tests.rs`](../../../backend/src/library/notes_tests.rs) adds to the browse seed notes on a game, a cube move and a checker move, a long note, a tag outside Events, and an XG match without its move and analysis catalogs. It transfers the seed and runs one scenario on both stores: reads and saves with every refusal and conflict and a note kept as created, searches by text (umlauts, `%`, `_`), tag, kind and collection on numbered pages and by cursor, tags, game notes including a running competition, bookmarks of a legacy, an analysed and a missing position and of one whose game plan differs by side, repeated and batch removals, and saved filters with renames, a deleted collection and refusals. It then compares eight tables row by row and checks the legacy match's new revision token. Mutations of the SQLite code were caught in all 34 cases, after the seed gained the note kept as created and the position whose plan differs by side; before, a note inserted without its search text and a plan classified for the other player both survived.

**Timings.** On a clone of the real library (230 matches), facade calls in one process; PostgreSQL ran only the reads, on the live database with one note:

| Case | SQLite, 1 note | SQLite, 5,001 notes | PostgreSQL, 1 note |
| --- | --- | --- | --- |
| Text search | 0.5 ms | 4.3 ms | 12.4 ms |
| Tag search | 0.1 ms | 2.8 ms | 11.9 ms |
| Page 3 with total | 0.1 ms | 7.2 ms | 2.4 ms |
| Absent text | 0.04 ms | 1.0 ms | 1.8 ms |
| All tags | 0.7 ms | 5.0 ms (50 tags) | 3.1 ms |
| Notes of the longest game | 2.0 ms | 0.2 ms | 5.6 ms |
| Saved filters | 0.08 ms | 0.03 ms | 1.7 ms |
| Save a position with an imported checker analysis | 8.9 ms | | |
| Save a position without one | 6.9 ms | | |
| Save a note | 5.0 ms | | |

`library::notes_tests::notes_timings_on_a_library_file` measures them; it is ignored, needs `NEONDOJO_LIBRARY`, and with `NEONDOJO_POSTGRES` also reads the source database.

#### Position browser as built

**Browse.** [`position_browser/browse/sqlite.rs`](../../../backend/src/position_browser/browse/sqlite.rs) answers `search_saved_positions` with the same filters, 15 sorts, directions, numbered pages, cursors and refusals. The parent module's `BrowsePlan` validates the cursor and assembles hits, cursors and error classes for both stores, so only the row query differs. One CTE `filtered` holds each visible saved row's sort value, name, match, ordinal and id; the page reads the ids after the cursor's anchor with a row-value comparison and `NULLS LAST`, then the page's columns, notes and deck memberships by id. A cursor whose anchor left the results is the same refusal.

**Analysis.** PostgreSQL chooses each row's analysis in lateral joins. The library reads [`effective_analysis_selections`](#schema-objects-owed-by-the-area-ports) once per match in a materialized CTE, then each row's latest checker move analysis of the selected job or its current imported projection, and from them the engine, depth, loss and card readiness. The CTE covers every saved row when the Loss sort or the analysis or loss filters read it, and the page rows otherwise. The engine falls back to the catalog views `analysis_catalog_match_jobs` and `analysis_catalog_position_jobs`, read separately instead of through the union view.

**Sort encodings.** Dice sort by `min * 10 + max` and Score by `white * 65536 + black`, which order like PostgreSQL's two-element arrays; Tags sort by the sorted tags joined with `char(1)`, Decks and Comment by their texts joined with `char(10)`. The either-die filter checks `die1` and `die2` of each saved row; PostgreSQL's GIN index `positions_browser_dice_any` has no counterpart, since the browse starts from the saved positions. Both dice use `positions_browser_dice`, an expression index on `min(die1, die2), max(die1, die2)`.

**Catch-up.** PostgreSQL answers 503 while saved positions lack their game plans or imported projections, or their match lacks its move and analysis catalogs, until its browse-index worker has filled them in. A library runs no such worker, so the browse fills them in first: it catalogs such matches from their stored source, logging and skipping a source that fails, then classifies and projects every saved position still missing a row, in one write. The game decisions of an uncatalogued match are catalogued when read, and a source that fails there is an error. Readiness ([`learning/content/sqlite.rs`](../../../backend/src/learning/content/sqlite.rs)) shares the card mapping with PostgreSQL. A source that cannot be catalogued stays pending, so each browse tries it again; PostgreSQL's worker retries it too.

**Move catalog.** [`move_catalog/sqlite.rs`](../../../backend/src/move_catalog/sqlite.rs) reads a game's decisions and a single move with the competition review guard.

**Known differences.** Text sorts compare by code point after `nd_lower`; PostgreSQL uses its collation. The 503 answers above do not occur.

**Parity.** [`library/positions_tests.rs`](../../../backend/src/library/positions_tests.rs) adds to the browse seed native decisions with forced, unsolved and inconsistent forced records, later analyses of two positions in the same job (one without a best move), a position analysis with a usable candidate, in a match whose analysis is its import a second checker record of one position and a record of the same move whose position is gone, notes on a game, a position (with an umlaut) and a checker move, saved positions across eight matches including the first position of every game, two decks, and a match of Events deleted with its saved positions, which a host match keeps. It transfers the seed and runs one scenario on both stores: every sort in every direction walked by cursor, numbered pages, 38 filter cases, a walk of ready positions by loss, refusals, readiness, game decisions and moves, and a cursor whose anchor was unbookmarked. A second test strips game plans, projections and the move catalogs of the gnubg match and of every match whose saved positions have imported checker records from a transferred library, reads a game's decisions first and then three browses, and compares them with the complete library.

**Mutations.** 54 mutations of the SQLite code (browse filters, sorts, cursor, analysis choice, catch-up, move catalog, readiness, refreshes and the primary-record view) were caught in 50 cases by the library tests. The first run caught 37: the seed then gained what the survivors needed (an inconsistent forced record, later move analyses, imported records in a match selected by its import, a match kept by a host, an umlaut note, game starts with other scores, positions in both decks, a usable position job, and an unsaved position with an analysis), and the catch-up test gained matches whose projections need their catalogs and reads the game decisions first. The four survivors change nothing observable: the readiness of a position job checks its first candidate's notation, which an empty candidate list already lacks; the selected job's engine and the catalog's engine are the same expression; a game job holds only its own game's decisions; and an imported card does not read the catalog engine.

**Primary imported records.** `primary_imported_analyses` first ranked every imported record in a window, as PostgreSQL does. SQLite cannot filter a window by a correlated position or match before ranking, so each read that touched the view ranked all 116,682 records of the real library, and every browse took 4 to 7 s even with no saved position. The view now keeps a record when no record of the same decision ranks before it. It flattens into the query, a correlated filter reaches `imported_analyses_position`, and `+match_uuid` keeps SQLite off the match's unique index, which would read every record of the match. On the real library the view holds the same 116,682 rows as the window, checked with the real `nd_analysis_has_values`, and a full read takes 0.25 s instead of 3.5 s. The browse also starts its joins from `saved_positions` (`CROSS JOIN`), not from all 136,859 positions.

**Timings.** On a clone of the real library (230 matches, 136,859 positions), facade calls in one process, release build. The clone held no saved position, so the test then saved every 68th position (2,000). PostgreSQL ran only the reads, on the live database, which holds no saved position:

| Case | SQLite, none saved | SQLite, 2,000 saved | PostgreSQL, none saved |
| --- | --- | --- | --- |
| Default, first page of 50 | 2.3 ms | 48 ms | 36 ms |
| Default, page 3 with total | 1.5 ms | 58 ms | 35 ms |
| By loss, first page | 2.6 ms | 276 ms | 4,878 ms |
| By loss, page 3 with total | 3.5 ms | 338 ms | 4,734 ms |
| By tags | 1.3 ms | 92 ms | 197 ms |
| By decks, descending | 1.3 ms | 47 ms | 186 ms |
| Ready, first page | 2.4 ms | 182 ms | 351 ms |
| Ready, page 3 with total | 3.5 ms | 338 ms | 4,168 ms |
| Text | 1.4 ms | 46 ms | 108 ms |
| Either die | 1.3 ms | 39 ms | 49 ms |
| Opening plan | 1.3 ms | 40 ms | 140 ms |
| First browse after saving, filling in 2,000 plans and projections | | 939 ms | |
| Readiness of 100 | | 85 ms | |
| Decisions of a game | | 0.3 ms | |

About 22 ms of each browse with 2,000 saved positions is the check for missing plans and projections. Before the view changed, the same browses took 7 to 18 s and readiness of 100 took 9 s. `library::positions_tests::browse_timings_on_a_library_file` measures them and prints the query plans; it is ignored, needs `NEONDOJO_LIBRARY`, takes `NEONDOJO_SAVED` for the number of positions to save, and with `NEONDOJO_POSTGRES` also reads the source database.

#### Players as built

**Directory.** [`player_directory/sqlite.rs`](../../../backend/src/player_directory/sqlite.rs) lists, searches, pages and sorts profiles with the same filters, cursor and refusals. The parent module's `ListPlan` validates a request and assembles the page for both stores. Details read the aliases, the rateable matches from `player_match_sides` and the ratings. Renames, aliases and merges keep the version checks and refusals. A merge moves the aliases, gives the destination the source's virtual profile when it has none, bumps that virtual profile and deletes the source, in one write. The library has one writer, so the row locks PostgreSQL takes are not needed. The game count looks the games up by match (`g.match_uuid IN (…)`); PostgreSQL's `EXISTS` form scanned every game once per profile and took 33 ms for the first page of the real library instead of 3 ms.

**Ratings.** `RatingHistory` builds a scope's ratings for both stores from the rated sides of each match's latest complete whole-match analysis per rating profile. The library finds that analysis as the one without a newer analysis of the same profile, where PostgreSQL uses `DISTINCT ON`. A side's saved checker losses are added in `move_analyses.id` order on both stores: PostgreSQL now sums with `ORDER BY a.id`, and the library adds the values in Rust. SQLite's `sum()` compensates rounding and PostgreSQL's does not, so `sum()` would differ in the last bits. The points of one match follow by rating profile and side; before, PostgreSQL's plan decided their order. A match without a played date uses its import date in UTC.

**Virtual profiles.** [`player_directory/virtual_profiles/sqlite.rs`](../../../backend/src/player_directory/virtual_profiles/sqlite.rs) creates, renames, fills, empties and deletes virtual profiles and chooses "me", with the same version checks and refusals. A name another virtual profile has without regard to case is the same conflict, through the unique index on `nd_lower(name)`.

**Player scope.** [`player_scope/sqlite.rs`](../../../backend/src/player_scope/sqlite.rs) holds the side SQL the ratings use and the name resolution: names, display names, choices and "me". Their callers, the mistake statistics, the decision search and transfer practice, move with steps 4 and 5. Until then only the parity test calls the name functions, and `expect(dead_code)` marks them, so the first caller has to remove the mark.

**Known differences.** Names sort by `nd_lower` and then by code point, aliases and platforms by code point; PostgreSQL uses its database collation.

**Parity.** [`library/players_tests.rs`](../../../backend/src/library/players_tests.rs) adds to the browse seed nine rated whole-match analyses: the latest and an older one of one rating profile, a second rating profile of the same match, saved decisions whose sum depends on the order they are added in, one without saved decisions, an incomplete one, one of an older source, one of a running competition, a finished money game with a side without decisions, and one of a match whose two sides are one profile. It adds 63 profiles listed by their own name (one with an umlaut, one with `%` and `_`), a profile sharing another's display name, one without aliases that comes to share a display name with one that has them, a second name for one of two profiles with the same match name, an alias moved to another profile, and a match without its game catalog. It transfers the seed and runs one scenario on both stores: the player scope's names, display names, choices and "me" for every match name, before and after; the directory walked by cursor and on numbered pages in every sort and direction, with searches and refusals; details; renames, aliases and merges with every refusal; virtual profiles created, renamed, filled, emptied and deleted; and "me" chosen, switched and cleared. It then compares profiles, virtual profiles and match sides row by row, and checks that the scenario reached its cases.

**Mutations.** 42 mutations of the SQLite code (display name, listing and alias search, counts, sorts, cursor, exclusion, shared names and platforms, rating selection and history, merges, aliases, virtual profiles, "me" and the player scope) were caught in 41 cases by the parity test. The first run caught 35: the seed then gained what the survivors needed (an alias in capitals with an umlaut, a profile with two matches and a match without games, a name with `%` and `_`, two aliases that match one search, a profile without aliases sharing a display name, and a second name for one of two profiles with the same match name). The survivor drops the side from the order of a match's rating points; that ordering is shared Rust code, so both stores change together and parity cannot see it.

**Timings.** On a clone of the real library (230 matches, 195 profiles), facade calls in one process, release build. PostgreSQL ran only the reads, on the live database, which had gained 5 matches and 2 profiles since the transfer:

| Case | SQLite | PostgreSQL |
| --- | --- | --- |
| Directory, first page of 50 | 3.0 ms | 12.6 ms |
| By matches, first page | 1.3 ms | 16.2 ms |
| By games, page 2 with total | 1.2 ms | 7.2 ms |
| Search names and aliases | 1.2 ms | 4.6 ms |
| Details of the profile with the most matches (43 matches, 42 rating points) | 7.6 ms | 13.9 ms |
| Virtual profiles | 8.2 ms | 12.3 ms |
| Details of a virtual profile with 2 members and 19 matches | 2.4 ms | |
| Names of one match name | 0.25 ms | 3.3 ms |
| Choices of all 196 match names | 5.2 ms | 12.2 ms |

`library::players_tests::players_timings_on_a_library_file` measures them and prints the plan of the game count; it is ignored, needs `NEONDOJO_LIBRARY`, and with `NEONDOJO_POSTGRES` also reads the source database.

### 4. Analysis and jobs

Job queue, claims, leases, checkpoints and recovery; match analysis; imported analyses and the analysis catalog; statistics and timing; review decisions and hits; browse indexes; similar positions; recurring mistakes; position rollouts; benchmarks; match assessments. About 330 statements. Workers claim inside one write closure and keep `lease_token` fencing for restarts. It lands in slices, each a pull request; the job queue comes first because every other slice runs on it:

- [x] **Job queue and position jobs.** Submission, reads, the status batch and event streams, cancellation, claims, lease recovery and release, heartbeat, progress and completion. The job worker runs on a library and executes position analysis and dice jobs.
- [x] **Match analysis.** Match job submission with its game scope, checkpoints, move analyses and game summaries, timing, remaining time and estimates, the latest analysis and the comparison runs. The worker then claims match jobs.
- [x] **Analysis catalog and imported analyses.** The catalog with its selection and deletion, the position jobs it lists, imported analysis reads and position analysis results.
- [x] **Statistics and assessments.** Match and job statistics, move assessments, and the batch review of one analysis they read. The match assessment worker moves to [step 5](#5-study): it reports through `study::report_checkpoint`.
- [ ] **Review decisions and browse indexes.** Numbered review pages and hits, the browse index worker and similar positions.
- [ ] **Recurring mistakes.** The index and its search, with the player scope's names and choices.
- [x] **Position rollouts.** Rollout targets, submission and execution. The worker then claims rollouts.
- [x] **Benchmarks.** Benchmark runs and their worker, which takes priority over analysis jobs.

#### Job queue as built

**Queue.** [`jobs::sqlite`](../../../backend/src/jobs/sqlite.rs) holds each transition of [`jobs`](../../../backend/src/jobs.rs) as one write: submission, cancellation, the claim with lease recovery, release on shutdown, completion, lease renewal and progress. Each is fenced by `(id, lease_token)` and by the lease's expiry against the transaction's `now()`, as on PostgreSQL. The library has one writer, so the claim needs neither the advisory lock nor `FOR UPDATE SKIP LOCKED`. The services in [`api::jobs`](../../../backend/src/api/jobs.rs) and the competition guard in [`play::review_gate`](../../../backend/src/play/review_gate.rs) read the store `state` runs on. Notifications, cancellation of running work and the browse wake-ups stay shared by both stores.

**Triggers.** Submission reads the source revision of the position's match (`jobs_source_revision`). Every write that finishes a job deletes its progress events (`jobs_prune_finished_progress`). Every status change of a match job gives its saved analysis a new revision through `library::derived::mark_native_analysis_rows` (`jobs_revision_update`).

**Worker.** The runtime starts the job worker on a library; the other four workers still start on PostgreSQL only. When it opens a library, it recovers every job still running, not only those whose lease expired: the file lock makes this process the library's only owner and its worker has not started, so each of those leases belongs to a process that is gone. The jobs are requeued at once, or failed after their third attempt, as an expired lease is (`runtime::tests::a_library_recovers_interrupted_jobs_when_it_opens`). PostgreSQL waits for the lease because another process may still hold it. A worker on a library claims analysis, dice, match and [rollout](#position-rollouts-as-built) jobs. A queued [benchmark](#benchmarks-as-built) runs before them, as on PostgreSQL. The slot count reads the library's settings. Running a position job reads the position and its cube rule there; a match without a game catalog gets one from its source first, as on PostgreSQL.

**Known differences.** Claims break ties on the creation time by id; PostgreSQL leaves their order open. Lease recovery fails a checker rollout without lines at progress 99, as PostgreSQL's `least(99, NULL)` does. Event ids differ after a transfer, since PostgreSQL's sequence counts the pruned progress events.

**Parity.** [`library/jobs_tests.rs`](../../../backend/src/library/jobs_tests.rs) adds to the browse seed running jobs whose lease expired after one attempt and after three (an analysis, a dice job with progress events, three rollouts with one, three and no lines, and a whole-match job with its timing and a saved revision), running jobs whose lease holds (a GNU Backgammon and a NeonGammon analysis), a queued NeonGammon and a queued legacy analysis, and a finished analysis of a position in an unfinished competition. It transfers the seed and runs one scenario on both stores: reads of jobs and positions with every refusal, the status batch, submissions with deduplication and refusals, event streams before, during and after work and resumed after an event, cancellation of queued and running jobs, two claims with progress fenced by the lease and a release, and every remaining job run. It then compares jobs, events, timings and revisions row by row, and checks that the scenario reached its cases. On a library a queued rollout is then claimed with the analyses, oldest first. With `GNUBG_BIN` the ignored `job_queue_with_gnubg_matches_postgres` runs the same scenario with GNU Backgammon, and the analysis and dice jobs complete with the same results on both stores.

**Mutations.** 40 mutations of the SQLite queue (submission and deduplication, source revision, events and their pruning, cancellation, lease recovery and its timing reset, claims, release, completion, progress, the status batch, event streams, the position and cube rule a job reads, and the competition guard) were all caught by the parity test. The first run caught 37: the scenario then gained a resubmission after a cancelled job with the same key, progress on a claim that is released and later fails, and a stream that starts after a finished job's last event while later jobs have newer ones.

#### Match analysis as built

**Queue.** [`match_jobs::sqlite`](../../../backend/src/match_jobs/sqlite.rs) holds the match analysis's writes and reads on a library: submission with its game scope and deduplication, the latest job, the comparison runs, the worker's timing and game checkpoints, the remaining-time sample and the pages of move analyses. Submission refuses a missing or collection-only match, a game the match does not have and a match without games, with PostgreSQL's messages. A match without a game catalog takes its games from its source, parsed outside the write and checked against the source revision and hash inside it. The handlers in [`api::analysis`](../../../backend/src/api/analysis.rs), [`analysis_timing`](../../../backend/src/analysis_timing.rs) and [`benchmarks::estimate`](../../../backend/src/benchmarks/estimate.rs) read the store `state` runs on, and the worker's [`match_jobs::checkpoint`](../../../backend/src/match_jobs.rs) validates a game once and writes it to either store. `jobs::JobStore` names the store a lease, timing or checkpoint write goes to.

**Fences.** Each checkpoint is one write: the lease check, the game's decisions and summary, the confirmed timing, the job's progress with a renewed lease and the progress event. Timing writes are fenced by the lease token and attempt as on PostgreSQL. `start_game` stamps the wall clock, PostgreSQL's `clock_timestamp()`; every other write uses the transaction's `now()`.

**Triggers.** A checkpoint gives the job's saved analysis a new revision through `library::derived::mark_native_analysis_rows` (`move_analyses_revision_insert`, `match_analysis_games_revision_insert`). `move_analyses_drop_review_hits` needs nothing: it acts on updates, and nothing updates a saved decision. Deleting saved analyses is part of the [catalog](#analysis-catalog-as-built).

**Comparison runs.** PostgreSQL's `DISTINCT ON` becomes the first row of each engine, depth, status and scope under `row_number()` in the same order.

**Estimates.** [`benchmarks::sqlite`](../../../backend/src/benchmarks/sqlite.rs) reads the machine id and the completed runs that match an engine installation, depth, machine and reference. A GNU Backgammon estimate takes the version a running [benchmark](#benchmarks-as-built) verified instead of probing the engine, on both stores.

**Known differences.** A checkpoint that fails after its decisions are inserted, such as one whose timing belongs to an earlier attempt, uses up decision ids on PostgreSQL, whose sequence ignores the rollback; the library hands the same ids out again. Later decisions keep their order on both stores.

**Parity.** [`library/match_analysis_tests.rs`](../../../backend/src/library/match_analysis_tests.rs) adds to the browse seed a stand-in NeonGammon installation; a matching benchmark run beside an older one and newer ones that differ in engine, path, version or depth; a match without a game catalog and the collection-only copy of a match whose source was removed, with the analysis it kept; finished whole-match jobs that the latest job and the comparison runs have to tell apart (one of an earlier source revision, one newer than a summarized checkpoint without a summary of its own, failed ones beside a queued one, and a completed one that did not complete every game); and running match jobs with observed timing, timed by the benchmark's rate, without timing, on a second attempt, on a stale attempt and with an expired lease. It transfers the seed and runs one scenario on both stores: estimates at several depths and scopes, of a match without a catalog included; the latest job per scope and engine and the comparison runs per scope; remaining time of every kind of job; the refusals of a match in an unfinished competition; every timing write and checkpoint on the seeded jobs, fenced by an expired lease, a stale attempt and missing timing, including a timed checkpoint on top of measured time and an untimed one; submissions with deduplication and every refusal; a claim with timing initialization, game starts, sampling and checkpoints, each also tried with another lease; a release and the runs; resubmissions after the work beside finished jobs and jobs of another scope, with their runs; and pages of move analyses with every filter, cursor and refusal, over a game with forced and unavailable moves that carry losses. It then compares jobs, events, timings, decisions, game checkpoints and revisions row by row, and checks that the scenario reached its cases. With `GNUBG_BIN` the ignored `match_analysis_with_gnubg_matches_postgres` runs the same scenario with GNU Backgammon, and the whole-match jobs complete with the same analyses on both stores.

**Mutations.** 96 mutations of the SQLite code (submission and deduplication, the latest job, the comparison runs, the source a run reads, the lease and timing fences, every timing write and checkpoint write, the remaining-time sample, the move pages and their cursor, the benchmark runs an estimate matches, and the estimate's reads) ran against both parity tests; 84 were caught. The 12 survivors are equivalent: the handler refuses a missing match, a removed source, an invalid game scope, a game outside the match and a match without games before the store's own guards, as on PostgreSQL; every write that takes a job out of `running` clears its lease token, so the status fence never decides alone; nothing reads the instant `start_game` stamps, only whether it is set; the errors-only page's loss bound follows from its grade filter; and `compatible_estimate` rejects every run the benchmark query's status, play, machine and reference filters drop, since the schema gives a non-completed run and a play run no analysis rate or reference and every run shares one reference hash. A first pass caught 10 of the first 43; the scenario then gained the seeds and steps listed under Parity.

#### Analysis catalog as built

**Reads.** [`analysis_catalog::sqlite`](../../../backend/src/analysis_catalog/sqlite.rs) lists a match's catalog from `analysis_catalog_sources`, newest first, with PostgreSQL's cursor (shared in `analysis_catalog::Cursor`), its position filter, the stored and the effective choice, and the depth of a job entry taken from the job. It resolves and stores a choice, deletes a finished job or the imported analyses, reads a position's result from the chosen imported records, position job or whole-match decision, and lists and removes a position's dice and analysis jobs. [`imported_analysis::sqlite`](../../../backend/src/imported_analysis/sqlite.rs) reads the imported summary of a match and the records of a position or of a source move, and [`imported_analysis::rollout`](../../../backend/src/imported_analysis/rollout.rs) reads an XG rollout from the stored archive, through the same cache as PostgreSQL. Each call checks the competition review guard, as PostgreSQL does. The conversion of a job, record or decision into the response is shared by both stores in `analysis_catalog::results`.

**Triggers.** Deleting imported analyses gives the match a new imported revision through `library::derived::mark_imported_analysis_rows` (`imported_analyses_revision_delete`), only when a record was deleted. Deleting a job deletes its decisions, checkpoints and revision row with it, so the delete triggers of `move_analyses` and `match_analysis_games` have nothing left to mark.

**Catch-up.** A match imported before the library catalogued imported analyses has them catalogued from its stored source when the catalog, a choice, the imported summary, records or a position result first reads them ([`ensure_imported_catalog`](../../../backend/src/store/matches/sqlite.rs)): parsed outside the write and written only if still missing. PostgreSQL answers 503 `index_preparing` until its browse-index worker has catalogued them; a library runs no such worker. This is the one known difference.

**Order.** PostgreSQL's `DISTINCT ON` in the position jobs becomes the first row of each kind under `row_number()`. The imported summary lists distinct engines and depths by `ORDER BY`; PostgreSQL's `array_agg(DISTINCT …)` sorts by the database's collation, which compares bytes on the servers NeonDojo runs on.

**Parity.** [`library/catalog_tests.rs`](../../../backend/src/library/catalog_tests.rs) adds to the browse seed saved decisions for two whole-match jobs (one with a cubeless checkpoint rule and a cube decision saved before a checker play of the same position), a running job with a checkpoint, eight position jobs of analysis and dice kinds (cubeless and cubeful rules, a NeonGammon engine, a tie on the creation time across a page boundary, older source revisions, queued, running, completed and failed), readable imported data, a position whose imported records were deleted, a stale choice and a match whose imported analyses are not catalogued. It transfers the seed and runs one scenario on both stores: catalog walks of two entries per page for a match and for positions, refusals, position results of every source including a decision with two imported records, choices that replace and clear another and their refusals, position jobs by engine, refused and permitted removals, imported summaries, records of a position, of a position with XG rollouts and of a move, checker and cube rollouts, catalog deletions with every outcome, and the walks after them. It then compares jobs, move analyses, game checkpoints, imported analyses, choices and revisions row by row, and checks that the scenario reached its cases. A second test resets the imported catalog before each of six reads on a library and checks that each catalogues the match, where PostgreSQL answers 503.

**Mutations.** 67 mutations of the SQLite code (catalog entries, depth, position filter, cursor and order, the stored and effective choice, deletion and its guards and revision, choices and their resolution, position results, position jobs and their removal, imported records, summaries and catch-up, and the rollout's guards and cache) were all caught by the library tests. The first run caught 63: the seed then gained a cube decision saved before a checker play of the same position, and the scenario gained the records of a position with XG rollouts, a choice that replaces another, and catalog reads after replacing and after clearing a choice.

#### Statistics and assessments as built

**Batch review.** [`review_decisions::sqlite`](../../../backend/src/review_decisions/sqlite.rs) reads every decision of one analysis, of a game or a kind, as statistics and move assessments read them: PostgreSQL's `load_all_review_on`. `REVIEW_SQL` keeps its shape; the source move and the position travel as columns and become the same JSON the projection reads, and the lateral next checker play becomes a correlated subquery. Both stores share the scope, the single-position review and the scan's projection, grading and filters in `review_decisions` (`SelectedScope`, `ScanSpec`, `scan_batch`, `finish_scan`), so the library port is the SQL and the reads. Numbered review pages and their hit sets stay on PostgreSQL until the review slice.

**Statistics.** [`analysis_statistics::sqlite`](../../../backend/src/analysis_statistics/sqlite.rs) reads a whole-match job's statistics: the job and its source checks, the game rows with their checkpoints, and the decision totals with the grades they were saved with and the grades the current thresholds give them, as one read. A match without a game catalog takes its games from its source, as on PostgreSQL. [`analysis_statistics::catalog::sqlite`](../../../backend/src/analysis_statistics/catalog/sqlite.rs) reads the statistics of a match's chosen analysis: a whole-match job's through the job statistics, imported ones from the batch review, the positions and the explicit cube actions. Both stores share the summaries in `analysis_statistics` (`assemble`, `summarize_imported_entry`). [`move_assessments::sqlite`](../../../backend/src/move_assessments/sqlite.rs) reads the checker marks of a game from the batch review; `checker_marks` is shared.

**Loss sums.** The statistics of a game whose checkpoint predates game summaries add its decisions' losses in SQL. The sums now round to the six decimals the losses are saved with, on both stores: PostgreSQL added them in the order of its plan without compensation, SQLite adds them with it, and the last bits differed. PostgreSQL's answers lose that binary noise and nothing else.

**Catch-up.** Statistics, marks and the batch review catalogue a match's moves and imported analyses from its stored source when they are missing, as the [analysis catalog](#analysis-catalog-as-built) does for imported analyses. PostgreSQL answers 503 `index_preparing` until its browse-index worker has catalogued them. This is the one known difference.

**Parity.** [`library/statistics_tests.rs`](../../../backend/src/library/statistics_tests.rs) adds to the browse and catalog seeds whole-match jobs whose checkpoints hold decisions of every evaluation status, losses on a grade threshold, unavailable plays with losses no grade counts, and cube decisions before rolls. They cover: every game of a match with two cubeless games, one evaluated with the cube; one game; a failed job whose first checkpoint has no summary and that holds decisions of a game it never checkpointed; a job missing one saved decision; every game of a long match, with forced plays and checkpoints without summaries, whose review runs past one scan batch and ends that batch on a checker play; and a job of a match without a game catalog. It adds jobs in an unfinished competition, of an earlier source revision and of a removed source, a catalogued match without analyses, and two imported records of a later game of the rollout match: one by another engine, one whose position was deleted. It transfers the seed and runs one scenario on both stores, under the default thresholds and again under coarser ones: job statistics of every job; statistics of every game scope of the chosen analysis (jobs, position analyses, the automatic and the stored choice, imported analyses and imported rollouts); checker marks with every refusal; and the batch review by game and kind. It checks that the scenario reached its cases, including that the coarser thresholds grade fewer errors. A second test resets the move and imported catalogs of two matches before each of six reads on a library. It checks that each read catalogues them and answers as a read that catalogued them before, that refused reads of a match in an unfinished competition catalogue nothing, and that PostgreSQL answers 503.

**Mutations.** 69 mutations of the SQLite code (the review gate and its catch-up, the review SQL's checkpoint join, event numbering, ids, imported filters, cursor, order and next checker play, the scan's batches, the job statistics' source checks, game rows and fallback, the decision totals' grades, bounds and checkpoint join, the match statistics' gates, choice and inputs, and the checker marks' scope) ran against both library tests; 59 were caught. A first pass caught 43; the seeds and steps above then caught 16 more, and found that the loss sums differed in their last bits (see Loss sums). Nine survivors are equivalent:
- the review gate's missing-match check, the match statistics' missing-match check and their game check repeat refusals the selection and the batch review make with the same answer;
- the next checker play's `>` and `kind = 'checker'` cannot change the result: only checker moves have positions, and a cube decision whose source move is a checker play has a checker ply, which skips the subquery;
- the totals' game filter repeats the checkpoint join, since a game job checkpoints only its game;
- the statistics' game-catalog check is unreachable, because imported records reference their game;
- the order of the statistics' positions matters only past the position limit, which refuses;
- the marks' order of `analysis_id` and `job_id` follows the handler, which refuses the two when they differ.

The tenth, the slice's `kind = 'checker'` order, changes an answer only when a scan batch ends between a cube and a checker record of the same imported move. That needs an imported analysis longer than one batch, and the corpus has none.

#### Position rollouts as built

**Storage.** [`position_rollouts::sqlite`](../../../backend/src/position_rollouts/sqlite.rs) reads a rollout target and its latest 50 rollouts of a subject, and queues a rollout, on a library. The source of a position or a source move is the same row PostgreSQL reads, with its dice from `die1` and `die2`; a move with a position is that position's occurrence. The competition guard runs where PostgreSQL runs it, through `play::require_review_available_sqlite`. The services in [`position_rollouts`](../../../backend/src/position_rollouts.rs) read the store `state` runs on; choices, preparation, the engine snapshot and its rollout probe are shared by both stores.

**Rules.** `Source::recorded_rules` gives the beaver rule and cube limit a match records, and `rules_from_original` completes them from its original file, at most 32 MiB, as on PostgreSQL. The library reads that file only when the match does not record both.

**Submission.** The library has one writer, so the submission needs no `FOR SHARE` on its match and no retry around the insert. One write checks that the occurrence still belongs to its match (a conflict otherwise; the foreign key keeps the match, so PostgreSQL's separate check of the match only takes its lock) and the competition guard, then finds the active rollout under the request's key or a key of an earlier submission's revision, or queues one with its `queued` event. The fingerprint `rollout_fingerprint` is shared.

**Worker.** A worker on a library claims rollouts with the other jobs. A NeonGammon rollout saves each finished line as one write fenced by the lease, with its progress event, as on PostgreSQL; TachiAI and PureTD rollouts save nothing before their engine call ends, and PureTD reports its progress through the job queue's `progress`, which writes to either store. Lease recovery and release already kept the progress of a rollout's saved lines. `runtime::tests::a_library_worker_runs_a_rollout` starts the runtime on a library file, as `--main-library` does, and its worker runs a submitted cube rollout to the end; `a_library_recovers_interrupted_jobs_when_it_opens` now reads a requeued rollout from its recovery event, since the worker may claim it at once.

**Parity.** [`library/rollouts_tests.rs`](../../../backend/src/library/rollouts_tests.rs) takes the browse seed without claimable jobs, a money session that records a beaver rule other than its file's and no cube limit (so the rules come from both), and a match played without the cube. It transfers the seed and runs one scenario on both stores: checker and cube targets of a position and of a source move, the checker history of a move, and every refusal of a target; every refused submission, of a game without the cube and of a match in an unfinished competition included; a checker rollout submitted twice, one on other dice that is cancelled and a cube rollout; a worker that claims and runs both with NeonGammon (native), 36 trials truncated after two half-moves, until nothing is left; and the histories after the run, of the move's position too, whose occurrence the cube rollout names. It then compares the targets, the rollouts' rows and their events, and both rollouts complete with the same lines on both stores. A second test checks on a library alone what PostgreSQL's `resubmission_reuses_legacy_rollouts_and_preserves_checkpoints` checks: an older running job of an earlier revision answers before a newer one under the request's key, and is found again with its checkpoint and no new events, also by two submissions at once; only the lease holder saves a checkpoint, and only before its lease expires; a finished job is not found again; a submission whose match is gone or no longer holds the occurrence is a conflict; and one whose match entered a competition meanwhile is refused.

**Mutations.** 24 mutations of the SQLite code (the target's subject, order and limit; the review gate in the target and in the submission; the source's occurrence, cube rule, recorded beaver rule, dice and original file; the occurrence and match checks; the earlier keys and the active rollout's status and order; the job's source revision and queued event; the checkpoint's lease, expiry, progress and event; and the claim of rollouts) ran against both rollout tests and the job queue's parity test. A first pass caught 13; the seed then gained a recorded beaver rule, a game without the cube and match revisions, and the tests gained the steps above, and the second pass caught 8 more. The match check's mutation showed it repeats the occurrence check, so the library drops it. Two survivors are equivalent: collecting earlier revisions from finished jobs, or revision 0, adds only keys no active rollout carries.

#### Benchmarks as built

**Storage.** [`benchmarks::sqlite`](../../../backend/src/benchmarks/sqlite.rs) holds the benchmark runs on a library: the history of the newest 1,000 runs by creation time and queue number, the status, submission, cancellation and deletion, the worker's claim, lease and records, release on shutdown and recovery at open, beside the reads an [estimate](#match-analysis-as-built) already made. The services in [`benchmarks`](../../../backend/src/benchmarks.rs) read the store `state` runs on; validation, the engine snapshot and its checks, the references and the machine description are shared by both stores, as are the measurements in [`benchmarks::runner`](../../../backend/src/benchmarks/runner.rs) and `play_latency`, which write their records through `jobs::JobStore`. The machine identity is recorded on the first submission. `benchmark_runs.queue_no` draws from the `counters` table. Deleting a run leaves the timings that used it with their copied average: the foreign key sets their `benchmark_id` to NULL, as on PostgreSQL. `benchmark_runs` has no triggers to port.

**Submission.** One write refuses a request while a run is queued or holds a live lease, then queues the request's runs in order under one creation time. The library has one writer, so the claim's advisory lock is not needed.

**Worker.** `jobs::fill` and `jobs::run_one` start benchmarks on both stores: while a run is queued, or a run's lease expired and it needs failing, no new analysis job starts. One write fails the runs whose lease expired and claims the oldest queued run, unless one is running. Every record (cold start, start, games, turns), the renewal and the finish are fenced by the worker's token, the `running` status and a live lease against the write's `now()`; the finish needs no row lock first, since nothing else writes meanwhile. A worker on a library watches its lease as on PostgreSQL, checking every 500 ms and renewing after a second, and stops when it loses the run to a cancellation or an expired lease. A stopping worker fails the run it holds. The version a running benchmark verified stands in for an engine probe in the health check, the engine list and the GNU Backgammon estimate, and a live run refuses a new Play session, on both stores. TachiAI and PureTD runs take the same paths.

**Recovery.** When the runtime opens a library it fails every run still running with "Benchmark interrupted by backend restart", without waiting for the lease: as for [jobs](#job-queue-as-built), the file lock makes this process the library's only owner. A timing run cannot resume partial times on either store.

**Tests.** [`library/benchmarks_tests.rs`](../../../backend/src/library/benchmarks_tests.rs) seeds a history of every status and kind (a completed GNU Backgammon analysis and play run created at the same instant as a cancelled play run, a failed and a timed analysis run), a run of another process whose lease expired, a queued NeonGammon play run whose rules engine is missing, and a whole-match analysis whose timing used the timed run. It transfers the seed and runs one scenario on both stores: the history and status; every refused submission (invalid depths, a retired engine, a request and a play request while a run is queued, a missing engine); refused deletions of queued, running and unknown runs, cancellation of an unknown and a failed run, and deletion of the timed run; a worker that fails the expired run and measures the play run until its first turn fails; two depths queued in one request, the same request refused, the second depth cancelled twice and the first measured with NeonGammon (native) 1-ply over the 460 reference moves; an estimate calibrated by that run; and a TachiAI and a PureTD 1-ply run where they are installed. It then compares the runs, the timings and the machine row by row and checks that the scenario reached its cases. With `GNUBG_BIN` the ignored `benchmarks_with_gnubg_match_postgres` also measures a GNU Backgammon analysis run and a NeonGammon play run under GNU Backgammon's rules on both stores. `a_library_fences_benchmark_workers_by_their_lease` checks on a library what `runner`'s PostgreSQL tests check: claim order and one run at a time, records, renewal and finish only for the holder of a live lease, failure of an expired run at the next claim, a cancelled run lost to its worker, release, and the reads of the live run. `benchmarks::runner::tests::a_library_watch_renews_the_lease_and_stops_on_cancellation` checks the watch. `runtime::tests::a_library_worker_runs_a_benchmark_before_analysis_jobs` starts the runtime on a library file, whose worker measures a submitted run; started again with a run and a NeonGammon position analysis queued, it starts the analysis only after the run has finished. `a_library_recovers_interrupted_jobs_when_it_opens` now also fails a running benchmark at open.

**Mutations.** 73 mutations of the SQLite code and its dispatch (the history's order and limit; the active, live, needs-worker and running-engine reads; the machine row; submission's refusal, queue number and creation time; cancellation; deletion and its guards; recovery; release; the claim's expiry, order and one-run rule; every record, the finish's fence and averages, renewal and `holds`; the saved reference and snapshot; the library watch; and the dispatch in `jobs::fill`, `jobs::run_one` and the runtime's recovery) ran against both parity tests, the fence test, the watch test and the runtime's library tests; 72 were caught. The survivor let `needs_worker` ignore a running run whose lease expired: every test that reached one still had a run queued. The fence test then gained a lone expired run with nothing queued, which catches it.

### 5. Study

Cards, decks, FSRS schedules, rounds, queue, search, topics, transfer practice, reports, and Anki import, media and sync. About 175 statements in `learning` and `study`. The match assessment worker moves here from step 4, since it reports through `study::report_checkpoint`. Issue 448 builds the native flashcard system directly on this schema.

### 6. Play and engine duels

Play sessions, pause and feedback, play library, engine match series, progress and checkpoints. About 95 statements.

### 7. Desktop

Replace the PostgreSQL URL in `app_context.rs` with the library path, move the desktop's `sqlx` tests onto a library, and localize library file and upgrade errors.

### 8. Backup, standalone libraries and first launch

- [ ] `.neondojo-sqlite` backup and restore for the main schema. Restore keeps host paths and engine installations, retires running work and requires a new opt-in for Anki sync.
- [ ] Import of a standalone library: original match bytes, match details, notes and saved positions.
- [ ] First launch: create a library, or offer the [transfer](#transfer-from-postgresql) when a PostgreSQL library is configured. The desktop calls `library::transfer::transfer` and needs progress, cancellation and localized errors.

### 9. Cutover

- [ ] The packaged app opens the SQLite library by default. Verify every workspace in the bundle and run the transfer on the real library.
- [ ] Release version 1: set `SCHEMA.latest_unreleased` to false in `library/mod.rs`. Later schema changes become version 2 and onward.
- [ ] Delete the PostgreSQL arms, `AppState.pool`, SQLx, `backend/migrations/`, `schema_migrations.rs`, `database_backup*`, `database_pool.rs`, `advisory_locks.rs`, the Axum routers, `utoipa`, `docs/openapi.json`, the Compose database and the standalone feature flag.
- [ ] `rusqlite` 0.39, removal of the SQLite link wrapper, and updated README, AGENTS files, architecture, testing and API docs.

## Work in flight on 3 December 2026

| Branch | Content | Effect on this plan |
| --- | --- | --- |
| `codex/standalone-practice-history` (uncommitted) | Practice history in the standalone library | Lands first. Step 8 imports its tables. |
