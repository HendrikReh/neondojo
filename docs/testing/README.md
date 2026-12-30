# Tester & QA Guide

This guide is for QA testers, release verifiers, and contributors validating NeonDojo builds on Apple Silicon M2+ macOS. It covers disposable test environments, manual release smoke checklists, Anki/opening-book/corpus verification, and handbook QA.

For automated Cargo suites, `tools/verify_local.sh`, NeonGammon oracle parity checks, and SQLite query-plan benchmarks, see [Automated Verification & Test Suites](../development/testing.md).

---

## Disposable test environment

Never run destructive QA, upgrade rehearsals, or corpus stress tests against a personal SQLite library.

### Main app (`NeonDojo.app`)

- Launch with a temporary library file without touching `bootstrap.json`:
  ```sh
  open -n target/local-desktop/NeonDojo.app --args --main-library /tmp/neondojo-qa.sqlite3
  ```
- Or inside the running app, open **File → Library File… → New Library…** to create and switch to a disposable SQLite file on a local volume.
- Public sample matches live under [`backend/tests/fixtures/`](https://github.com/HendrikReh/neondojo/tree/main/backend/tests/fixtures):
  - `WC2014.xg` — Yazawa vs. Mayfield, 11-point match, 10 games, 460 checker moves
  - `tutorial.mat` — small MAT match for fast import/analysis smoke tests
  - `rollout-54.sgf` — checker rollout reference position (`xs7BgCGY88gDQA:cAmvAAAAAAAE`)

---

## Manual release smoke checklist

Run this checklist on the packaged release bundle (`target/local-desktop/NeonDojo.app` or the archived release ZIP) before tagging or publishing.

### 1. Launch, libraries, and upgrade safety

- [ ] **Fresh library:** Launch against a new `--main-library` path; verify **Home** loads cleanly and `library.sqlite3` initializes without errors.
- [ ] **Library selector:** Use a disposable macOS profile. Start a local build without arguments, check that **Development library** is selected and open a copy of the main file. Check that the installed build still opens the original. Verify the PID, **Refresh**, the remember checkbox, and the upgrade warning in both languages.
- [ ] **Upgrade snapshot:** Open a copy of an older main library; confirm NeonDojo writes a `NeonDojo-before-v…-to-v…-….neondojo-sqlite` snapshot beside the library before migrating.
- [ ] **Missing library & bootstrap errors:** Point `bootstrap.json` to a missing path or unreadable JSON in a scratch profile; verify NeonDojo reports a clear error, preserves the unreadable `bootstrap.json`, and allows picking a valid library for this session. Recheck the file bytes after quitting.
- [ ] **Quit confirmation:** Press **⌘Q** and **⌘W** with and without unsaved notes or active analysis jobs; verify unsaved-note prompts (**Save**, **Don't Save**, **Cancel**) and quit confirmation appear as expected.

### 2. Engines and About NeonDojo

- [ ] Open **NeonDojo → About NeonDojo** and expand **Technical details**. Confirm the release version, full commit SHA, and availability/versions of:
  - **NeonGammon** (6.0.0 Stage 13, bundled `models/sl_s13_cubeful.dcfn`; requires Apple Silicon M2+)
  - **PureTD** (0.1.8, both bundled 5L-Wide networks and `bg_bearoff_c.bin`)
  - **GNU Backgammon** (1.08.003 via **Settings → Engines → Check installation**)
- [ ] Click **Copy version information** and confirm the clipboard contains the full report.
- [ ] Close the window with **⌘W**, choose **File → New Window** and confirm the footer shows only the engines marked available in **About NeonDojo** after the checks finish.
- [ ] Confirm NeonDojo never silently switches engines when a selected engine is unavailable.

### 3. Match import and duplicate detection

- [ ] Import `WC2014.xg` via **⌘O**; verify it opens directly in **Analysis** with 10 games and 460 positions.
- [ ] Import `tutorial.mat` and a folder containing mixed formats (`.xg`, `.mat`, `.txt`, `.sgf`, `.bgf`, `.ogxm`) via **Match database → Import folder** (⌘⇧O); confirm the window remains responsive during scanning and hidden files are skipped cleanly.
- [ ] Import the same match in two formats or two databases; open **Match database → Duplicates**, verify **Identical files** vs **Same moves** grouping, and test **Select copies**.
- [ ] Verify date filters accept `YYYY-MM-DD`, `D.M.YYYY`, and `M/D/YYYY`, and reject invalid dates with an inline note and no filter chip.

### 4. Playing

- [ ] **vs Bot:** Start a 3-point match in **Coach** mode against **NeonGammon** (2-ply or a difficulty preset) and verify opening roll, checker hover arrows, dice swap (**Space**), **Undo step** (**Z**), **Double** (**D**), **Hint** (**H**), **Pause match**, and **Resume match** from **Match database → Paused Matches**.
- [ ] **Two Humans & Manual dice:** Start a **Two Humans** match with **Manual** dice; enter opening and turn dice from the keyboard, test **Take back**, and confirm archiving into **Unsorted**.
- [ ] **Mode switching:** Switch live between **Competition**, **Training**, **Coach**, and **Tutor**; confirm pip counts hide in Competition and unconfirmed checker steps survive the switch.

### 5. Analysis and rollouts

- [ ] Run a game or match analysis with **NeonGammon**, **GNUbg**, and **PureTD**. Verify the progress line below the header, remaining-time estimates, and **Cancel** at its end.
- [ ] Switch **Match → Displayed analysis…** between imported and local results; confirm missing positions show `—` / **Not evaluated** without mixing engines.
- [ ] Verify a dead-cube double analyzed by PureTD displays **Not evaluated** in **Analysis → Review** and **Partial** in **Match database**, with **Roll out cube decision** disabled and an explanatory tooltip.
- [ ] Run a short checker rollout (for example 36 trials at 1-ply) and a cube rollout on `WC2014.xg`, reopen via **Saved rollouts**, and confirm trial counts and intervals display properly.
- [ ] In **Analysis**, press **1**, **2** and **3** on a mistake and confirm **Position**, **Played** and **Best** on the board, then open a double and confirm that only **Position** is available. Save, find and copy the position in the **Match** menu.
- [ ] At 1200 × 720 in English and German, confirm that players, result, tabs and **Match** share one row for an analyzed match, a match with import notes and a saved position whose match was deleted. Open **Match** with **Tab** and **Enter**.
- [ ] Open **Engine data → Dice equity** and verify the 6 × 6 heatmap, **Ø**, **σ**, **Worst**/**Best** chips, and **Delete dice equity**.

### 6. Study, flashcards, and Anki

- [ ] With a test provider (or local oMLX `http://127.0.0.1:8000/v1` · `Qwen4-35B-A3B-4bit`) and a disposable point-match report, open **Create AI assessment** and dismiss it. Confirm no request was sent. Run each starter prompt once, reopen the report and switch between all three results without sending another request.
- [ ] In **Settings → AI provider → Connection**, confirm loopback `http://127.0.0.1:8000/v1` saves without an API key while non-loopback `http://` is rejected.
- [ ] In **Settings → AI provider → Assessment prompt**, click **Show base prompt** to inspect the immutable grounding layer, edit a used prompt, confirm its saved assessment remains available under its original name, choose **Duplicate**, edit the copy, apply the changes and verify that the copy can run independently. See the [AI Assessment Prompt Pipeline](../development/ai-assessment-prompt-pipeline.md#phase-6--tester-guide--neonjudge-evaluation-loop) for the full 6-phase QA checklist and `neonjudge_eval` benchmark workflow.
- [ ] Create a deck with the filled button in **Analysis → Review**, add a checker and a cube decision with it, take one back with **Undo** and add it again, and review due cards in **Study → Flashcards & Anki** (check that losses below the configured **Error** threshold `0.020` grade as playable, and losses ≥ `0.020` grade as errors).
- [ ] Export a deck as `.ndeck` (with progress) and reimport into a second disposable library; confirm cards, media, and FSRS schedules survive.
- [ ] Export an **Anki-compatible copy** (`.apkg`) and verify it with the Anki package verifier below.
- [ ] Import a third-party `.apkg` / `.colpkg` (including an XG2Anki deck if available); verify interactive native board review, **Show original Anki card**, audio playback, and deck option presets.
- [ ] Resize the board divider in Analysis, Flashcards, and Recurring Mistakes practice; verify double-click and **View → Reset Pane Widths** restore default widths.

### 7. Backup and restore

- [ ] Export a `.neondojo-sqlite` backup in **Extras → Database backup**, modify the library, restore the backup, and confirm counts and local engine paths are preserved.
- [ ] Click **Switch to Previous Library** and confirm toggling back works cleanly.

### 8. Localization and layout

- [ ] Switch **Settings → General → Language** to German and check menus, dialogs and checker, cube and depth labels against the [German catalog](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-i18n/locales/de.json). Return to English before capturing handbook screenshots.
- [ ] Select a checker row in **Positions → All analyzed decisions** at both target resolutions. Confirm the preview changes and you can immediately switch workspaces.
- [ ] Check a flashcard where the configured engine and saved analysis disagree. Compare the grade, arrows and explanation, then reopen the pending review.
- [ ] Confirm a dead cube blocks rollout from both the panel and menu. Switch to a completed local analysis and save an evaluated standalone cube with **Add to “[deck]”** without refreshing manually.
- [ ] Spot-check dense views (**Analysis**, **Match database**, **Positions**, **Study**) at target logical resolutions (including `1710×1112` and `2560×1440`).
- [ ] Confirm **Edit → Find…** (⌘F), **View → Reset Pane Widths**, **Analysis** menu items, and **Profile → Show changes…** are disabled in views where they do not apply.

---

## Focused manual QA procedures

### Testing opening-book states

Use a saved path override to test every **Opening book** panel state without moving real book files. Note your current **Opening-book source** and paths before starting, and close Settings after each save to return to Analysis:

1. In **Settings → Analysis → Manage opening books**, choose **Automatic** and save. Open a standard-rules match and select a late bear-off checker move; confirm **Opening book** shows **No book entry**.
2. Choose **Off** and save; confirm the same decision shows **Off**.
3. Select an opening decision (such as **3–1 at 0–0 in a 7-point match**). Choose **BackgammonDB** and append `.missing-test` to the BackgammonDB path so it points to a nonexistent file. Save and return to Analysis; confirm the panel shows **Book unavailable** and offers **Manage opening books** even when collapsed.
4. Click **Manage opening books** directly from the panel, restore the original source and paths, and save. Confirm the opening decision returns to **Available**.

### Verifying exported Anki `.apkg` packages

To verify a NeonDojo `.apkg` export inside an isolated temporary Anki profile using the official Python `anki` package (pinned reference version: **Anki 25.9.4**):

```sh
python3 tools/verify_anki_package.py deck.apkg --expected-cards 10
# Verify an updated export containing the same cards (duplicate & update check):
python3 tools/verify_anki_package.py before.apkg --updated after.apkg
```

For full automated Anki fidelity checks (source fields, templates, CSS, presets, scheduling, audio playback, and image occlusion pixels), see [Anki package fidelity](../development/testing.md#anki-package-fidelity).

### Testing a local match corpus

1. Create a disposable main SQLite library (**File → Library File… → New Library…**).
2. Import your private match corpus (`games/xg`, `games/mat`, `games/bgf`, etc.) through **Match database → Import folder** (⌘⇧O) and review the per-file outcome summary (imported, duplicates, warnings, rejected).
3. For a reproducible automated MAT parser check against `games/mat`, run:
   ```sh
   cargo test --locked -p neondojo --test library_facade mat_corpus:: -- --ignored --nocapture
   ```
   See [Import corpus results](../import-corpus-results.md) for historical reference runs.

---

## Automated checks quick reference

| Goal | Command | Details |
| --- | --- | --- |
| Default local verification (committed `HEAD`) | `tools/verify_local.sh` | [Local verification](../development/testing.md#local-verification) |
| Handbook and NeonGammon checks | `tools/verify_local.sh --docs --neongammon` | [Local verification](../development/testing.md#local-verification) |
| Full pre-merge verification | Add the required oracle flag from `tools/verify_local.sh --help` to the command above | [Engine parity checks](../development/testing.md#engine-parity-checks) |
| Uncommitted working-tree check | `tools/verify_local.sh --in-place` | [Local verification](../development/testing.md#local-verification) |
| Full release verification & ZIP packaging | `tools/verify_local.sh --release` | [Release packaging](../development/testing.md#release-packaging-and-publication) |
| Python helper & docs-checker unit tests | `python3 -m unittest discover -s tools -p 'test_*.py'` | [Verification](../development/testing.md#verification) |
| Build & validate Zensical handbook + all guide screenshots | `local-data/docs-venv/bin/zensical build --clean --strict && local-data/docs-venv/bin/python tools/check_docs_site.py` | [Documentation site](../development/testing.md#documentation-site) |
| Recapturing User Guide `.webp` screenshots | Capture from packaged app (**English**, **Ocean**, **Dark**, **Pelagic**) and run `check_docs_site.py` | [User guide screenshots](../development/testing.md#user-guide-screenshots) |
