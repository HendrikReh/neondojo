# Track B6 — Reading reports and studying HTML cards

**GPUI left both faces of the imported Anki card blank.** The same question and answer rendered in Chrome. GPUI also lacked text selection and in-report search on the tested report, used ⌘N for New Match, and added 32 pixels to the restored window height on each relaunch. Chrome supported all four reading and window tasks. Its ⌘, shortcut opened Chrome Settings, so opening NeonDojo Settings required the in-app button.

## Matched fixture

Both production clients were built at `3873f69635f12292f7b3511b04770c0fc309b968` and exercised on the Mac mini M4 Pro on 30 November 2026. GPUI used a private macOS home. Chrome 158.0.8127.37 used a private persistent profile. Each client used its own clone of the same 101-match seed with the English **Standard • modified** profile and no player, date, or report filter.

The seed contained the **Parity external** deck. Before cloning, we added a completed Tutor match for **B6 Reader** (7–3), a saved assessment, and a game 1 review starting at checker decision 1 (3–1, `8/5 6/5`). Both clients opened report `e6b60000-0000-4000-8000-000000000001`, version 3, through Study → Reports. Reading the saved assessment required no model request. [Source for the report fixture](../../backend/tests/study_reports.rs)

## Observed behavior

| Action | Packaged GPUI | Production React in Chrome |
| --- | --- | --- |
| Drag across the report table’s first-attempt PR, then across the assessment sentence. Press ⌘C after each selection. | Dragging across the PR opened the row. The clipboard kept its previous value after both copy attempts. | The macOS clipboard contained exactly `4.5` and then `Compare the cube before the next roll.` |
| Press ⌘F while reading the assessment. | Switched to Flashcards & Anki. Typing “before” populated the card search. | Stayed in the assessment. Chrome Find showed **1/1** for “next roll”. |
| Open a second window for side-by-side comparison. | ⌘N opened New Match in the existing window. The macOS window list still contained one NeonDojo window. | ⌘N opened a second browser window. The report and Match database remained visible side by side, each at 1250 × 800. |
| Quit and relaunch twice after moving and resizing the outer window to 1290 × 800 at (210, 164). | Local UI state saved 1290 × 800. The window reopened at 1290 × 832, then 1290 × 864. Its origin stayed fixed. | The window reopened at the exact original position and size both times, without launch-time geometry flags. |
| Review the due HTML card, open Settings, then return and show the answer. | The review controls rendered and Show answer exposed the rating buttons, but both card faces were blank. ⌘, opened NeonDojo Settings. See the painted-card control below. | The question rendered. With the card focused, ⌘, opened `chrome://settings/`. The app’s Settings button opened NeonDojo Settings, Appearance worked, and closing it returned to the question. Show answer displayed the stored answer. |

## What explains the differences

The native report renders ordinary GPUI text, with a click handler on the table row. Study routes its search shortcut to the flashcard search input. React renders selectable document text, which Chrome also indexes for Find. Native ⌘N is bound to `NewPlayMatch`. The native shell persists the outer window bounds and feeds that rectangle back to macOS window creation as content bounds, accounting for the repeated title-bar increment. [Native report rendering](../../crates/neondojo-desktop/src/workspaces/study/reports.rs) · [Study search](../../crates/neondojo-desktop/src/workspaces/study/mod.rs) · [Native shortcuts](../../crates/neondojo-desktop/src/keybindings.rs) · [Window save and restore](../../crates/neondojo-desktop/src/lib.rs) · [React reports](https://github.com/HendrikReh/neondojo/blob/861fe78f4d62c212c29fe562d4a252c84b8e8836/web/src/workspaces/study/reports/StudyReports.tsx) · [React assessment](https://github.com/HendrikReh/neondojo/blob/861fe78f4d62c212c29fe562d4a252c84b8e8836/web/src/workspaces/study/reports/MatchAssessmentPanel.tsx)

**Painted-card control.** The HTML host gives a full-height native view a parent with only a 220 px minimum height. Changing that single constraint to a fixed 220 px height and rebuilding made “Parity diagram question” visible. With the question focused, ⌘, opened NeonDojo Settings over it. Appearance accepted a click, closing Settings returned to the same question, and Show answer painted “Parity diagram answer”. Restoring the original source and rebuilding reproduced both blank faces at the same 1290 × 928 outer size. Both clones ended with a review count of zero for that card. The fixed height was a diagnostic control. A production layout still needs verification with longer cards and the C7 overlay checks. [Native Anki host and shortcut handling](../../crates/neondojo-desktop/src/anki_webview.rs)

The focused GPUI tests for workspace search focus and headless Anki face switching both passed on the baseline. The latter exercises switching between faces. Verifying that their HTML actually painted required the packaged app.

Prioritize the invisible HTML card because it prevents answering. Report selection and Find affect routine study. Window restoration and independent comparison windows are separate follow-ups. The gitignored evidence directory `local-data/reviews/desktop-b6/` contains the captures, build logs, clipboard comparisons, and window measurements. [Evaluation checklist](desktop-client-evaluation.md)

## Native fixes verified on 30 November 2026

The follow-up used the packaged app built from `d5a60942` plus the fixes, the same isolated B6 report and card, and the Chrome results above as the reference.

| Workflow | Native follow-up |
| --- | --- |
| Report reading | Drag and ⌘C copied exactly `4.5` and `Compare the cube before the next roll.`. ⌘F stayed in Reports. Searching for “before” found both paragraphs and the next and previous controls moved the counter from 1/2 to 2/2 and back. |
| HTML card | A definite viewport height follows the browser’s sizing rule. The question and answer painted. With the short question focused, Settings opened, Appearance was clickable and closing Settings returned to review. Both faces of a synthetic 60-paragraph card scrolled from their first to their last marker. The test restored the original card content. |
| Window bounds | AppKit converted the saved outer frame to the content size used for window creation. Across two quits and relaunches the outer frame remained 1290 × 928 at (210, 164). |

Independent side-by-side windows remain a product decision. File → New Window activates the existing primary window or reopens it after closing.
