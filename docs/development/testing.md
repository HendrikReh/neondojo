# Verification and tests

## Verification

Run the checks for the changed surface from the repository root. For a documentation change, use the [documentation site checks](#documentation-site). For Rust changes, start the [PostgreSQL test server](#postgresql-test-server) before running the full suite. The examples below use the default Compose port. Use `cargo test --workspace --lib` for Rust library tests without SQLx integration tests.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres cargo test --workspace
./tools/build_local_desktop.sh --locked  # release macOS GPUI NeonDojo.app bundle
python3 -m unittest discover -s tools -p 'test_*.py'
```

After changing an API contract, [regenerate the OpenAPI document with Cargo](api.md#api-reference).

All integration tests in [`backend/tests/`](https://github.com/HendrikReh/neondojo/tree/main/backend/tests) link into one test binary, `integration`. Each file is a module of [`backend/tests/integration.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/integration.rs), and Cargo's automatic test discovery is off, so add a `mod` line there for a new test file; the test `every_test_file_is_a_module` fails until you do. Select a file's tests by its module path:

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test -p neondojo --test integration position_browser::
```

The filter matches substrings, so `play::` also selects `open_sage_play::` and `settings::` also selects `open_sage_settings::`. Exclude those with `--skip open_sage_play::` or `--skip open_sage_settings::` after `--`. Tests of all modules share one process. Use `--test-threads=1` for tests that need exclusive use of a process-wide resource, such as the NeonGammon worker described in [Local NeonGammon setup](../open-sage-local.md).

[cargo-nextest](https://nexte.st/) runs each test in its own process and in parallel across test binaries. With nextest installed, `cargo nextest run --workspace` replaces `cargo test --workspace` and does not run doctests; `-E 'binary(integration) & test(/^play::/)'` selects exactly the `play` module of the integration tests. On November 21, 2026, on the Mac mini M4 Pro, the default suite of 604 tests took 56 s with `cargo test` and 54 s with nextest, after the build. With one binary per test file, `cargo test` had needed 100 s. After a change in the library, rebuilding the tests took 4.0 s instead of 6.3 s.

### Continuous integration

[GitHub Actions](https://github.com/HendrikReh/neondojo/blob/main/.github/workflows/ci.yml) runs the default tier every night at 02:17 UTC on `main` and on pushes to `release/**`. Pull requests and pushes to `main` do not trigger a run, so run the relevant checks locally before merging; `gh workflow run ci.yml --ref <branch>` starts a run for a pushed branch. The `Rust` job runs `cargo fmt`, Clippy, and `cargo test -p neondojo -p neondojo-rules -p neondojo-i18n` against a PostgreSQL 17 service on Ubuntu. The `Desktop (macOS GPUI)` job runs `cargo fmt`, Clippy, and headless `#[gpui_kit::test]` suites for `neondojo-board` and `neondojo-desktop` on the [self-hosted macOS runner](#self-hosted-macos-runner). It also starts PostgreSQL on port 54339 for the native first-run test and stops it afterwards. That test switches from English to German and back across a restart using a fresh SQLx database. The `Python tools` job runs `python3 -m unittest discover -s tools -p 'test_*.py'`. Rust CI also verifies the checked-in OpenAPI document. The Rust toolchain is pinned in the workflow (`1.100.1`), so new Clippy lints only arrive when someone updates that pin.

The Rust CI job checks Library job tracking against PostgreSQL. Its reconnect test disconnects the listener in an isolated SQLx database and verifies the visible match and bulk-job status through completion. To run it separately with the maintenance `DATABASE_URL`, use `cargo test -p neondojo --test integration row_and_bulk_follow_commits_and_reconcile_after_listener_reconnect`.

The standalone workflow runs on the self-hosted macOS runner for relevant pull requests and on manual dispatch. It packages the standalone app with pinned SQLite 3.51.3, compares all 738 WC2014 decision rows and their open targets against a disposable native PostgreSQL 16 library, and verifies that saved checker and cube decisions reopen with their original notes and analysis after match deletion and again after restoring a backup. The checks run without opening a GPUI window. [Standalone SQLite workflow](https://github.com/HendrikReh/neondojo/blob/main/.github/workflows/standalone-sqlite.yml)

Run the standalone workflow manually to get the preview ZIP from the run's **Artifacts** section. After the checks pass, the run uploads the same app bundle it built, named `NeonDojo-Standalone-<app-version>-<commit>-arm64.zip`. For a disposable launch test on this Mac, extract the ZIP outside the checkout and start the app's executable with `--sqlite-library /path/to/test.sqlite3`. Pass the path to `WC2014.xg` as the next argument to import it on launch. For an upgrade test, use a copy of the older library and omit the XG argument so the app opens its saved decision.

CI has neither GNUbg, NeonGammon, import corpora, nor the BGBlitz theme archives. The board tests that load every local archive from `themes/` therefore skip that part. The ignored Rust tests and the macOS-specific code paths still need a local run before a release.

#### Self-hosted macOS runner

The `Desktop (macOS GPUI)` and `Standalone SQLite (macOS)` jobs run on a self-hosted Apple Silicon runner with the labels `self-hosted`, `macOS`, and `ARM64`. GitHub-hosted macOS minutes count ten times against the private repository's quota. When the quota or spending limit is used up, GitHub fails the jobs before their first step. While no runner is online, both jobs wait in the queue.

To register the Mac mini, open the repository's **Settings → Actions → Runners → New self-hosted runner**, choose macOS and ARM64, and follow the commands shown there. Put the runner directory on `/Volumes/OWC Envoy Ultra`, because its work folder holds checkouts and Cargo build targets. The work folder path must not contain spaces: the runner passes step scripts to `bash` without quotes, so a path under `/Volumes/OWC Envoy Ultra` fails with `/Volumes/OWC: No such file or directory`. Link a path without spaces to the folder on the external volume, and pass that link to `config.sh`:

```sh
ln -s "/Volumes/OWC Envoy Ultra/actions-runner/neondojo/_work" ~/actions-runner-neondojo-work
./config.sh --url https://github.com/HendrikReh/neondojo --token <token> --work ~/actions-runner-neondojo-work
```

Start the runner with `./run.sh` in a terminal tab, which has access to the external volume. It takes jobs while the tab is open. Do not install it with `./svc.sh`: macOS denies a launch agent access to the external volume (`runsvc.sh: Operation not permitted`) unless that process has Full Disk Access, which would extend to every workflow step. Run a single runner instance, so the jobs run one after another. The runner needs the Xcode Command Line Tools, `rustup`, `python3`, and Homebrew `postgresql@16`. The workflows install Rust 1.100.1 through `rustup` when it is missing.

The runner is the shared development machine. The desktop job therefore starts PostgreSQL on port 54339 instead of the Compose port 54329 and stops it at the end of the job. The standalone job's parity check uses a Unix socket and deletes its `/tmp` work folder. Use the runner only while the repository is private: on a public repository, pull requests from forks could run code on this machine.

### Documentation site

From the repository root, build the manual with the same Zensical version as the publication workflow. The virtual environment can be reused for later edits.

```sh
python3.12 -m venv local-data/docs-venv
local-data/docs-venv/bin/python -m pip install zensical==0.1.4
local-data/docs-venv/bin/zensical build --clean --strict
local-data/docs-venv/bin/python tools/check_docs_site.py
```

The checker reads `target/docs-site/` and verifies page links, anchors, images, the logo and favicon, and links to files in the repository. To preview changes as you edit, run `local-data/docs-venv/bin/zensical serve`. Use relative links between handbook pages and GitHub URLs for source files outside the handbook. Changes to the documentation on `main` trigger publication. [Documentation workflow](https://github.com/HendrikReh/neondojo/blob/main/.github/workflows/docs.yml) · [Published manual](https://hendrikreh.github.io/neondojo/)

After GitHub Pages deploys, the workflow fetches the published user guide and its 35 screenshots. It checks that each screenshot appears once, returns HTTP 200 as WebP, and matches the file from the deployed revision byte for byte. It retries briefly to allow the new files to reach the Pages cache. To run the same check against a deployed revision from its checkout, use `python3 tools/check_docs_site.py --published-url https://hendrikreh.github.io/neondojo/`.

The documentation build runs screenshot checker regression tests against a local HTTP server. Pull requests that change the checker, its tests, or the documentation workflow also run this build. Run the tests locally with `python3 -m unittest discover -s tools -p 'test_check_docs_site.py' -v`.

### Which Rust tests run by default

| Requirement | Default `cargo test --workspace` | Marked |
| --- | --- | --- |
| Nothing external | Runs | No attribute |
| PostgreSQL only | Runs; needs `DATABASE_URL` | `#[sqlx::test]` |
| GNUbg, NeonGammon, Anki, opening books, local corpora, or large synthetic datasets | Skipped | `#[ignore = "requires …"]` naming the resource |

Mark a test `#[ignore]` only for a resource beyond PostgreSQL and name that resource in the reason. Keep long waits out of the default suite by injecting shorter intervals, as `AppState::with_job_heartbeat` does for the lease heartbeat. Pure checks of OpenAPI or of fixed reference data need no database; use `#[test]` and `api::ApiDoc::openapi()` for them. Shared HTTP helpers for the integration tests are in [`backend/tests/support/mod.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/support/mod.rs); a test module uses them with `use crate::support;`.

### PostgreSQL test server

Start PostgreSQL with `docker compose up -d --wait db` or use a dedicated test server. Give the test process a maintenance database URL and a role with `CREATEDB`. This example uses the Compose role and port. The assignment applies only to the Cargo command, so the next app launch uses its usual library connection.

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres cargo test --workspace
```

SQLx creates a database for each test and keeps its bookkeeping in the maintenance database’s `_sqlx_test` schema. Without an explicit URL, a test can load the library URL from the checkout’s `.env`. A failed test leaves its database for inspection. Tests with the same Rust module and function name use the same database name. Run those tests sequentially on one server or give concurrent runs separate PostgreSQL servers.

### PostgreSQL and GNUbg integration tests

The ignored tests need a native engine or other local resources in addition to the [PostgreSQL test server](#postgresql-test-server). Set `GNUBG_BIN` if GNUbg is outside `PATH`. Native analysis needs the neural-network weights, and native play tests also need GNUbg's embedded Python support. `--ignored` runs only the ignored tests; `--include-ignored` runs them together with the default suite.

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test --workspace -- --ignored --nocapture --skip all_local_game_files_import_atomically_and_deduplicate
```

Use `cargo test -p neondojo --test integration <module>:: -- --ignored --nocapture` for the tests of an affected file. Integration coverage includes import and deduplication, game catalogs and older matches, scope-bound cursors, SSE replay, worker claims and lease recovery, Dice Distribution, and native checker and cube analysis. The reference match exercises 10 games and 460 moves. Native depth tests check actual 4- and 5-ply GNUbg engine output (`settings::`) and 3- and 5-ply opening candidates (`match_analysis::`), plus game and match exports. Parser tests compare XG positions with the same match imported from MAT through GNUbg.

The search performance test (`search_performance::`) builds 50,000 synthetic matches and 250,000 positions in an isolated database. It uses `EXPLAIN (ANALYZE, BUFFERS)` to verify a GIN trigram index for a selective player-name search and a B-tree index for an exact Position ID search. Each query returns one row. On November 8, 2026, the warm test queries took 0.279 ms and 0.036 ms respectively in PostgreSQL. These measurements cover database execution only.

The saved-position browser performance test (`cargo test -p neondojo --lib position_browser::browse_performance -- --ignored --nocapture`) lives beside the private query builder in `backend/src/position_browser/browse_performance.rs`. It builds 10,000 matches in 10 databases (200 of them collection-only copies), 450,000 positions, 7,000 native match analyses with 315,000 checker decisions, 180,000 imported analyses with cached projections and 22,500 saved positions (5%), 296 of them (1.3%) in the database used for the scoped filter. It runs `EXPLAIN (ANALYZE, BUFFERS)` on the page queries with `jit = off`, as the application pool does. It checks that sorts and filters without analysis read analysis rows only for the page, that the database filter uses `matches_effective_database_idx`, and that the card content of 100 saved positions does not build the analysis catalog of the whole library. On November 22, 2026, warm database execution of a 25-row page took, before and after the change in the same run: default sort 685 → 44 ms, page 400 1,078 → 55 ms, database filter 119 → 6 ms, cursor page 69 → 42 ms, loss sort 1,511 → 860 ms, loss sort in the scoped database 120 → 43 ms, and card content 386 → 16 ms. The **Ready** filter went from 604 to 720 ms, because it needs the analysis selection of every saved match in scope. These measurements cover database execution only.

On November 26, 2026, the read-only imported-projection freshness check on that fixture took 4.18 ms for one database (296 saved positions) and 147.80 ms for the whole collection (22,500 saved positions). These are PostgreSQL execution times from `EXPLAIN (ANALYZE, BUFFERS)` with JIT off and all projections current. The page query and HTTP transport run separately.

`search_performance::decision_search_stays_index_bound_on_a_large_library` loads [`decision_search_library.sql`](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/decision_search_library.sql): 10,000 matches in four databases, 600,000 positions and 399,000 decision-index rows whose fingerprints are current. The player Hero has 5,000 matches (3,500 with a native match analysis, 1,000 with imported analysis, 500 unanalyzed) and 94,500 indexed decisions (23.7 %); 31,571 of them (7.9 %) meet the default loss of 0.05, and 215 (0.05 %) are also cube offers at cube 4. For each warm request it explains the production statements with the handler's parameters and checks the plans: the read-only freshness check includes pending legacy catalogs, finds Hero's matches through the `lower(btrim(...))` name indexes and reads position analyses only for the 500 unanalyzed matches, and the count and page use `decision_index_player_loss` without scanning the table, joining `matches` only for a database filter and reading only the 50 returned hits. On November 22, 2026, with JIT off as in the application, PostgreSQL execution times before → after migration `0093` on the same data were: legacy-catalog check 9.1 + 7.6 → 0.03 + 0.02 ms; freshness check 231 → 83 ms (2,500 matches of one database: 115 → 36 ms); first page 53 → 0.2 ms; selective page 39 → 1.0 ms; page in one database 44 → 0.4 ms; page at offset 90,000 131 → 33 ms; count 7.5 → 4.0 ms, selective count 39 → 3.0 ms, count in one database 5.5 → 6.5 ms. Planning the freshness check takes 6 ms instead of 4 ms. The earlier values come from the previous statements run with `PREPARE`/`EXPLAIN EXECUTE` on an identical dataset. They cover database execution only, not API or UI latency.

On November 25, 2026, the two 10,000-match fixtures above were retained in disposable databases on PostgreSQL 17.12. The production queries ran with JIT off, alternating the schema at `d93796a` and [migration 0096](https://github.com/HendrikReh/neondojo/blob/main/backend/migrations/0096_analysis_selection_probes.sql) three times each on the same data. Each value below is the median warm database execution time or the number of shared buffer hits plus reads in `EXPLAIN (ANALYZE, BUFFERS)`. The readiness and loss queries fetch 25 rows and one lookahead row. Both fixtures returned identical effective selections in a bidirectional `EXCEPT ALL` comparison.

| Query and selectivity | Time before | Time after | Buffers before | Buffers after |
| --- | ---: | ---: | ---: | ---: |
| Decision Search freshness, Hero's 5,000 matches | 86.35 ms | 80.88 ms | 180,639 | 177,959 |
| Decision Search freshness, Hero's 2,500 matches in one database | 36.44 ms | 34.36 ms | 58,990 | 52,426 |
| Saved Positions, Ready, 12,960 of 22,500 saved positions | 484.60 ms | 410.69 ms | 477,239 | 438,882 |
| Saved Positions, loss sort, 22,500 saved positions | 470.71 ms | 410.90 ms | 477,284 | 438,927 |

The loss-sort runs varied from 468 to 516 ms before the change and 405 to 542 ms after it. The buffer totals for each query were identical across all three runs of each schema.

The baseline planner already removed the catalog's decision counts and imported engine/depth aggregation from selection. For Hero, the native eligibility check read one decision for each of 3,500 jobs. The completeness check counted three game checkpoints per job. The import check probed 1,500 matches, visiting 42,000 index entries for 1,000 matching imports. Its new partial index returns at most one qualifying entry per probe and takes 3,001 buffers versus 5,681 for the previous bitmap/heap scan. Automatic position fallback still makes 30,000 indexed job probes for the 500 unanalyzed matches. This accounts for 60,000 buffers in both plans.

The Ready query looked up the explicit selection once for each of 10,000 matches. The covering index reduced those probes from 29,925 to 20,001 buffers. On the 200 explicitly selected imports, the analysis ID prefix also avoided 9,000 native job probes. The full ID and source revision still determine which selection is valid. On this fixture the import index occupied 1,296 KiB for 180,000 imported analyses and the covering index occupied 40 KiB for 200 selections. Inserting the same 10,000 fixture analyses into temporary copies with all other production indexes took 24.4 ms before and 32.9 ms with the partial index, median of three warm pairs. This isolates row and index insertion. The temporary copies omit foreign keys, triggers and WAL, and the measurement excludes parsing and the rest of the import workflow.

`search_performance::duplicate_finder_and_active_job_checks_use_indexes_on_a_large_library` builds 10,000 library matches in two databases with 100,000 positions. 1,000 pairs (2,000 matches, 20 %) share a played record, 250 of the pairs in the second database (2,500 matches). The jobs table holds 14,000 finished jobs and 10 active ones (0.07 %), none in the second database. With JIT off, it checks that the first page of `GET /api/library/duplicates` reads `matches_played_record_idx` without scanning `matches`, that the active-job check before deleting matches reads only the active jobs through `jobs_active_claim`, and that lease recovery and the job claim use `jobs_active_claim`. On November 23, 2026, warm PostgreSQL execution before → after migration `0094` on the same data was: duplicate groups 12.8 → 8.0 ms (1,385 → 247 shared buffers), in one database 3.9 → 2.0 ms (1,382 → 244 buffers); the active-job check 0.04 → 0.03 ms for one match and 0.09 → 0.08 ms for the 2,500 matches of a database (23 → 22 buffers); lease recovery 0.06 → 0.04 ms and the claim 0.9 → 0.7 ms (50 → 48 buffers). Planning took under 0.6 ms in every case. These measurements cover database execution only, not API or UI latency.

In the default PostgreSQL suite, `review_decisions::review_query_plans_use_the_current_page_parameters` also checks that paginated match review queries keep parameter-specific query plans rather than caching a generic prepared statement across filters and page modes.

### NeonGammon checker rollout reference

Set `NEONDOJO_SAGE_PYTHON` to the verified 4.0.0 interpreter. This test runs both checker comparisons through the local job worker. [NeonGammon #54](https://github.com/HendrikReh/neongammon/issues/54)

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test -p neondojo --test integration position_rollouts::checker_comparison_issue_54 -- --ignored --nocapture
```

The [SGF fixture](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/rollout-54.sgf) reproduces `xs7BgCGY88gDQA:cAmvAAAAAAAE`. The table shows the first move’s cubeful equity minus the second’s, with approximate 95% intervals. Each candidate played full games with 2-ply checker and cube decisions, the bundled bearoff database, and four threads. NeonDojo used base seed 1 and independent streams per candidate. The published 3.2.2 reference uses different seeds.

| First move minus second move | 1,296 games per candidate | 20,736 games per candidate |
| --- | --- | --- |
| `bar/16` − `bar/22 13/7` | +0.34016 [+0.29218, +0.38814] | +0.35741 [+0.34572, +0.36910] |
| `bar/22 13/7` − `bar/22 8/2` | −0.01953 [−0.07450, +0.03543] | +0.01558 [+0.00247, +0.02869] |

### GNUbg executable verification

On macOS, point `GNUBG_BIN` at a native GNUbg binary with its evaluation weights available. This opt-in benchmark measures the executable identity check on its own and the complete version and 1-ply position probe with and without a saved engine version.

```sh
cargo test --release -p neondojo --lib benchmark_native_installation_checks -- --ignored --nocapture
```

On November 25, 2026, a Mac mini M4 Pro ran GNUbg 1.08.003 (1,927,608-byte ARM64 executable) in four paired release-build runs against NeonDojo 1.4.1. Each build went first in two pairs. Each run rotated through the three operations, discarded three warmups per operation and timed 30 samples per operation against a warm filesystem cache. Each value is the median of four run medians, in milliseconds.

| Operation | 1.4.1 | Single blocking task and ARM SHA-256 |
|---|---:|---:|
| Resolve and hash the executable before and after a run | 8.05 | 1.88 |
| Full probe with a saved engine version | 164.95 | 158.33 |
| Full probe without a saved engine version | 159.55 | 156.21 |

The pinned path launches the executable it verified and resolves the configured path again when the process exits. Wrappers also report their version before and after execution. The unpinned probe skips the executable hashes and shows the variation in GNUbg startup and position evaluation. Timings cover backend work, excluding HTTP and database access.

### Optional local import corpus

The corpus test reads `games/xg`, `games/mat`, and `games/bgf` by default. Set `NEONDOJO_GAMES_DIR` to use a different parent directory. It sends the files through the multipart API in its own SQLx test database and skips when the local files are absent.

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
NEONDOJO_CORPUS_REPORT=/tmp/neondojo-import-results.json \
  cargo test -p neondojo --test integration import_corpus:: -- --ignored --nocapture
```

The `mat_corpus` tests replay each file in `games/mat` through GNUbg and check that it normalizes to strictly replayable SGF. They need GNUbg but no database.

```sh
cargo test -p neondojo --test integration mat_corpus:: -- --ignored --nocapture
```

The November 8, 2026 rerun imported 33 of 42 files and rejected nine XG tournament transcripts. On November 20, 2026, after the importer started resolving their irregularities, 41 of 41 local XG files imported. The earlier 37-of-37 result used a different corpus with 17 distinct contents and 20 recognized duplicates. The corpus test requires every supplied file to pass. See the [import corpus report](../import-corpus-results.md).

### User guide screenshots

The [user guide images](https://github.com/HendrikReh/neondojo/tree/main/docs/user-guide/images) come from the packaged macOS app with **Graphite**, **Dark** and **BGBlitz X22**. Use a disposable PostgreSQL library and the public [match fixtures](https://github.com/HendrikReh/neondojo/tree/main/backend/tests/fixtures). Import the BGBlitz archive through **Settings → Board** and keep the checker set, cube and dice on **Match board**.

Capture the native window at a consistent size. Crop to the relevant controls, convert the captures to WebP and update the numbered legends and image descriptions when the controls move. Use the existing filenames so guide links stay valid. Run the [documentation site checks](#documentation-site) after replacing images.

### Native play tests

With PostgreSQL running and `DATABASE_URL` set as described under [Verification](#verification), run the native integration suite. SQLx creates isolated test databases. The tests cover complete matches, both colors, saved engine settings, forced passes including rolls on which both players dance, cube offers and responses, gammons and backgammons, Crawford and post-Crawford games, SGF replay, concurrent actions, and failure recovery.

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
GNUBG_BIN=/absolute/path/to/gnubg \
  cargo test -p neondojo --test integration play:: -- --ignored --skip open_sage_play::
```

### Engine Duel process reuse

The native regression plays a three-point match using dice seed 13, NeonGammon at 2-ply versus 3-ply, and four threads per side. It counts Python worker starts separately for each depth and GNUbg rules processes per game. It checks the saved checker evaluations and per-side move counts, then prints hashes of the played decisions and imported evaluations for comparison across builds.

```sh
NEONDOJO_SAGE_PYTHON=/path/to/venv/bin/python \
cargo test -p neondojo --lib two_neongammon_depths_reuse_workers -- --ignored --nocapture
```

On November 25, 2026, four local runs per version on an Apple M4 Pro used NeonGammon 3.1.2 and GNUbg 1.08.003 (20261117). Wall time covers one completed duel, including worker startup and SGF retention. The initial installation probes run before timing begins.

| Measurement | Before reuse | With reuse |
|---|---:|---:|
| Python workers for the 2-ply / 3-ply sides | 56 / 55 | 1 / 1 |
| GNUbg processes in games 1 / 2 / 3 | 20 / 158 / 76 | 1 / 1 / 1 |
| Median duel wall time (range) | 57.7 s (53.1–65.6 s) | 7.9 s (7.8–8.3 s) |

Both versions produced the same 3–1 result. All 134 played events, 117 retained NeonGammon checker evaluations and three sets of GNUbg game statistics matched. Process counts exclude GNUbg version checks. The timings describe this seeded match under local host load.
