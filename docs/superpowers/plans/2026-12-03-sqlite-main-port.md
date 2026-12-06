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
| `concat_ws` | | PostgreSQL skips NULL arguments and keeps empty strings. The SQLite 3.46.0 that `libsqlite3-sys` 0.30 bundles, which the tests link, drops empty strings too; 3.53.1 keeps them. Where the joined text is stored or compared, select the parts and join them in Rust, as `review_decisions::sqlite::hits_fingerprint` does. |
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
| Tag lookup | `annotations_tags`: `json_each` over the tag array (done); `learning_cards_tags`: `json_each` over the card's tags (done for the tag suggestions; the card search's tag filter follows with it) | 3 and 5 |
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

**Player scope.** [`player_scope/sqlite.rs`](../../../backend/src/player_scope/sqlite.rs) holds the side SQL the ratings use and the name resolution: names, display names, choices and "me". The [recurring mistakes and the decision search](#recurring-mistakes-as-built) call them on a library; transfer practice moves with step 5.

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
- [x] **Review decisions and similar positions.** Review pages by cursor and by number, their hit sets, similar positions and the similar-practice history. The browse index worker does not start on a library: hit sets are built by the page that finds them missing, and catalogs are filled in by their first read. Its recurring-mistake index moves with the next slice.
- [x] **Recurring mistakes.** The decision index, the mistake groups, unanalyzed matches, practice questions with their reveal, attempts and history, and the decision search, with the player scope's names and choices. The index is kept current by the browse index worker on PostgreSQL; on a library each read rebuilds the stale entries of its scope, so the browse index worker has nothing left to do there.
- [x] **Position rollouts.** Rollout targets, submission and execution. The worker then claims rollouts.
- [x] **Benchmarks.** Benchmark runs and their worker, which takes priority over analysis jobs.

#### Job queue as built

**Queue.** [`jobs::sqlite`](../../../backend/src/jobs/sqlite.rs) holds each transition of [`jobs`](../../../backend/src/jobs.rs) as one write: submission, cancellation, the claim with lease recovery, release on shutdown, completion, lease renewal and progress. Each is fenced by `(id, lease_token)` and the `running` status, as on PostgreSQL; unlike PostgreSQL, not also by the lease's expiry (see Known differences). The library has one writer, so the claim needs neither the advisory lock nor `FOR UPDATE SKIP LOCKED`. The services in [`api::jobs`](../../../backend/src/api/jobs.rs) and the competition guard in [`play::review_gate`](../../../backend/src/play/review_gate.rs) read the store `state` runs on. Notifications, cancellation of running work and the browse wake-ups stay shared by both stores.

**Triggers.** Submission reads the source revision of the position's match (`jobs_source_revision`). Every write that finishes a job deletes its progress events (`jobs_prune_finished_progress`). Every status change of a match job gives its saved analysis a new revision through `library::derived::mark_native_analysis_rows` (`jobs_revision_update`).

**Worker.** The runtime starts the job worker on a library, and since [reports and match assessments](#reports-and-match-assessments-as-built) the AI assessment worker, and since [Anki](#anki-as-built) the Anki sync worker, and since [engine duels](#engine-duels-as-built) the engine duel worker; the browse index worker still starts on PostgreSQL only. When it opens a library, it recovers every job still running, not only those whose lease expired: the file lock makes this process the library's only owner and its worker has not started, so each of those leases belongs to a process that is gone. The jobs are requeued at once, or failed after their third attempt, as an expired lease is (`runtime::tests::a_library_recovers_interrupted_jobs_when_it_opens`). PostgreSQL waits for the lease because another process may still hold it. A worker on a library claims analysis, dice, match and [rollout](#position-rollouts-as-built) jobs. A queued [benchmark](#benchmarks-as-built) runs before them, as on PostgreSQL. The slot count reads the library's settings. Running a position job reads the position and its cube rule there; a match without a game catalog gets one from its source first, as on PostgreSQL.

**Known differences.** Claims break ties on the creation time by id; PostgreSQL leaves their order open. Lease recovery fails a checker rollout without lines at progress 99, as PostgreSQL's `least(99, NULL)` does. Event ids differ after a transfer, since PostgreSQL's sequence counts the pruned progress events. A running job's writes are not fenced by its lease's expiry. The library has one writer, and a renewal, progress write, checkpoint or completion that waits behind another write longer than the 30 s lease would find its lease expired, and a claim queued first would requeue the job under a new token while its task still ran. Only one process owns a library: its file lock guarantees it, and recovery at open fails or requeues every job still running. So within the process a claim stays valid while its token and the `running` status are unchanged. Renewal, progress, the engine snapshot read, the checkpoint and timing writes of [`match_jobs::sqlite`](../../../backend/src/match_jobs/sqlite.rs), a rollout's checkpoint and completion fence on those two alone, and still write `lease_until`. A claim recovers an expired lease only if no live task of the worker holds it: `jobs::fill` passes the lease tokens of its tasks (`owned_claims`), so a job whose task died without finishing is still recovered once its lease expires. The job heartbeat waits for the writer without a deadline. PostgreSQL keeps the expiry fence, since another process may have recovered the job. The remaining-time sample still shows a job with an expired lease as inactive, as PostgreSQL does. `library::jobs_tests::a_job_keeps_its_claim_while_another_write_holds_the_writer` queues a claim, renewals, progress, the timing writes, the snapshot read and the finish each behind a write that holds the writer past the lease; seven mutations that restore the expiry fence of one of them, or recover the live task's lease, each fail it.

**Parity.** [`library/jobs_tests.rs`](../../../backend/src/library/jobs_tests.rs) adds to the browse seed running jobs whose lease expired after one attempt and after three (an analysis, a dice job with progress events, three rollouts with one, three and no lines, and a whole-match job with its timing and a saved revision), running jobs whose lease holds (a GNU Backgammon and a NeonGammon analysis), a queued NeonGammon and a queued legacy analysis, and a finished analysis of a position in an unfinished competition. It transfers the seed and runs one scenario on both stores: reads of jobs and positions with every refusal, the status batch, submissions with deduplication and refusals, event streams before, during and after work and resumed after an event, cancellation of queued and running jobs, two claims with progress fenced by the lease and a release, and every remaining job run. It then compares jobs, events, timings and revisions row by row, and checks that the scenario reached its cases. On a library a queued rollout is then claimed with the analyses, oldest first. With `GNUBG_BIN` the ignored `job_queue_with_gnubg_matches_postgres` runs the same scenario with GNU Backgammon, and the analysis and dice jobs complete with the same results on both stores.

**Mutations.** 40 mutations of the SQLite queue (submission and deduplication, source revision, events and their pruning, cancellation, lease recovery and its timing reset, claims, release, completion, progress, the status batch, event streams, the position and cube rule a job reads, and the competition guard) were all caught by the parity test. The first run caught 37: the scenario then gained a resubmission after a cancelled job with the same key, progress on a claim that is released and later fails, and a stream that starts after a finished job's last event while later jobs have newer ones.

#### Match analysis as built

**Queue.** [`match_jobs::sqlite`](../../../backend/src/match_jobs/sqlite.rs) holds the match analysis's writes and reads on a library: submission with its game scope and deduplication, the latest job, the comparison runs, the worker's timing and game checkpoints, the remaining-time sample and the pages of move analyses. Submission refuses a missing or collection-only match, a game the match does not have and a match without games, with PostgreSQL's messages. A match without a game catalog takes its games from its source, parsed outside the write and checked against the source revision and hash inside it. The handlers in [`api::analysis`](../../../backend/src/api/analysis.rs), [`analysis_timing`](../../../backend/src/analysis_timing.rs) and [`benchmarks::estimate`](../../../backend/src/benchmarks/estimate.rs) read the store `state` runs on, and the worker's [`match_jobs::checkpoint`](../../../backend/src/match_jobs.rs) validates a game once and writes it to either store. `jobs::JobStore` names the store a lease, timing or checkpoint write goes to.

**Fences.** Each checkpoint is one write: the lease check (the claim's token and status, see the [job queue's known differences](#job-queue-as-built)), the game's decisions and summary, the confirmed timing, the job's progress with a renewed lease and the progress event. Timing writes are fenced by the lease token and attempt as on PostgreSQL. `start_game` stamps the wall clock, PostgreSQL's `clock_timestamp()`; every other write uses the transaction's `now()`.

**Triggers.** A checkpoint gives the job's saved analysis a new revision through `library::derived::mark_native_analysis_rows` (`move_analyses_revision_insert`, `match_analysis_games_revision_insert`). `move_analyses_drop_review_hits` needs nothing: it acts on updates, and nothing updates a saved decision. Deleting saved analyses is part of the [catalog](#analysis-catalog-as-built).

**Comparison runs.** PostgreSQL's `DISTINCT ON` becomes the first row of each engine, depth, status and scope under `row_number()` in the same order.

**Estimates.** [`benchmarks::sqlite`](../../../backend/src/benchmarks/sqlite.rs) reads the machine id and the completed runs that match an engine installation, depth, machine and reference. A GNU Backgammon estimate takes the version a running [benchmark](#benchmarks-as-built) verified instead of probing the engine, on both stores.

**Known differences.** A checkpoint that fails after its decisions are inserted, such as one whose timing belongs to an earlier attempt, uses up decision ids on PostgreSQL, whose sequence ignores the rollback; the library hands the same ids out again. Later decisions keep their order on both stores.

**Parity.** [`library/match_analysis_tests.rs`](../../../backend/src/library/match_analysis_tests.rs) adds to the browse seed a stand-in NeonGammon installation; a matching benchmark run beside an older one and newer ones that differ in engine, path, version or depth; a match without a game catalog and the collection-only copy of a match whose source was removed, with the analysis it kept; finished whole-match jobs that the latest job and the comparison runs have to tell apart (one of an earlier source revision, one newer than a summarized checkpoint without a summary of its own, failed ones beside a queued one, and a completed one that did not complete every game); and running match jobs with observed timing, timed by the benchmark's rate, without timing, on a second attempt, on a stale attempt and with an expired lease. It transfers the seed and runs one scenario on both stores: estimates at several depths and scopes, of a match without a catalog included; the latest job per scope and engine and the comparison runs per scope; remaining time of every kind of job; the refusals of a match in an unfinished competition; every timing write and checkpoint on the seeded jobs, fenced by a stale attempt and missing timing, and on PostgreSQL alone by an expired lease (see the job queue's known differences), including a timed checkpoint on top of measured time and an untimed one; submissions with deduplication and every refusal; a claim with timing initialization, game starts, sampling and checkpoints, each also tried with another lease; a release and the runs; resubmissions after the work beside finished jobs and jobs of another scope, with their runs; and pages of move analyses with every filter, cursor and refusal, over a game with forced and unavailable moves that carry losses. It then compares jobs, events, timings, decisions, game checkpoints and revisions row by row, and checks that the scenario reached its cases. With `GNUBG_BIN` the ignored `match_analysis_with_gnubg_matches_postgres` runs the same scenario with GNU Backgammon, and the whole-match jobs complete with the same analyses on both stores.

**Mutations.** 96 mutations of the SQLite code (submission and deduplication, the latest job, the comparison runs, the source a run reads, the lease and timing fences, every timing write and checkpoint write, the remaining-time sample, the move pages and their cursor, the benchmark runs an estimate matches, and the estimate's reads) ran against both parity tests; 84 were caught. The 12 survivors are equivalent: the handler refuses a missing match, a removed source, an invalid game scope, a game outside the match and a match without games before the store's own guards, as on PostgreSQL; every write that takes a job out of `running` clears its lease token, so the status fence never decides alone; nothing reads the instant `start_game` stamps, only whether it is set; the errors-only page's loss bound follows from its grade filter; and `compatible_estimate` rejects every run the benchmark query's status, play, machine and reference filters drop, since the schema gives a non-completed run and a play run no analysis rate or reference and every run shares one reference hash. A first pass caught 10 of the first 43; the scenario then gained the seeds and steps listed under Parity.

#### Analysis catalog as built

**Reads.** [`analysis_catalog::sqlite`](../../../backend/src/analysis_catalog/sqlite.rs) lists a match's catalog from `analysis_catalog_sources`, newest first, with PostgreSQL's cursor (shared in `analysis_catalog::Cursor`), its position filter, the stored and the effective choice, and the depth of a job entry taken from the job. It resolves and stores a choice, deletes a finished job or the imported analyses, reads a position's result from the chosen imported records, position job or whole-match decision, and lists and removes a position's dice and analysis jobs. [`imported_analysis::sqlite`](../../../backend/src/imported_analysis/sqlite.rs) reads the imported summary of a match and the records of a position or of a source move, and [`imported_analysis::rollout`](../../../backend/src/imported_analysis/rollout.rs) reads an XG rollout from the stored archive, through the same cache as PostgreSQL. Each call checks the competition review guard, as PostgreSQL does. The conversion of a job, record or decision into the response is shared by both stores in `analysis_catalog::results`.

**Triggers.** Deleting imported analyses gives the match a new imported revision through `library::derived::mark_imported_analysis_rows` (`imported_analyses_revision_delete`), only when a record was deleted. Deleting a job deletes its decisions, checkpoints and revision row with it, so the delete triggers of `move_analyses` and `match_analysis_games` have nothing left to mark.

**Catch-up.** A match imported before the library catalogued imported analyses has them catalogued from its stored source when the catalog, a choice, the imported summary, records or a position result first reads them ([`ensure_imported_catalog`](../../../backend/src/store/matches/sqlite.rs)): parsed outside the write and written only if still missing. PostgreSQL answers 503 `index_preparing` until its browse-index worker has catalogued them; a library runs no such worker. This is the one known difference.

**Order.** PostgreSQL's `DISTINCT ON` in the position jobs becomes the first row of each kind under `row_number()`. The imported summary lists distinct engines and depths by `ORDER BY`; PostgreSQL's `array_agg(DISTINCT …)` sorts by the database's collation, which compares bytes on the servers NeonDojo runs on.

**Parity.** [`library/catalog_tests.rs`](../../../backend/src/library/catalog_tests.rs) adds to the browse seed saved decisions for two whole-match jobs (one with a cubeless checkpoint rule and a cube decision saved before a checker play of the same position), a running job with a checkpoint, eight position jobs of analysis and dice kinds (cubeless and cubeful rules, a NeonGammon engine, a tie on the creation time across a page boundary, older source revisions, queued, running, completed and failed), readable imported data, a position whose imported records were deleted, a stale choice and a match whose imported analyses are not catalogued. It transfers the seed and runs one scenario on both stores: catalog walks of two entries per page for a match and for positions, refusals, position results of every source including a decision with two imported records, choices that replace and clear another and their refusals, position jobs by engine, refused and permitted removals, imported summaries, records of a position, of a position with XG rollouts and of a move, checker and cube rollouts, catalog deletions with every outcome, and the walks after them. It then compares jobs, move analyses, game checkpoints, imported analyses, choices and revisions row by row, and checks that the scenario reached its cases. A second test resets the imported catalog before each of six reads on a library and checks that each catalogues the match, where PostgreSQL answers 503.

**Mutations.** 67 mutations of the SQLite code (catalog entries, depth, position filter, cursor and order, the stored and effective choice, deletion and its guards and revision, choices and their resolution, position results, position jobs and their removal, imported records, summaries and catch-up, and the rollout's guards and cache) were all caught by the library tests. The first run caught 63: the seed then gained a cube decision saved before a checker play of the same position, and the scenario gained the records of a position with XG rollouts, a choice that replaces another, and catalog reads after replacing and after clearing a choice.

#### Statistics and assessments as built

**Batch review.** [`review_decisions::sqlite`](../../../backend/src/review_decisions/sqlite.rs) reads every decision of one analysis, of a game or a kind, as statistics and move assessments read them: PostgreSQL's `load_all_review_on`. `REVIEW_SQL` keeps its shape; the source move and the position travel as columns and become the same JSON the projection reads, and the lateral next checker play becomes a correlated subquery. Both stores share the scope, the single-position review and the scan's projection, grading and filters in `review_decisions` (`SelectedScope`, `ScanSpec`, `scan_batch`, `finish_scan`), so the library port is the SQL and the reads. Numbered review pages and their hit sets came with the [next slice](#review-pages-and-similar-positions-as-built).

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

#### Review pages and similar positions as built

**Review pages.** [`review_decisions::sqlite`](../../../backend/src/review_decisions/sqlite.rs) answers `load_review` on a library: pages by cursor from the scan the [batch review](#statistics-and-assessments-as-built) already reads, and numbered pages of up to 100 decisions from the analysis's hit set. Both stores share the scope, the projection of a row into a hit (`hits::hit_of`) and the numbering of a page from the hits with the current thresholds (`hits::hit_page_ids`). A hit set is current while its fingerprint matches the one computed from the match's source revision, format, catalog flags, the analysis's native and imported revision tokens and every game's cube rule. A page reads its hits, then reads and projects its decisions by id; if they no longer project as the set recorded, the page is scanned.

**Building hit sets.** PostgreSQL answers a numbered page whose hit set is missing or stale with a scan and queues the set for the browse index worker. A library answers with the same scan, then builds the set before returning: the analysis is projected in a read and stored in a write only if its fingerprint is unchanged, so a concurrent change leaves the set to the next numbered page. A failed build is logged and the page is still returned. The first numbered page of an analysis therefore takes as long as projecting all of it; later pages read the set. This is the one known difference.

**Similar positions.** [`similar_positions::sqlite`](../../../backend/src/similar_positions/sqlite.rs) finds the target, refuses a position in an unfinished competition, and widens the pip band as PostgreSQL does, sharing `next_band` and `keep`. The band condition repeats the expressions of `positions_similar_pips_idx`, so the scan reads the band from the index; the parity test checks the plan. The 50 nearest positions are read in one statement from a JSON array of ids, with the native analysis of each match chosen once in a materialized CTE.

**Practice history.** Saving a round inserts it unless its id exists and reads it back; a retry with the same summary returns it, and one with another summary is a conflict, as on PostgreSQL (`history::same_round`). The list pages by completion time and id, newest first. Answering and scoring a practice position read study data and move with [step 5](#5-study).

**Parity.** [`library/review_tests.rs`](../../../backend/src/library/review_tests.rs) reuses the browse, catalog and statistics seeds. For similar positions it adds positions at distance 0 from a middle-game position, each differing in one filtered field: a copy in another library from a file with the same hash, a copy in a collection, its board with an owned cube beside candidates that are the same, mirrored for the other side, at Crawford and with a higher cube, and its board in two money games at different scores. It transfers the seeds and runs one scenario on both stores. Its steps:
- cursor walks of seven analyses (every game, a long match past one scan batch, a failed job, a job missing a decision, imported rollouts, imported analyses and a position analysis), of the errors of the long match, of the automatic choice's cubes and of a game job;
- 14 numbered pages of each before and after its hit set is built, with page, limit, errors, severity, player, kind and game filters;
- every refusal;
- a stale set that also misses a hit, which a page must not read; a hit whose id no longer projects; and a deleted hit in a current set, which a page read from it counts one fewer;
- coarser thresholds;
- similar positions of eight targets under six filter combinations, and their refusals;
- 30 saved rounds with ties on the completion time, retries and refusals, and the history's pages.

It then compares hit sets, hits and practice summaries row by row and checks that the scenario reached its cases, including which seeded positions each filter keeps. It also checks that the pip band reads `positions_similar_pips_idx`, and that on a library a numbered page rebuilds a deleted hit set.

**Mutations.** 50 mutations of the SQLite code (the page limit, the rebuild after a stale page, the hit page's fingerprint, filters, order, slice and projection check, the build's selection, fingerprint checks, delete and inserts, the batches of the full review, the ids filter, every part of the fingerprint, the target's guards, the pip band, every similar-position filter, the native analysis and loss shown, the rank order, the match name, and the history's save, conflict, cursor and order) ran against the parity test; 39 were caught. The survivors showed that the stale-set step changed nothing a hit records and that the seeds had no positions on which seven similar-position filters or the match name decide anything; the seeded variants and the stale set's missing hit then caught all nine. A tenth, keeping NULL fingerprint parts, became impossible once the parts are read as non-null text. The last survivor is equivalent: building a hit set rechecks that the match is catalogued, but every caller on a library catalogues it first.

#### Recurring mistakes as built

**Index.** [`recurring_mistakes::sqlite`](../../../backend/src/recurring_mistakes/sqlite.rs) keeps PostgreSQL's `decision_index` and `decision_index_matches` with the same fingerprint and rows. Both stores read a match's selected analysis (native checkpoints and saved decisions, or imported records with the match's moves), project it with the same code (`source::SavedDecisions::project`) and build its rows with `index::index_rows`; the groups' rates and trends come from `index::assemble`. The fingerprint's parts are selected and joined in Rust, because the bundled SQLite's `concat_ws` drops empty strings. A rebuild catalogues a match's legacy imports, reads its candidate and decisions in one read, projects them outside the store, and stores the rows in a write that first checks the match still has the fingerprint they were read under, retrying as PostgreSQL does.

**Rebuilding on read.** PostgreSQL answers 503 `index_preparing` while a match in a request's scope is stale, until its browse index worker has rebuilt it. A library runs no worker: the groups, unanalyzed matches and the decision search first rebuild the stale matches of their scope, then answer. The first read of a large scope therefore takes as long as projecting its stale matches; later reads find the index current. This is the one known difference. The browse index worker has nothing left to do on a library: hit sets, catalogs and this index are all built by their reads.

**Practice.** Practice questions, their reveal and attempts read the player's projected decisions as on PostgreSQL, and share the question selection; an attempt records one row, and the history groups the rows by day. Practice cube rules are read from the library.

**Search.** The decision search binds the same filters. With one match name it compares `player_name` with `=`, so a page in loss order is read from `decision_index_player_loss` without sorting; with several names the index is read for each, the page's keys are chosen from the covering index, and only the page's hits are read. Other orders read the hits they sort by. The parity test checks these plans.

**Dates and sums.** Practice history days and the played date of a match without one are taken in UTC; PostgreSQL uses its session time zone. The groups' total losses are rounded to the six decimals the losses are saved with, on both stores, as the [statistics](#statistics-and-assessments-as-built) do.

**Known differences.** Besides the rebuild on read, the search's text orders compare `nd_lower` by code point, the history's player order compares by code point, and of player names that differ only in case the choices list the first by code point; PostgreSQL uses its database collation.

**Parity.** [`library/mistakes_tests.rs`](../../../backend/src/library/mistakes_tests.rs) reuses the browse, catalog and statistics seeds and chooses the analyses the index reads: a whole-match job of the results match, the imported XG analysis of the rollout match, and the imported analysis of the match in an unfinished competition, which the catalog leaves out until it ends. The seed also marks the GNU Backgammon match as assisted, gives it, the competition match and the 54-point rollout one date, makes Douglas Mayfield white in the rollout against an opponent whose name sorts against the match order, and adds a collection-only copy with a player of its own. It transfers them before either store has built its index, so the library builds every entry on read while PostgreSQL's backfill builds its own. One scenario runs on both stores:
- the player choices, each resolved from its name in capitals, and the groups of every player by default, of every loss and of independent matches;
- for the first three players with mistakes, groups with large errors, one collection and each game plan;
- unanalyzed matches of every player by limit, collection and independence;
- practice of each group, of independent matches for the first group, and the reveal and both answers of its first two questions, graded from the saved analysis or refused without an engine;
- the history;
- searches with every filter, page and direction for the first three players, and every sort in both directions for every player with mistakes;
- every refusal;
- then a failed job chosen, a deleted saved decision, the competition ended, a player renamed with spaces around the name, a cubeless game, an empty imported revision and a move catalog to rebuild, after which the unanalyzed matches are read first, then groups, practice, searches and the history;
- last, the results match's first job chosen again, after which searches are read first.

It compares the index entries (with each store's revision tokens named kept or new), the indexed decisions and the practice attempts row by row, and checks the search plans. It also checks that the scenario reached its cases, among them imported cube decisions, the competition match counted once it ended, the failed job's decisions left out, the assisted match left out of independent groups, and a trend.

**Mutations.** 57 mutations of the library code: the first run caught 34. The two-match player, the shared date, the assisted match, the collection-only player, names in capitals, more away scores, sorts for every player with mistakes and reads that come first after a change then caught 12 more. Of the 11 left:
- **Nine are equivalent.**
  - Four selection filters repeat what the catalog views already require: no live competition, the match's source revision, the job's game and a catalog engine.
  - The blocked flag in the fingerprint always changes with the selection, which the catalog drops during a competition.
  - A pending catalog is cleared before every rebuild stores.
  - The imported games' selection filter and the event order only matter past the size limit, which refuses.
  - A reference to a position job finds no decision either way.
- **One is a known difference:** case-variant player choices, above.
- **One is not reached:** the Crawford key of the score order. No two of a player's decisions share an away score with and without Crawford.

#### Position rollouts as built

**Storage.** [`position_rollouts::sqlite`](../../../backend/src/position_rollouts/sqlite.rs) reads a rollout target and its latest 50 rollouts of a subject, and queues a rollout, on a library. The source of a position or a source move is the same row PostgreSQL reads, with its dice from `die1` and `die2`; a move with a position is that position's occurrence. The competition guard runs where PostgreSQL runs it, through `play::require_review_available_sqlite`. The services in [`position_rollouts`](../../../backend/src/position_rollouts.rs) read the store `state` runs on; choices, preparation, the engine snapshot and its rollout probe are shared by both stores.

**Rules.** `Source::recorded_rules` gives the beaver rule and cube limit a match records, and `rules_from_original` completes them from its original file, at most 32 MiB, as on PostgreSQL. The library reads that file only when the match does not record both.

**Submission.** The library has one writer, so the submission needs no `FOR SHARE` on its match and no retry around the insert. One write checks that the occurrence still belongs to its match (a conflict otherwise; the foreign key keeps the match, so PostgreSQL's separate check of the match only takes its lock) and the competition guard, then finds the active rollout under the request's key or a key of an earlier submission's revision, or queues one with its `queued` event. The fingerprint `rollout_fingerprint` is shared.

**Worker.** A worker on a library claims rollouts with the other jobs. A NeonGammon rollout saves each finished line as one write fenced by the lease, with its progress event, as on PostgreSQL; TachiAI and PureTD rollouts save nothing before their engine call ends, and PureTD reports its progress through the job queue's `progress`, which writes to either store. Lease recovery and release already kept the progress of a rollout's saved lines. `runtime::tests::a_library_worker_runs_a_rollout` starts the runtime on a library file, as `--main-library` does, and its worker runs a submitted cube rollout to the end; `a_library_recovers_interrupted_jobs_when_it_opens` now reads a requeued rollout from its recovery event, since the worker may claim it at once.

**Parity.** [`library/rollouts_tests.rs`](../../../backend/src/library/rollouts_tests.rs) takes the browse seed without claimable jobs, a money session that records a beaver rule other than its file's and no cube limit (so the rules come from both), and a match played without the cube. It transfers the seed and runs one scenario on both stores: checker and cube targets of a position and of a source move, the checker history of a move, and every refusal of a target; every refused submission, of a game without the cube and of a match in an unfinished competition included; a checker rollout submitted twice, one on other dice that is cancelled and a cube rollout; a worker that claims and runs both with NeonGammon (native), 36 trials truncated after two half-moves, until nothing is left; and the histories after the run, of the move's position too, whose occurrence the cube rollout names. It then compares the targets, the rollouts' rows and their events, and both rollouts complete with the same lines on both stores. A second test checks on a library alone what PostgreSQL's `resubmission_reuses_legacy_rollouts_and_preserves_checkpoints` checks: an older running job of an earlier revision answers before a newer one under the request's key, and is found again with its checkpoint and no new events, also by two submissions at once; only the lease holder saves a checkpoint, also after its lease expired ([known differences](#job-queue-as-built)); a finished job is not found again; a submission whose match is gone or no longer holds the occurrence is a conflict; and one whose match entered a competition meanwhile is refused.

**Mutations.** 24 mutations of the SQLite code (the target's subject, order and limit; the review gate in the target and in the submission; the source's occurrence, cube rule, recorded beaver rule, dice and original file; the occurrence and match checks; the earlier keys and the active rollout's status and order; the job's source revision and queued event; the checkpoint's lease, expiry, progress and event; and the claim of rollouts) ran against both rollout tests and the job queue's parity test. A first pass caught 13; the seed then gained a recorded beaver rule, a game without the cube and match revisions, and the tests gained the steps above, and the second pass caught 8 more. The match check's mutation showed it repeats the occurrence check, so the library drops it. Two survivors are equivalent: collecting earlier revisions from finished jobs, or revision 0, adds only keys no active rollout carries.

#### Benchmarks as built

**Storage.** [`benchmarks::sqlite`](../../../backend/src/benchmarks/sqlite.rs) holds the benchmark runs on a library: the history of the newest 1,000 runs by creation time and queue number, the status, submission, cancellation and deletion, the worker's claim, lease and records, release on shutdown and recovery at open, beside the reads an [estimate](#match-analysis-as-built) already made. The services in [`benchmarks`](../../../backend/src/benchmarks.rs) read the store `state` runs on; validation, the engine snapshot and its checks, the references and the machine description are shared by both stores, as are the measurements in [`benchmarks::runner`](../../../backend/src/benchmarks/runner.rs) and `play_latency`, which write their records through `jobs::JobStore`. The machine identity is recorded on the first submission. `benchmark_runs.queue_no` draws from the `counters` table. Deleting a run leaves the timings that used it with their copied average: the foreign key sets their `benchmark_id` to NULL, as on PostgreSQL. `benchmark_runs` has no triggers to port.

**Submission.** One write refuses a request while a run is queued or holds a live lease, then queues the request's runs in order under one creation time. The library has one writer, so the claim's advisory lock is not needed.

**Worker.** `jobs::fill` and `jobs::run_one` start benchmarks on both stores: while a run is queued, or a run's lease expired and it needs failing, no new analysis job starts. One write fails the runs whose lease expired and claims the oldest queued run, unless one is running. Every record (cold start, start, games, turns), the renewal and the finish are fenced by the worker's token and the `running` status; the finish needs no row lock first, since nothing else writes meanwhile. A worker on a library checks its run every 500 ms and renews its lease after a second, as on PostgreSQL, and stops when it loses the run to a cancellation or a release. The watch and the renewal are `worker_lease::watch_library` and `renew_library`, which Engine Duels share. A stopping worker fails the run it holds. The version a running benchmark verified stands in for an engine probe in the health check, the engine list and the GNU Backgammon estimate, and a live run refuses a new Play session, on both stores. TachiAI and PureTD runs take the same paths.

**Known differences.** A library fences a worker by its token and the `running` status, not by the lease's expiry, and its watch sets no deadline. Its single writer runs one write at a time, so a renewal can wait behind a long write until the lease has run out. On PostgreSQL an expired lease means another backend may have taken the run; a library has one owner, and that process starts no other benchmark while one measures, so nothing takes the run meanwhile. The renewal then still holds it and renews the lease. The lease is still written, and a claim still fails a run whose lease expired, which is what a run whose task died without finishing leaves. The reads of a live run (history, status, Play's refusal, the engine's version) still go by the lease.

**Recovery.** When the runtime opens a library it fails every run still running with "Benchmark interrupted by backend restart", without waiting for the lease: as for [jobs](#job-queue-as-built), the file lock makes this process the library's only owner. A timing run cannot resume partial times on either store.

**Tests.** [`library/benchmarks_tests.rs`](../../../backend/src/library/benchmarks_tests.rs) seeds a history of every status and kind (a completed GNU Backgammon analysis and play run created at the same instant as a cancelled play run, a failed and a timed analysis run), a run of another process whose lease expired, a queued NeonGammon play run whose rules engine is missing, and a whole-match analysis whose timing used the timed run. It transfers the seed and runs one scenario on both stores: the history and status; every refused submission (invalid depths, a retired engine, a request and a play request while a run is queued, a missing engine); refused deletions of queued, running and unknown runs, cancellation of an unknown and a failed run, and deletion of the timed run; a worker that fails the expired run and measures the play run until its first turn fails; two depths queued in one request, the same request refused, the second depth cancelled twice and the first measured with NeonGammon (native) 1-ply over the 460 reference moves; an estimate calibrated by that run; and a TachiAI and a PureTD 1-ply run where they are installed. It then compares the runs, the timings and the machine row by row and checks that the scenario reached its cases. With `GNUBG_BIN` the ignored `benchmarks_with_gnubg_match_postgres` also measures a GNU Backgammon analysis run and a NeonGammon play run under GNU Backgammon's rules on both stores. `a_library_fences_benchmark_workers_by_their_lease` checks on a library what `runner`'s PostgreSQL tests check: claim order and one run at a time, records, renewal and finish only for the holder, a holder whose lease expired keeping the run until a claim fails it, a cancelled run lost to its worker, release, and the reads of the live run. `benchmarks::runner::tests::a_library_watch_outlasts_a_busy_writer_and_stops_on_cancellation` holds the writer for 2 s while the lease runs out: the watch keeps the run and its renewal renews the lease, and it ends when the run is cancelled. `runtime::tests::a_library_worker_runs_a_benchmark_before_analysis_jobs` starts the runtime on a library file, whose worker measures a submitted run; started again with a run and a NeonGammon position analysis queued, it starts the analysis only after the run has finished. `a_library_recovers_interrupted_jobs_when_it_opens` now also fails a running benchmark at open.

**Mutations.** 73 mutations of the SQLite code and its dispatch (the history's order and limit; the active, live, needs-worker and running-engine reads; the machine row; submission's refusal, queue number and creation time; cancellation; deletion and its guards; recovery; release; the claim's expiry, order and one-run rule; every record, the finish's fence and averages, renewal and `holds`; the saved reference and snapshot; the library watch; and the dispatch in `jobs::fill`, `jobs::run_one` and the runtime's recovery) ran against both parity tests, the fence test, the watch test and the runtime's library tests; 72 were caught. The survivor let `needs_worker` ignore a running run whose lease expired: every test that reached one still had a run queued. The fence test then gained a lone expired run with nothing queued, which catches it. The lease fences were later relaxed to the token and status; the fence and watch tests above cover that rule.

### 5. Study

Cards, decks, FSRS schedules, rounds, queue, search, topics, transfer practice, reports, and Anki import, media and sync. About 175 statements in `learning` and `study`. The match assessment worker moves here from step 4, since it reports through `study::report_checkpoint`. Issue 448 builds the native flashcard system directly on this schema.

Step 4's position rollouts and benchmarks wait for the open TachiAI pull requests, which rewrite the same files and add migrations; step 5 starts meanwhile. It lands in slices, each a pull request:

- [x] **Decks and card writes.** Deck lists and changes; cards added from a position, a match, a job, saved positions and analysed decisions; memberships added, moved and removed; cards deleted; duplicates listed and merged; card tags, tag suggestions and saved topics.
- [x] **Card search and reviews.** Card search and the card view, previews, reviews and attempts, the queue, the daily plan and card suggestions.
- [x] **Rounds and exercises.** Practice rounds, transfer practice, pip and score exercises.
- [x] **Reports and match assessments.** Study reports and their history, match assessments and their worker.
- [x] **Anki.** Package import and export, media, AnkiConnect sync and its worker.

#### Decks and card writes as built

**Writes.** [`learning::sqlite`](../../../backend/src/learning/sqlite.rs) holds the deck, membership, duplicate, tag and topic writes. Each runs in one write, whose lock from `BEGIN IMMEDIATE` replaces PostgreSQL's deck and card row locks, their lock order and the topic limit's advisory lock. Requests are validated by the shared handlers before they dispatch, and the refusals keep PostgreSQL's order and messages. A new card's due, creation and update times are the write's start time, as PostgreSQL's column defaults are. A card's payload is compared with the stored one as parsed JSON, as `jsonb IS DISTINCT FROM` does: a transferred payload keeps PostgreSQL's key order and spacing. The tag edit (`topics::next_tags`) and the duplicate identity check (`management::duplicate_identity`) are shared.

**Card content.** The readers that build a card from a position, a match, a job or an analysed decision take the app state, and [`learning::content::sqlite`](../../../backend/src/learning/content/sqlite.rs) reads their rows from a library: a position's cards from a requested analysis or each match's selection (the saved-position query, now with the requested analysis and an option for unsaved positions), a match's primary imported records, a whole-match job's match and decisions, and the owners of imported records. The library's `primary_imported_analyses` view ranks without a window, so requested records filter it directly. A selection loads the match's imported catalog first, as PostgreSQL's does; the cards from imported records catalogue the match's moves first.

**Duplicates.** The identity is the card signature built from the payload with `card_signature_sql!`. JSON's `false` is compared with `->`, since `->>` turns it into 0. A card in more than one deck needs `LIMIT -1 OFFSET 1`.

**Known differences.** Tag suggestions, the duplicates' deck names and saved topic names compare by code point (topics and deck names lowercased with `nd_lower`); PostgreSQL uses its database collation, which may place a name such as `Ärger` before `Zug`; the library always places it after. Cards a store creates get new ids, so pages of duplicates that hold them list them in a different order on each store.

**Parity.** [`library/cards_tests.rs`](../../../backend/src/library/cards_tests.rs) reuses the saved-positions seed, whose two decks hold the saved positions' cards. It adds dice to the GNU Backgammon match's checker decisions, a later copy of its whole-match analysis at one more ply, a copy of a card under a legacy signature with Anki reviews, a cubeless card with a legacy copy of its own, and a cubeless game to the rollout match, whose cards it puts in two more decks: more than a page of duplicates, with ids the transfer keeps. One scenario runs on PostgreSQL and on a library transferred from it:
- decks created, renamed and refused;
- cards from a position (again, with a high minimum loss, from each of the match's two analyses), from imported and native matches and jobs by game, player and minimum loss, from the rollout match's imported analysis by game and player, and every refusal;
- saved positions and analysed decisions added, with missing, unanalysed and blocked ones and an imported record whose position is gone;
- duplicates by cursor and by page with their peers;
- tags added, kept and refused, and tag suggestions;
- topics saved, refused, listed and deleted, then saved up to the limit of 200 and refused past it;
- memberships added (once more with cards the deck already holds), moved and removed, and their refusals, among them a move from a missing deck to a stale one;
- cards deleted, merges refused and done (the legacy copy taking the signature of the card it replaced, the cubeless card keeping its own), and a deck deleted.

It compares every answer, with due times blanked, and the decks, memberships, cards (by signature, with payload, versions, tags and whether due and update times equal the creation time) and topics row by row. It also checks that the scenario reached a payload change, tags on cards, the cubeless signature and the legacy copy's merge.

**Mutations.** 65 mutations of the library code: the first run caught 48. A change that adds nothing, a move from a missing deck, more than a page of duplicates, Anki reviews, the topic limit, the imported player filter, a cubeless imported game and a record whose position is gone then caught 9 more. Of the 8 left:
- **Three are equivalent.**
  - Every caller checks the deck before a card write does.
  - The requested records' filter only matters past the size limit: cards of other records are dropped either way.
  - A missing match is reported by the selection itself.
- **Five are not reached.**
  - The 1,000-card deck limit.
  - The collection-only filter of imported records and of a whole-match job's match: the fixture has no analysed collection-only copy.
  - A whole-match job's game catalog: every match's catalog equals its replay.
  - The order of a whole-match job's decisions across games: a read of every game stops at the first game's unusable decisions in either order.

#### Card search and reviews as built

**Search.** [`learning::search::sqlite`](../../../backend/src/learning/search/sqlite.rs) holds the card filters, sorts and pages, the card view and card answers. The shared handler validates the query and assembles the page from the rows either store reads (`PageRows`, `CardRows`), so note excerpts, tags and the cursor are built once. A card's payload keeps its ids as text and the library stores ids as 16-byte BLOBs, so the note scope (`NOTE_SCOPE`: the notes of the card's match, position, game and move) converts them with `unhex`. Text filters lowercase with `nd_lower` where PostgreSQL uses `lower`, and match with the same `LIKE … ESCAPE` patterns; note text matches the stored `search_text`. A game-plan filter classifies the cards that have no plan first, in one write of up to 4,096 cards; PostgreSQL commits its batches one by one. Both stores refuse the search with the same message while cards are left.

**Reviews.** [`learning::reviews::sqlite`](../../../backend/src/learning/reviews/sqlite.rs) holds the overview, the queue, previews, reveals, ratings and first attempts, and the daily allowance of new cards. A write holds the library's single write lock from `BEGIN IMMEDIATE`, so PostgreSQL's card row locks have no counterpart; a rating's time is the write's start time. A first attempt reads the card and its gate, evaluates the answer outside the store, then saves it in a write that checks the card's version and an existing attempt again. The FSRS step (`scheduler::rate`), the revealed and attempted cards (`attempts::revealed`, `attempts::attempted`) and the card answer (`content::answer`) are shared.

**Suggestions.** The match scope and the existing cards read the library in [`learning::suggestions::sqlite`](../../../backend/src/learning/suggestions/sqlite.rs). A match's decisions and a player's history come from the recurring mistakes' loaders, which read a library too (`recurring_mistakes::sqlite::load_native_match`).

**Known differences.** Sorts by question and by tags, and a card's deck names, compare by code point; PostgreSQL uses its database collation. Card ids a store creates differ, so a sort that ties on its key orders those cards by different ids.

**Parity.** [`library/study_tests.rs`](../../../backend/src/library/study_tests.rs) reuses the cards seed and adds:
- an Anki card with Anki reviews only, in Zeta and in a later deck `Übung` with the largest id;
- a card of the match in an unfinished competition, in no deck, reviewed in Anki and due first, with non-ASCII players;
- a copy of a whole-match job's card without its position, whose saved first attempt has outlived its session's day;
- notes only one part of the note scope reaches: on the game of the blocked card's position, on the game of two cube cards without a position (with mixed-case tags) and on a position of that game, on the decision move of the card without a position, and on the move of the competition match the blocked card's decision counts to, which belongs to the other side;
- prompts and players that sort differently trimmed, lowercased or with the players reversed; a new card due before the others and one not due yet; a new card whose first attempt belongs to its earlier version;
- game plans of a retired classifier;
- an earlier review of the cubeless card with its expired session, and a legal best play for the single-candidate card of a position, so its first attempt is graded from the saved analysis without an engine.

One scenario runs on PostgreSQL and on a library transferred from it:
- decks, the daily plan read, refused and changed, and the overview;
- every card by cursor and by page; each filter (deck, without a deck, kind, status, game plan, position id, player, topics with descendants, note comments, card and note tags, free text over players, prompt, position id, match id, tags, notes and deck names, with non-ASCII capitals and literal `%` and `_`) and every refusal; sorts by question and tags in both directions on several pages;
- the card view and previews of a noted card, a card with notes of two kinds, the Anki card, a cubeless and a cube card, a missing card and a blocked card;
- suggestions of an analysed match by player and minimum loss, of a match without a native analysis, of a collection-only copy and every refusal, saved and listed again for the deck and for another deck;
- the queue of each deck; reveals and ratings with stale versions, repeated and reused requests, a request and a session of another card, and an expired session; first attempts with stale versions, an Anki card, a blocked card, a reveal before and after, repeated and changed requests, the queue with the saved attempt, and a rating of it; the queue and the overview at the end.

It compares every answer, with due times near now as passed or ahead, and the cards (by signature, with versions, review counts, rounded stability and difficulty, and whether due and update times follow creation), review sessions (with whether they have expired), reviews, game plans and preferences row by row.

**Mutations.** 142 mutations of the library code. The first scenario caught 63 of the 100 that finished, one of them by never ending its cursor walk; that hang stopped 42 more. Notes on games and decision moves, non-ASCII capitals, Anki-only reviews, prompts and tags that sort differently, a retired classifier, cards outside decks and queue cases then brought the count to 134. Of the 8 left:
- **Three are equivalent.**
  - A first attempt's write checks again for a saved attempt and the competition gate, which its read already checked. They differ only when another request saves an attempt or a competition starts in between.
  - A decision move's kind: a game numbers its moves once, so the move the decision counts to is the card's kind on consistent data.
- **Five are not reached.**
  - A whole-match job's cube card that was not doubled, and a "no double" analysis before a noted decision move: the fixture has neither.
  - The game plan batches' limit of 4,096 cards, twice.
  - The match players' history in suggestions: the players of the analysed match play no other analysed match, so both histories are empty.

#### Rounds and exercises as built

**Rounds.** [`learning::rounds::sqlite`](../../../backend/src/learning/rounds/sqlite.rs) starts, reads, answers, advances, marks and retries practice rounds. Each change runs in one write, whose lock from `BEGIN IMMEDIATE` replaces PostgreSQL's round row lock. Reading a round is a write too, since a transfer round's first pass completes when it is read at its end. A start picks its cards with the card search's filters (`search::sqlite::filters`), classifying unplanned cards first for a game-plan filter, in random order. An answer is checked in one write, evaluated outside the store, and saved in a second write that checks the round again, as PostgreSQL's two transactions do. The shared handler validates requests, and the round's snapshot, a question's card and answer, and an advance's diagnosis and lesson are built by helpers both stores use (`practice_round`, `question_card`, `question_answer`, `advance_notes`).

**Transfer practice.** [`learning::transfer::sqlite`](../../../backend/src/learning/transfer/sqlite.rs) reads a player's decisions with the recurring mistakes' loader and the matches that already have cards. The questions (`questions`) and the unseen selection by group (`choose`) are shared. One write reads the seen signatures, records the chosen ones and starts the round, so its lock replaces PostgreSQL's selection lock. The history counts first-pass items with SQLite's aggregate `FILTER`; a confidence of JSON `false` is found with `json_type`, since `->>` turns it into 0.

**Exercises.** Pip counts read the card from the library. Score variants keep their profile in [`learning::exercises::sqlite`](../../../backend/src/learning/exercises/sqlite.rs): saving one removes expired profiles and checks the card's version in the same write, and it expires a day after the write's start time. The competition gate reads the library (`play::require_review_available_in`).

**Known differences.** None in answers or rows. Rounds draw their cards in random order on both stores, so the same request picks different cards when more match than its limit.

**Behaviour kept from PostgreSQL.** A transfer round of cube offers cannot start from native analyses. It takes questions from two groups keyed `double` and `no double`, but a native analysis records a double's best action as `Double, take`, so the `double` group stays empty and the request is refused for too few questions.

**Parity.** [`library/rounds_tests.rs`](../../../backend/src/library/rounds_tests.rs) runs two scenarios on PostgreSQL and on a library transferred from it.

The first reuses the study seed. It adds an expired score profile, and makes two cube cards' played actions mistakes of 0.1 and 0.01, so the saved analysis grades them as an error and, below the default error threshold of 0.02, as playable without an engine. The scenario covers:
- refusals of starts, reads, advances and retries;
- a graded card answered, repeated, answered again under the same and another request, with stale rounds and cards, marked, unmarked, advanced with refused and trimmed notes, retried, and answered and advanced on the second pass, with every refusal at the end of each pass;
- an error retried without a mark, a playable answer with nothing to retry, an Anki card revealed and retried, a blocked card, and a card deleted during its round;
- a deck of eleven cards walked, marked and retried;
- starts of twenty cards, by game plan and of due cube offers;
- pip counts;
- score variants with an expired profile, refusals, and a card changed by a review.

The second reuses the recurring mistakes seed with PostgreSQL's decision index, and gives the rollout match to Zoe Black on both stores (the seed picks its player by random match ids). It adds a card with the signature of one of her opening questions. The scenario covers:
- refusals of transfer starts;
- one question answered with a stale card and unsure, then advanced, read and refused a retry;
- the history before, during and after it, and a repeat refused as seen;
- her opening questions walked and marked with lessons from their positions (some empty), then retried;
- a card of her match added later, which leaves her attacking questions out as trained;
- ten of Douglas Mayfield's racing questions, left open.

It compares every answer (a round of several cards by the parts its order leaves the same) and the rounds, items, score profiles and seen positions row by row. Items are listed by round, pass and card. Rounds that picked some of more matching cards, the racing round and its seen positions are listed as `random`. Each store also checks that its history lists a round's lessons in the order its walk gave them.

**Mutations.** 81 mutations of the library code. The first scenario caught 59. Then 13 more were caught by these additions:
- a playable answer;
- a history read while a round is open;
- the same request with another answer, unmarking, and marking before an answer and on the second pass;
- a card that has seen a question, and a trained match;
- lessons from positions, some empty, checked in walk order;
- an expired score profile.

Of the 9 left:
- **Six are equivalent.**
  - A round's first-pass items are all advanced before its second pass exists.
  - An answer's write checks the card's version again, and a score profile's write checks the card again, after a read that just checked them. They differ only when the card changes in between.
  - A transfer question's answer built as a card's: a question's card is never stored, so it has no notes or tags.
  - The player filter of the transfer candidates: the questions keep only the player's decisions anyway.
  - Card rounds in the transfer history: only transfer rounds complete.
- **Three are not reached.**
  - A forced pass counted as correct: the fixture has no card without a legal play.
  - Playable and error verdicts in the transfer history: a transfer question grades a play other than the best only from a native NeonGammon analysis, and the fixture's analyses come from GNU Backgammon.

#### Reports and match assessments as built

**Reports.** [`study::sqlite`](../../../backend/src/study/sqlite.rs) reads the learning reports: snapshots saved with completed sessions, and finished sessions with a review and no snapshot yet. A report page selects its groups from small keys, as on PostgreSQL. PostgreSQL then inlines its report sources into the page join; SQLite would materialize them, with every report's state and SGF, so each source joins the selected groups by its own index. The library's `study_report_snapshots_recent` index also covers the session and game, because a table scan would read through each snapshot's state and SGF to reach `updated_at`. A report read stamps the report's match and, for a snapshot, its id, version and game into the state in Rust, as PostgreSQL's `jsonb_set` chain does. Both stores share the validation, the cursors, the paging and the summaries (`report_rows` on PostgreSQL, `ReportRow::into_summary`). The history is built from the report by the shared `play::build_history_snapshots`.

**Match assessments.** [`match_assessment::sqlite`](../../../backend/src/match_assessment/sqlite.rs) holds the queue: the job read, the start that queues a new job or a failed one again, the claim and the outcome. The library has one writer, so a claim needs no `FOR UPDATE SKIP LOCKED`: one write marks jobs whose lease ran out interrupted and claims the oldest queued job. Saving an outcome fences on the claim's token, so a result that arrives after its lease ran out is still saved until another claim acts on the job. The worker now starts on both stores. Its library loop (`run_one_on_library`) has no transient errors to wait out: a failed report read fails the job as `source_unavailable`, and a failed write ends the attempt with its error, where PostgreSQL requeues the job or retries the write for up to two minutes. Availability, the evidence, the provider call and the result's validation are shared.

**Known differences.** None in answers or rows. Waiting out a database outage is PostgreSQL's alone, as above.

**Parity.** [`library/reports_tests.rs`](../../../backend/src/library/reports_tests.rs) runs one scenario on PostgreSQL and on a library transferred from it. The seed holds two finished point matches saved at the same time, one with a named library match and a valid SGF, the other without analysed decisions, in a library match without a name and against a named NeonGammon opponent; a completed assessment of an earlier version of the first; a point session archived in a snapshot at an older version; an ended money session archived in three game snapshots; a running money session; and a session still being played and one without a review. The scenario covers:
- every report, flat and by session, and every page of one, two and three reports and of one and two groups;
- refusals of limits, groupings and cursors, including a cursor of the other grouping;
- each report read, and the sessions that are no reports, including the archived session's own id;
- the history of a report and a snapshot, and refusals of other versions, an invalid record and a missing report;
- assessment availability: ready (without the earlier version's job), without analysed decisions, and a money game;
- starts refused for an old version, missing analyses, a money game and a missing report;
- a start, its repetition and a start in another language;
- the worker failing a job whose provider changed its address, a failed job started again with the new provider, a job whose report was deleted before the worker read it, and a claim with nothing queued;
- a job whose worker stopped, recovered as interrupted, and a completed job kept by a new start.

The provider's address never matches a claimed job that still has its report, so the worker sends no request. The scenario compares every answer and the assessment rows. [`match_assessment::sqlite`](../../../backend/src/match_assessment/sqlite.rs) also tests on a library that a late result is saved while the claim holds, that a lost claim saves nothing, and that a running job is neither queued again nor expired by another claim.

**Mutations.** 64 mutations of the library code. The scenario first caught 56. A library match without a name, an earlier version's assessment and a second claim while a job runs caught three more. The five left are equivalent:
- The tie-break of the selected groups: it decides only which group is selected last, and that extra group is dropped; the page and its cursor follow the final order.
- A live money report counted as a point report in the keys: its session is its own id, so it forms the same group.
- In a grouped page, a money game snapshot joined by its own id, or a point snapshot by its session: neither id names a group. A money game's group is its session, and a session with a snapshot has no live report.
- An assessment's outcome saved without checking that the job runs: every transition clears the claim's token, so a matching token means the job runs.

#### Anki as built

**Packages.** [`learning::anki::sqlite`](../../../backend/src/learning/anki/sqlite.rs) holds the library's side of exports, rendered packages, faces and media. An export reads the deck, its cards and their answers in one snapshot, builds the `.apkg` outside the store, and then records every card's fingerprint in one write. A note keeps its Anki modification time while its fingerprint is unchanged and otherwise moves past the stored one. A rendered package is read and checked in full by `flashcards::read_rendered_package`, in PostgreSQL's order and with its limits, and then saved in one write. The write covers the source decks, media, cards, faces and memberships, and then each deck's completeness and capacity checks and version. `PreparedCard` and `prepare_card` hold the card checks both stores share. The face reader and the media reader dispatch on the store. Media looks up the package as given and then in lower case, as on PostgreSQL. The `.apkg` builder, the renderer and the NeonDojo package import are shared.

**Review sync.** [`review_sync::sqlite`](../../../backend/src/learning/anki/review_sync/sqlite.rs) reads a deck's cards, checks a link, counts sent reviews, and reconciles both review histories in one write. That write checks the deck, the link and the matched cards, reads the local reviews with their previous intervals, reserves Anki ids outside those already taken, and stores the received reviews and their counts. The pure `export_range` and `plan` decide what is sent and received on both stores. The library has one writer, so PostgreSQL's deck, card and link locks and its advisory lock on export ids have no counterpart.

**Automatic sync.** [`auto_sync::sqlite`](../../../backend/src/learning/anki/auto_sync/sqlite.rs) holds the overview, the history, the settings, linking and unlinking, pauses and the worker's claims and finished attempts. A claim picks the next due deck of the collection and marks it running inside one write, with no `FOR UPDATE SKIP LOCKED`. A finished attempt fences on the claim's `running_until`, writes the history, resolves retried errors and prunes the history to its limit, as on PostgreSQL. The runtime now starts the Anki sync worker on both stores. The worker loop, the AnkiConnect client and the error mapping are shared.

**Known differences.**
- An export reads its deck in a snapshot instead of locking it. A card deleted between the read and the recorded fingerprint keeps the export's candidate modification time and records nothing.
- A rendered package is held in memory before its write, within the package limits of up to 512 MiB of media and 512 MiB of card records. PostgreSQL streams it into its transaction.
- Linked decks are listed by `nd_lower` of their names and then by id. PostgreSQL's `lower` follows its collation.

**Parity.** [`library/anki_tests.rs`](../../../backend/src/library/anki_tests.rs) runs one package scenario on PostgreSQL and on a library transferred from it. A fake renderer copies a prepared folder, so no Anki installation is needed. The scenario covers:
- exports of decision decks and copies, an Anki deck, a missing and an empty deck, a repeated export that keeps every modification time, and an export after a tag change that moves one note;
- NeonDojo package imports into a deck with cards, an empty and a missing deck, and of a text file, a missing file and a folder;
- rendered packages: a first import, faces and face documents, media by exact and upper-case package, and a missing name;
- a second import with a changed prompt, a changed back, and new and changed media;
- a second package that adds a card and moves another card to it unchanged, imported twice;
- refusals of an unknown deck, an incomplete deck, a repeated card, an empty GUID, unsupported media, a deck listed twice, an empty deck, a long name, an invalid fingerprint and a deck over 1000 cards;
- a deleted source deck that the next import creates again.

[`library/anki_sync_tests.rs`](../../../backend/src/library/anki_sync_tests.rs) runs the sync scenario. It never contacts AnkiConnect: it hands the reconciliation the reviews Anki would list, and claims and finishes attempts itself. The seed adds:
- three links: one deck failing with a conflict, one due after it, and a paused one in another collection;
- a full history with open, resolved and synced entries;
- reviews of two cards, one exported earlier under the id a new review would take.

The scenario covers:
- the overview, the history, settings and cards of linked, unlinked, empty and missing decks;
- claims in due order, of another collection, of a paused deck, and retries of a synced attempt and of another deck's error;
- a paused deck synced on request, failing, resumed, claimed at once and synced;
- pauses and their refusals, link checks and sent counts;
- reconciliations: nothing listed yet, an echo of an earlier export, a manual and a filtered review, a repeat, Anki listing what was sent, and a sync without a link that receives;
- reconciliation refusals: an Anki id used for another review, an unrequested card, a card of another deck, another link and a missing deck;
- finished attempts: a failure and the overview's status for it while the collection is open, a single error retried, all open errors retried, a stale claim, a resolved error, an attempt without matches, and a timeout with a long detail;
- links to a new deck, to the same collection, to another collection, of a paused deck to another collection and to a missing deck, then unlinks.

Both scenarios compare every answer and the rows they write.

**Mutations.** 92 mutations of the library code; one of them does not compile.
- **Packages.** The first run caught 33 of 37. A changed prompt and a card that moves to another package unchanged caught two more.
- **Sync.** The first run caught 51 of 54. The overview of a failure with the collection open and a paused deck linked elsewhere caught two more.

The three left are equivalent:
- An export that skips its check for Anki cards: the next read refuses the first Anki card with the same error, and a deck never holds more than 1000 cards, so the size check cannot come first.
- A rendered deck that reports its announced count: the completeness check just before it requires the same number.
- A history read past its limit: every finished attempt prunes the history to that limit.

### 6. Play and engine duels

Play sessions, pause and feedback, play library, engine match series, progress and checkpoints. About 95 statements. It lands in two slices, each a pull request:

- [x] **Play sessions.** Sessions and their library matches: creation, every play action's write, take-backs and rewinds, the playing mode, pause and resume, forfeits, reviews and their report snapshots.
- [x] **Engine duels.** Engine match series in Engine Duels: their routes, runner, checkpoints, progress and worker (`engine_matches`, `play/engine_match.rs`).

#### Play sessions as built

**Sessions.** [`play::sqlite`](../../../backend/src/play/sqlite.rs) reads saved sessions and the recent list, and writes a session with its library match. Engine calls, the SGF's normalization, replay and hash (`PreparedSync::prepare`), reviews and the presentation run outside the store, as on PostgreSQL. One write then saves the session, archives its report snapshots, prunes those a rewind invalidates and syncs its library match. A session's link and pause are set on its state in Rust, as `SAVED_STATE` does in SQL on PostgreSQL. The library has one writer, so PostgreSQL's database and match locks and its "Library match moved" retry have no counterpart. `repo.rs` and `pause.rs` dispatch on the store; the work after the commit is shared: cancelling invalidated jobs, waking the browse index and presenting the session.

**Library match sync.** `play::sqlite::sync` writes what PostgreSQL's `library::sync` writes, and what PostgreSQL's triggers derive from it:
- A new match counts its `match_no`, takes its source platform and its players' catalog, and dates `played_on` from the session's creation in UTC. PostgreSQL's `created_at::date` uses the server's time zone, which is UTC on the local server.
- A bot match whose playing mode changes gets its player catalog rebuilt. A new player name rebuilds it and drops the match's decision index rows.
- A new source fails the match's queued and running match jobs with their `failed` event, drops their progress events, resets their active time and gives them new analysis revisions. Other jobs of the match stay.
- A rewind deletes tail positions. Jobs that lose analysed decisions get new revisions. Imported analyses detached from a deleted position give the match a new imported revision and drop its review hits. Games deleted by a rewind give it a new imported revision and keep its review hits: PostgreSQL drops review hits only when imported analyses are updated, not deleted.
- Every position change refreshes the played-record fingerprint.

The pure checks and choices are shared: `check_stored`, `result_state`, `filename`, `play_side`, `assisted`, `reports::snapshot` and `reports::pruned`.

**Pause and resume.** One write picks a resumed match's destination in priority order among collections that are not collection-only and hold no copy of it. It then updates the session, and moves the match or archives a detached one in Paused Matches. A moved match gets its player catalog rebuilt, as PostgreSQL's trigger on `database_id` does.

**Starting a session.** A new session refuses a benchmark that holds a live lease, on both stores: `start_session` asks the store `state` runs on through `benchmarks::has_live_run`, which the [benchmark port](#benchmarks-as-built) made store-aware. The parity scenario starts a session while a run measures.

**Legacy backfill.** `library::backfill` archives sessions saved before sessions kept library matches. It stays on PostgreSQL: a transferred library carries the archived matches.

**Known differences.** None in answers or rows. `played_on` is the UTC date, as above.

**Parity.** [`library/play_tests.rs`](../../../backend/src/library/play_tests.rs) runs one scenario on PostgreSQL and on a new library without an engine. It saves sessions, and the SGF their native engine would have written, at the store level, and calls the facade for everything that needs no engine. It covers:
- a bot match that grows with a cube action, with a running, a completed and a queued analysis and a queued rollout; a new source that fails the first and third; the same source again; a stale version, a rewritten and a removed decision;
- a rewind refused for adding decisions, a rewind to one event over an analysed decision, an imported analysis, review hits and decision index rows, and a new player name;
- coaching mode, pause, a refused second pause, resume, a match deleted and archived again on pause, and a resume without its match;
- a Human vs Human match moved to Bot Matches in tutor mode, paused from there and resumed there; a forfeit, a refused pause, the forfeited match's review and report, and a rewind out of the finished match that drops the report;
- a money session's three game reports and a reviewed game whose report exists; rewinds to the end of game 2 and into game 2 over a second game with an imported analysis; a resume blocked by copies in every destination, and one into Bot Matches; a pause from Unsorted whose resume falls back to Bot Matches past a copy;
- the list, exports and a missing session.

It compares every answer; the session, match, position, game, move, player, job, event, timing, analysis, report, imported analysis, review hit and decision index rows after each phase; and which analysis revisions changed. An opt-in second scenario plays with GNU Backgammon on both stores (`GNUBG_BIN`, `--ignored`): with manual dice, a Human vs Human match moves, doubles, takes back, pauses, resigns and starts its next game, and a bot match plays, pauses, is forfeited and reviewed by the engine. Every answer and row is the same on both stores. Its sessions get random ids, so it orders each table's rows by their content without ids.

**Mutations.** 78 mutations of [`play/sqlite.rs`](../../../backend/src/play/sqlite.rs) (the saved and recent sessions, the archive collection, insertion and its link, the version check, report archiving and its review, pruning after a rewind, mode metadata, failed jobs and their events and timing, the sync's new match, source change, stored check, tail positions and games, imported revisions, review hits, game upsert, match metadata, players and moves, and pause and resume with their destinations, copies and conflicts) were all caught by the parity test. The first run caught 70: the scenario then compared the session and match rows right after a Human vs Human insert, read a forfeited session back, reviewed a money game whose report exists, compared position and move ids, and resumed a bot match paused from Unsorted.

#### Engine duels as built

**Series.** [`engine_matches::sqlite`](../../../backend/src/engine_matches/sqlite.rs) lists series by creation time and id with PostgreSQL's cursor, reads a series with its live progress and committed results in one snapshot, and queues, cancels, resumes and deletes series with PostgreSQL's states and messages. A stopped series reports the saved games of its unfinished unit, as `SERIES_QUERY` does. `routes.rs` dispatches on the store; checking the engines and preparing archives run outside the store, as on PostgreSQL.

**Deletion.** PostgreSQL locks the series, archives its unfinished unit's saved games into Engine Duels and deletes it in one transaction. A library write cannot wait for the archive's SGF and parse, so deletion reads the stopped series and its saved games, prepares the archive, and then writes the archive and the deletion together only if the series still has the same committed units and last saved game. Otherwise it reads again. `store::matches_sqlite::write_import` writes an import inside another write for this and for unit commits.

**Library entries.** A played unit's library entry is found by its source hash, preferring Engine Duels, in any collection that is not collection-only or Paused Matches, as on PostgreSQL. An entry deleted from the library is imported again into Engine Duels through `store::import_source`.

**Worker.** `runner.rs` takes a `jobs::JobStore`. The claim, the failure of a series, the host-path check, checkpoints, live progress and unit commits write to either store. On PostgreSQL a write holds only while its lease token, status, unit and lease time match; on a library it holds while its lease token, status and unit match, checked inside the write (see Known differences). The claim requeues expired leases, or fails them after three attempts, and claims the oldest queued series while none runs. The library's single writer replaces PostgreSQL's claim lock, row locks and `SKIP LOCKED`. `worker_lease::watch_library` checks the series every second and renews its lease, without a deadline, as for [benchmarks](#benchmarks-as-built). A checkpoint's games are restored by `checkpoint::Restore` for both stores.

**Recovery.** When the runtime opens a library, `engine_matches::recover_interrupted` requeues every series still running, or fails it after its third attempt, as the claim does with an expired lease. The file lock makes the process the library's only owner, so those leases belong to a process that is gone.

**Known differences.** None in answers or rows. A library fences a worker by its lease token, the `running` status and its unit, not by the lease's expiry, and its watch sets no deadline, as for [benchmarks](#benchmarks-as-built). Its single writer runs one write at a time, so a renewal or a checkpoint can wait behind a long write, such as a unit commit that imports a match, until the lease has run out. On PostgreSQL an expired lease means another backend may have taken the series; a library has one owner, and its worker runs one series at a time, so nothing takes the series meanwhile and the worker keeps it. The lease is still written: a claim requeues a series whose lease expired, which is what one whose task died leaves, and the former worker then holds nothing. Live progress in the details still goes by the lease.

**Parity.** [`library/duels_tests.rs`](../../../backend/src/library/duels_tests.rs) runs one scenario on PostgreSQL and on a new library without an engine. It refuses invalid requests and a missing engine, answers for a missing series, and seeds series in every state: completed matches with and without measured costs, 60 results, a cubeless money block with outcomes, a running series with live progress, queued series, a cancelled series with two saved games and a result past its committed units, a failed series with one saved game and a game left in a committed unit, saved games with a gap, and fillers for a second page whose shared creation time spans the end of the first. It then covers:
- the list, its cursor and an unknown cursor; details with result pages and refused offsets; exports and missing units; the restore of a unit without saved games and one refused for a gap;
- library entries restored, found, found after a move, restored after a deletion, preferred in Engine Duels over two copies and found in the older copy, and refused for an unparsable result;
- cancel, resume and delete in every state, a finished series that was cancelled, and the saved games archived into Engine Duels;
- the worker's store steps through `engine_matches::testing`: a claim, a second claim and the deletion of the running series, live progress for the held unit only, checkpoints by the holder, a stranger and another unit, their restore, unit commits once and by a stranger, live progress hidden once its lease expires, for another lease and for another unit (PostgreSQL alone refuses the worker's progress and failure after the expiry), an expired lease requeued after one and two attempts and failed after three, a commit that starts the count again, the last unit completing a series, a failure and a second failure, and the lease watch renewing a lease about to run out and ending when the series is cancelled.

It compares every answer, the series, result, progress, checkpoint and archived match rows after each phase, and the exact list of refusals. `opening_a_library_recovers_interrupted_duels` checks the recovery. `a_library_duel_keeps_its_series_past_its_lease` checks that a worker whose lease ran out still saves, shows progress, commits and renews, and that a claim after a second expiry takes the series from it. With `GNUBG_BIN` the ignored `duels_with_gnubg_match_postgres` plays a pair of one-point matches between two depths and a cubeless money block on both stores, and every answer, result and archived match is the same, without the times each engine took.

**Mutations.** 74 mutations of the library code in `engine_matches/sqlite.rs`, `checkpoint.rs` and `worker_lease::watch_library`, run with GNUbg. The first run caught 56, and two did not compile until they were rewritten. These additions caught 15 more: a creation time shared across the end of the list's first page, live progress hidden once its lease expires and for another lease or unit, a result past the committed units, a game left in a committed unit, a finished series that was cancelled, a restore without saved games and one with a gap, two copies of a played match, an expiry after two attempts and after a commit, and a lease about to run out during the watch. The three left are equivalent:
- `details` reads live progress only for a running series, and its query checks the status again;
- `stopped` refuses a queued or running series, and `remove` refuses it again inside the write with the same message;
- the lease watch checks the status, but every write that ends a run (cancel, failure, requeue and the last commit) also clears its lease token, which the watch checks too.

After the library dropped the expiry from the worker's fences, three more mutations were caught: the expiry put back into the duel fence, into `renew_library` (caught by the duel and the benchmark fence tests), and a deadline put back into `watch_library` (caught by `a_library_watch_outlasts_a_busy_writer_and_stops_on_cancellation`).

### 7. Desktop

Replace the PostgreSQL URL in `app_context.rs` with the library path, move the desktop's `sqlx` tests onto a library, and localize library file and upgrade errors.

- [x] **Library path, tests and errors.** Built as described below. Choosing or creating the library from the app belongs to [first launch](#8-backup-standalone-libraries-and-first-launch); the default switches at [cutover](#9-cutover).

#### Desktop as built

**Library path.** `bootstrap.json` names the main library as `library_path`. `--main-library` takes precedence, and without either the app starts on PostgreSQL as before, so the packaged app keeps its store until cutover. `ResolvedBootstrap::storage_mode` names the store in the diagnostics report.

**Errors.** [`sqlite_store::OpenError`](../../../backend/src/sqlite_store/mod.rs), re-exported as `library::OpenError`, says why a library could not be opened: it is open in another window or process, it lies on a network volume, the file is not a NeonDojo library, a newer NeonDojo wrote it, it has no schema version, another development build created it from a different draft of the unreleased schema, or its volume cannot hold a write-ahead log. Its English display is the text these errors had before. The desktop keeps it with a failed start (`DesktopAppContext::set_failed_error`), and the startup banner names the library file and explains the error from the `library-file` messages in English or German. Retrying on a library opens it again; on PostgreSQL it still asks for the connection first.

**Tests.** `configuration_startup.rs` starts a new library twice and finds the Standard profile at the same revision. The first-run language test runs on a library only. One PostgreSQL test stays until cutover: PostgreSQL creates the Standard profile on its first read and must not create one when that read fails for another reason, which a library, starting with the profile, cannot reach. The desktop's offline test facades still use a lazy pool that never connects; they move when `AppState.pool` is deleted. `a_library_open_elsewhere_is_explained_in_each_language` opens a library, starts a runtime on it, and checks the banner in both languages; the store and library tests check each error's variant.

### 8. Backup, standalone libraries and first launch

- [x] `.neondojo-sqlite` backup and restore for the main schema. Restore keeps host paths and engine installations, retires running work and requires a new opt-in for Anki sync.
- [x] Import of a standalone library: original match bytes, match details, notes and saved positions.
- [x] First launch: create a library, or offer the [transfer](#transfer-from-postgresql) when a PostgreSQL library is configured. The desktop calls `library::transfer::transfer` and needs progress, cancellation and localized errors. Built as a sheet reached from the File menu, described below; [cutover](#9-cutover) shows it at launch.

#### First launch as built

**Sheet.** **File → Library File…** (also in the command palette) opens [`library_file.rs`](../../../crates/neondojo-desktop/src/library_file.rs). It names the current store and offers **New Library…**, **Open Library…**, **Transfer from PostgreSQL…** and, on a library, **Use PostgreSQL**. Each choice saves `library_path` in `bootstrap.json` (`DesktopAppContext::update_library_path`), restarts the backend on the chosen store and starts the workspaces over, as after a restore. Launch behaviour is unchanged until cutover: the app opens the sheet only from the menu. `--main-library` still takes precedence at the next launch.

**Checks before switching.** A new library is created and closed first and never replaces a file; an opened file must open as a library of this build. Either failure stays in the sheet, explained in English or German, and the app keeps its store. A file that is not SQLite at all is now `OpenError::NotALibrary` rather than SQLite's own error text.

**Transfer.** The sheet stops the backend, so no job writes after the snapshot, connects to the configured PostgreSQL URL and calls `transfer::transfer_with`. It reports each copied table (`TransferProgress::Copied`, shown as "Copied 3 of 40 tables…") and the verification, and its Cancel button cancels a `CancellationToken` that the transfer checks between tables, every 256 rows, during verification and before the final rename; a cancelled or failed transfer leaves no file and starts the previous store again. `TransferError` names the refusals (cancelled, destination exists, unfinished or other migration, schema differs) for the localized messages; their English display is unchanged. A finished transfer opens the new library and shows a notice with its path.

**Tests.** `a_transfer_reports_its_progress_and_stops_when_cancelled` checks the progress order and cancellation before the start and after the third table. The desktop tests create a library twice, refuse a text file, fail on an unreachable PostgreSQL without a file, check the refusal and progress messages in both languages and find the menu item in both languages.

#### Main-library backup and restore as built

**Format and generations.** [`library::backup`](../../../backend/src/library/backup.rs) exports self-contained `.neondojo-sqlite` snapshots (`NDJ2`, `journal_mode=DELETE`, `page_size=4096`, `0o600` atomic write) via SQLite's online backup API from a pinned read snapshot. [`Library`](../../../backend/src/library/mod.rs) manages `<root>.current` and `<root>.generations/<uuid>/library.sqlite3` with `.staging/<uuid>` ownership markers, startup cleanup, rollback (`switch_previous`), and pruning to `MAX_OLDER_GENERATIONS = 2` beyond `(current, previous)`. [`Store::replace`](../../../backend/src/sqlite_store/mod.rs) atomically switches every `Store` clone onto the newly published generation and drains/closes the previous writer and read pool.

**Sanitization and drain.** Before closing live admission, `stage_restore` validates the backup read-only (`untrusted_sqlite`), copies it into a new generation, preserves destination host settings (`app_settings`, `opening_book_settings`, `benchmark_machine`, rebound `configuration_state`/`configuration_profiles` book paths, and rebound `play_sessions`/`engine_match_runs` `gnubg_path`), clears derived tables and rebuilds analysis revisions, and retires queued/running `jobs` (+ failed `job_events`), `match_analysis_timing`, `match_assessments`, `benchmark_runs`, `engine_match_runs`, `anki_auto_sync`, and `score_practice_profiles`. [`database_backup`](../../../backend/src/database_backup.rs) shares `drain_and_replace` (409 conflict on unstoppable background work, job drain, exclusive request write lock, and `notify_database_restored`) between PostgreSQL and SQLite, and re-applies host settings right before activation.

**Parity and recovery.** [`library/backup_tests.rs`](../../../backend/src/library/backup_tests.rs) covers full export/check/restore/sanitization/restart/rollback, rejection of foreign (`NDJ1`), WAL-mode, incompatible `NDJ2`, corrupt, and missing-system-DB files, 409 busy refusal, generation pruning and abandoned staging cleanup, and SQLite-vs-PostgreSQL parity (`backup_target_counts_and_restore_match_postgres`).

#### Standalone library import as built

**Scope and sources.** [`library::standalone_import`](../../../backend/src/library/standalone_import.rs) (exposed on `BackendFacade::import_standalone_library_path` and wired into `Extras → Database Backup` in [`workspaces/extras/backup.rs`](../../../crates/neondojo-desktop/src/workspaces/extras/backup.rs) when running on a SQLite main library) imports a NeonDojo Standalone SQLite library (`NDJ1`, schema v9) into the main SQLite library (`NDJ2`), accepting either a live Standalone `library.sqlite3` (resolving `<path>.current` / `.generations/<uuid>/library.sqlite3`) or an exported Standalone `.neondojo-sqlite` backup. The source file is validated read-only via `untrusted_sqlite` and read inside a pinned snapshot transaction.

**Entities and idempotency.**
- **Full matches (`collection_only = 0`):** original `.xg` bytes are parsed off-thread (`convert_xg` -> `parse_sgf` -> `MatchImport::prepare`) and committed atomically per match with `match_details` (`display_name`, `played_on`, `tournament`), checker notes (`decisions.comment`), cube notes (`cube_notes.comment`), and saved checker positions (with `position_game_plans` and `imported_analysis::projections` refreshed). Cube-only Standalone bookmarks have no counterpart in main `saved_positions` and are counted in `StandaloneImportReport.skipped_cube_bookmarks`. Re-importing into the same target database deduplicates by match SHA-256 and merges any missing details, notes, or bookmarks idempotently.
- **Retained hosts (`collection_only = 1`):** deleted Standalone matches that kept bookmarked positions are recreated under `COLLECTION_DATABASE_ID` (`Saved positions`) with `sha256 = standalone:<host_id>`, preserving `match_games`, `positions`, `match_moves`, `imported_analyses` (+ `derived::mark_imported_analysis_rows`), checker/cube `annotations`, and `saved_positions`.
- **Practice history:** `practice_attempts` rows are copied into `mistake_practice_attempts` keyed by their original UUID (`game_plan = "Standalone"`, `mistake_kind = "checker" | "unclassified_cube"`), so repeated imports skip already-imported attempts.

**Tests.** [`library/standalone_import_tests.rs`](../../../backend/src/library/standalone_import_tests.rs) builds a real Standalone library via `DecisionLibrary`, exercises full matches, edited details, checker/cube notes, checker/cube bookmarks, a deleted-match retained host, practice history, idempotent re-import from a Standalone `.neondojo-sqlite` backup, and rejection of missing, foreign, main-schema (`NDJ2`), and unsupported-version SQLite files.

### 9. Cutover

- [ ] The packaged app opens the SQLite library by default. Verify every workspace in the bundle and run the transfer on the real library.
- [ ] Release version 1: set `SCHEMA.latest_unreleased` to false in `library/mod.rs`. Later schema changes become version 2 and onward.
- [ ] Delete the PostgreSQL arms, `AppState.pool`, SQLx, `backend/migrations/`, `schema_migrations.rs`, `database_backup*`, `database_pool.rs`, `advisory_locks.rs`, the Axum routers, `utoipa`, `docs/openapi.json`, the Compose database and the standalone feature flag.
- [ ] `rusqlite` 0.39, removal of the SQLite link wrapper, and updated README, AGENTS files, architecture, testing and API docs.

## Work in flight on 3 December 2026

| Branch | Content | Effect on this plan |
| --- | --- | --- |
| `codex/standalone-practice-history` (uncommitted) | Practice history in the standalone library | Lands first. Step 8 imports its tables. |
