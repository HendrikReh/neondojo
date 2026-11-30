# Packaged GPUI upgrade and restore rehearsal

On November 30, 2026, the packaged GPUI app upgraded the isolated 1.5.1 fixture from migration 97 to 107 on an Apple M4 Pro with 64 GiB of RAM. After a native backup, restore, and relaunch, the destination contained the same match and study records. This rehearsal measures data integrity for this fixture. A breaking release remains an accepted product decision.

## Revisions and isolation

- Source fixture backend built with the locked dependencies from [the 1.5.1 release commit](https://github.com/HendrikReh/neondojo/commit/d3a60de5eed2061ffce38d24fce7c91e8d854f88). SQLx initialized a new PostgreSQL database using the migrations from that tag. The tagged backend imported its own `WC2014.xg` fixture and created the note, bookmark, decks, cards, and review through its API.
- GPUI bundle built with `./tools/build_local_desktop.sh --locked` from [pinned main](https://github.com/HendrikReh/neondojo/commit/8a5e7f523359c6e75d9e104aae228d757c35e554). The tagged backend and the GPUI bundle both display version 1.5.1. The commit IDs distinguish them.
- Two new databases on a Unix-socket-only PostgreSQL cluster, each with a separate app home. The tagged backend exited before GPUI first opened the source. Before restore, the destination contained zero matches and zero cards. The cluster was stopped afterward with both databases retained.

## What survived

| Record | Before upgrade, after upgrade, and after restore |
| --- | --- |
| Match and history | Akiko Yazawa 11–9 Douglas Mayfield, 10 games, 487 move records, 460 positions |
| Source and analyses | Original XG bytes, stored SGF, 738 imported analysis records |
| Library | 2 player profiles and aliases, 1 tagged Unicode note, 1 bookmarked position |
| Study | 2 cards in 2 decks, 3 memberships. One card belongs to both decks and has one Good review. The other card is new. |
| Scheduling | Card IDs, review session, rating, difficulty, stability, and due timestamp matched at all three stages. |

The original XG bytes in both databases matched the tag fixture SHA-256, `5785ae4d210dc07bca9d1adb8ac8e0d077d5bff00e0162fd9b6a2a6f5183445f`.

## How preservation was checked

1. With the clients closed, read every backup-managed table in a repeatable-read transaction. For each table, hash the full rows serialized as PostgreSQL JSONB text, sorted under the C collation. Compare all release columns across the upgrade and all current columns across the restore. Counts and hashes include UUIDs, timestamps, binary contents, and relationships.
2. Launch the packaged app against the source. All recorded release migration checksums survived and migrations 98–107 succeeded. Of the 54 release tables, 49 matched exactly on their release columns. GPUI populated four previously empty configuration tables. The fifth difference was the saved imported-analysis projection. Substituting its former cache revision (2 for 3) reproduced the original hash exactly. The new `games_cataloged` flag was true for the imported match.
3. Use **Extras → Database backup → Export backup**. The resulting 1,403,321-byte archive and the copy opened by the destination had SHA-256 `e0a3bc6a3e299f74071e0a2a5ef1834ccbcff4b616f6ddcb1572e734dd3469c0`. The app validated the archive and previewed one match, one saved position, and two flashcards before replacement.
4. Restore through the destination app. All 55 current backup-managed tables had matching row counts. Full-row hashes matched in 52. The other three differed exclusively in the two opening-book paths, stored in the settings, profile, and active configuration. Each path resolved to the same relative location under the corresponding isolated app home, as specified by the [restore implementation](../../backend/src/database_backup/restore.rs).
5. Quit and relaunch the packaged app against the destination. Match database showed the players, 11–9 result, and 460 positions. Flashcards & Anki showed both decks and both cards, with one and zero reviews respectively. Study offered one new card. A second fingerprint after relaunch matched the first restored fingerprint across all 55 tables.

The fixture exercises imported XG analysis and a shared, reviewed study card. Tables for live play, native analysis jobs, and Anki sync history were empty in this run.

## Full CI on the pinned commit

The [full CI run](https://github.com/HendrikReh/neondojo/actions/runs/46517406603) failed. The macOS GPUI and Python jobs passed. In the Rust job, formatting, Clippy, and the backend unit and integration test binaries passed. The localization test `catalogs_have_matching_groups_and_keys` then failed at its fixed count of 2,355 entries.

The failure reproduced on the M4 Pro. English and German each contain 2,357 entries with identical group and key sets. The additions since the test count was set are `app.games.search` and `card-practice.ankiBackgroundSync`. All 16 rules tests passed locally when run alongside localization with `--no-fail-fast`.

GitHub skipped OpenAPI verification after the test failure. Regenerating the document from the same commit on the M4 Pro produced a byte-for-byte match with [the checked-in contract](../openapi.json).

## Localization fix and CI follow-up

After the rehearsal, the desktop table controls added `moveColumnLeft` and `moveColumnRight` in both languages. The [same commit](https://github.com/HendrikReh/neondojo/commit/c11772d1fd7648f41031cb62514d92bc0291c6e4) corrected the test expectation to 2,359. On `845ccb47`, an independent comparison found identical sets of 2,359 group-and-key pairs in English and German. All 15 localization tests passed on the M4 Pro.

GitHub declined to start the macOS GPUI job on the first attempt of the [full CI rerun](https://github.com/HendrikReh/neondojo/actions/runs/46521603534/attempts/1), citing account billing or a spending limit. On the same commit, the M4 Pro passed the desktop workflow's formatting and Clippy checks, 31 board tests, 255 desktop unit tests, and 3 startup integration tests. The local run used a fresh, isolated PostgreSQL 16 cluster.

The hosted Rust job passed, including localization and OpenAPI verification. The Python tools job also passed. GitHub declined the macOS job again on the [second attempt](https://github.com/HendrikReh/neondojo/actions/runs/46521603534/attempts/2) for the same billing reason. The full workflow therefore remains red.

The maintainer accepted the local M4 Pro checks on `845ccb47` as sufficient verification to merge this report.
