# Track B3 — Bulk local folder import

On 30 November 2026, the folder picker and a Finder drop in both packaged GPUI and React stored all 54 expected matches in **Unsorted**. Every repeat preserved its original 54 match IDs. **React scored Pass. GPUI initially scored Friction** because the native result rows omitted the containing folders. GPUI passed the [folder-label follow-up](#folder-label-follow-up). Both panels reported the two skipped files as a count. The fixture manifest identified the individual files.

## Browser measurements

Each row is one observation on a Mac mini M4 Pro at revision `5ea1a297838861617272ef9b2a8538fc113a02c8`. Each route used a fresh headed Chrome session, 1440 × 900 logical content, the English Standard profile, and a dedicated backend on port 18896. Each started with zero matches in a separate PostgreSQL database created from `template0`. No Library filters were applied.

| Browser interaction | First import | Sampled peak RSS | Reimport | Sampled peak RSS |
| --- | ---: | ---: | ---: | ---: |
| Match database → Import folder | 5.410 s | 887.2 MiB | 3.894 s | 974.2 MiB |
| Finder → Home drop zone | 12.502 s | 875.1 MiB | 10.063 s | 952.4 MiB |
| Chrome drag protocol → same Home drop zone (supplemental) | 4.807 s | 858.8 MiB | 3.811 s | 942.6 MiB |

The picker run clicked **Import folder** and supplied the actual directory to Chrome’s file chooser. For the Finder run, the driver dragged the selected folder from a separate Finder window onto the rendered Home drop zone. Chrome received drag-enter, drag-over and drop events with a file payload. The supplemental run supplied the same directory through Chrome’s drag protocol. In both cases Chrome enumerated files on disk and React submitted real multipart requests.

Timing began at chooser submission, at the start of the Finder gesture, or at protocol drag-enter. It ended when the completed results were observable in the DOM. Finder timings include pointer motion, release and dismissing the test Finder window. An additional successful first Finder drop took 8.688 s. Its repeat was interrupted before submission, so the table uses the complete pair. Each first pass showed **54 imported, 6 duplicates, 0 failed**. Each repeat showed **0 imported, 60 duplicates, 0 failed**. All six result lists contained the expected 60 relative paths. A separate query matched every stored SHA-256 to the manifest and compared the complete hash-to-match-ID mapping before and after reimport.

RSS is the highest simultaneous sum observed across the dedicated Chrome and backend process trees. Sampling ran approximately every 0.1 s, with 36–105 samples per browser pass. This includes browser helpers and can count shared pages more than once. PostgreSQL, the measurement driver and other user sessions are outside the figures. A repeat ran in the same processes as its first import. These observations measure whole-batch cost for this fixture.

## Native verification

The packaged GPUI client built with `./tools/build_local_desktop.sh --locked`. Each release run used private macOS Application Support and a dedicated database verified through live PostgreSQL connections. The app showed the English Standard profile, All databases and the Unsorted destination.

| GPUI interaction | First import | Sampled peak RSS | Reimport | Sampled peak RSS |
| --- | ---: | ---: | ---: | ---: |
| Match database → Import folder, macOS folder picker | 5.415 s | 262.1 MiB | 4.351 s | 275.2 MiB |
| Finder → Match database drop zone | 8.713 s | 261.0 MiB | 7.579 s | 271.9 MiB |

Timing started with the final macOS folder-picker confirmation or the start of the Finder gesture and ended when window capture and text recognition found the finished panel. The four release screenshots showed the expected counts, and PostgreSQL matched all expected source hashes and IDs. Setup attempts in separate disposable databases were excluded when focus or text recognition failed to establish the timing boundary. Memory covers the GPUI process tree, including its in-process backend. Browser DOM observation and native screen recognition have different overheads. These single pairs cannot establish a general speed ratio between the clients.

The GPUI integration checks also exercised both inputs on separate empty databases. One clicked the Library button and supplied a directory to the GPUI path prompt. The other dispatched external-file enter, pending and submit events at the rendered drop zone. Both used the production importer, real `CoreRuntime` and PostgreSQL. Each processed the 60 expected paths, identified one hidden and one unsupported file, and preserved match IDs on reimport.

**Result rows at the measured revision.** The native results identified the two XG files as `WC2014.xg` and `xg-rollout.xg`. React included `Finals/` in both labels. GPUI retained the full path in each result and built its display label from `path.file_name()`. This gave files with the same basename indistinguishable labels. Both clients report skipped files as a count with a filtering explanation. Neither panel lists their individual paths. [Native row construction](../../crates/neondojo-desktop/src/workspaces/library/mod.rs) · [Native results panel](../../crates/neondojo-desktop/src/workspaces/library/import_panel.rs) · [React results panel](https://github.com/HendrikReh/neondojo/blob/861fe78f4d62c212c29fe562d4a252c84b8e8836/web/src/workspaces/library/import/ImportRunPanel.tsx)

## Fixture and reproduction

The folder held 62 files totaling 585,740 bytes. The 60 supported paths contained 54 distinct byte streams. The expected total was computed before either client imported a file.

| Source in the repository | Fixture construction |
| --- | --- |
| `backend/tests/fixtures/tutorial.mat` | 28 transcripts. For index 1–28, replace `Tutor Demo` with `B3 White NN` (two-digit index) and write `Tour {index % 3}/Round {index}.MAT`. |
| `backend/tests/fixtures/game-results-match.sgf` | 24 transcripts. For index 1–24, replace all `PW[Hendrik]` with `PW[B3 SGF NN]` and write `Tour {index % 3}/Série B/Game {index}.sgf`. |
| `backend/tests/fixtures/WC2014.xg`, `backend/tests/fixtures/xg-rollout.xg` | Copy both into `Finals/` unchanged. |
| Duplicate and skip controls | Under `ZZ copies/`, copy MAT rounds 1, 3 and 28, SGF game 1, and both XGs, byte for byte. Add the unsupported `read me.md` and the hidden `Tour 1/._metadata.mat`. |

To repeat, build both clients from the specified revision, including `./tools/build_local_restart.sh` for React. Give each route its own empty database and private client state. Before submitting, verify the connection to that database and count its matches. After each pass, compare the results with the sorted output of `SELECT sha256, id, database_id FROM matches ORDER BY sha256`. Match IDs are compared within each database. Source hashes are compared across clients.

React uploads one file at a time. GPUI reads local paths through `BackendFacade::import_match_path`. PostgreSQL enforces uniqueness on the destination collection and source SHA-256. This is why the six renamed copies have predictable outcomes. [React importer](https://github.com/HendrikReh/neondojo/blob/861fe78f4d62c212c29fe562d4a252c84b8e8836/web/src/app/useMatchImporter.ts) · [Native facade](../../backend/src/facade/library.rs) · [Match storage](../../backend/src/store/matches.rs)

The manifest, measurements and screenshots from this machine are under `local-data/reviews/desktop-b3-5ea1a297/`. [Evaluation checklist](desktop-client-evaluation.md)

## Folder-label follow-up

**GPUI passed B3 after the folder-label fix.** The native collector now carries the label from the selected folder alongside the path read by the import facade. This also gives duplicate results the same label as the original import. [Folder collector](../../crates/neondojo-desktop/src/ui/drop_zone.rs)

The follow-up used React at `de3be85f` and the packaged GPUI client with the label change applied to that revision. Two distinct fixtures, `tutorial.mat` and `WC2014.mat`, were each named `Game 1.mat`. The English Standard profile was active, with All databases visible and Unsorted as the destination. Each route started in a fresh isolated PostgreSQL database.

The macOS folder picker and Finder drop both displayed `B3 Mixed Matches/Finals/Game 1.mat` and `B3 Mixed Matches/Qualifiers/Game 1.mat`. A headed Chrome folder chooser and a directory drop through Chrome’s drag protocol displayed the same two labels. Each first pass imported both matches. Each repeat showed both labeled rows as duplicates. Source hashes matched the two fixtures and both match IDs survived every repeat. Screenshots and row checks are under `local-data/reviews/desktop-b3-labels-de3be85f/`.
