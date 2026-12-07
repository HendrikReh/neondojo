# Verification and tests

## Verification

Run the checks for the changed surface from the repository root. For a documentation change, use the [documentation site checks](#documentation-site). NeonDojo is [moving its storage from PostgreSQL to embedded SQLite](architecture.md#storage-migration), and the store decides what a Rust test needs. [SQLite tests](#sqlite-tests) create temporary library files and run without a database server. Every area that has not been ported keeps its PostgreSQL tests, so start the [PostgreSQL test server](#postgresql-test-server) before running the full suite. The examples below use the default Compose port. Use `cargo test --workspace --lib` for Rust library tests without SQLx integration tests.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres cargo test --workspace
cargo test -p neondojo --lib decision_library::  # standalone SQLite library, no database server
./tools/build_local_desktop.sh --locked  # release macOS GPUI NeonDojo.app bundle
./tools/build_local_desktop.sh --standalone-sqlite --locked  # NeonDojo Standalone.app with SQLite 3.51.3
python3 -m unittest discover -s tools -p 'test_*.py'
```

After changing an API contract, [regenerate the OpenAPI document with Cargo](api.md#api-reference).

All integration tests in [`backend/tests/`](https://github.com/HendrikReh/neondojo/tree/main/backend/tests) link into one test binary, `integration`. Each file is a module of [`backend/tests/integration.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/integration.rs), and Cargo's automatic test discovery is off, so add a `mod` line there for a new test file; the test `every_test_file_is_a_module` fails until you do. Select a file's tests by its module path:

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test -p neondojo --test integration position_browser::
```

The filter matches substrings, so `play::` also selects `neongammon_play::` and `settings::` also selects `neongammon_settings::`. Exclude those with `--skip neongammon_play::` or `--skip neongammon_settings::` after `--`. Tests of all modules share one process. Use `--test-threads=1` for tests that need exclusive use of a process-wide resource, such as the NeonGammon workers described in [NeonGammon](../neongammon-native.md#engine-behavior).

[cargo-nextest](https://nexte.st/) runs each test in its own process and in parallel across test binaries. With nextest installed, `cargo nextest run --workspace` replaces `cargo test --workspace` and does not run doctests; `-E 'binary(integration) & test(/^play::/)'` selects exactly the `play` module of the integration tests. On November 21, 2026, on the Mac mini M4 Pro, the default suite of 604 tests took 56 s with `cargo test` and 54 s with nextest, after the build. With one binary per test file, `cargo test` had needed 100 s. After a change in the library, rebuilding the tests took 4.0 s instead of 6.3 s.

### Local verification

Run verification on the Apple Silicon Mac used to build and run NeonDojo. Use a PostgreSQL maintenance database with a role that has `CREATEDB`. The default is the local Compose service on port 54329. Set `NEONDOJO_TEST_DATABASE_URL` to use a separate test server.

```sh
tools/verify_local.sh
tools/verify_local.sh --standalone --docs --neongammon --tachiai
tools/verify_local.sh --in-place
```

By default, the script tests the committed `HEAD` in the reusable `target/worktrees/verify-local` checkout under the main checkout. Pass `--commit <revision>` to verify another commit. The verification directory keeps its build outputs under `target/` and reuses the handbook builder’s ignored `.cache/` directory. It requires a clean checkout before switching revisions. A lock keeps simultaneous runs apart. Use `--in-place` when testing uncommitted changes.

The default checks cover formatting, workspace Clippy with warnings denied, workspace Rust tests against PostgreSQL, the checked-in OpenAPI document, and Python tool tests. The script prints the tested commit, Rust toolchain, and elapsed time. Run the opt-in engine and corpus tests that apply to the change separately.

`--standalone` builds the signed standalone bundle with SQLite 3.51.3, compares all 738 WC2014 decisions against a disposable native PostgreSQL 16 library, and runs the SQLite integration suite and the live GPUI reviewer test. Homebrew `postgresql@16` supplies the parity server. The bundle is available at `target/local-desktop/NeonDojo Standalone.app` in the verification checkout. To test Finder launch, run the signed app with a disposable library using `--sqlite-library`.

`--neongammon` runs NeonGammon on the pinned 5.0.0 assets: live checker, cube, and match analysis (`neongammon::native_checker_cube_and_match_analysis`) and the comparison with the wheel's recorded answers (`native_matches_the_recorded_wheel`), both in release. It needs the wheel only for its networks and bearoff database. `tools/neongammon/extract_assets.py` verifies the wheel's SHA-256 against the [wheel manifest](https://github.com/HendrikReh/neondojo/blob/main/tools/neongammon/wheel-macos-arm64.sha256) and extracts `neongammon/_assets/*` under `target/` (reusing `local-data/neongammon-5.0.0/assets` if present). The script takes the wheel from `local-data/neongammon-<version>/wheels` of the main checkout ([developer setup](../neongammon-native.md#download-and-extract-the-verified-wheel)), or downloads it with the authenticated GitHub CLI. Set `NEONDOJO_NEONGAMMON_ASSETS` to an assets directory to skip extraction. [Parity with the 5.0.0 wheel](../neongammon-native.md#parity-with-the-500-wheel)

`--tachiai` runs the [TachiAI checks against BGBlitz](#tachiai-checks-against-bgblitz) in a release build and fails if one of them cannot run. The workspace tests include the same checks, but they skip without BGBlitz or its results, which a clean verification checkout never holds. The option reads the results from `local-data/tachiai-oracle` of the main checkout; set `TACHIAI_ORACLE_DIR` to use another directory. It needs BGBlitz in `/Applications/BGBlitz` (`BGBLITZ_HOME` selects another install).

### Pull requests and merges

Push the PR branch after bringing it up to date with `main`. After reviewing the diff, run the local merge command from a checkout containing the PR head.

```sh
tools/merge_local_pr.sh <number>
```

The command verifies the exact PR head on this Mac, including SQLite, NeonGammon, TachiAI, and handbook checks. It confirms the PR head and `main` are still at the tested revisions, then fast-forwards `main` to the verified commit. GitHub records the PR as merged when that commit reaches `main`. Rerun against the updated PR if either revision advances.

### Release packaging and publication

Prepare the approved version, changelog, and notes in a PR. After merging, update the local `main` checkout and verify the release commit.

```sh
git switch main
git pull --ff-only
tools/verify_local.sh --release
```

A successful run includes the `--standalone`, `--docs`, `--neongammon` and `--tachiai` checks, so it needs BGBlitz and its results as [`--tachiai`](#local-verification) does. It builds the PostgreSQL app and standalone SQLite app, verifies their local signatures, builds the handbook, and archives both app bundles and the handbook. Use the printed `target/local-release/` directory and verify the checksums in it.

```sh
cd "/path/to/printed-release-directory"
shasum -a 256 -c SHA256SUMS
```

Launch the app bundles on the target Mac and exercise the workflows affected by the release. Publish from a repository checkout. Set the tag to the version shown in the app bundle.

```sh
assets="/path/to/printed-release-directory"
tag=v2.0.1
git tag -a "$tag" "$(cat "$assets/COMMIT")" -m "NeonDojo $tag"
git push origin "refs/tags/$tag"
gh release create "$tag" "$assets"/*.zip "$assets/COMMIT" "$assets/SHA256SUMS" --verify-tag --generate-notes
```

### Documentation site

The [user guide](../user-guide/README.md) in this repository is the current handbook. Each local release build includes a checked static handbook ZIP. To view it after extraction, run `python3 -m http.server --directory /path/to/extracted-handbook` and open `http://localhost:8000`.

For documentation-only work, build with Zensical 0.1.4 in a Python 3.12 virtual environment.

```sh
python3.12 -m venv local-data/docs-venv
local-data/docs-venv/bin/python -m pip install zensical==0.1.4
local-data/docs-venv/bin/zensical build --clean --strict
local-data/docs-venv/bin/python tools/check_docs_site.py
```

The checker verifies links, anchors, images, logo, favicon, links to repository files, and the static header repository label and release version (`zensical.toml` `project.extra.release_version`, kept in sync with `Cargo.toml`) in `target/docs-site/`. It also serves the built handbook locally to check the content type and bytes of all 35 screenshots. Set `NEONDOJO_DOCS_PYTHON` to this virtual environment’s Python to reuse it with `tools/verify_local.sh --docs`. The screenshot checker tests also run locally with `python3 -m unittest discover -s tools -p 'test_check_docs_site.py' -v`.

#### Publish to GitHub Pages

GitHub Actions is disabled on `HendrikReh/neondojo`, and the repository publishes the handbook from the orphan `gh-pages` branch via `tools/publish_docs.sh`:

```sh
tools/publish_docs.sh --dry-run                # build and run check_docs_site.py from origin/main
tools/publish_docs.sh                          # verify locally, push gh-pages, and update GitHub Pages
tools/publish_docs.sh --zip v2.0.0             # build target/local-release/NeonDojo-Handbook-2.0.0-<sha>.zip
tools/publish_docs.sh --zip v2.0.0 --upload    # also attach the ZIP to GitHub Release v2.0.0
```

The default publish and dry run fetch `origin/main` before building. Use `--ref <ref>` to build a specific local revision.

When GitHub Actions is disabled, `tools/publish_docs.sh` temporarily enables it only for the `pages-build-deployment` run and restores `actions/permissions.enabled = false` on exit, even if the deployment fails. Set `NEONDOJO_DOCS_PYTHON` to reuse another Python 3.12 environment with Zensical 0.1.4.

### Which Rust tests run by default

| Requirement | Default `cargo test --workspace` | Marked |
| --- | --- | --- |
| Nothing external | Runs | No attribute |
| A SQLite library file | Runs; the test creates the file in a temporary directory | No attribute; `#[test]`, `#[tokio::test]` or `#[gpui_kit::test]` |
| PostgreSQL only | Runs; needs `DATABASE_URL` | `#[sqlx::test]` |
| GNUbg, NeonGammon, Anki, opening books, local corpora, or large synthetic datasets | Skipped | `#[ignore = "requires …"]` naming the resource |

Mark a test `#[ignore]` only for a resource beyond a SQLite library file or PostgreSQL and name that resource in the reason. Keep long waits out of the default suite by injecting shorter intervals, as `AppState::with_job_heartbeat` does for the lease heartbeat. Pure checks of OpenAPI or of fixed reference data need no database; use `#[test]` and `api::ApiDoc::openapi()` for them. Shared HTTP helpers for the integration tests are in [`backend/tests/support/mod.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/support/mod.rs); a test module uses them with `use crate::support;`.

### SQLite tests

Tests of SQLite storage are unit tests next to the code. Each one creates its library in a `tempfile` directory, so the tests need neither `DATABASE_URL` nor a server and leave the user's library alone. Write them as `#[test]` or `#[tokio::test]`. Only a parity test, which also runs the scenario on PostgreSQL, is a `#[sqlx::test]`.

```sh
cargo test -p neondojo --lib decision_library::
```

The command runs the tests of the [standalone library](architecture.md#standalone-sqlite-library) in `backend/src/decision_library/sqlite.rs` and `sqlite/backup.rs`. They cover import and duplicate imports, paging and search, notes and saved positions across a restart, match deletion, schema upgrades of existing libraries, the reader pool and WAL checkpoints, the library lock, and backup, restore and switching between library generations. The [main-app store](architecture.md#main-app-sqlite-store) has its tests in the same form: `cargo test -p neondojo --lib sqlite_store::` for the store and `cargo test -p neondojo --lib library::` for the main library, its lock and its schema. The second filter also selects `decision_library::` and the PostgreSQL transfer tests under `library::transfer::`, which need the [PostgreSQL test server](#postgresql-test-server).

**SQLite version.** A plain Cargo command links the SQLite 3.46.0 bundled with `rusqlite`. Both desktop bundles ship SQLite 3.51.3. Main-library startup, File menu operations, and Standalone refuse older versions before writing. Storage tests can explicitly allow the older bundled version in temporary libraries. [`tools/with_standalone_sqlite.sh`](https://github.com/HendrikReh/neondojo/blob/main/tools/with_standalone_sqlite.sh) runs a command with the pinned 3.51.3 archive linked instead. `tools/verify_local.sh --standalone` uses it for the library suite and for the live reviewer test in `neondojo-desktop`, which imports an XG fixture into a temporary library, navigates, saves and reopens it without opening a window. To run the two suites on their own:

```sh
./tools/with_standalone_sqlite.sh cargo test --locked --release --target-dir target/local-desktop \
  -p neondojo --lib decision_library::sqlite -- --test-threads=1
./tools/with_standalone_sqlite.sh cargo test --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --lib decision_review::tests:: -- --test-threads=1
```

**Parity with PostgreSQL.** An area switches stores only after SQLite returns the same result as PostgreSQL on the same input. For the standalone reviewer, comparison scripts in [`tools/perf/`](https://github.com/HendrikReh/neondojo/tree/main/tools/perf), such as `compare_decision_list.py`, `compare_match_library.py` and `compare_library_restore.py`, run the same workflow on a SQLite library and on a disposable native PostgreSQL cluster started from the binaries passed with `--pg-bin`, and compare the results. `tools/verify_local.sh --standalone` runs `compare_decision_list.py --storage-only` on all 738 WC2014 decisions. The reports of the earlier comparisons are the `sqlite-gpui-*.md` files in [`docs/reviews/`](https://github.com/HendrikReh/neondojo/tree/main/docs/reviews). For the main-app port, a ported area writes its behavior as scenarios over `BackendFacade` and runs them through [`library::parity`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/parity.rs). `on_library` runs a scenario on a new library without a server. `compare` also runs it on PostgreSQL and requires the same recorded answers, with new ids numbered and times blanked; it needs the [PostgreSQL test server](#postgresql-test-server). The settings area in [`configuration/sqlite_tests.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/configuration/sqlite_tests.rs) is the model:

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test -p neondojo --lib configuration::sqlite_tests::
```

The opt-in `profiles_with_engine_checks_match_postgres` repeats the profile scenario with the real GNUbg checks; add `-- --ignored` and set `GNUBG_BIN` when `gnubg` is not on the `PATH`. The area's router-driven tests keep testing the REST API on PostgreSQL until it is retired.

**Query plans.** For a search or index change on SQLite, run `EXPLAIN QUERY PLAN` on representative data and report dataset size and selectivity, as the PostgreSQL measurements below do. Those measurements stay the reference for an area until it is ported.

**Disposable library.** For a manual check, start the standalone app's executable with `--sqlite-library /path/to/test.sqlite3`. Pass the path of an XG file as the next argument to import it on launch. For an upgrade test, use a copy of an older library and omit the XG argument. `--sqlite-version` prints the linked SQLite version. To check a ported area of the main app, start it on a new library file with `tools/with_standalone_sqlite.sh cargo run --locked -p neondojo-desktop -- --main-library /path/to/library.sqlite3`; areas that have not moved report that the PostgreSQL store is closed.

### PostgreSQL test server

The areas that have not been ported keep their `#[sqlx::test]` cases until they move to SQLite. A ported area keeps its router-driven tests on PostgreSQL until the REST API is retired.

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

The test needs the NeonGammon assets, which a checkout finds automatically. It runs both checker comparisons through the local job worker on NeonGammon and checks the equity gaps against the published 3.2.2 reference intervals. [NeonGammon #54](https://github.com/HendrikReh/neongammon/issues/54)

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test -p neondojo --test integration position_rollouts::checker_comparison_issue_54 -- --ignored --nocapture
```

The [SGF fixture](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/rollout-54.sgf) reproduces `xs7BgCGY88gDQA:cAmvAAAAAAAE`. The table shows the first move’s cubeful equity minus the second’s, with approximate 95% intervals. The values were recorded with the retired Python engine, NeonGammon 4.0.0. Each candidate played full games with 2-ply checker and cube decisions, the bundled bearoff database, and four threads. NeonDojo used base seed 1 and independent streams per candidate. The published 3.2.2 reference uses different seeds.

| First move minus second move | 1,296 games per candidate | 20,736 games per candidate |
| --- | --- | --- |
| `bar/16` − `bar/22 13/7` | +0.34016 [+0.29218, +0.38814] | +0.35741 [+0.34572, +0.36910] |
| `bar/22 13/7` − `bar/22 8/2` | −0.01953 [−0.07450, +0.03543] | +0.01558 [+0.00247, +0.02869] |

### TachiAI checks against BGBlitz

Every layer of the TachiAI port is compared with the installed BGBlitz, bit for bit. Java oracles in [`tools/tachiai-oracle/`](https://github.com/HendrikReh/neondojo/tree/main/tools/tachiai-oracle) drive BGBlitz by reflection with its evaluator cache off, noise 0, the plain forward pass, and Bebop with its tie-break on. Each oracle reads commands from stdin and writes JSON lines, which the tests of `neondojo-tachiai` read from the git-ignored `local-data/tachiai-oracle/` (`TACHIAI_ORACLE_DIR` selects another directory). The oracles need a JDK 21 or later and BGBlitz in `/Applications/BGBlitz` (`BGBLITZ_HOME` selects another install). BGBlitz's weights and results stay out of the repository.

| Test | Oracle | What must agree with BGBlitz |
| --- | --- | --- |
| `tests/oracle.rs` | `TachiOracle` | Network selection, input encoding, forward pass, output post-processing and the Bebop bearoff database at 1-ply |
| `tests/moves.rs` | `TachiOracle` (`moves`) | The legal plays of `neondojo-rules`, as sets of resulting positions |
| `tests/search.rs` | `SearchOracle` | The multi-ply evaluation and `chooseMove` with its candidate filters in money play |
| `tests/matchplay.rs` | `MatchOracle` | The match equity tables and the match-play search |
| `tests/cube.rs` | `CubeOracle` | Cube decisions in money and match play, for both cube models |
| `tests/analysis.rs` | `AnalysisOracle` | The value and order of the checker plays an analysis lists ([details](#tachiai-analysis-checks)) |
| `tests/rollout.rs` | `RolloutOracle` | Rollouts ([details](#tachiai-rollout-checks)) |

The header of each test file gives the commands that make its reference files. Run all of them in a release build; a debug build skips the rows above 2-ply, and a test without its reference files or without BGBlitz reports that it was skipped.

Keep the reference files in `local-data/tachiai-oracle/` of the main checkout, where they outlive worktrees. `tools/verify_local.sh --tachiai` reads them there and fails on a check that cannot run, and `tools/merge_local_pr.sh` includes it. In a worktree, set `TACHIAI_ORACLE_DIR` for the tests and `TACHIAI_ORACLE_BUILD` for `run.sh` to that directory; setting `TACHIAI_ORACLE_REQUIRED` turns a skipped check into a failure.

```sh
cargo test --release -p neondojo-tachiai -- --nocapture
```

### TachiAI analysis checks

The values TachiAI shows for checker plays are checked against BGBlitz's own analyser. The oracle calls `getBestMoves` of the installed BGBlitz by reflection, with its evaluator cache off, and writes one JSON line per list into the git-ignored `local-data/tachiai-oracle/analysis/`. It needs a JDK and BGBlitz in `/Applications/BGBlitz`.

```sh
python3 tools/tachiai-oracle/analysis_cmds.py \
  local-data/tachiai-oracle/search/positions.txt \
  local-data/tachiai-oracle/positions-large.txt local-data/tachiai-oracle/analysis
for set in money match order; do
  TACHIAI_ORACLE_MAIN=AnalysisOracle tools/tachiai-oracle/run.sh \
    < local-data/tachiai-oracle/analysis/cmds_$set.txt | grep '^{' \
    > local-data/tachiai-oracle/analysis/ref_$set.jsonl
done
cargo test --release -p neondojo-tachiai --test analysis
```

The release run compares 14,441 plays of 3,060 lists (half in money play, half in match play) and 218 played moves the list leaves out, bit for bit: the plays, their order, their cubeless evaluation and their value, at 1–3 ply, with and without the cube, with centred and owned cubes, Jacoby, Crawford and plays that end the game. A debug run skips the 3-ply rows. The search hands BGBlitz its plays ordered by cubeless value already, so these lists do not show how plays of equal cubeful value are ordered. `cmds_order.txt` covers that: BGBlitz's list comparator sorts 400 lists of made-up values, 277 of them decided by the cubeless value, and the port must return the same order. Without the reference files the tests report that they were skipped.

### TachiAI rollout checks

TachiAI's rollouts are checked against BGBlitz itself. The oracle drives the rollout job of the installed BGBlitz by reflection, with its evaluator cache off, and writes one JSON line per rollout into the git-ignored `local-data/tachiai-oracle/rollout/`. It needs a JDK and BGBlitz in `/Applications/BGBlitz`; the weights and BGBlitz's results stay out of the repository.

```sh
python3 tools/tachiai-oracle/rollout_cmds.py \
  local-data/tachiai-oracle/search/positions.txt local-data/tachiai-oracle/rollout
for set in dice money match; do
  TACHIAI_ORACLE_MAIN=RolloutOracle tools/tachiai-oracle/run.sh \
    < local-data/tachiai-oracle/rollout/cmds_$set.txt > local-data/tachiai-oracle/rollout/ref_$set.jsonl
done
cargo test --release -p neondojo-tachiai --test rollout
```

The release run compares all 726 rollouts (275 in money play, 451 in match play) and the dice of seven jobs bit for bit: every candidate, count, mean, match winning chance and variance, at 1–3 ply, with and without truncation, variance reduction and the cube, cube decisions, Jacoby, Crawford and 1,296-trial stratification. A debug run checks a sample. Without the reference files the tests report that they were skipped.

The job path, from the request to the saved lines, runs through the local worker with the installed weights:

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
  cargo test -p neondojo --test integration position_rollouts::tachiai_rolls_out -- --ignored
```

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

### Anki package fidelity

The [reference manifest](../../tests/fixtures/anki-reference.json) pins eleven community packages, totaling 437 notes, 437 cards and 2,068 media entries. The packages live locally in `assets/anki decks/`. In a worktree, set `NEONDOJO_ANKI_CORPUS` to that directory in the main checkout. The corpus test skips each missing file. The two-dice package is available from [AnkiWeb](https://ankiweb.net/shared/info/1000950600).

Use Anki 25.9.4 for repeatable reference output. Its package reader restores a known reference deck into a temporary collection, preserving source IDs, schedules and the collection epoch. The [fixture test](../../tools/test_anki_fidelity.py) also generates original cloze, image occlusion and audio cards, a flagged reviewed card and its review log. It exercises `collection.anki2`, `collection.anki21`, `collection.anki21b` and a whole-collection export.

```sh
anki_python="$HOME/Library/Application Support/AnkiProgramFiles/.venv/bin/python"
"$anki_python" -m unittest discover -s tools -p 'test_anki_fidelity.py' -v
package="${NEONDOJO_ANKI_CORPUS:-assets/anki decks}/Backgammon_Opening_Moves.apkg"
reference=$(mktemp)
"$anki_python" tools/anki_fidelity.py snapshot "$package" > "$reference"
tools/with_standalone_sqlite.sh cargo run --locked -p neondojo --example verify_anki_fidelity -- "$package" "$reference"
```

The independent Rust reader first checks source note IDs, GUIDs, model IDs, modification times, tags and the exact UTF-8 bytes of each field. To run that check alone, pass `--notes-only` before the package path. Set `NEONDOJO_ANKI_FIDELITY=$PWD/target/debug/examples/verify_anki_fidelity` when running the Python tests to check every present community package through SQLite as well as reading notes from each generated format. With the verifier enabled, the generated two-template and cloze fixture checks both legacy and modern package imports with an unavailable Anki interpreter.

The native reviewer comparison uses Anki 25.9.4 to answer the same cards in disposable collections. It checks daily new and review limits, home and shared deck memberships, all four rating buttons, learning and relearning steps, due dates at rollover and FSRS memory. Run `test_anki_fidelity.ReferenceTests.test_native_review_against_anki_scheduler` with the verifier and reference interpreter configured as below. The fixtures include both legacy and modern deck and collection packages. A deck export can omit collection-wide FSRS settings even when its presets carry FSRS parameters.

Pass `--presets` to compare a repeated content-only import with Anki’s deck assignments and the complete exported settings, including legacy JSON and modern protobuf fields. The SQLite settings column contains the complete legacy preset object or the decoded fields of a modern preset. The modern preset’s original protobuf is also stored verbatim. The verifier checks the source deck IDs and the live library deck links. Run `python3 tools/anki_fidelity.py compare-presets reference.json library.sqlite` against a library directly after importing the reference package.

Pass `--scheduling` to the Rust verifier to exercise a content-only import followed by two imports with learning progress. The generated progress fixture covers original and version 2 decks, compressed decks and a compressed collection. It compares all scheduler columns and every review-log entry with Anki, including signed intervals and manual entries. Anki’s Card Info supplies the expected due dates and repetition counts. Generate a fresh reference on the same machine when comparing day boundaries or buried cards. Run `python3 tools/anki_fidelity.py compare-scheduling reference.json library.sqlite` to check a freshly imported library independently.

The generated audio fixture runs `--playback` on macOS with Swift and WebKit. It imports both legacy and modern packages, compares the stored sound markers and ordered question/answer lists with Anki, and opens each reviewer body in a temporary WebKit window. The check observes actual playback start and end events for silent WAV and MP3 clips, including repeats, silent sides, cloze reveal, and manual replay of question audio from the answer. The Anki interpreter is disabled for the NeonDojo import.

The full example then imports one package through the desktop's `BackendFacade` into a fresh main-app SQLite library, shuts it down, and verifies persisted source note rows, model definitions and card-to-note links. Pass `--stored-model` for the source checks alone. Use `--rendered` to compare both stored template outputs, CSS, and the front and back returned by the desktop reviewer. The reference takes the template HTML from Anki and applies the established NeonDojo input and reveal markup to its typed-answer markers. For legacy packages the comparison includes the entire model JSON. For modern packages it includes every original protobuf configuration and its identifying columns, even detached field and template records. The full check then compares each card's front, back, CSS, extracted audio references, deck membership and tags, plus media names and bytes. It returns a nonzero status on an import error or a difference. The reference captures Anki's template engine output before reviewer widgets and JavaScript execute. A difference in a typed-answer marker identifies a rendering-stage difference. Browser interaction, script behavior and visual parity require separate checks.

On 2026-12-07, all 437 notes, including their 23,915 fields, original tags, model definitions and card links, matched the reference after SQLite import. The Rust renderer also matched both Anki template faces, reviewer faces and CSS for all 437 cards. The separate full-library comparison includes the editable NeonDojo study tags, which are normalized on import. The source checks include the original tag strings.

The full snapshot additionally records note GUIDs and field hashes, note types with their templates and CSS, decks, presets, card state and review logs. The reference reads original schema-11 JSON before Anki upgrades it. Use `python3 tools/anki_fidelity.py compare-source reference.json library.sqlite` to verify stored original data independently of display differences. To compare two full snapshots, run `python3 tools/anki_fidelity.py compare reference.json candidate.json`. To inspect the manifest entry for a new corpus package, use `snapshot --summary`. The checked-in manifest contains counts and digests. Keep the third-party packages and per-card snapshots local.

### User guide screenshots

The [user guide images](https://github.com/HendrikReh/neondojo/tree/main/docs/user-guide/images) come from the packaged macOS app with **Graphite**, **Dark** and **BGBlitz X22**. Use a disposable PostgreSQL library and the public [match fixtures](https://github.com/HendrikReh/neondojo/tree/main/backend/tests/fixtures). Import the BGBlitz archive through **Settings → Board** and keep the checker set, cube and dice on **Match board**.

Capture the native window at a consistent size. Crop to the relevant controls, convert the captures to WebP and update the numbered legends and image descriptions when the controls move. Use the existing filenames so guide links stay valid. Run the [documentation site checks](#documentation-site) after replacing images.

### Native play tests

With PostgreSQL running and `DATABASE_URL` set as described under [Verification](#verification), run the native integration suite. SQLx creates isolated test databases. The tests cover complete matches, both colors, saved engine settings, forced passes including rolls on which both players dance, cube offers and responses, gammons and backgammons, Crawford and post-Crawford games, SGF replay, concurrent actions, and failure recovery.

```sh
DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres \
GNUBG_BIN=/absolute/path/to/gnubg \
  cargo test -p neondojo --test integration play:: -- --ignored --skip neongammon_play::
```

### Engine Duel process reuse

The native regression plays a three-point match using dice seed 13, NeonGammon at 2-ply versus 3-ply, and four threads per side. It counts GNUbg rules processes per game, checks the saved checker evaluations and per-side move counts, then prints hashes of the played decisions and imported evaluations for comparison across builds. It needs GNUbg with embedded Python and the NeonGammon assets.

```sh
cargo test -p neondojo --lib two_neongammon_depths_use_one_rules_process_per_game -- --ignored --nocapture
```

The measurement below predates NeonGammon: it counted the Python engine's worker processes, which the native engine no longer starts. On November 25, 2026, four local runs per version on an Apple M4 Pro used NeonGammon 3.1.2 and GNUbg 1.08.003 (20261117). Wall time covers one completed duel, including worker startup and SGF retention. The initial installation probes run before timing begins.

| Measurement | Before reuse | With reuse |
|---|---:|---:|
| Python workers for the 2-ply / 3-ply sides | 56 / 55 | 1 / 1 |
| GNUbg processes in games 1 / 2 / 3 | 20 / 158 / 76 | 1 / 1 / 1 |
| Median duel wall time (range) | 57.7 s (53.1–65.6 s) | 7.9 s (7.8–8.3 s) |

Both versions produced the same 3–1 result. All 134 played events, 117 retained NeonGammon checker evaluations and three sets of GNUbg game statistics matched. Process counts exclude GNUbg version checks. The timings describe this seeded match under local host load.
