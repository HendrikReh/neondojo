# 5. Extras, Profiles & Settings

Measure engine speed, run paired engine duels, back up or restore your library, switch configuration profiles, and customize engines, themes, error thresholds, and languages.

[← Library, Positions & Players](library.md) · [Next: Learning Paths, Shortcuts & Help →](reference-and-help.md) · [Extras reference](../reference/extras.md) · [Settings reference](../reference/settings.md)

---

## Extras

### Benchmark

![Engine benchmark with engine, measurement type, depths, comparison and history](images/extras-benchmark.webp)

Measure how fast your Mac runs each engine on the bundled **WC2014 v1** reference match (Yazawa vs. Mayfield, 11 points, 10 games, 460 checker moves):

1. Choose **Benchmark engine**: **NeonGammon**, **GNUbg**, **PureTD**, or **TachiAI**.
2. Choose **Match analysis** (calibrated across the 460 moves) or **Play-turn latency** (11 representative checker turns).
3. Select one or more supported depths and click **Start benchmark** (or **Measure play-turn latency**). Depths run from lowest to highest in the background; other NeonDojo engine work waits until the benchmark finishes or is cancelled.
4. **Comparison** shows the median and range once three runs share the same machine, engine, and protocol. NeonDojo uses completed match-analysis benchmarks to calibrate [analysis time estimates](../reference/analysis.md#analysis-time-estimates). Sort **History** by any column or delete finished runs permanently.

Details: [Engine benchmark](../reference/extras.md#engine-benchmark)

### Engine duels

![Engine duels with the series list and the results of a completed series](images/extras-duels.webp)

Pit two engine configurations against each other over many matches or cubeless money blocks:

- **New series:** Pick the engine and playing strength for **Engine A** and **Engine B** (**NeonGammon** 1–4 ply, **GNUbg** 1–5 ply, **PureTD** 1–3 ply, **TachiAI** 1–4 ply), **Format** (point match 1–25 points, or **Money games without cube** in blocks of 1–1,000 games), and count (up to 1,000 matches, blocks, or pairs).
- **Paired with sides swapped** *(default)* plays each dice sequence twice with sides reversed, dramatically reducing luck variance.
- **Progress & resumption:** Live progress tracks the current match/block, game, score, and remaining time. Cancelled or interrupted series resume cleanly from the last verified game via **Resume series**; **Delete series** removes the series entry while keeping completed games in **Match database → Engine Duels**.
- **Results:** Displays win rate (or points per game), **CPU time per move** (and elapsed time), and a **95% confidence interval** once at least 20 complete pairs/blocks finish. Click **Analysis** on any match row to inspect it directly, or **Repeat series …** to reuse settings and seed.

Details: [Engine duels](../reference/extras.md#engine-duels)

### Database backup

Keep portable `.neondojo-sqlite` snapshots of your entire library (matches, analyses, notes, profiles, and study history):

- **Export backup:** Saves a verified `.neondojo-sqlite` snapshot (within the 16 GiB restore limit).
- **Restore backup:** Choose a compatible snapshot to preview counts, compare against your current library, and replace the active library. Your Mac keeps its local GNUbg path, engine thread counts, opening-book paths, and benchmark machine identity. Finish active benchmarks, duels, AI assessments, or Anki syncs before restoring.
- **Switch to Previous Library:** After any restore, toggle back to the retained previous copy in one click.

```mermaid
sequenceDiagram
  participant U as You
  participant B as NeonDojo
  U->>B: Choose backup file
  B->>B: Verify SQLite snapshot and schema
  B-->>U: Preview: creation time, matches, positions, flashcards
  U->>B: Review database replacement
  B-->>U: Compare backup counts with current library
  U->>B: Replace database
  B->>B: Stage and activate restored library generation
  B-->>U: Success — reload NeonDojo
```

> **Novice:** Export a backup regularly — and always before restoring another snapshot or moving to a new Mac.

Details: [Database backup](../reference/extras.md#database-backup)

### About NeonDojo (Versions)

![About NeonDojo shows the NeonDojo version and the availability of GNU Backgammon, NeonGammon, TachiAI and PureTD](images/extras-versions.webp)

Open **NeonDojo → About NeonDojo** in the macOS menu bar to inspect the running version and build commit, license notice, and availability/versions of **NeonGammon**, **PureTD**, **GNU Backgammon**, and **TachiAI** (including BGBlitz version and weight set). Expand **Technical details** for full commit hashes and engine outputs, or click **Copy version information** when reporting a bug.

Details: [Version information](../reference/extras.md#version-information)

---

## Profiles and Settings

### Configuration profiles

The **Profile** button in the header switches between **configuration profiles**, your saved presets for analysis, play, and appearance. Player identities and match history are managed in the **Player database**. [Aliases, merges, and virtual profiles](library.md#aliases-merges-and-virtual-profiles)

On every launch, **Choose a profile** opens first with your last-used profile preselected so you can confirm with **Continue**, switch profiles, create a new named profile from NeonDojo's defaults (**Create profile…**), or choose **Quit NeonDojo** before entering the workspace.

The header shows your active configuration profile and flags it *modified* whenever settings diverge from saved values. Use the **Profile** menu for these actions.

- Switch profiles (with **Save and switch** or **Discard and switch** if modified)
- Choose **Show changes** to inspect every modified field and revert individual settings
- Choose **Manage profiles** to jump to **Settings → Profiles**

Configuration profiles store engines, default depths, error thresholds, playing defaults, your default player name, language, sound, interface and board appearance, and opening-book references. Machine-specific engine paths and local window/table widths stay on this Mac.

[Configuration profiles reference](../reference/settings.md#configuration-profiles)

### Settings categories

Click the gear icon in the header (or press **⌘,**) to open Settings. Use **Up**/**Down** and **Home**/**End** to switch categories. Click **Apply** to save while keeping Settings open; closing with unsaved edits prompts to **Apply**, **Discard draft**, or **Keep editing**.

#### General

![Settings: General](images/settings-general.webp)

Choose the interface language (**English** or **Deutsch**) and set the two player fields under **General**.

- **Player name** fills in your name when you start a new game. It belongs to the active configuration profile. For bot matches, the name you play under identifies your NeonDojo alias in the Player database.
- **My player profile** selects the virtual player profile that represents you in the Player database, Study, and Positions. **Included player profiles** previews the players and their aliases for the current choice. All configuration profiles in the library share the selection you apply. [A worked example](library.md#a-worked-example) · [Set My player profile](library.md#set-my-player-profile)

#### Appearance

![Settings: Appearance](images/settings-appearance.webp)

Choose **Graphite**, **Club**, **Paper**, **Ocean**, or **Leonie** in **Light**, **Dark**, or **System** mode with an instant live preview. Ocean uses pale blue surfaces in Light mode and deep navy in Dark mode. Leonie pairs blush pink in Light mode with deep plum and pink accents in Dark mode.

Scroll to **Window size** to limit the main window on this Mac. Choose a [display preset](../reference/settings.md#window-size) or resize the window as you like and select **Use current window size**. To constrain just the width, leave **Unlimited** checked beside **Maximum height**. Select **Apply** to save. **Window → Zoom** centers the largest window that fits your limits. **Reset to Unlimited** followed by **Apply** removes both limits.

#### Analysis

![Settings: Analysis](images/settings-analysis.webp)

Select the default **Analysis engine**, **Default analysis profile** (depth), default analysis scope, the four **Error thresholds**, opening books (**Manage opening books**), and a shortcut to **Benchmark**.

#### Playing

![Settings: Playing](images/settings-playing.webp)

Select the default **Engine for future games**, playing strength (including **2-ply + Top-2 (10 mEq)** for NeonGammon), default match length, checker color, default play mode, **Open training analysis automatically**, **Game sounds**, and **Bear-off direction** (**Left** or **Right**).

#### Board

![Settings: Board](images/settings-board.webp)

Choose from eleven built-in boards — including the pink **Leonie** board with a subtle unicorn silhouette and the turquoise-and-coral **Miami** briefcase — or import third-party archives via **Import theme ZIPs…**. Mix and match **Playing surface**, **Checker set**, **Doubling cube**, and **Dice** independently (**Match board** follows the board; **Match checkers** follows the checker set), customize **Move preview arrows** color and opacity, and save combinations with **Save theme…**.

#### Profiles

![Settings: Profiles](images/settings-profiles.webp)

Compare saved profiles against current settings, use **Save in profile** or **Save as new profile**, or rename and delete profiles under **Profile actions**.

Details: [Settings and engines](../reference/settings.md#settings-and-engines) · [Themes and language](../reference/settings.md#themes-and-language)

### Error grades

The four inclusive lower bounds in **Settings → Analysis** (in normalized equity loss) control severity colors in Analysis, Statistics, Cube review, Coach/Tutor feedback, and Study practice grading:

| Grade | Default lower bound |
| --- | ---: |
| **Questionable** | `0.005` |
| **Error** | `0.020` |
| **Blunder** | `0.080` |
| **Large Blunder** | `0.120` |

Values must be strictly increasing between `0` and `1`. Changing thresholds immediately reclassifies existing analyses from their stored equity losses. **Inaccuracies** in Statistics sums all four grades.

### Engines on this computer

The footer shows the availability of GNUbg, NeonGammon, PureTD and TachiAI. Click any engine indicator to open **Settings → Engines**, where you can inspect engine status and tune CPU usage.

- **NeonGammon:** Built into `NeonDojo.app`; needs no setup. Default threads: **4** for analysis/duels, **2** for playing (configurable from 2 up to logical CPUs).
- **PureTD:** Embedded in process (1–4 ply analysis, 1–3 ply play/duels, all-core rollouts). Uses bundled weights or `NEONDOJO_PURETD_HOME` / `local-data/puretd`.
- **GNUbg:** Enter or confirm the executable path and click **Check installation** to validate its version and weights on a real position. Default threads: **1** for analysis and playing. Required for GNUbg analysis, MAT conversion, and play rules (playing also requires GNUbg's embedded Python module).
- **TachiAI:** Automatically available when BGBlitz is installed in `/Applications/BGBlitz` (or `NEONDOJO_BGBLITZ_HOME`). Uses fixed thread counts (4 for analysis/duels, 2 for playing).
- **Simultaneous analysis jobs:** Run 1–8 analysis jobs concurrently (**Default (1)**). Engines share a single host CPU budget so interactive playing, hints, and Study answers stay responsive while background analyses run.

NeonDojo never silently substitutes another engine if the selected one is unavailable.

---

[← Library, Positions & Players](library.md) · [Next: Learning Paths, Shortcuts & Help →](reference-and-help.md)
