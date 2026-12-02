# Choosing one NeonDojo client for macOS

**Decision on November 29, 2026. Keep GPUI as the sole actively maintained NeonDojo client for macOS. Freeze React as a browser reference.** Playing, Study, and Library completed the same core workflows. The final comparison also verified the native Anki chooser, two-way review sync, cross-client backup restore, and full NeonGammon games. Existing React users can open their local library in GPUI or restore their backup. [Final comparison](#final-comparison)

**Removal on December 2, 2026.** GPUI is now the only NeonDojo user interface. The repository no longer contains the React client, its Playwright suite, the npm build, the browser CI workflow, or the theme preparation for the browser build, and the command-line backend no longer serves a web build. The backend keeps its REST API, server-sent events, and OpenAPI document. The last revision with the React client is [`861fe78f`](https://github.com/HendrikReh/neondojo/tree/861fe78f4d62c212c29fe562d4a252c84b8e8836/web).

## What the two clients did

| Workflow | Input and result |
| --- | --- |
| GNUbg Competition | Both resumed the same saved five-point match with the same board, match context, and 5–3 roll. Clicking checkers committed **6/1 6/3** in each client. GNUbg replied. Each client then paused and resumed its own resulting game with the entire position and move history intact. Live bot dice can differ after the shared starting point. |
| NeonGammon Training | Both started a one-point Training match with the installed NeonGammon 4.0.0 engine at 2-ply, submitted a legal checker move, displayed decision feedback, and played an engine reply. Cancelling a forfeit kept the match active. Confirming it recorded a **0–1** loss. These games ended by forfeit. |
| Same saved Training decision | Both reopened the same pending **8/2 6/4** on 6–2. The board ID was `4HPiQSDgc/ABMA`. Both reported **15** candidates and an equity loss of **0.175987**. Continue committed that move in both clients. The corrected native control was visible and clickable on opening the dialog. |
| Study and scheduling | Both answered the same checker, cube-offer, and cube-response cards. The checker answer used undo and finished with **24/21 24/23**. The cube answers were **Double** and **Take**. Checking each answer created zero reviews. Rating it Good produced one review, one future due date, and a review count of one on a card belonging to two decks. |
| Third-party Anki | Both rendered the same generated Anki package, including a packaged PNG on the front and back, and saved a Good rating. Chrome used its file chooser. The native test seeded the package through the backend importer, then used the GPUI deck picker, review buttons, and actual WKWebView. The readback checked text and decoded image width on both faces. |
| Library | Both created a collection, imported `WC2014.xg` into it, reached the first board in Analysis, renamed the match, reopened it, and imported the same file again. Each retained one match named **Parity final**, with **Akiko Yazawa vs. Douglas Mayfield**, **10 games**, and **460 positions**. All 460 ordered game numbers, ordinals, board IDs and match IDs agreed. |

## Native changes

- **Training.** A long list of candidate moves pushed Continue below the visible area of the feedback dialog. The decision controls now appear directly below the feedback heading and warning, above the candidate analysis. A layout regression covers 24 alternatives at 1440 × 900 and 1024 × 720. The live replay covered the actual 15-candidate decision. [Feedback controls](../../crates/neondojo-desktop/src/workspaces/play/dialogs.rs) · [Layout tests](../../crates/neondojo-desktop/src/workspaces/play/layout_tests.rs)
- **Anki media.** WebKit loaded the text of an imported card but omitted its diagram. Card text and media use different local hosts. Both the response header and the HTML now permit images and media from the card’s own validated package directory. The same one-pixel PNG went from zero decoded width to one on each side. [Native Anki renderer and regression](../../crates/neondojo-desktop/src/anki_webview.rs)
- **Study labels.** Three Undo controls and the select-page action now use the existing English and German catalog entries. The native replay also checked the accessible name “Undo step”.

## Evidence and scope

The comparison used an Apple M4 Pro Mac mini with 64 GiB, macOS 27.0.1, PostgreSQL 17.12, and headed Chrome 158.0.8127.37. Both windows used 1440 × 900. The production React build and release GPUI shell used the same application baseline, `781c068d`, plus the native fixes above. A temporary native driver sent pointer and keyboard events to rendered controls and inspected the WebKit document. It redirected application support and database access to disposable fixtures. The shared GNUbg game and study cards came from cloned database snapshots. The match file’s SHA-256 was `5785ae4d210dc07bca9d1adb8ac8e0d077d5bff00e0162fd9b6a2a6f5183445f`.

The desktop suite passed 136 tests. Desktop Clippy with warnings denied, workspace formatting, and the diff whitespace check passed. The release macOS app bundle passed strict code-signature verification. The React reference used live workflow checks. Paired screenshots, before-and-after observations, and the temporary drivers are in the worktree under `local-data/reviews/gpui-client-retirement/`.

For a Mac-only product, the desktop release builds with Cargo and the macOS toolchain. Retiring React removes the need to maintain React, Vite, TypeScript and Node.js for the client. PostgreSQL, the engine installations, and the scoped WebKit renderer for third-party Anki cards still serve the native app. At the time of the decision, the port-8787 web build and web CI still used npm. The removal on December 2, 2026 dropped them. [Desktop build](../../tools/build_local_desktop.sh) · [Server build](../../tools/build_local_restart.sh)

Earlier work covers long-match Analysis navigation, native Library analysis-job updates, and other workspace checks. [Earlier parity review](gpui-browser-parity.md)

## Final comparison

Both clients ran on the same M4 Pro Mac mini. The release GPUI test shell used the production workspaces and in-process backend. Headed Chrome used the production React build and the local Rust server. Tests used disposable PostgreSQL databases and separate Anki Desktop 25.9.4 profiles.

| Workflow | GPUI and React results |
| --- | --- |
| Import an Anki package | In GPUI, cancelling the macOS file panel left the deck list intact. Selecting `diagram.apkg` imported one card. React selected the same file through Chrome’s chooser. Both rendered the question, answer, and packaged PNG on both faces. Both stored one Good rating with a future due date. The final runs had `NEONDOJO_ANKI_PYTHON` unset. |
| Send and sync Anki reviews | Each client sent a three-card deck to a real Anki Desktop profile, then exchanged one locally rated review and one rated in Anki. A second sync added zero reviews. Both apps preserved the due dates and scheduling state recorded immediately before sync. The Mac’s regular AnkiConnect installation only supported the legacy API. The isolated profiles used the official add-on with the required versioned review API. [Tested add-on revision](https://git.sr.ht/~foosoft/anki-connect/commit/1f872f9ea7149dc29b362971b4e22dc67a22e41a) |
| Restore a backup | Both rejected a damaged archive. Each showed a preview, allowed cancellation with all destination edits preserved, then restored its own archive and the other client’s archive. All four restores recovered the original values across 11 populated library and study tables, including 461 positions in 12 games, annotations, deck memberships, and reviews. Both reopened `WC2014.xg` in Analysis. |
| Play through bear-off | Each started a one-point Competition match with NeonGammon 4.0.0 at 1-ply. The driver played the human turns through each board. Independent rolls yielded 79 plies in GPUI and 45 in React. Both finished 0–1 with the engine bearing off its last two checkers (`1/off 1/off`). A fresh database read after both clients closed found two completed sessions, each with one linked Library game and no forfeit. |

**Fix from the final comparison.** Opening the macOS chooser worked, but the import failed on a normal launch because the system Python lacked the Anki package. The shared Rust importer now finds the interpreter installed by Anki Desktop on macOS. An explicit interpreter setting takes precedence, and installations without Anki Desktop retain the `python3` fallback. The regression reproduced the original failure. The real file-chooser runs verified the fix with both clients. [Importer and regression](../../backend/src/learning/anki/flashcards.rs) · [Anki setup](../reference/study.md#flashcards-and-anki)

**Backup compatibility.** After each cross-client restore and reopening the match, a fresh export was compared with the source across all 55 archive tables, ignoring row order. GPUI reproduced every row of the React export exactly. React reproduced every row of the GPUI export and initialized three previously empty settings tables with one default row each (`opening_book_settings`, `configuration_profiles`, and `configuration_state`). The original match, position, and study rows were identical in both directions.

Paired screenshots, final match histories, Anki schedule readbacks, both fixture backups, and the table audit are under `local-data/reviews/gpui-retirement-final/` in this worktree. The Rust macOS client can ship without a React, Vite, TypeScript, or Node.js build. PostgreSQL, the selected engine, and Anki for its integration remain runtime dependencies. At the time, the repository still contained the browser build and its CI job.

The final release-mode Rust workspace run passed 997 tests, including 136 desktop tests and the new Anki interpreter regression. The repository marked 179 opt-in tests ignored. Workspace Clippy passed for all targets with warnings denied. Formatting, the diff whitespace check, and strict code-signature verification of the rebuilt macOS app also passed.
