# Settings, engines and profiles

To reproduce the guide, select [Ocean and Dark](../user-guide/settings-and-extras.md#appearance)
for the interface and [Pelagic](../user-guide/settings-and-extras.md#board)
for the board. To keep these choices together, save a [configuration profile](#configuration-profiles).

**Player name** fills in the name for new games. **My player profile**
tells Study and Positions which games belong to you. See the [example with
several accounts](../user-guide/library.md#a-worked-example).

Start with the [engine table](#engine-capabilities-at-a-glance) to check
whether a particular task needs extra software. The [ply convention](#ply-convention)
explains why the same search can have different depth labels.

---

## Settings and engines

Open **Settings** (**⌘,**) and choose from **General**, **Appearance**, **Analysis**, **Playing**, **Sounds**, **Board**, **Engines**, **AI provider**, and **Profiles**. Navigate categories with **Up**/**Down** and **Home**/**End**.

- **Apply** saves the draft while keeping the current category open; **Close** or **Escape** returns to the workspace (prompting **Apply**, **Discard draft**, or **Keep editing** if changes remain unsaved).
- **General** sets the interface language (English by default) and **Player name** for new games in the active configuration profile. **My player profile** selects the virtual player profile used for personal study and match history across all configuration profiles in the library. [Virtual player profiles](library.md#virtual-player-profiles)
- **Analysis** configures the default **Analysis engine**, **Default analysis profile** (depth), default analysis scope, [PR calculation](#pr-calculation), the four **Error thresholds**, opening books (**Manage opening books**), and a direct link to **Benchmark**.
- **Playing** configures the default **Engine for future games**, playing strength, default match length (**Money game** or 3, 5, 7, 9, 11 points), checker color, default play mode (**Competition**, **Training**, **Coach**, **Tutor**), **Open training analysis automatically**, and **Bear-off direction** (**Left** or **Right**).
- [**Sounds**](#sounds) controls game audio and the dice and checker recordings.

### Sounds

Open **Settings → Sounds**, directly below **Playing**. **Game sounds** turns playback on or off for the current configuration. **Preview** plays one roll and two moves, even when game sounds are off. It leaves the selection unchanged. Another preview, switching categories or closing Settings stops the previous preview.

Select **Original** or one of ten numbered pairs and click **Apply**. The pair is shared across profiles on this Mac and takes effect on the next roll or move, even in an open match. **Discard draft** keeps the saved pair. Bear-offs use the checker sound. Hits and cube offers keep their own sounds.

### AI provider

Under **Settings → AI provider → Connection**, save your endpoint, model, reasoning effort and key. **Assessment prompt** manages your prompt library and the default shown first in **Create AI assessment**. Both settings apply across profiles and match libraries on this Mac, including when you use a key from the environment.

1. Choose **Match coach** for the original detailed assessment, **Quick review** for a short debrief, or **Practice plan** for drills. Type in the picker to search by name.
2. Edit the selected name and text directly, choose **Duplicate** to keep the original, or choose **New** to start with a blank prompt. Each name must be unique (up to 80 characters). The instructions can span multiple lines (up to 16,000 characters).
3. Use **Apply** to save all edits and make the displayed prompt the default. Switching tabs keeps the draft. Closing Settings lets you discard it.
4. **Delete…** asks for confirmation. Deleting the last prompt disables new assessments after you apply the change. **Restore missing examples** adds missing starter texts and keeps your edited versions.

NeonDojo sends your instructions to the provider with the [assessment data](study.md#ai-assessment). Keep private details and credentials out of the text. Duplicate an example to keep the report requirements while changing the coaching style. The app supplies the JSON format and checks the ten topics, decision references and exercise counts.

The prompt library is stored in `~/Library/Application Support/NeonDojo/assessment-prompts.json`, separately from the API key. Removing the saved key leaves the prompts in place. Each queued job keeps its own copy of the selected text in the match library until it completes or fails. The assessment keeps its original prompt name. Editing, renaming or deleting a prompt leaves saved assessments available. Use **Duplicate** to try different instructions on an already assessed report. Retrying a failed prompt uses its latest saved instructions.

### Window size

Under **Settings → Appearance → Window size**, choose a preset or enter a **Maximum width** and **Maximum height**. The app starts with **Unlimited** on both axes. Values are whole macOS logical points including the frame and title bar. The screen diagonals are suggestions. Display scaling, the menu bar and the Dock affect the space available.

| Window size preset | Maximum width × height |
|---|---|
| 13″–14″ Laptop | 1280 × 800 pt |
| 15″–16″ Laptop | 1440 × 900 pt |
| 21″–24″ Desktop | 1600 × 900 pt |
| 27″ Desktop | 1920 × 1080 pt |
| 32″ Desktop | 2240 × 1260 pt |
| 34″+ Ultrawide | 2560 × 1280 pt |

Editing a dimension selects **Custom**. Use **Unlimited** beside either dimension to leave it unrestricted. Up and Down change a value by 1 pt, or 10 pt with Shift. NeonDojo needs at least 1200 × 720 pt of content plus the native window frame. **Effective maximum** shows how much of the requested size fits on this display. Larger limits remain saved for larger displays.

The first time you select **Custom**, the fields start with the preset dimensions or, from **Unlimited**, the current window size. Later selections recall the last saved custom values. **Use current window size** copies both dimensions into the draft. In fullscreen it uses the previous windowed size. **Reset to Unlimited** clears both limits and keeps the saved custom values.

**Apply** shrinks only oversized dimensions, keeping the top-left corner in place when possible. Raising a limit or returning to a larger display leaves the window at its current size. **Window → Zoom** centers the largest allowed window. Choose it again to restore the prior size and position. Fullscreen is unrestricted. On relaunch the app restores the previous windowed or zoomed state. If the previous display is missing, the window opens centered on the primary display.

### Engine capabilities at a glance

New installations default to **NeonGammon** for both analysis and playing. Analysis and playing engines can be chosen independently; NeonDojo never silently falls back to another engine when the selected one is unavailable.

| Engine | Internal ID | Analysis depths | Play depths / options | Duel depths | Practice cap | Rollouts | Default threads (Analysis / Play) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **NeonGammon** *(built in)* | `neongammon` | 1–4 ply | 1–2 ply, **2-ply + Top-2**, 4 presets | 1–4 ply | 2-ply | Checker & cube | 4 / 2 (min 2) |
| **GNUbg** | `gnubg` | 1–5 ply (default 3) | 1–3 ply (default 1) | 1–5 ply | 3-ply | — | 1 / 1 (min 1) |
| **PureTD** *(embedded)* | `puretd` | 1–4 ply *(4-ply cube, 3-ply checker)* | 1–3 ply | 1–3 ply | 3-ply | All-core stratified VR | 4 / 2 (fixed) |
| **TachiAI** *(optional)* | `tachiai` | 1–4 ply | 1–4 ply | 1–4 ply | 2-ply | Bit-exact BGBlitz | 4 / 2 (fixed) |
| **[TachiAI Enhanced](#tachiai-enhanced)** *(optional)* | `tachiai_enhanced` | 1–4 ply | 1–4 ply | 1–4 ply | 2-ply | — | 4 / 2 (fixed) |

- **NeonGammon** (`neongammon`) is NeonDojo's in-process Rust port of NeonGammon 5.0.0. Its networks and bearoff database ship inside `NeonDojo.app`, are SHA-256 verified before first use, and require no Python environment. Its 2–4 ply searches and game analyses run deterministically across the configured thread count. The former Python engine (`bgsage`) was retired on December 5, 2026 ([Retirement of the Python engine](../neongammon-native.md#retirement-of-the-python-engine)).
- **NeonGammon Stage 12** is an [experimental evaluator](../neongammon-native.md#experimental-stage-12) enabled at launch for new NeonGammon profiles. Stage 11R remains the default.
- **GNUbg** (`gnubg`) is optional. Use **Check installation** to verify its executable and weights when selecting GNUbg. Playing against GNUbg also requires its embedded Python module.
- **2-ply + Top-2 (10 mEq)** is available for NeonGammon at 2-ply (incompatible with difficulty presets): in contact positions where the two leading checker plays are within `0.010` equity at 2-ply, both are re-evaluated at 3-ply.

### PR calculation

Choose **Settings → Analysis → PR calculation** and select **Apply**. The choice belongs to the active configuration profile. It updates local match and game statistics, the match list and player ratings using saved evaluations. You can switch back without running the engine again. The engine, analysis depth, individual errors, manual PR overrides and live first-attempt feedback stay unchanged.

- **Classic** is the default. It keeps GNUbg's exported statistics or NeonDojo's original calculation for a built-in engine.
- **XG-style** divides the total normalized equity lost by the number of counted decisions and multiplies by 500. In a one-point match the multiplier is 750. The adjustment applies to the rating only, including its checker and cube components. A game in a longer match keeps the multiplier of 500 even at double match point.

XG-style PR excludes forced moves and checker choices whose saved equities span less than 0.001. The range includes the played move. For cube decisions it counts takes and passes separately. It excludes optional cashes within 0.001 of passing equity when the opponent should pass. It also excludes waiting when waiting is at least 0.200 better than doubling or both waiting and taking are below −0.900. Other actual doubles count.

This follows the [XG performance rating rules](https://www.extremegammon.com/support.aspx) using the selected engine's data. XG can flag moves during its search using information absent from the saved candidate list. Two engines can count different decisions even when they agree on the best move. The **XG-style PR v1** label identifies these results separately in the player history. Missing evaluations, insufficient saved data or a zero denominator leave the corresponding PR blank. Imported analysis entries retain their original coverage rules.

### Error thresholds

The four inclusive lower bounds in **Settings → Analysis** (normalized equity loss) must be strictly increasing, greater than `0`, and at most `1`:

| Grade | Default threshold |
| --- | ---: |
| **Questionable** | `0.005` |
| **Error** | `0.020` |
| **Blunder** | `0.080` |
| **Large Blunder** | `0.120` |

Thresholds belong to the active configuration profile. Applying new thresholds immediately reclassifies existing analyses from their stored losses. New matches capture the **Error** threshold for Coach/Tutor feedback, and **Study** practice grades answers as errors starting at the **Error** threshold.

### Engines on this computer and CPU budget

**Settings → Engines** displays availability, the GNUbg executable path, per-engine thread limits, and **Simultaneous analysis jobs** (`1–8`, **Default (1)**, stored per Mac).

- **Thread budgets:** GNUbg defaults to **1** thread (analysis and play); NeonGammon defaults to **4** threads (analysis/duels) and **2** threads (play), configurable from `2` up to detected logical CPUs. TachiAI and PureTD use 4 threads for analysis/duels and 2 for play (PureTD rollouts use all physical cores).
- **Shared host CPU budget:** All engines draw from a single CPU budget (performance-core count on Apple Silicon). Background work normally leaves two cores reserved for interactive playing, hints, Study practice, and installation checks (or one core for background work on smaller hosts). NeonGammon keeps separate locks for playing, interactive feedback/Study, and background analysis so foreground requests never wait for an entire game analysis.
- **Simultaneous jobs:** Controls concurrent analysis jobs. NeonGammon analyses share one general worker and take turns between games/batches; duels and play sessions have dedicated workers and do not consume analysis job slots.
- **GNUbg executable resolution & verification:** Absolute paths resolve directly, paths with separators resolve from the working directory, and bare names resolve on `PATH` (the desktop app also probes `/opt/homebrew/bin` and `/usr/local/bin`). **Check installation** and path saves verify both version and a real position evaluation within a 10-second foreground limit using reserved foreground threads. Every job pins its executable SHA-256 and version; changing the binary mid-run fails the job rather than mixing results.
- **Revision-checked Apply:** **Apply** saves configuration, engine installation settings, and **My player profile** sequentially with SQLite revision checks so self-saves never trigger spurious conflicts; if a later step fails, earlier saved steps stay committed and only the remaining draft stays unsaved.

### TachiAI

**TachiAI** (`tachiai`) is NeonDojo's native Rust port of [BGBlitz](https://www.bgblitz.com/)'s evaluator, built with its author's approval. NeonDojo never ships BGBlitz's weights: TachiAI reads eight files from a local BGBlitz installation (`/Applications/BGBlitz` by default, or `NEONDOJO_BGBLITZ_HOME`):

- The six `v6_192_nf` networks under `system/bot/tachiai/` (race, contact, crashed, backgame, prime-vs-prime, containment; 192 hidden units each)
- The Bebop bearoff database `system/bebop/bebop.dat`

NeonDojo computes BGBlitz's default match equity table internally (no `.met` file is read) and ignores BGBlitz's older `v5_192_nf`, `sen_180_f`, and `weak_16_nf` weight sets.

- **Capabilities:** 1–4 ply analysis (positions, dice equity, matches, practice answers, play feedback), 1–4 ply bot play and engine duels, benchmarks, and bit-exact [BGBlitz rollouts](analysis.md#tachiai-rollouts). No difficulty presets or Top-2 search. Fixed 4 analysis / 2 play threads within the host CPU budget.
- **Bit-exact parity:** Network evaluations, multi-ply search, candidate filters, match equity table, cube model, analysis values, and rollouts match BGBlitz bit for bit (with BGBlitz's cache off and noise 0), verified by [TachiAI checks against BGBlitz](../development/testing.md#tachiai-checks-against-bgblitz).
- **Analysis & play details:** Match search ranks by MWC; checker analyses list kept plays valued cubefully as BGBlitz's analyser does (adding any dropped played move evaluated alone at that depth; play feedback grades dropped moves at up to 2-ply, capped at the weakest kept move). As a bot, TachiAI makes BGBlitz's checker, cube, and resignation decisions (respecting Jacoby on centered-cube gammon resignations) while NeonDojo handles game rules.
- **Integrity:** Selecting TachiAI or starting a job hashes the weight and bearoff files and checks the opening position; each job records install path, BGBlitz version, weight set, SHA-256 fingerprint, and port version, failing closed if files change on disk. **About NeonDojo** reports the detected BGBlitz version and weight set.

### TachiAI Enhanced

Choose **TachiAI Enhanced** (`tachiai_enhanced`) for analysis or play at **3-ply** or **4-ply** to search the next cube opportunity explicitly. Both TachiAI modes read the same local BGBlitz installation and use the same checker search. You can save analyses from both modes side by side and select each one in **Compare moves**.

The extra search applies when the player on roll can double, the opponent needs at most the current cube value, and the roller needs more than that value but at most twice as much. For example, at 2-away, 1-away after Crawford, a take puts the match at stake. Waiting lets the roller offer the cube next turn or play on for a gammon.

Enhanced searches each player's 21 possible rolls, weighted by frequency. It chooses checker plays separately for waiting and for double/take. At the next cube opportunity it estimates the value of playing on from TachiAI's winning and gammon chances, discounting the chance to cash later in short bearoffs. At 4-ply it searches another roll on the best lines. The extra search can take longer and can change cube errors and performance ratings.

Other scores, money games and depths below 3-ply use the original evaluation. For BGBlitz parity and [position rollouts](analysis.md#tachiai-rollouts), select **TachiAI**.

### PureTD

**PureTD** (`puretd`, version `0.1.6`) is an embedded Apple Silicon self-play reinforcement-learning engine (`puretd-search` / `puretd-nn`). It reads three binary files:

- `cubeful_money_768_768_512_256_256.bin` (BGNV v2 5L-Wide cubeful money network)
- `cubeless_prob5_768_768_512_256_256.bin` (BGNV v2 5L-Wide 5-outcome cubeless network)
- `bg_bearoff_c.bin` (BGBO v1 one-sided and two-sided bearoff tables)

NeonDojo looks for these files in order:
1. `NEONDOJO_PURETD_HOME`
2. `NeonDojo.app/Contents/Resources/puretd`, which the app bundle carries

A packaged app looks nowhere else. Debug builds and tests also use `local-data/puretd` in the repository checkout, then a sibling `puretd/local-exports` directory.

`tools/package_macos_app.sh` copies the three files and PureTD's `LICENSE` into the bundle. It takes them from `--puretd-assets DIR`, then `NEONDOJO_PURETD_HOME`, then `local-data/puretd` in this checkout or a parent checkout, then a sibling `puretd/local-exports`, whose `LICENSE` is the one of that PureTD checkout. An incomplete set fails the build. Without any directory it prints a note and builds a bundle in which PureTD is unavailable; `tools/verify_local.sh --release` refuses to archive such a bundle.

- **Capabilities.** PureTD supports 1–4 ply analysis (native 0–3 ply), 1–3 ply bot play and engine duels (`play-2ply` at 3-ply), practice grading up to 3-ply, play feedback, benchmarks, and all-core stratified variance-reduced [PureTD rollouts](analysis.md#puretd-rollouts). At 4-ply, cube decisions use the thresholds in `Analysis3PlyCube` and checker analysis stops at 3-ply.
- **Checker depth in match play.** PureTD narrows the list of moves as it searches. Each candidate shows the depth it reached. Before grading the played move, NeonDojo searches it to the same depth as the best move, up to 3-ply. Live match feedback does this for every legal choice. To update a rating from an older analysis, run a new whole-match analysis with PureTD.
- **Money vs match evaluation:** Cubeful money games use `cubeful_money` for equity and `cubeless_prob5` for the six outcome probabilities. Match play (up to 25-away) and cubeless games use `cubeless_prob5` with the Kazaross-XG2 match equity table and recursive match Janowski conversion.
- **Integrity:** Selecting PureTD or starting a job hashes all three files and validates the opening position; each job records the directory and SHA-256 fingerprint, failing if files change. **About NeonDojo** lists PureTD and its version when assets are available. Profiles saved with 0.1.5, 0.1.4, 0.1.2 or 0.1.0 remain usable with matching assets. If an earlier job reports changed weights, restart it to use the current networks.

### Ply convention

NeonDojo stores, displays, and compares every search depth using **XG / NeonGammon ply numbering**: **1-ply is the raw neural-network evaluation**, and each higher ply looks one roll further ahead.

- GNUbg numbers the same raw evaluation `0-ply`, so NeonDojo's **3-ply** corresponds to GNUbg's native `2-ply` (and PureTD's native `2-ply`). NeonDojo converts only at each engine's boundary (`engine::gnubg_plies` for GNUbg, and `-1` for PureTD), so a 3-ply vs. 3-ply duel searches the same depth on both sides.
- New GNUbg 3-ply and 5-ply analysis jobs pin a Top-14 checker move filter (sending up to the top 14 1-ply candidates to 3-ply, and at 5-ply the top 14 3-ply candidates to 5-ply). Historical records created before the ply-unification baseline keep their original raw text labels where appropriate.

---

## Configuration profiles

On every launch, NeonDojo opens **Choose a profile** before the workspace becomes usable. The picker lists all saved profiles with the last-used profile preselected (showing **Standard** alongside **Create profile…** on a fresh install) and requires confirming with **Continue** even when only one profile exists; **Quit NeonDojo** is available directly from the picker. Users can also create a new named profile from NeonDojo's built-in defaults within the startup flow. Continuing with a modified profile preserves its modified settings, while switching away from a modified profile — including to a newly created profile — prompts **Save and switch** or **Discard and switch**.

The header shows the active configuration profile and flags it **modified** whenever live settings diverge from its saved snapshot.

- **Switching & reverting:** Switching away from a modified profile prompts **Save and switch**, **Manage profiles**, or **Discard and switch**. **Show changes** lists each changed setting with its category, saved value, and current value, with a one-click revert arrow per field (paired fields like dice or numeric ranges revert together) and **Reset all changes**.
- **What a profile stores:** Engines, default depths, error thresholds, playing/training defaults, default player name, language, the **Game sounds** switch, interface and board appearance, and opening-book references.
- **What stays outside profiles:**
  - **Local to this Mac (`ui-state.json`):** The dice and checker sound pair, window size limits and position, database selection, table columns/widths/sorting, Analysis and Study board widths, Study deck selection, and custom saved board themes (`~/Library/Application Support/NeonDojo/ui-state.json`).
  - **Local to this Mac (engine installation):** GNUbg executable path, thread overrides, and simultaneous job limit.
  - **Shared across all profiles in the library:** **My player profile**.
- **Managing profiles:** In **Settings → Profiles**, compare any profile against current settings, update with **Save in profile**, create with **Save as new profile**, restore with **Restore saved profile**, or use **Profile actions** to **Rename** or **Delete** an inactive profile. Running analyses and live matches keep the settings snapshot captured when they started.

---

## Themes and language

### Board artwork

NeonDojo ships with eleven built-in boards: **Forest**, **Walnut**, **Slate**, **Moonstone**, **Viridian**, **Terra Rossa**, **Ion**, **Pelagic**, **Carbon**, **Leonie**, and **Miami**. Leonie has a pink playing field with a faint unicorn silhouette; Miami pairs a turquoise wood cabinet with coral-pink Alcantara, butter-yellow and seafoam points, and ivory/cobalt marble checkers.

- **Independent slots & custom themes:** Under **Settings → Board**, select **Playing surface**, **Checker set**, **Doubling cube**, and **Dice** independently (with searchable dropdowns). **Match board** follows the selected board; **Match checkers** follows the checker set. Click **Save theme…** to store a combination locally in `ui-state.json` with a miniature gallery preview (updatable, renameable, and deletable).
- **Hover move-preview arrows:** Configure **Move preview arrows** color preset (default **Orange**) and **Arrow opacity** (`20%`–`100%`, default `100%`) for live Playing and checker practice; Analysis and review arrows stay green.
- **Importing BGBlitz archives:** Click **Import theme ZIPs…** to install original BGBlitz theme ZIPs (supports single-image and paired point-number strips and GIF checkers/dice). Valid ZIPs copy to `~/Library/Application Support/NeonDojo/themes/` (or `custom_themes_dir` in `bootstrap.json`) and survive app updates. Because BGBlitz labels checker/dice sets "red" and "green" rather than light/dark, NeonDojo measures mean relative luminance of opaque checker pixels and assigns the lighter set to White. Use **Remove theme…** (moves to Trash) after replacing any active slots. [Board theme formats, sources and rights](https://github.com/HendrikReh/neondojo/blob/main/assets/themes/README.md)

### Interface appearance and language

- **Appearance:** Under **Settings → Appearance**, pick **Graphite**, **Club**, **Paper**, **Ocean**, or **Leonie** in **Light**, **Dark**, or **System** mode with a live preview.
- **Language** is under **Settings → General**. Select **English** to follow the screenshots. NeonDojo also supports German. Applying a change updates menus, dialogs, status messages, errors, numbers and dates. Saved analyses, player names, filenames and GNUbg move notation stay unchanged. When a technical message is available only in English, the app can show a translated summary followed by the original detail.

### Action icons and tooltips

NeonDojo uses a shared Lucide Outline icon set (`crates/neondojo-desktop/src/ui/action_button.rs`, `icons.rs`) for routine actions, pairing icons with text labels on primary game, form, and study controls. Compact icon buttons carry localized accessible names and show tooltips (including shortcuts) on hover and keyboard focus. Tooltips float above modal dialogs and dismiss cleanly with **Escape** without closing the underlying dialog.
