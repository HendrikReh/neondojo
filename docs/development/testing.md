# Verification and tests

Automated verification suites, release packaging, handbook checks, SQLite query plans, engine parity oracles, and Anki fidelity checks for NeonDojo.

> **Looking for manual release smoke checklists or disposable QA setup?** See the [Tester & QA Guide](../testing/README.md). For AI assessment prompt assembly phases, deterministic facts unit tests, oMLX+DFlash2+Qwen4 verification, and the NeonJudge benchmark loop, see the [AI Assessment Prompt Pipeline](ai-assessment-prompt-pipeline.md).

## Verification

Run the default tests from the repository root. Storage tests create temporary SQLite libraries. Cargo builds SQLite 3.51.3 through the pinned `rusqlite` 0.39.0 dependency for development, tests and the packaged app.

```sh
# Check NeonDojo formatting without traversing sibling ../puretd crates (or use tools/verify_local.sh --in-place):
cargo fmt --check -p neondojo -p neondojo-desktop -p neondojo-board -p neondojo-rules -p neondojo-i18n
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
tools/build_local_desktop.sh --locked
```

### Lints

All crates inherit the Clippy lints in `[workspace.lints.clippy]` of the root [Cargo.toml](https://github.com/HendrikReh/neondojo/blob/main/Cargo.toml). A new crate needs `[lints]` with `workspace = true`. Findings are warnings while you work and errors in the Clippy command above and in `tools/verify_local.sh`.

- `unwrap_used`: return an error, or use `expect` to name the invariant that rules out the failure. `clippy.toml` exempts test functions and test modules.
- `large_futures`: box the innermost large future, or the work passed to a shared wrapper, as `Store::read` and the engine gate do. Every caller then stays small.
- `redundant_clone`: remove the clone. Clippy can fix these with `cargo clippy --fix`.
- `undocumented_unsafe_blocks`: put a `// SAFETY:` comment above every unsafe block and `unsafe impl`. Name the condition the call needs and why it holds there. Prefer a safe wrapper, such as `MainThreadBound` for main-thread values.
- `allow_attributes_without_reason`: suppress a finding on the smallest item, with `#[expect(lint, reason = "…")]`.

### Local verification

Run verification on the Apple Silicon **M2 or later** Mac used to build and run NeonDojo (NeonGammon 6.0.0 requires `ARMv8.6-A i8mm`; Apple M1 Macs are not supported).

```sh
tools/verify_local.sh
tools/verify_local.sh --docs --neongammon
tools/verify_local.sh --in-place
```

By default, the script tests the committed `HEAD` in `target/worktrees/<PureTD revision>/verify-local` under the main checkout. Following the [sibling-pinned engine integration contract](architecture.md#integrating-fast-moving-engines), it reads `tools/puretd/revision` and `tools/neongammon/revision` from the commit being tested and stages those exact commits via `git archive` from the sibling PureTD (`../puretd`) and NeonGammon (`../neongammon` or `../bgsage`) Git repositories. Fetch the pinned commits there if needed. The script compares the cached sources on reuse and leaves older checkouts and their links intact. Revisions predating the pin still use `target/worktrees/verify-local`.

Pass `--commit <revision>` to verify another commit. The verification directory keeps its build outputs under `target/` and reuses the handbook builder’s ignored `.cache/` directory. It requires a clean checkout before switching revisions. A lock keeps simultaneous runs apart. Use `--in-place` when testing uncommitted changes.

The default checks cover formatting, workspace Clippy, Rust tests with the SQLite library and Python tool tests.

`--neongammon` runs the Stage 13 (`neongammon-engine --test stage13`) live checks up to 3-ply, rollouts, presets and >25-away matches, plus the backend's live Stage 13 checker, cube, preset, rollout, reference-match and facade tests (`native_stage13_exercises_checker_cube_presets_and_rollouts`, `native_stage13_analyzes_reference_match`, `neongammon::native_checker_cube_and_match_analysis`), all in release. It needs the wheel only for `models/sl_s13_cubeful.dcfn`. `tools/neongammon/extract_assets.py` verifies the wheel's SHA-256 against the [wheel manifest](https://github.com/HendrikReh/neondojo/blob/main/tools/neongammon/wheel-macos-arm64.sha256) and extracts `neongammon/_assets/*` under `target/` (reusing `local-data/neongammon-6.0.0/assets` if present). The script takes the wheel from `local-data/neongammon-<version>/wheels` of the main checkout ([developer setup](../neongammon-native.md#download-and-extract-the-verified-wheel)), or downloads it with the authenticated GitHub CLI. Set `NEONDOJO_NEONGAMMON_ASSETS` to an assets directory to skip extraction.

For the full pre-merge run, include the required [engine parity checks](#engine-parity-checks) as well. Run `tools/verify_local.sh --help` for the additional oracle flag and the location of the reference files. A clean checkout has no local fixtures. The normal workspace tests can skip missing fixtures, but the merge and release checks must run every required comparison.

### Pull requests and merges

Push the PR branch after bringing it up to date with `main`. After reviewing the diff, run the local merge command from a checkout containing the PR head.

```sh
tools/merge_local_pr.sh <number>
```

The command verifies the exact PR head on this Mac, including SQLite, NeonGammon, required engine parity, and handbook checks. It confirms the PR head and `main` are still at the tested revisions, then fast-forwards `main` to the verified commit. GitHub records the PR as merged when that commit reaches `main`. Rerun against the updated PR if either revision advances.

#### Required GitHub status

The [GitHub ruleset for main](https://github.com/HendrikReh/neondojo/rules/29790726) requires the `neondojo/knowledge` commit status for both pushes and web merges. It requires an up-to-date branch, blocks force pushes and deletion, and has no bypass actors. The [ruleset definition](https://github.com/HendrikReh/neondojo/blob/main/tools/github/knowledge-ruleset.json) records the settings. Editing that file alone does not change GitHub.

Use the local merge command above for every PR, including those that leave `knowledge/` unchanged. The Mac publishes the status through the authenticated GitHub CLI. GitHub Actions stays disabled. A missing status means the commit still needs verification. The standalone audit below cannot authorize a merge.

The merge command posts **pending** to the PR head, runs verification and rechecks both branches. It posts **success** only for that commit immediately before the fast-forward. If verification or the push fails, it reports **failure**. Check the local output, address the cause and rerun the merge command. If GitHub cannot receive the status, check the latest status on the PR before retrying.

[GitHub accepts commit statuses](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-status-checks-to-pass-before-merging) from accounts and integrations with status write access. Limit that permission to trusted publishers. The rule has no dedicated GitHub App as its expected source.

#### Knowledge changes

When a PR changes `knowledge/`, the merge script runs BundleWalker’s read-only audit on the PR commit before the build and again before the final branch checks. The second audit catches reviews that expire during verification. Other PRs do not require BundleWalker.

To check a committed revision independently, run the following command from the checkout root. It defaults to `HEAD`.

```sh
tools/check_knowledge.sh HEAD
```

The check uses the Python interpreter in `../BundleWalker/.venv/bin/python` relative to the main checkout and the local helper at `~/Library/Application Support/NeonGammonSuite/okf-sync/sync.py`. Both must be available on the verification Mac. The helper runs `--check` on the committed Git tree without syncing the preview or recording reviews.

If a page changes, preserve earlier verification events, update `generated.at` for changed prose, and check each citation against its pinned source. Append a fresh `verified` event and set `stale_after` using the page’s review interval. Commit the corrections, then record the source findings for the exact page hashes through the knowledge review workflow. Rerun the check before merging. Missing reviews, invalid metadata and expired deadlines block the merge.

### Release packaging and publication

Prepare the approved version, changelog, and notes in a PR. After merging, update the local `main` checkout and verify the release commit.

```sh
git switch main
git pull --ff-only
tools/verify_local.sh --release
```

Only `--release` submits software to Apple. Ordinary local builds stay ad hoc.
Configure the Mac once with the [shared signing setup](https://github.com/HendrikReh/Folio/blob/main/docs/DeveloperGuide.md#configure-developer-id-once)
or set `MACOS_TEAM_ID` and install the matching Developer ID Application
identity and `HendrikReh-Notary` Keychain profile. An unconfigured Mac can still
build for development. After the engine checks, a release requires
hardened runtime, a timestamp, Apple acceptance and a stapled ticket.
The script verifies the extracted app with Gatekeeper before writing
checksums. Any failure stops the release. The handbook stays separate.

Release verification includes `--docs`, `--neongammon` and the full [engine parity checks](#engine-parity-checks). Prepare the licensed reference installation and local results before running it. It builds the desktop app, verifies its local signature, builds the handbook, and archives the app bundle and the handbook. Before archiving, `tools/check_release_bundle.sh` requires the NeonGammon 6.0.0 Stage 13 model (`models/sl_s13_cubeful.dcfn`) and the [PureTD](../reference/settings.md#puretd) networks, bearoff table, and license. It rejects BGBlitz data. The release script checks the bundled PureTD files against `tools/puretd/assets.sha256`. A release-mode probe outside the app with both asset overrides unset must report both engines unavailable, even on the build Mac. In a fresh process, `engine_installation::bundled_engines_report_release_versions` probes both bundled engines through the same facade as **About NeonDojo**. This verifies NeonGammon’s file digest, both opening evaluations, both reported versions and the NeonGammon source revision. Each probe must run exactly once and pass. Use the printed `target/local-release/` directory and verify the checksums in it.

```sh
cd "/path/to/printed-release-directory"
shasum -a 256 -c SHA256SUMS
```

Launch the app bundles on the target Mac and exercise the workflows affected by the release. Publish from a repository checkout. Set the tag to the version shown in the app bundle.

```sh
assets="/path/to/printed-release-directory"
tag=v3.0.0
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

The checker verifies links, anchors, images, the [logo, favicon and social preview](../typography.md#brand-assets), links to repository files, and the static header repository label and release version (`zensical.toml` `project.extra.release_version`, kept in sync with `Cargo.toml`) in `target/docs-site/`. It also serves the built handbook locally to check the content type and bytes of all published screenshots. Set `NEONDOJO_DOCS_PYTHON` to this virtual environment’s Python to reuse it with `tools/verify_local.sh --docs`. The screenshot checker tests also run locally with `python3 -m unittest discover -s tools -p 'test_check_docs_site.py' -v`.

#### Publish to GitHub Pages

GitHub Pages publishes the handbook from the root of `gh-pages` in
`HendrikReh/neondojo`. The publisher checks this source under **Settings →
Pages** before changing the branch. It leaves the repository’s GitHub Actions
settings alone.

```sh
tools/publish_docs.sh --dry-run                # build and run check_docs_site.py from origin/main
tools/publish_docs.sh                          # verify locally, push gh-pages, and update GitHub Pages
tools/publish_docs.sh --zip v3.0.0             # build target/local-release/NeonDojo-Handbook-3.0.0-<12-character-sha>.zip
tools/publish_docs.sh --zip v3.0.0 --upload    # attach to a release without SHA256SUMS
```

For releases with `SHA256SUMS`, publish the handbook ZIP generated by `tools/verify_local.sh --release` together with the other verified assets. The standalone `--zip` command requires a tag that matches the tagged app version. Its `--upload` option refuses releases with a checksum manifest or an asset of the same name.

The default publish and dry run fetch `origin/main` before building. Use `--ref <ref>` to build a specific local revision.

The publisher compares the verified site with the tip of `gh-pages`. If
the files changed, a single fast-forward push triggers publication. A second
run with identical files skips the push. In both cases the script checks
the `github-pages` deployments for the exact site commit and verifies the
public URL after a success. An older commit can have both a successful
automatic deployment and a failed manual rebuild. If all deployments fail
or the wait times out, check that commit under **Deployments**. The script
does not request a second build.

Set `NEONDOJO_DOCS_PYTHON` to reuse another Python 3.12 environment with
Zensical 0.1.4.

### Which Rust tests run by default

| Requirement | Default `cargo test --workspace` | Marked |
| --- | --- | --- |
| Nothing external | Runs | No attribute |
| A SQLite library file | Runs; the test creates the file in a temporary directory | No attribute; `#[test]`, `#[tokio::test]` or `#[gpui_kit::test]` |
| GNUbg, NeonGammon, Anki, opening books, local corpora, or large synthetic datasets | Skipped | `#[ignore = "requires …"]` naming the resource |

Name the required external resource in an ignored test’s reason. Keep long waits out of the default suite by injecting shorter intervals, as `AppState::with_restore_waits` does for database restores. The SQLite facade integration tests use temporary libraries managed by [their test harness](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/native/main.rs).

### SQLite tests

Run storage unit tests and the typed facade integration tests directly with Cargo.

```sh
cargo test --locked -p neondojo --lib sqlite_store::
cargo test --locked -p neondojo --lib library::
cargo test --locked -p neondojo --test library_facade
```

The [main-app store](architecture.md#main-app-sqlite-store) tests cover the writer, readers, locking, and schema. Library tests exercise match import, library operations, and backup and restore. The facade tests cover match reads, checker turns, import warnings, game results and saved filters.

#### Match and Anki import benchmarks

Run the six import regressions on temporary SQLite libraries. The benchmark flag expands the match and Anki fixtures and prints the timings. The tests check buffer ownership, duplicate identity, position links, the played-record fingerprint, card faces, statement reuse, conflict choices and atomic rollback. They have no machine-specific latency thresholds.

```sh
NEONDOJO_SQLITE_BENCH=1 cargo test --locked -p neondojo --lib phase4_ -- --nocapture --test-threads=1
```

Local measurements compare merged Phase 3 at `07d4a2c3` with Phase 4 on Apple Silicon using bundled SQLite 3.51.3 and the Rust debug profile. Each value is the median of seven run medians. Each run measured seven samples after a warm-up. The order of the two builds alternated between pairs. All four timings improved in each pair.

| Operation | Before | After | Latency reduction |
|---|---:|---:|---:|
| Fresh SGF import | 116.78 ms | 99.09 ms | 15.1% |
| Same SGF imported again | 38.48 ms | 24.81 ms | 35.5% |
| Anki writer transaction | 154.57 ms | 56.90 ms | 63.2% |
| Anki preparation and persistence | 154.71 ms | 69.79 ms | 54.9% |

The match clock covers `BackendFacade::import_match_path` from file read through SQLite commit. The fixture repeats the 48 checker plays of the second game in `game-results-match.sgf` as 40 money games, for 1,920 positions. Each fresh import has different trailing whitespace. An immediate repeat uses identical bytes. A separate trace on `analysis-game1.sgf` showed the writer's extra position query for fingerprinting dropped from one to zero.

The Anki fixture uses 1,000 distinct notes and cards, one deck and one two-field template in a fresh library per sample. The total starts with the decoded source and ends when the import returns. It excludes archive decoding, media, scheduling, UI and fixture setup. The writer interval uses the store's [transaction timing](architecture.md#main-app-sqlite-store). A separate trace showed 1,000 source renders on the writer before and zero after. The final card insert statement's SQLite run counter rose from 1 to 1,000, confirming reuse. Packages with conflicting local edits or merged templates can still require rendering inside the transaction.

#### Scoped player statistics and live match saves

Run the five regressions on temporary SQLite libraries. The benchmark flag enlarges the fixtures and prints timings and query plans. The default tests check the exact match IDs, write counts and saved records without latency thresholds.

```sh
NEONDOJO_SQLITE_BENCH=1 cargo test --locked -p neondojo --lib phase3_ -- --nocapture --test-threads=1
```

These local measurements compare the Phase 2 commit `6151b006` with Phase 3 using bundled SQLite 3.51.3 and the Rust debug profile on Apple Silicon. Each column gives the median of three runs. Each run took the median of seven samples after a warm-up. Tracing, query plans, fixture creation, engine work and UI rendering were outside the timers.

| Operation | Before | After |
|---|---:|---:|
| Stats, last 20 of 200 matches, empty decision index | 1,165.08 ms | 138.72 ms |
| Stats, same request with the index current | 17.51 ms | 18.70 ms |
| Append one checker move, writer dispatch through commit | 18.71 ms | 13.51 ms |
| Same append including replay and fingerprint preparation | 35.89 ms | 32.56 ms |

The Stats timer covers `BackendFacade::get_player_stats`. The synthetic profile has 200 matches without moves or analyses to isolate the cost of checking and publishing index entries. The test clears the index outside the timer before each pair of requests. The first request indexed 20 matches instead of 200. The repeat request varied across runs and showed no consistent speedup. SQLite still ranks the player's eligible history. The candidate query used indexed lookups for profiles, match sides, matches and index entries, returning 20 rows with 22,623 VM steps and 237 full-scan steps.

The live fixture appends to 963 events across 21 money games, including a double and take. A separate trace counted 964 move insert attempts and 21 game upserts before the change, then one of each. SQLite looks up games by match and counts saved moves with a covering index on match, game and move number. The writer timer includes validation and the archive transaction. The longer timer also includes SGF normalization, replay and hashing. Both exclude session state and undo serialization. Replay and validation still scale with history, and timings varied more than the statement counts.

#### Writer scheduling under contention

The scheduling tests hold the writer, queue prepared work, then queue one foreground edit to the default database's version. They check which writes the edit sees, verify the entire backlog completes, and exercise decision publication, cancellation, lease renewal and timing events. The default tests queue two items and make no machine-specific latency assertions.

```sh
NEONDOJO_SQLITE_BENCH=1 cargo test --locked -p neondojo --lib sqlite_store::tests::scheduling -- --nocapture --test-threads=1
```

With the benchmark flag, each run uses a fresh temporary library and queues 12 transactions before the edit. The import fixture repeats `analysis-game1.sgf` with different trailing whitespace so each source has a distinct hash. The checkpoint fixture writes 100 decision rows per game for a running match job.

| Queued work | Edit before | Edit after | Speedup | All writes before | All writes after |
|---|---:|---:|---:|---:|---:|
| 12 prepared match imports | 108.34 ms | 4.20 ms | 25.8× | 108.35 ms | 109.12 ms |
| 12 game checkpoints | 57.52 ms | 3.88 ms | 14.8× | 57.53 ms | 60.90 ms |

These local measurements compare the Phase 1 writer priorities at `553e3a7e` with the background scheduling changes. Both runs used bundled SQLite 3.51.3, the Rust debug profile and disabled timing logs. Times are medians of seven samples after one warm-up. Both clocks start when the test releases the writer. Edit latency ends when the store returns the committed edit. Total time ends when all queued calls return. The measurements exclude fixture creation, parsing, the artificial hold and UI work.

The edit observed 12 prior commits in every baseline run and zero in every updated run. The same transactions still run, and the total time was slightly higher in this sample. Actual edit latency also depends on the remaining duration of any transaction already in progress. For live diagnostics see [transaction timings](architecture.md#main-app-sqlite-store).

#### Decision index, job polling and bookmark query plans

The `sqlite_work_` tests run on temporary libraries. They check results and reject full-scan steps during single-match decision loading, idle worker claims and single-bookmark classification. The normal suite uses small fixtures. To print `EXPLAIN QUERY PLAN` and measure the same operations on larger fixtures, run

```sh
NEONDOJO_SQLITE_BENCH=1 cargo test --locked -p neondojo --lib sqlite_work_ -- --nocapture --test-threads=1
```

Local measurements with bundled SQLite 3.51.3 and the debug Rust profile compared the queries at `038b84d6` with the scoped lookups and cached statements. Each time is the median of seven warm store calls after one traced execution. The timer includes writer dispatch, the transaction, SQL preparation or cache lookup, Rust decoding and result checks. Fixture setup, tracing, query plans, engine work and UI rendering are excluded.

| Operation and synthetic fixture | Before | After | Full-scan steps before → after |
|---|---:|---:|---:|
| Load the candidate and 100 selected decisions for one of 500 matches, each with 100 native and 100 imported decisions | 710.61 ms | 2.14 ms | 9,481 → 0 |
| Recover and claim with 50,000 completed jobs and none active | 34.78 ms | 0.096 ms | 99,998 → 0 |
| Recover and claim with 5,000 completed assessments and none active | 0.924 ms | 0.046 ms | 9,998 → 0 |
| Classify one of 50,000 saved positions | 31.07 ms | 4.95 ms | 49,999 → 0 |

The decision test runs the source queries on the writer connection to collect their counters together. It stops before SGF replay and index publication. The bookmark test saves an existing bookmark with a missing plan and rolls back a savepoint inside each sample so the next run sees the same data. The assessment worker walks the partial index of active requests, which is empty in this fixture. Timings vary with machine load and statement cache state.

#### Study Overview review streak

Run the regression tests and the opt-in benchmark from the repository root.

```sh
cargo test --locked --release -p neondojo --lib learning::reviews::sqlite::streak_tests -- --test-threads=1
cargo test --locked --release -p neondojo --lib study_streak_benchmark -- --ignored --nocapture --test-threads=1
```

The benchmark creates a temporary library with 1,000 cards in one deck and 100,000 reviews. The three-day streak contains 300 reviews (0.3%), split evenly across today and the previous two local days. The other 99,700 reviews are at least 30 days old.

| Measurement | Before | After | Time saved |
|---|---:|---:|---:|
| Streak lookup on an open reader | 57.452 ms | 0.011 ms | 99.98% |
| Complete Study summary through the SQLite store | 81.878 ms | 8.779 ms | 89.3% |

The Phase 7 comparison used release builds on Apple Silicon with bundled SQLite 3.51.3. The baseline at `251c5730` included the same timing harness. Values are medians of ten paired runs with alternating execution order. Each run discarded one warm-up and took the median of seven samples. Both measurements improved in all ten pairs. The streak timer includes statement preparation or cache lookup and decoding. The summary timer also includes reader dispatch, the snapshot, the queue, the daily allowance and the other summary queries. Fixture setup, query plans, counters and UI rendering are outside both timers.

The original plan scanned a covering index and built a temporary B-tree for distinct local dates. The new query checks today separately and searches `card_reviews_by_day` for each preceding local day until the first gap. Computing both midnight boundaries independently accommodates daylight saving changes. The work grows with the length of the streak. A separate run of the SQL to completion recorded 99,999 → 0 full-scan steps and 2,612,067 → 137 SQLite VM steps. The regression test adds duplicate reviews and older history and checks the work counts without a timing threshold.

#### Deck picker counts

Run the count regressions and the opt-in benchmark from the repository root.

```sh
cargo test --locked --release -p neondojo --lib learning::sqlite::deck_tests -- --nocapture --test-threads=1
cargo test --locked --release -p neondojo --lib deck_picker_benchmark -- --ignored --nocapture --test-threads=1
```

The Phase 8 benchmark generates a temporary library with 64 decks and 32,768 cards. Each deck holds 128 due reviews, 128 due new cards and 256 future reviews. Half the cards are due. Each Anki home permits 64 reviews a day. The native run uses the same card distribution without home assignments and allows ten new cards per day. Each run checks deck order and all five counts, including 256 due cards per deck and 64 available today with Anki limits or 138 with native limits.

| Complete deck list | Before | After | Time saved |
|---|---:|---:|---:|
| Native cards | 37.537 ms | 18.283 ms | 51.3% |
| Cards with Anki home decks | 124.986 ms | 82.952 ms | 33.6% |

The comparison used Apple Silicon release binaries with bundled SQLite 3.51.3 and the same timing harness on baseline `dc7cf55e`. Each value is the median of ten run medians. Each run discarded one warm-up and timed seven calls. Builds alternated first position across pairs. Both workloads improved in all ten pairs. The timer covers `list_decks` through the SQLite store, including reader dispatch, the snapshot, daily allowance, deck metadata, count queries and Rust decoding. Setup, query plans, assertions and UI rendering are excluded.

The metadata query now counts memberships and checks for Anki homes using covering indexes. The native query groups due cards once. The existing preset query also returns the raw due total for Anki and mixed decks. Both count queries seek memberships by deck ID and cards by primary key. Empty decks and decks with no due cards keep zero due counts.

On a separate fixture, reading one of eight native decks (512 of 4,096 cards) took 47,995 → 23,190 SQLite VM steps. On the [48,000-card fixture](#study-browser-and-queue-query-plans) with shared memberships, the combined metadata and preset statements took 15,427,371 → 11,390,654 VM steps. These counts exclude the separate daily allowance query on that fixture. The Mac was under load, and individual timings varied during concurrent compilation. The paired comparison ran before workspace compilation.

#### Anki and mixed deck counts

Phase 10 reuses the [deck picker benchmark](#deck-picker-counts) and the [mixed-library query fixture](#study-browser-and-queue-query-plans). Run both from the repository root.

```sh
cargo test --locked --release -p neondojo --lib preset_counts_ -- --nocapture --test-threads=1
cargo test --locked --release -p neondojo --lib deck_picker_benchmark -- --ignored --nocapture --test-threads=1
cargo test --locked --release -p neondojo --lib study_query_plans -- --ignored --nocapture --test-threads=1
```

The picker uses separate 64-deck libraries of 32,768 cards. The half-due workloads have 256 due cards in each 512-card deck. The sparse workload has four due reviews and four due new cards per deck (1.56% due). The mixed library has 48,000 cards (40% due), 1,548 shared memberships and 230,400 reviews.

| Operation | Before | After | Latency reduction | SQLite VM steps before → after |
|---|---:|---:|---:|---:|
| Anki deck list, half due | 60.398 ms | 45.021 ms | 25.5% | 8,534,839 → 5,946,836 |
| Anki deck list, eight due per deck | 35.411 ms | 9.535 ms | 73.1% | 4,885,551 → 972,236 |
| Mixed library, batched count SQL | 92.180 ms | 66.700 ms | 27.6% | 11,239,342 → 7,210,865 |
| Native deck list, half due (control) | 10.042 ms | 10.106 ms | −0.6% | 1,479,505 → 1,479,505 |

Apple Silicon release builds with bundled SQLite 3.51.3 used the same harness on baseline `e711bc73` and Phase 10. Each value is the median of ten run medians, alternating which build ran first. After one warm-up, each run timed seven complete `list_decks` calls through the store or five executions of the prepared mixed-library statement. VM counts for deck lists cover `read_decks` inside the snapshot. Setup, tracing, plans, assertions and UI rendering are outside the timers. All three targeted workloads improved in every pair.

The native list, mixed overview and selected-deck queue served as controls. Their SQLite instruction counts were unchanged. The mixed overview median went from 82.955 to 83.105 ms and the selected queue from 2.350 to 2.380 ms. A separate 100-pair comparison of the selected queue on one connection measured 2.329 and 2.333 ms. These controls showed no speedup.

The picker filters on the effective due time before preparing Anki schedules. A full list contains every deck with an Anki home, so it can count distinct waiting reviews from the due memberships. A single deck still checks for reviews in other decks that share the same home budget. `EXPLAIN QUERY PLAN` shows indexed membership and card lookups and a temporary B-tree for distinct waiting reviews. The sparse regression on 4,096 cards fell from 635,389 to 146,250 VM steps.

#### Native Study queues

Run the regressions and the opt-in benchmark from the repository root.

```sh
cargo test --locked --release -p neondojo --lib native_queue_ -- --nocapture --test-threads=1
cargo test --locked --release -p neondojo --lib study_queue_benchmark -- --ignored --nocapture --test-threads=1
```

Phase 9 uses the [deck picker fixture](#deck-picker-counts) with 32,768 cards across 64 native decks, no review history and ten new cards allowed today. Of the 16,384 due cards, 8,192 are reviews and 8,192 are new. The overview offers 8,202 cards. The selected deck contains 512 cards, of which 256 are due and 138 are available today.

| Operation | Before | After | Latency reduction | SQLite VM steps before → after |
|---|---:|---:|---:|---:|
| Complete Study summary | 46.870 ms | 22.488 ms | 52.0% | — |
| Overview queue | 41.684 ms | 17.172 ms | 58.8% | 7,250,264 → 2,408,535 |
| Selected deck queue | 1.225 ms | 0.297 ms | 75.7% | 114,133 → 37,206 |

The summary timer includes the SQLite store read, daily allowance, overview queue, review statistics, forecast and next-deck lookup. Each queue timer measures the Rust `queue` call inside an open read snapshot, including query selection and result decoding. Fixture creation, assertions, tracing, query plans and UI rendering are outside the timers. The Apple Silicon comparison used release builds with bundled SQLite 3.51.3 and the same timed operations on baseline `4672d6ca`. Each value is the median of ten run medians. Each run discarded one warm-up and timed seven calls. Builds alternated first position and all three operations improved in every pair.

With no Anki homes or local Anki schedules, the queue counts due cards directly and orders only to find the first eligible card. The availability view still applies holds and suspensions. `EXPLAIN QUERY PLAN` shows both membership branches. The overview reads distinct IDs from the covering `deck_cards_card` index. A selected deck seeks memberships by deck ID and skips the collection scan at runtime. Reading the same 512-card deck took 37,206 VM steps in both the 4,096-card regression fixture and the 32,768-card benchmark. Libraries with Anki homes or local Anki schedules retain the [preset query](#study-browser-and-queue-query-plans).

#### Study queue membership and Anki scheduling

Phase 11 streams distinct card IDs into the overview and uses the deck membership index for a selected deck. The preset queue keeps the effective due time for every member, including held and suspended cards, so the total and next due date remain available even when no card is due. Only due cards enter Anki preset processing and ranking.

```sh
cargo test --locked --release -p neondojo --lib preset_queue_ -- --nocapture --test-threads=1
cargo test --locked --release -p neondojo --lib study_queue_benchmark -- --ignored --nocapture --test-threads=1
cargo test --locked --release -p neondojo --lib study_query_plans -- --ignored --nocapture --test-threads=1
```

The queue benchmark uses temporary libraries of 32,768 cards across 64 decks. The sparse case has eight cards due per deck, the half-due cases have 256 and the all-due case has 512. The complete summary includes the store read, daily allowance, queue, review statistics, forecast and next-deck lookup. Each queue timer measures the Rust call within the snapshot, including SQL selection and row decoding. The selected deck contains 512 cards.

| Workload | Complete summary before → after | Summary latency reduction | Overview queue before → after | Selected queue before → after |
|---|---:|---:|---:|---:|
| Anki, 1.56% due | 35.938 → 18.685 ms | 48.0% | 33.640 → 16.266 ms | 1.195 → 0.946 ms |
| Anki, 50% due | 60.925 → 49.216 ms | 19.2% | 59.359 → 46.598 ms | 1.662 → 1.465 ms |
| Anki, 100% due | 89.911 → 83.540 ms | 7.1% | 85.840 → 78.492 ms | 2.124 → 2.033 ms |
| Native, 50% due | 21.871 → 20.025 ms | 8.4% | 16.553 → 14.796 ms | 0.289 → 0.268 ms |

The [mixed-library fixture](#study-browser-and-queue-query-plans) has 48,000 cards (40% due), 1,548 shared memberships and 230,400 reviews. Its timings cover execution of prepared SQL through the last row.

| Mixed-library SQL | Before | After | Latency reduction | SQLite VM steps before → after |
|---|---:|---:|---:|---:|
| Overview queue | 82.975 ms | 63.980 ms | 22.9% | 10,619,734 → 8,052,248 |
| Selected deck queue (775 cards) | 2.385 ms | 2.095 ms | 12.2% | 214,655 → 176,905 |
| Batched deck counts | 66.035 ms | 62.965 ms | 4.6% | 7,210,865 → 6,787,587 |

The comparison used Apple Silicon release binaries with bundled SQLite 3.51.3 and the same benchmark workloads on baseline `965a6e4d` and Phase 11. Each value is the median of ten run medians. The builds alternated first position. Each run discarded one warm-up and timed seven calls or five mixed-library SQL executions. Setup, tracing, plans, assertions and UI rendering were outside the timers. Every complete summary improved in all ten pairs. The all-due selected queue improved in nine pairs.

`EXPLAIN QUERY PLAN` shows `CO-ROUTINE members` in place of a temporary membership table. The overview reads distinct IDs from the covering `deck_cards_card` index without a separate temporary tree for membership deduplication. The sparse regression with 64 due cards out of 4,096 fell from 592,857 to 279,261 VM steps. A separate regression checks a shared review at the instant a hold expires, a suspended review and a future due date.

#### Study browser and queue query plans

Generate a temporary 48,000-card library with 64 decks, 1,548 shared memberships, imported home presets, 128 annotated matches and 230,400 reviews. The selected deck contains 775 cards. Seven match the text `anchor`. The test checks the returned IDs, sort order, distinct card counts, daily budgets, due time and first eligible card. It prints each production SQL query's `EXPLAIN QUERY PLAN`, median of five warm executions after one warm-up, SQLite VM instruction count and number of rows returned. Fixture creation, query preparation, JSON deserialization and UI rendering are outside the timer.

```sh
cargo test --locked -p neondojo --lib study_query_plans -- --ignored --nocapture
```

A local Apple M4 Pro run before Phase 8 with the pinned SQLite 3.51.3 and the debug Rust profile gave these measurements. Elapsed time varies with host load.

| Operation | Median | VM instructions | Rows returned |
|---|---:|---:|---:|
| All cards, cursor page | 0.14 ms | 877 | 51 |
| Selected deck, total | 0.45 ms | 3,888 | 1 |
| Selected deck, cursor page | 0.18 ms | 1,033 | 51 |
| Selected deck, literal search page | 3.93 ms | 68,150 | 7 |
| All cards, literal search total | 371 ms | 3,996,045 | 1 |
| Selected deck, hierarchical topic page | 0.87 ms | 7,743 | 34 |
| Selected deck, source annotation page | 1.35 ms | 5,442 | 51 |
| Selected deck, question sort, page 10 | 2.30 ms | 21,438 | 51 |
| All deck picker totals and due counts | 130 ms | 1,370,412 | 64 |
| Native daily introductions | 0.63 ms | 8,098 | 1 |
| All-card study overview | 1,223 ms | 8,858,760 | 1 |
| Selected deck queue | 29.5 ms | 186,866 | 1 |

A cursor page seeks the card primary key, or `(deck_id, card_id)` for a selected deck. The SQL result includes one extra row to establish whether another page exists. Question sorting uses a temporary sort over the selected candidates. A collection-wide literal substring total examines every card. The date-leading index restricts daily introductions to recent reviews, and the per-card history index checks for earlier activity. On the same data the previous selected-deck total took 241,563 VM instructions, the previous selected-deck literal text page took 7,495,911, and daily introductions took 928,761.

The overview counts each card once across shared memberships and applies native and imported budgets in SQL. In two interleaved comparisons on the same connection, the median overview time changed from 618 to 533 ms and from 742 to 538 ms. The selected-deck queue also counts waiting reviews in each affected card's original home deck, because those reviews can reduce its new-card allowance.

#### Player stats and insights query plans

Point the test at a copy of a library: opening it migrates the file (schema v17 drops and rebuilds `decision_index` on next use with the separated `bearoff` checker theme and refined coach's notes) and builds the decision index of the measured profile, so never use a library in use. It measures the virtual profile marked as yours, or else the player profile with the most matches that carry an imported checker analysis, over all time and over 12 months. The production scope CTE binds profile/virtual ID, `since`, `database_id`, `format` (exact length or match/money filter), and `last_n_matches`, and the decision-groups query also binds the configured error and blunder thresholds to compute thresholded counts, score situations, cube stages, and earlier-vs-recent trend halves. The test prints the library and scope sizes, each production query's `EXPLAIN QUERY PLAN`, the median of five warm executions after one warm-up, VM instructions and rows returned, and the median of the whole Stats and Insights reads. Decoding rows into Rust values is inside the whole-read timings only. The test fails when a query reads `decision_index` other than through the scoped match.

```sh
NEONDOJO_INSIGHTS_LIBRARY=/path/to/copy.sqlite3 \
  cargo test --locked -p neondojo --lib insights_query_plans -- --ignored --nocapture
```

A baseline Apple M4 Pro run with the pinned SQLite and the debug Rust profile (schema v16, prior to the v17 threshold, score-situation, cube-stage, and trend columns) used a library of the private demo matches: 222 matches, 50,452 positions and 90 stored luck rows. The measured profile had 21 matches against an opponent, 9.5 % of the library, with 13,389 indexed decisions of both sides and 8,364 recorded rolls.

| Operation | Median | VM instructions | Rows returned |
|---|---:|---:|---:|
| Matches of the scope | 0.13 ms | 3,380 | 21 |
| Decision totals per match | 17.5 ms | 484,875 | 84 |
| Dice | 9.75 ms | 261,092 | 8,364 |
| Luck | 0.15 ms | 3,029 | 21 |
| Decision groups | 33.0 ms | 646,407 | 520 |
| Analyzed matches | 0.10 ms | 2,305 | 1 |
| Largest errors, all | 6.98 ms | 109,187 | 20 |
| Largest errors, one theme | 6.79 ms | 104,763 | 20 |
| Matches without luck | 0.20 ms | 2,358 | 0 |
| Whole Stats read | 40.9 ms | | |
| Whole Insights read | 35.4 ms | | |

Every query materializes the scoped matches from the profile's aliases and reads the decision index and positions of one match at a time through their primary keys, so its cost grows with the decisions and rolls of the scope, not of the library. A covering index for the decision groups cut that query to 22.4 ms on the same data and was left out for its size: it would hold one entry for every indexed decision of the library.

### Rollout conversion and desktop diagnostics

Run the position rollout tests and the desktop diagnostics tests with their timing fixtures.

```sh
cargo test --locked -p neondojo --lib position_rollouts:: -- --test-threads=1
cargo test --locked -p neondojo --lib phase5_rollout_benchmark -- --ignored --nocapture --test-threads=1
NEONDOJO_DIAGNOSTICS_BENCH=1 cargo test --locked -p neondojo-desktop --lib diagnostics -- --nocapture --test-threads=1
```

The rollout benchmark decodes a job's saved JSON and applies two prepared rollout lines for either a checker comparison or a cube response. PureTD uses the same conversion. The diagnostics benchmark formats an English report with engine statuses, a failed library connection, one tracked job, a play session, a recorded error and a source URL containing credentials. Neither benchmark includes engine simulation, SQLite I/O, UI rendering or clipboard access.

The Phase 5 comparison used Apple Silicon debug binaries. The baseline at `1ec3e026` included the timing fixtures and extracted the original clone-and-decode expression into the same helper. Each run warmed up once and measured seven batches of 5,000 operations. The table shows the median of seven run medians per operation. The builds alternated first position across pairs. All three timings improved in every pair.

| Operation | Before | After | Time saved |
|---|---:|---:|---:|
| Decode and apply checker lines | 27.500 µs | 10.590 µs | 61.5% |
| Decode and apply cube response | 17.982 µs | 7.086 µs | 60.6% |
| Format and redact diagnostics | 47.973 µs | 34.758 µs | 27.5% |

The Mac had other workloads running. Median whole-process CPU time also fell from 1.698 s to 0.696 s for both rollout cases together and from 1.848 s to 1.294 s for the report test. The regression tests check saved data, buffer reuse, paired intervals, responder perspective, redaction and the active job count at copy time without machine-specific timing thresholds.

### NeonGammon checker rollout reference

These historical measurements compare two checker plays against the published [NeonGammon #54 reference intervals](https://github.com/HendrikReh/neongammon/issues/54).

The [SGF fixture](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/rollout-54.sgf) reproduces `xs7BgCGY88gDQA:cAmvAAAAAAAE`. The table shows the first move’s cubeful equity minus the second’s, with approximate 95% intervals. The values were recorded with the retired Python engine, NeonGammon 4.0.0. Each candidate played full games with 2-ply checker and cube decisions, the bundled bearoff database, and four threads. NeonDojo used base seed 1 and independent streams per candidate. The published 3.2.2 reference uses different seeds.

| First move minus second move | 1,296 games per candidate | 20,736 games per candidate |
| --- | --- | --- |
| `bar/16` − `bar/22 13/7` | +0.34016 [+0.29218, +0.38814] | +0.35741 [+0.34572, +0.36910] |
| `bar/22 13/7` − `bar/22 8/2` | −0.01953 [−0.07450, +0.03543] | +0.01558 [+0.00247, +0.02869] |

### Engine parity checks

The merge and release scripts require bit-for-bit agreement with the licensed reference installation. Keep the installation, weights and generated results outside Git and release bundles. Use JDK 21 or later to compile the Java oracles. The reference run disables the evaluator cache, sets noise to zero and uses the plain forward pass with bearoff tie-breaking enabled.

From the checkout root, find the oracle runner and the integration tests. The runner lists its installation and build directory overrides. The test headers give the exact commands for generating each fixture from the installed reference. Each oracle reads commands from standard input and writes JSON lines.

```sh
tools/verify_local.sh --help
git ls-files 'tools/*-oracle/run.sh' 'crates/*/tests/oracle.rs'
```

| Test | Oracle | What must agree with the reference |
| --- | --- | --- |
| `tests/oracle.rs` | Default runner | Network selection, input encoding, forward pass, output post-processing and the bearoff database at 1-ply |
| `tests/moves.rs` | Default runner (`moves`) | The legal plays of `neondojo-rules`, as sets of resulting positions |
| `tests/search.rs` | `SearchOracle` | The multi-ply evaluation and `chooseMove` with its candidate filters in money play |
| `tests/matchplay.rs` | `MatchOracle` | The match equity tables and the match-play search |
| `tests/cube.rs` | `CubeOracle` | Cube decisions in money and match play, for both cube models |
| `tests/analysis.rs` | `AnalysisOracle` | The value and order of the checker plays an analysis lists ([details](#checker-analysis-checks)) |
| `tests/rollout.rs` | `RolloutOracle` | Rollouts ([details](#rollout-parity-checks)) |

Keep generated files in the main checkout’s ignored `local-data/` directory, where they outlive worktrees. When generating them in a worktree, point the runner’s build output and the tests’ reference directory at the same location. Use the oracle flag shown by `tools/verify_local.sh --help` to run the full release suite. The flag makes a missing installation, missing fixture or skipped comparison a failure. A debug run omits rows above 2-ply.

### Checker analysis checks

Use the commands at the top of `tests/analysis.rs` to generate the money, match and order fixtures with `analysis_cmds.py` and `AnalysisOracle`. Run the oracle with the reference cache off. It calls `getBestMoves` and writes one JSON line per list to the local `analysis/` directory. Run the release suite with all three sets.

The release run compares 14,441 plays across 3,060 lists (half money play, half match play) and 218 played moves omitted from the lists. The plays, their order, their cubeless evaluation and their value must match bit for bit. Cases cover 1–3 ply, play with and without the cube, centered and owned cubes, Jacoby, Crawford and plays that end the game. A debug run skips the 3-ply rows. The search passes plays to the reference in cubeless value order, so these lists do not show how plays of equal cubeful value are ordered. To check tie-breaking, the reference comparator sorts 400 synthetic lists in `cmds_order.txt`. Cubeless values decide the order in 277 of them. The port must reproduce every ordering. Without the reference files the tests report that they were skipped.

### Cube regression against rollouts

Keep the private 53-position JSON fixture in ignored `local-data/` and use the same local weights as the original analyses. Set the fixture variable read by `enhanced_against_rollouts` in `tests/enhanced.rs` to the file’s absolute path. Run this separate regression explicitly.

```sh
cargo test --locked --release --test enhanced enhanced_against_rollouts -- --ignored --nocapture
```

Each row in the JSON array contains a unique `key` (match, game and decision numbers), the absolute 26-count board `b`, player on roll `p` (0 or 1), away scores `ax` and `ay` from that player's perspective, cube `val`, owner `own` (`"0"` for centered or `"x"` for the roller) and `craw` (0). Both `gnu` and `sage` hold a pair of full-game rollout equities in EMG, with no double first and double/take second.

Average GNUbg and Open Sage for each branch before computing the cost of waiting as `max(0, min(double_take, 1) - no_double)`. The 3-ply test checks mean loss, mean absolute errors in loss and no-double equity, and the number of loss errors above 0.020. These positions helped develop the cube search, so they measure regression on this set. Use fresh positions to assess generalization.

### Rollout parity checks

Follow the commands at the top of `tests/rollout.rs`. Generate the dice, money and match command files with `rollout_cmds.py`. Run `RolloutOracle` against the installed reference with its cache off. Keep the resulting JSON lines in the ignored `rollout/` directory and run the release suite with all three sets.

The release run compares all 726 rollouts (275 in money play, 451 in match play) and the dice of seven jobs. Every candidate, count, mean, match winning chance and variance must agree bit for bit. The 1–3 ply cases cover play with and without truncation, variance reduction and the cube, as well as cube decisions, Jacoby, Crawford and 1,296-trial stratification. A debug run checks a sample. Without the reference files the tests report that they were skipped.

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

The MAT corpus test reads each file under `games/mat` with the native importer and parses the resulting SGF. Set `NEONDOJO_GAMES_DIR` to the parent of another `mat` directory. The test skips if the directory is absent.

```sh
cargo test --locked -p neondojo --test library_facade mat_corpus:: -- --ignored --nocapture
```

Use the main app’s folder import with a disposable SQLite library to exercise a mixed-format corpus. The [historical import reports](../import-corpus-results.md) record the file counts, duplicates and import failures observed with earlier builds.

### Anki package fidelity

The reference manifest at `tests/fixtures/anki-reference.json` pins eleven community packages, totaling 437 notes, 437 cards and 2,068 media entries. The packages live locally in `assets/anki decks/`. In a worktree, set `NEONDOJO_ANKI_CORPUS` to that directory in the main checkout. The corpus test skips each missing file. The two-dice package is available from [AnkiWeb](https://ankiweb.net/shared/info/1000950600).

Use Anki 25.9.4 for repeatable reference output. Its package reader restores a known reference deck into a temporary collection, preserving source IDs, schedules and the collection epoch. The fixture test in `tools/test_anki_fidelity.py` also generates original cloze, image occlusion and audio cards, a flagged reviewed card and its review log. It exercises `collection.anki2`, `collection.anki21`, `collection.anki21b` and a whole-collection export.

```sh
anki_python="$HOME/Library/Application Support/AnkiProgramFiles/.venv/bin/python"
"$anki_python" -m unittest discover -s tools -p 'test_anki_fidelity.py' -v
package="${NEONDOJO_ANKI_CORPUS:-assets/anki decks}/Backgammon_Opening_Moves.apkg"
reference=$(mktemp)
"$anki_python" tools/anki_fidelity.py snapshot "$package" > "$reference"
cargo run --locked -p neondojo --example verify_anki_fidelity -- "$package" "$reference"
```

The independent Rust reader first checks source note IDs, GUIDs, model IDs, modification times, tags and the exact UTF-8 bytes of each field. To run that check alone, pass `--notes-only` before the package path. Set `NEONDOJO_ANKI_FIDELITY=$PWD/target/debug/examples/verify_anki_fidelity` when running the Python tests to check every present community package through SQLite as well as reading notes from each generated format. With the verifier enabled, the generated two-template and cloze fixture checks both legacy and modern package imports with an unavailable Anki interpreter.

The native reviewer comparison uses Anki 25.9.4 to answer the same cards in disposable collections. It checks daily new and review limits, home and shared deck memberships, all four rating buttons, learning and relearning steps, due dates at rollover and FSRS memory. Run `test_anki_fidelity.ReferenceTests.test_native_review_against_anki_scheduler` with the verifier and reference interpreter configured as below. The fixtures include both legacy and modern deck and collection packages. A deck export can omit collection-wide FSRS settings even when its presets carry FSRS parameters.

The rendered comparison also checks every recognized XG2Anki position against an independent projection of the original fields. The corpus pins 126 checker decisions, 70 cube offers and 13 cube responses, including both GNUbg IDs, the full board, XGID rules, player names and source actions. Run `test_anki_fidelity.ReferenceTests.test_xg2anki_decisions_and_local_alternatives` with the reference interpreter, `PYTHONPATH=tools`, the built verifier and the bundled NeonGammon assets (`NEONDOJO_NEONGAMMON_ASSETS`). It imports generated legacy and modern packages, submits an equivalent checker play, an imported cube response and independently graded alternatives, and records each rating through the native facade. The same test explicitly exports an Anki-compatible copy and round-trips the native deck with progress through a second library, checking the card, answer and original faces after two imports.

On macOS, run `"$ANKI_PYTHON" tools/verify_anki_occlusion_pixels.py` to compare stock image occlusion with the native WebKit renderer. The check creates its own cards using Anki Desktop's built-in note type. It compares interior RGBA samples, highlight-border presence and toggle visibility on both sides, after a click and after the stock **M** shortcut.

On macOS, the display check uses two representative decisions and the real template from the optional UBC corpus. It creates temporary Anki decks with each template parameter, builds the native reviewer faces, then compares their WebKit controls, text, visibility and display settings with Anki Desktop's installed Qt reviewer. It also checks the built-in presets, the note-type fallback, and editing display settings before clicking a multiple-choice answer. Run it with the Anki 25.9.4 interpreter.

```sh
"$ANKI_PYTHON" tools/verify_xg2anki_display.py \
  "assets/anki decks/UBC Final 2024.apkg" target/debug/examples/verify_anki_fidelity
```

Pass `--presets` to compare a repeated content-only import with Anki’s deck assignments and the complete exported settings, including legacy JSON and modern protobuf fields. The SQLite settings column contains the complete legacy preset object or the decoded fields of a modern preset. The modern preset’s original protobuf is also stored verbatim. The verifier checks the source deck IDs and the live library deck links. Run `python3 tools/anki_fidelity.py compare-presets reference.json library.sqlite` against a library directly after importing the reference package.

Pass `--scheduling` to the Rust verifier to exercise a content-only import followed by two imports with learning progress. The generated progress fixture covers original and version 2 decks, compressed decks and a compressed collection. It compares all scheduler columns and every review-log entry with Anki, including signed intervals and manual entries. Anki’s Card Info supplies the expected due dates and repetition counts. Generate a fresh reference on the same machine when comparing day boundaries or buried cards. Run `python3 tools/anki_fidelity.py compare-scheduling reference.json library.sqlite` to check a freshly imported library independently.

The generated audio fixture runs `--playback` on macOS with Swift and WebKit. It imports both legacy and modern packages, compares the stored sound markers and ordered question/answer lists with Anki, and opens each reviewer body in a temporary WebKit window. The check observes actual playback start and end events for silent WAV and MP3 clips, including repeats, silent sides, cloze reveal, and manual replay of question audio from the answer. The Anki interpreter is disabled for the NeonDojo import.

The full example then imports one package through the desktop's `BackendFacade` into a fresh main-app SQLite library, shuts it down, and verifies persisted source note rows, model definitions and card-to-note links. Pass `--stored-model` for the source checks alone. Use `--rendered` to compare both stored template outputs, CSS, and the front and back returned by the desktop reviewer. The reference takes the template HTML from Anki and applies the established NeonDojo input and reveal markup to its typed-answer markers. For legacy packages the comparison includes the entire model JSON. For modern packages it includes every original protobuf configuration and its identifying columns, even detached field and template records. The full check then compares each card's front, back, CSS, extracted audio references, deck membership and tags, plus media names and bytes. It returns a nonzero status on an import error or a difference. The reference captures Anki's template engine output before reviewer widgets and JavaScript execute. A difference in a typed-answer marker identifies a rendering-stage difference. Browser interaction, script behavior and visual parity require separate checks.

On 2026-12-07, all 437 notes, including their 23,915 fields, original tags, model definitions and card links, matched the reference after SQLite import. The Rust renderer also matched both Anki template faces, reviewer faces and CSS for all 437 cards. The separate full-library comparison includes the editable NeonDojo study tags, which are normalized on import. The source checks include the original tag strings.

The full snapshot additionally records note GUIDs and field hashes, note types with their templates and CSS, decks, presets, card state and review logs. The reference reads original schema-11 JSON before Anki upgrades it. Use `python3 tools/anki_fidelity.py compare-source reference.json library.sqlite` to verify stored original data independently of display differences. To compare two full snapshots, run `python3 tools/anki_fidelity.py compare reference.json candidate.json`. To inspect the manifest entry for a new corpus package, use `snapshot --summary`. The checked-in manifest contains counts and digests. Keep the third-party packages and per-card snapshots local.

### User guide screenshots

The [user guide images](https://github.com/HendrikReh/neondojo/tree/main/docs/user-guide/images) come from the packaged macOS app. Set **Settings → General → Language** to **English** before capturing any workspace. Use the **Ocean** interface theme in **Dark** mode and the built-in **Pelagic** board, with the checker set, cube and dice on **Match board**. Use a disposable SQLite library with **NeonGammon** selected for analysis and play. Leave optional evaluators unconfigured and frame each example around the controls used in the lesson. Import [first-game.sgf](../user-guide/first-game.sgf) and follow [the opening lesson](../user-guide/README.md#your-first-decision) to reproduce the candidate, [Pin A and Pin B](../user-guide/analysis.md#trying-two-lines), bookmark and card examples. Use **NeonGammon** at 2-ply for the saved match and 3-ply for the reply comparison. For longer examples use the public [match fixtures](https://github.com/HendrikReh/neondojo/tree/main/backend/tests/fixtures): `WC2014.xg`, `WC1988-final.txt`, `tutorial.mat`, `game-results-match.sgf` and `hedgehog-cdf-analyzed.ogxm`.

Capture the native window at 1800 × 1140 points on a display at 1× scale, for example with `screencapture -o -l <window id>`. Crop to the relevant controls, convert the captures to WebP and update the linked full-size views, image descriptions and nearby instructions when the controls move. Use the existing filenames so guide links stay valid, and change `SCREENSHOT_COUNT` in `tools/check_docs_site.py` when you add or remove an image. Run the [documentation site checks](#documentation-site) after replacing images.

### Study and Play workspace benchmarks

Run the desktop regressions and the opt-in microbenchmarks from the repository root.

```sh
cargo test --release --locked -p neondojo-desktop --lib -- workspaces::study:: workspaces::play:: --test-threads=1
cargo test --release --locked -p neondojo-desktop --lib phase6_ -- --ignored --nocapture --test-threads=1
```

The original Phase 6 comparison at `83158e6f` used Apple Silicon release binaries with identical fixtures. The baseline at `69e8fb08` included the test harness and the original clone and linear search operations extracted into helpers. Each value is the median of ten run medians. Each run warmed up once and measured seven batches. The builds alternated first position across pairs.

| Operation | Before | After | Time saved | Faster pairs |
|---|---:|---:|---:|---:|
| Resolve archived positions | 5.300 ms | 3.814 ms | 28.0% | 7/10 |
| Collect human review decisions | 1.585 ms | 0.159 ms | 89.9% | 10/10 |
| Match attempts by notation (original fixture) | 0.623 ms | 0.140 ms | 77.5% | 10/10 |
| Copy Play session and cached review handles | 309.1 µs | <0.1 µs | >99.9% | 10/10 |

Study uses 24 games with 80 checker turns each, a no-double before each turn, 3,840 decisions, 1,920 human rows and 1,920 attempt records with repeating notation. Batches run 12 archive resolutions, 40 decision collections or 10 attempt lookups over all rows. Play copies the session and review state 100 times per batch with 512 turns and cached before/after boards. Sharing that data reduced the copy to a few nanoseconds in this fixture, so the table reports a bound. Regression tests check buffer identity, revision isolation, game ordering, dice, mismatched history and repeated notation.

The Mac was under load. Median whole-process CPU time for the combined fixtures fell from 423 ms to 170 ms. These timings cover in-memory operations only. They exclude fixture setup from the individual measurements, and exclude rendering, SQLite and engine work throughout.

#### Matching attempts after the Study update

The current benchmark includes archived turn indices. It compares the lookup added in `6fb7a71b` with the Phase 6 index. The timing run used a temporary copy of the linear search with the same action classification as the index. Both returned the same decision IDs for all 1,920 rows. The committed benchmark runs the indexed lookup.

| Operation | Linear search | Indexed lookup | Time saved | Faster pairs |
|---|---:|---:|---:|---:|
| Match by game, turn and decision kind | 15.381 ms | 0.426 ms | 97.2% | 10/10 |

The ten pairs alternated execution order within one release binary and used the same batch sizes and median calculation as above. The updated lookup consumes each attempt record once and distinguishes a no-double from a checker move on the same turn. The original notation-only timings describe a different operation.

### Native play tests

Run the play-session scenario on a temporary SQLite library. The standalone scenario exercises opening rolls, moves, pause, resume, forfeit and review with the bundled engines and an invalid GNUbg path. The GNUbg scenario requires embedded Python.

```sh
cargo test --locked -p neondojo --lib play_sessions_sqlite_facade_scenario
cargo test --locked --release -p neondojo --lib standalone_play_and_settings -- --ignored --test-threads=1
GNUBG_BIN=/absolute/path/to/gnubg cargo test --locked -p neondojo --lib play_with_gnubg_on_a_library -- --ignored
```

### Engine Duel process reuse

The native regression plays a three-point match using dice seed 13, NeonGammon at 2-ply versus 3-ply, and four threads per side. It checks that no GNUbg rules process starts, checks the saved checker evaluations and per-side move counts, then prints hashes of the played decisions and imported evaluations for comparison across builds. It needs the NeonGammon assets.

```sh
cargo test -p neondojo --lib standalone_duel_uses_no_rules_process -- --ignored --nocapture
```

The measurement below predates NeonGammon: it counted the Python engine's worker processes, which the native engine no longer starts. On November 25, 2026, four local runs per version on an Apple M4 Pro used NeonGammon 3.1.2 and GNUbg 1.08.003 (20261117). Wall time covers one completed duel, including worker startup and SGF retention. The initial installation probes run before timing begins.

| Measurement | Before reuse | With reuse |
|---|---:|---:|
| Python workers for the 2-ply / 3-ply sides | 56 / 55 | 1 / 1 |
| GNUbg processes in games 1 / 2 / 3 | 20 / 158 / 76 | 1 / 1 / 1 |
| Median duel wall time (range) | 57.7 s (53.1–65.6 s) | 7.9 s (7.8–8.3 s) |

Both versions produced the same 3–1 result. All 134 played events, 117 retained NeonGammon checker evaluations and three sets of GNUbg game statistics matched. Process counts exclude GNUbg version checks. The timings describe this seeded match under local host load.
