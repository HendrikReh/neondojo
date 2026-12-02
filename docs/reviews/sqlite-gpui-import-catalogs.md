# WC2014 import with played moves and imported analysis

SQLite imported WC2014 and bound the first decision in **107.47 ms** at the median. Native PostgreSQL took **300.37 ms** on the same Apple M4 Pro running macOS 27.0.1. Both GPUI reviewers loaded the same source evaluation for the final checker play and recovered it alongside the saved note after restart.

## Decision and analysis

Game 10, checker ply 65 is source event 67 and checker decision 460 of 460. Akiko Yazawa played **1/off 1/off** with 4–3 against Douglas Mayfield. The GNUbg Position ID is `FAAAGAAAAAAAAA` and the Match ID is `EQFuAZAASAAE`. Both catalogs contain one eXtreme Gammon **3-ply evaluation** for this occurrence. Its sole candidate ranks **1/off 1/off** first, with **+1.000 cubeful equity**, **100% wins** and **0% gammons**. The fixture supplies no engine version for this record.

Each release GPUI run imported the original binary XG, selected **Last**, checked the displayed source event, engine, depth, candidate, equity and win probability, typed a note and saved it. A fresh process opened the library without the XG path and checked the same rendered analysis and note. The occurrence UUID matched across the save and reopen operations within each engine. A separate launch of the signed app bundle on each measured library also recovered that UUID, source event 67, its analysis record and note revision 1.

## Catalog parity

The GPUI reviewer navigates checker decisions. All five pairs matched across ten games and 460 checker positions. The comparison used the complete ordered catalogs, including source events without an attached checker position.

| Catalog | Rows in each engine | Comparison |
| --- | ---: | --- |
| Played events | 487 | 460 checker plays, 24 cube actions and 3 resignations. Checked game, source event number, kind, player, notation, pre-action board, dice, GNUbg IDs and linked checker ordinal. |
| Imported analyses | 738 | 460 checker and 278 cube records. Checked source ordinal, event and occurrence links, plus the complete decoded payload, including ranks, equities, units, probabilities, depths, cube values and raw source fields. |

XG can record a cube evaluation before a checker roll even when the players make no cube action. That accounts for the different counts of cube actions and cube analyses.

The SQLite importer uses the same SGF event and analysis extractor as PostgreSQL. It prepares the catalog rows before handing the match to the immediate 4 KiB group writer. The match, positions and both catalogs commit together. Existing version-one SQLite libraries backfill from their stored SGF in a schema transaction. A disposable copy of the preceding benchmark library reopened in GPUI with the same occurrence UUID, original note text and revision 1.

## Timings

Five alternating pairs, in milliseconds. Each cell gives the median and the observed minimum–maximum. Each pair used fresh libraries on the same volume. SQLite 3.51.3 used WAL, synchronous FULL and macOS fullfsync. Native PostgreSQL 16.13 used a private Unix socket, fsync, synchronous commit and fsync_writethrough. [Per-run samples and selected candidate](sqlite-gpui-import-catalogs.json)

| Operation | SQLite | PostgreSQL |
| --- | ---: | ---: |
| Import XG and bind first decision with analysis | 107.47 (92.90–125.81) | 300.37 (229.19–346.20) |
| Jump to final decision with analysis | 2.50 (2.16–5.83) | 6.77 (3.56–9.87) |
| Save note and acknowledge revision 1 | 5.42 (4.48–10.57) | 7.63 (6.56–9.71) |
| Restart to verified rendered analysis and note | 347.28 (291.34–382.72) | 377.78 (325.70–418.45) |

The import timer starts in the GPUI operation handler after the file path is known and ends when the backend result is applied to the view. It includes parsing, persistence and fetching the first decision and its analysis. Library initialization, the file picker and the subsequent paint are outside this interval. The restart timer runs from process entry until the driver observes the rendered note and analysis, polling every 25 ms.

The previous medians were 37.59 ms for SQLite and 216.82 ms for PostgreSQL. SQLite now writes both catalogs, and both reviewers fetch imported analysis during import. The earlier and current measurements were separate runs. [Earlier note-only workflow](sqlite-gpui-decision-workflow.md)

## Reproduction

Build the standalone bundle and release smoke driver, then run `tools/perf/compare_decision_review.py` with a fresh work directory and `--pairs 5`. The driver and command lines are shared with the [first workflow](sqlite-gpui-decision-workflow.md#reproduce).
