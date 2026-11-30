# C7 — Packaged GPUI polish checks

**Current result — Pass.** The packaged follow-up verified the File export command, the existing Library export flow and the German corrections in all five affected workspaces. [Fix verification](#fix-verification-on-the-m4-pro)

On 30 November 2026 the original packaged app exported and reimported a match with all 487 history entries intact. **File → Export Current Match…** was missing. The native HTML flashcard passed the modal checks. German persisted across relaunch and all seven workspaces opened, with several misleading or untranslated labels.

The full run used NeonDojo 1.5.1 at `153270db`, built with `./tools/build_local_desktop.sh --locked` on an Apple M4 Pro with 64 GiB RAM and macOS 27.0.1. The source and destination used separate macOS app profiles and separate PostgreSQL databases, `neondojo_e2e_c7_153270db_src` and `neondojo_e2e_c7_153270db_dst`. Both started with the same XG rollout seed and neither contained the match under test.

## Match export and reimport

1. Import [WC2014.xg](../../backend/tests/fixtures/WC2014.xg) through the native file chooser. Open it in Analysis. The header shows Akiko Yazawa and Douglas Mayfield, an 11-point match, final score 11–9, and game 1 of 10.
2. Inspect the macOS File menu (`Ablage`) with that match open. It offers match import, folder import and database backup. There is no current-match export command. The registered menu agrees with the running app. [Native menu](../../crates/neondojo-desktop/src/keybindings.rs)
3. Open **Match database**, tick the match row, choose **Export → Original files**, and save through the native panel. Launch the packaged app with the destination database, import the saved file, and reopen it in Analysis. The same players, score and game count appear.

**File command — Gap. Library round trip — Pass.** The exported archive matched the original byte for byte (196,780 bytes, SHA-256 `5785ae4d210dc07bca9d1adb8ac8e0d077d5bff00e0162fd9b6a2a6f5183445f`). The two imports had different match IDs. A database comparison matched the participants, match length, completed result, final score and each game's starting score, Crawford flag and position count. All 460 checker moves, 24 cube decisions and 3 resignations matched in game and move order, including player, notation, dice, board, Position ID and GNUbg Match ID. This run covered the original-file export of an imported XG match.

## Flashcard dialogs

The destination database held one new, due Anki HTML card in deck `C7 HTML`. Each face had a distinct first marker, 60 numbered paragraphs and a last marker. These markers made it possible to distinguish returning to the same face and scroll position from remounting at the top. [Native HTML card host](../../crates/neondojo-desktop/src/anki_webview.rs) · [Earlier B6 controls](desktop-track-b6-3873f696.md#native-fixes-verified-on-30-november-2026)

| Interaction | Observed result |
| --- | --- |
| Focus the question, scroll to the last marker, press ⌘, and edit the player-name field in Settings. | The dialog covered the underlying HTML. The field accepted `C7 modal input`, and clicking Appearance changed the active pane. Close opened the unsaved-changes prompt. |
| Discard the draft and show the answer. | Review returned to question paragraphs 48–60 and the last marker. Show answer displayed the first answer marker and the rating controls. Scrolling reached the last answer marker. |
| Return to card search, select the same card, and open **Deck actions → Manage decks** over the preview. | The menu item over the HTML responded to the click. The rename field accepted `C7 draft only`. Cancel returned to the original deck and selected card with its question visible. |

**Pass.** The stored card ID, due timestamp, review count (0), FSRS version (0) and last review (null) matched before and after the checks. The user can reveal and inspect an answer without submitting a rating.

**Manage decks follow-up at `d34e7e0e`.** The shared deck picker landed on main during the run. After rebuilding the package and relaunching with the same German profile, we scrolled the card preview to the last question marker and opened **Deckaktionen → Decks verwalten**. The picker showed **C7 HTML (1 Karte im Deck)**. The rename field accepted `C7 recheck`. **Abbrechen** returned to the original deck with paragraph 60 and the last marker still visible. The stored card state again matched the pre-test snapshot.

## German across the seven workspaces

Selected **Deutsch** in Settings, applied it, quit and relaunched using the same private destination profile. Navigation, connection status and the visited dialogs reopened in German. The table covers the visible controls on the named screens. Imported tournament titles, engine names, notation and the seeded HTML card text were treated as content.

| Workspace | Screens and controls checked | Observation or follow-up |
| --- | --- | --- |
| Spielen | New match, sides, match length, engine, play modes and start button | **Competition** appears beside a German explanation. The German catalog already uses **Wettkampf** elsewhere. Use one display name for this mode. |
| Analyse | Populated match, game selector, history, candidates and checker-rollout dialog | The history reads **Spiel 1 · 10 Verschieben**. It uses the Library action for moving a match as a count noun. Use a count-aware label such as **1 Zug / 10 Züge**. The rollout controls showed **Durchgänge je Variante**, **Simulationstiefe** and **Rollout starten**. |
| Lernen | Overview, due-card action and daily new-card limit | The button beside **Neue Karten pro Tag** says **Namen speichern**. It uses the deck-rename action label. **Limit speichern** would describe what it saves. |
| Positionen | Saved-position search, empty collection and analyzed-decision filters | The empty state explained how to save a position in Analysis. The decision search prompted for a player in German. |
| Matchdatenbank | Populated library, import destinations, row actions and export dialog | **Originaldateien**, **Abbrechen** and **Exportieren** were localized. Both the sidebar and destination controls showed the seeded names **Unsorted**, **Bot Matches**, **Engine Duels** and **My matches**. Localize the display of built-in names by stable identity while preserving custom names. |
| Spielerdatenbank | Player list, profile, match history and new virtual-profile dialog | The list says **1 Matches · 10 Spiele** while the detail pane correctly says **1 Match · 10 Spiele** for the same player. Reuse the count-aware profile wording in the list. |
| Extras | Database backup and restore, Benchmark, Engine-Duelle | Backup actions, benchmark settings and history, and the empty duel-series view showed German instructions and actions. |

**Friction.** Fix the two labels that describe the wrong action or object first, then align singular counts, mode names and built-in collection names. The move count and daily-limit issues come from selecting translation keys for different actions. Changing the German values of those existing keys would also change the correctly labeled Library and deck-management actions. [History heading](../../crates/neondojo-desktop/src/workspaces/analysis/move_history.rs) · [Study limit](../../crates/neondojo-desktop/src/workspaces/study/overview.rs) · [Player list](../../crates/neondojo-desktop/src/workspaces/players/mod.rs) · [German catalog](../../crates/neondojo-i18n/locales/de.json) · [Seeded database names](../../backend/migrations/0001_schema.sql)

Local captures, the archive and history comparison, card-state snapshots and build logs are under `local-data/reviews/desktop-c7-153270db/`. [Evaluation checklist](desktop-client-evaluation.md)

## Fix verification on the M4 Pro

Tested the working tree based on `d34e7e0e` with the locked release build of NeonDojo 1.5.1 on the same M4 Pro. Two fresh, isolated databases and private app profiles separated the German source from the English reimport. The source contained WC2014 and the rollout fixture. The destination initially held only the rollout fixture.

| Check | Packaged result |
| --- | --- |
| Native File command | **Aktuelles Match exportieren…** was disabled on Home and in Matchdatenbank, and enabled with WC2014 open in Analyse. The English **Export Current Match…** also opened the format dialog after reimport. |
| Original file | Accepted the suggested `WC2014.xg` in the native Save panel. Analysis stayed on the match and showed the saved path. The file matched the fixture byte for byte, including the SHA-256 recorded above. |
| Reimport | Opened the saved file in the second database through the packaged app. Analysis showed Yazawa–Mayfield, 11–9, game 1 of 10. The independent database comparison matched all 10 game records and all 487 ordered history entries, including board and match IDs. |
| Independent Library selection and cancellation | Checked the other match in the Library, returned to Analysis and invoked File export. The suggested filename was still `WC2014.xg`. Canceling the Save panel and then the format dialog preserved the checked Library row. |
| Other export paths | From Analysis, saved `match.sgf` and `match.xg` through the same dialog. From the Library, exported both selected matches together. Both original XG members of the ZIP matched their fixtures byte for byte. The full history comparison covered the original-file reimport. |

| Workspace | German text verified on screen |
| --- | --- |
| Spielen | **Wettkampf** in the new-match mode selector. |
| Analyse | **Spiel 1 · 10 Züge** above the move list. |
| Lernen | **Limit speichern** beside the new-card limit. |
| Matchdatenbank | **Unsortiert**, **Bot-Matches**, **Engine-Duelle** and **Meine Matches** in both the sidebar and the import destinations. A regression test also checks renamed and user-created collections. |
| Spielerdatenbank | **1 Match · 10 Spiele** for both WC2014 players in the list. |

All 248 desktop library tests and 15 localization tests passed. Clippy passed for all targets in both crates with warnings denied. The workspace formatting check passed.

The archive comparison, ZIP checksums, native captures and build log are available locally under `local-data/reviews/desktop-c7-153270db/fixes/`. [Shared export dialog](../../crates/neondojo-desktop/src/ui/match_export.rs) · [Library export instructions](../reference/library.md)

### Pre-merge rerun against main

After syncing to `51f0d31e`, the rebuilt M4 Pro package showed all five German corrections, including the four built-in database names in both the sidebar and the new destination radio buttons. File export was disabled on Home and opened the format dialog from Analysis. The saved WC2014 archive matched the original byte for byte. Importing it into a fresh isolated database reproduced the 11–9 score, all 10 games and all 487 ordered history entries. Library export of the two selected matches produced `neondojo-matches.zip`. Each member matched its source fixture byte for byte.

All 248 desktop and 15 localization tests passed on the synchronized tree. Formatting and Clippy passed with warnings denied for both affected crates. The rerun evidence is under `local-data/reviews/desktop-c7-153270db/sync-51f0d31e/`.

The final sync to `364fa4dd` incorporated the searchable checker-rollout picker and its additional translation key. Both language catalogs contained 2,355 entries. The rebuilt package again passed the five German workspace checks, File export and reimport into a fresh database. The archive hash, score and 487 history entries matched the first rerun. All 249 desktop and 15 localization tests passed, as did formatting, Clippy and the strict documentation build with link checks on 19 pages.
