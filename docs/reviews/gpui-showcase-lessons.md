# GPUI showcase lessons for NeonDojo

The first change I would make is in **Analysis → Checker → Compare moves**. After choosing an engine’s move, a player should be able to look from the board back to the exact cell that produced it. This fits the current three-pane workspace and can be tested with a match already used by the project.

This review used the November 29, 2026 showcase (122 listings, 23 featured), published product descriptions and screenshots, and the native NeonDojo source at `b29b3010`. The checks below are proposed acceptance cases. The review did not include running the external apps, timing interactions, or testing the proposals with players. [GPUI Kit App Stories](https://gpui-kit.com/apps/)

## 1. Identify the engine and move behind a board preview

Bare Compare aligns corresponding files, leaves a gap for a missing counterpart, and highlights the individual values that differ. In Longbridge Pro’s screenshot, NVDA appears in the selected watchlist row, chart header and quote inspector. DBFlux gives its results pane its own keyboard navigation. NeonDojo already groups moves by resulting board across XG, GNUbg and NeonGammon, marks missing entries with a dash, and previews the route from a clicked engine cell. The comparison row highlights the played move, but the preview callback passes only the route, and the board caption shows player and notation. Option–Up/Down currently steps candidates only in **Candidate moves**. [Bare Compare](https://gpui-kit.com/apps/bare-compare/) · [Longbridge Pro screenshot](https://gpui-kit.com/apps/longbridge-pro/) · [DBFlux keyboard navigation](https://github.com/0xErwin1/dbflux#keyboard-navigation) · [Comparison table](../../crates/neondojo-desktop/src/workspaces/analysis/candidates.rs) · [Board caption](../../crates/neondojo-desktop/src/workspaces/analysis/board_pane.rs) · [Keyboard handling](../../crates/neondojo-desktop/src/workspaces/analysis/mod.rs)

Mark the selected engine cell with a visible outline and a localized preview label. Carry its engine, rank and route into the board caption. Let someone focus the comparison and reach the same choice by keyboard. **Check** the WC2014 six-two opening. Select XG’s `24/18 13/11`, then GNUbg’s `13/11 24/18`. The row and final board should agree, while the caption and highlighted cell identify each choice. Sort by equity difference and verify the selection follows the move. A missing engine entry should never preview another source. [Comparison fixture](../../crates/neondojo-desktop/src/workspaces/analysis/tests.rs)

## 2. Add a checker decision to study where the mistake is visible

NearWord opens a word’s definition beside the passage being read and lets the reader return to a lookup later. Its default macOS lookup panel uses AppKit. The transferable idea is keeping the source in view. NeonDojo’s **Study cards** inspector already adds the active checker position and displayed analysis to a selected deck. Offer it beside the candidate list when the selected decision is a checker play. Show the destination deck by name and give the result there. Check the decision type explicitly because a cube decision can carry a checker position ID for return navigation. [NearWord](https://gpui-kit.com/apps/nearword/) · [Study cards inspector](../../crates/neondojo-desktop/src/workspaces/analysis/notes_cards.rs) · [Current-position action](../../crates/neondojo-desktop/src/workspaces/analysis/mod.rs)

**Check** with a previously reviewed card. Preview an alternative, add the original checker decision to a second deck, and repeat. The same card should belong to both decks once, carry its previous due date and review history, and leave the player on the same candidate preview. Select a cube decision with a return position and verify it cannot add the adjacent checker decision. [Card writes](../../backend/src/learning/card_writes.rs) · [Study card identity](../reference/study.md#create-and-manage-decks)

## 3. Show which matches a batch deletion will remove

disktree lets users inspect the marked items before committing a removal. In NeonDojo, **Select copies** can select duplicate matches with separate notes and analyses. The native delete dialog names the count and warns about notes. Add a scrollable list to that confirmation showing each selected match’s filename, collection and import time, with a match identifier where needed to distinguish copies. [disktree](https://gpui-kit.com/apps/disktree/) · [Duplicate match finder](../reference/library.md#duplicate-match-finder) · [Batch dialog](../../crates/neondojo-desktop/src/workspaces/library/dialogs.rs)

**Check** with two copies of a match in different collections in a test library. After **Select copies**, the confirmation should identify the exact copy that would be removed. Cancel and verify both copies and their notes are still present.

## 4. Explain unavailable NeonGammon difficulty settings

Zedis explains why a control is unavailable for the connected server. In NeonDojo’s **New Match** dialog, engine buttons already say when an engine is unavailable. A named difficulty preset can also be disabled because a verified engine lacks preset support or the required depth. Use the existing capability values to show a short explanation beside the strength choices. [Zedis](https://github.com/vicanso/zedis) · [New Match controls](../../crates/neondojo-desktop/src/workspaces/play/setup_dialog.rs) · [Engine capabilities](../../backend/src/settings.rs)

**Check** with two engine fixtures, one reporting no named presets and one supporting presets but missing a requested depth. The dialog should identify the correct reason in English and German, and keep supported choices selectable.

## Measure how long candidates take to appear

GeeTree lets users scroll and jump to loaded commits while the remaining history streams in. In NeonDojo, selecting a checker move updates the board first. A background task then reads the position analysis, bookmark, opening book, position jobs and up to three comparison sources in sequence. The inspector receives the primary candidates after those reads finish, even when **Compare moves** is closed. [GeeTree](https://geetree.app/) · [Native position loading](../../crates/neondojo-desktop/src/workspaces/analysis/mod.rs)

Measure from move selection to the first painted candidate row across repeated moves in the same analyzed game, with **Candidate moves** open. Compare runs with one and three available sources. If the extra reads materially delay review, publish the selected analysis first and fetch comparison data when requested. Change the move and displayed analysis during a slow read and verify late results cannot replace the current selection.

### Implementation and measurements, November 29, 2026

The native app now displays the selected engine, rank and route in **Compare moves**, saves a checker decision to a named deck from **Candidate moves**, lists the exact matches in the delete confirmation, and explains disabled NeonGammon presets in English and German. The selection and sorting example above is covered by a GPUI interaction test. [Analysis](../reference/analysis.md) · [Library](../reference/library.md) · [Playing](../reference/playing.md)

Before changing the loader, a baseline run measured a median of 112 ms with one saved source and 181 ms with three. The implementation now publishes the primary candidates as soon as they arrive. Opening **Compare moves** reuses the primary analysis and reads the other selected sources. [Primary read](../../crates/neondojo-desktop/src/workspaces/analysis/mod.rs) · [Comparison read](../../crates/neondojo-desktop/src/workspaces/analysis/comparison_load.rs)

The paired comparison below used eight interleaved release-app launches. Each launch visited all eight checker moves in game 1 of `WC2014.xg` six times, with **Candidate moves** open and XG displayed. Times run from selecting a move to GPUI painting the first candidate row. The one-source database contained the imported XG evaluations. The three-source database also held eight synthetic GNUbg decisions and eight synthetic NeonGammon decisions in the normal saved-analysis format. [All 384 samples in run order (CSV)](gpui-candidate-latency.csv)

| Visits per build and source count | Saved sources | Median before → after | 95th percentile before → after |
| --- | --- | --- | --- |
| Repeat visits (80) | XG | 119 → 69 ms | 352 → 161 ms |
| Repeat visits (80) | XG + GNUbg + NeonGammon | 176 → 90 ms | 394 → 198 ms |
| First pass (16) | XG | 181 → 82 ms | 388 → 179 ms |
| First pass (16) | XG + GNUbg + NeonGammon | 184 → 133 ms | 204 → 311 ms |

Runs used a 1440 × 900 window on an Apple M4 Pro with 14 CPU cores and 64 GiB RAM, macOS 27.0.1 and local PostgreSQL 17.12. Other Rust builds ran during some samples. The repeat-visit median and 95th percentile fell in both fixtures. The three-source first-pass tail increased in the smaller 16-sample set. The endpoint measures GPUI painting and excludes compositor presentation.

A separate native run checked all three comparison columns against independent reads for each position. Reopening **Compare moves** reused the loaded matrix. Moving twice while an earlier comparison was outstanding cleared the old rows immediately, and every subsequently painted cell belonged to the final selection.
