# NeonDojo repository guidance

NeonDojo is a local backgammon study and play application for Apple Silicon macOS. Design for dense desktop use with a mouse and keyboard, especially on the Mac mini M4 Pro with 64 GB RAM. Mobile devices are outside the product scope. The native GPUI client is the only user interface; the React browser client has been removed. [Client maintenance decision](docs/reviews/gpui-client-retirement.md)

## Before editing

- Run `git status` and inspect staged and unstaged changes in the affected files. Preserve existing work. When several agents are active, give each task its own branch and worktree. Reserve the main checkout for reviews, merges, and running services. Keep Cargo build targets local to the worktree.
- Read [backend/AGENTS.md](backend/AGENTS.md) for backend, storage, migration, engine, or database test changes.
- Use `rg` to find the module, callers, and tests that own the behavior. Check the current implementation and reference docs before following a dated plan. Make reversible decisions independently. Clarify ambiguities that would change backgammon rules, stored data, calculations, or user behavior. [README](README.md) · [Feature references](docs/reference/) · [Architecture](docs/development/architecture.md#repository-layout)
- Get explicit authorization for destructive Git operations, database resets, or deletion of user data. Commit, push, and publish within the requested scope. For demo imports, use the app’s folder importer. [Private demo data](docs/development/architecture.md#private-demo-data)

## Where changes belong

| Change | Implementation |
| --- | --- |
| Native windows, controls, and workspaces | Use the [desktop crate](crates/neondojo-desktop/src/). Reuse its GPUI Kit controls in [ui/](crates/neondojo-desktop/src/ui/) and decision views in [review/](crates/neondojo-desktop/src/review/). Call the typed [BackendFacade](backend/src/facade/) in-process through the desktop Tokio bridge. Keep the WebKit surface scoped to third-party Anki cards. |
| Board, rules, and language | Put rendering, animation, themes, and sound in [neondojo-board](crates/neondojo-board/). Put pure rules, legal turns, notation, and GNUbg IDs in [neondojo-rules](crates/neondojo-rules/). Use [neondojo-i18n](crates/neondojo-i18n/) for native English and German strings and locale-aware formatting. |
| Backend behavior | Put validation, persistence, jobs and engine decisions in their owning [backend modules](docs/development/architecture.md#repository-layout). The desktop calls the typed facade. |
| Storage | Use the embedded main [SQLite library](backend/src/library/) and its [single-writer store](backend/src/sqlite_store/). The standalone reviewer owns a separate file format. |
| Shared configuration | Change shared defaults in [configuration-options.json](shared/configuration-options.json) and check normalization with the [shared fixture](tests/fixtures/configuration-normalization.json). |

Keep refactors focused. Preserve observable behavior, file formats, and errors unless the task calls for a change.

## Backgammon and study rules

- A GNUbg Position ID identifies a checker arrangement. Evaluation also needs the Match ID context, including score, cube, dice, and rules. To return to a decision, retain its occurrence in the match and game. [Position storage](docs/development/architecture.md#how-matches-and-positions-are-stored)
- Verify changes to rules, parsers, perspective, and equity math against reproducible reference cases. Cover the affected cases for move direction, bar entry, hits, bearing off, forced passes, doubles, match and money scoring, Crawford, cube value, and ownership.
- Distinguish checker and cube decisions, imported and locally calculated analyses, and equity and win probability. Convert units explicitly. Preserve missing evaluations and mark incomplete coverage as partial. Use complete analyses for full-match statistics.
- Use `player_match_sides` for performance-rating eligibility and [player_scope.rs](backend/src/player_scope.rs) for real and virtual profiles. Bot matches catalogue the human side under platform `neondojo`. Assisted and running bot matches are excluded from ratings.
- Dice equity uses 21 unordered pairs representing 36 equally likely ordered rolls. Weight doubles once and other pairs twice. Include blocked rolls as forced passes.
- Count study cards by card identity across decks. Recommendations count due cards belonging to a deck. Checking an answer evaluates the decision. Submitting a rating updates the card’s shared FSRS schedule. [Study and Anki](docs/reference/study.md#flashcards-and-anki)

## APIs, jobs, and engines

- Preserve typed facade errors, revision conflicts and stable pagination cursors when changing desktop contracts. Update the callers and facade scenarios together.
- Persist long analyses as background jobs. Preserve atomic claims, deduplication, checkpoints, lease recovery, and protection from stale workers. Keep each started job’s engine and profile snapshot immutable. Retain the source, depth, scope, and settings of results, including saved checker and cube rollouts. [Position rollouts](docs/reference/analysis.md#position-rollouts)
- Store, display, and compare depths in XG/NeonGammon numbering. A raw neural-net evaluation is 1-ply. Convert only at the GNUbg boundary in `engine::gnubg_plies`. [Ply convention and supported depths](docs/reference/settings.md#ply-convention)
- Start GNUbg with controlled process arguments. Bound runtime, concurrency, and output, and handle cancellation and cleanup. Verify its weights with a real position evaluation. GNUbg play also requires embedded Python.
- NeonGammon runs in process as **NeonGammon** (`neongammon`), the Rust port of release 5.0.0; the retired Python engine `bgsage` is not supported. The app bundles the `stage11r` networks and bearoff database, which builds extract from the 5.0.0 wheel pinned in the [wheel manifest](tools/neongammon/wheel-macos-arm64.sha256) under ignored `local-data/`, and verifies them against the pinned digests. Surface missing or failed results from the selected engine without switching engines. [NeonGammon assets](docs/neongammon-native.md)
- Display **TachiAI** and retain the internal ID `tachiai`. [neondojo-tachiai](crates/neondojo-tachiai/) ports BGBlitz's evaluator with its author's approval and loads BGBlitz's weights from the local install at runtime; the weights and BGBlitz's results stay under ignored `local-data/`. Keep the port bit-identical to BGBlitz: run `tools/verify_local.sh --tachiai` after changing evaluation, search, cube model, analysis values or rollouts, and raise the crate version when results change. [TachiAI checks](docs/development/testing.md#tachiai-checks-against-bgblitz)

## Storage and user data

The desktop runs on the main SQLite library. The legacy PostgreSQL connection supplies the source for one-way transfers.

- Put new schema and queries in the SQLite library that owns the workflow. Preserve released schema versions and test migration from an existing file.
- Preserve structured conflicts, stable pagination, Position and Match IDs, checker and cube perspective, incomplete analyses, engine snapshots and one FSRS schedule per card.
- Keep imports and job transitions transactional and idempotent under concurrency. Verify backup, restore and recovery against SQLite library generations.
- **Large lists.** Filter, sort, and paginate in the storage layer with a stable order. Avoid loading entire libraries or issuing one query per row. For search and index changes, run `EXPLAIN QUERY PLAN` (SQLite) or `EXPLAIN (ANALYZE, BUFFERS)` (PostgreSQL) on representative test data. Report dataset size and selectivity, and identify whether timings measure database execution, API latency, or the UI.

## Verification and handoff

Run focused checks first, then the server-free workspace checks. Library tests use temporary SQLite files. An explicit legacy transfer or reference comparison needs a dedicated PostgreSQL source.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
tools/with_standalone_sqlite.sh cargo test --workspace
```

- **Native UI.** Build with `tools/build_local_desktop.sh --locked` and verify the affected workspace in the packaged app. Use a disposable SQLite library for tests. Keep `strip = "none"` in the workspace profiles and build overrides.
- **Python tools.** Run `python3 -m unittest discover -s tools -p 'test_*.py'`. For engine, corpus, and rollout changes, select the relevant opt-in cases from the [testing guide](docs/development/testing.md#verification).
- **Documentation.** Verify commands, paths, links, and UI labels against the implementation. Update the relevant guide when behavior, configuration, APIs, or workflows change.
- **PRs and releases.** Verify the exact commit on the target Mac before merging or publishing. Use the local merge and packaging commands in [Verification and releases](docs/development/testing.md#local-verification).
- Review the final diff for unrelated edits, duplicate rules, and sensitive data. Report the result, checks actually run, existing failures, and remaining limitations in the user’s language (German when unspecified).
