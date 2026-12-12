# NeonDojo User Guide

Use NeonDojo on your Apple Silicon Mac to play against strong backgammon engines, analyze matches move by move, and drill decisions from your own games. Everything — matches, analyses, notes, and flashcard history — lives in a local SQLite library on your Mac. The only optional network feature is **AI assessment**, which sends the game and decision data for a requested point-match report to your configured provider ([AI assessment](../reference/study.md#ai-assessment)).

The chapters follow the workspaces in the macOS app. Screenshots show the native app with the **Ocean** interface theme in **Dark** mode and the built-in **Pelagic** board. For exact rules, limits, and engine behavior, see the [Feature Reference](../index.md#feature-reference).

## Choose your starting point

| Skill level | You are … | Start here |
| --- | --- | --- |
| **Novice** | learning rules and basic strategy, or new to engine analysis | [Playing](playing.md), [Play modes](playing.md#play-modes), and the [Glossary](reference-and-help.md#glossary) |
| **Advanced** | playing online or in tournaments and hunting recurring leaks | [Analysis](analysis.md), [My recurring mistakes](study.md#my-recurring-mistakes), and [Flashcards & Anki](study.md#flashcards--anki) |
| **Professional** | preparing seriously, comparing engines, or managing a large library | [Compare moves](analysis.md#compare-moves), [Displayed analysis](analysis.md#displayed-analysis-and-new-calculations), [All analyzed decisions](library.md#all-analyzed-decisions), and [Engine duels](settings-and-extras.md#engine-duels) |

Tips for a particular level are marked throughout the guide:

> **Novice:** basic tips for getting started.
>
> **Advanced:** working more efficiently and drawing better conclusions.
>
> **Pro:** precise details about sources, search depth, and units.

## Chapters

| Chapter | What it covers |
| --- | --- |
| [1. Playing](playing.md) | Starting bot or two-human matches, manual dice, difficulty presets, play modes, moving checkers, cube, hints, and resigning |
| [2. Analysis](analysis.md) | Screen layout, candidate moves, opening books, comparing engines, position rollouts, dice equity, statistics, cube review, notes, and study cards |
| [3. Study & Flashcards](study.md) | Daily overview, FSRS flashcards, `.ndeck` and Anki packages, AnkiConnect sync, learning reports, AI assessments, recurring mistakes, and practice history |
| [4. Library, Positions & Players](library.md) | Saved positions, searching all analyzed decisions, similar positions, match collections, importing, duplicate detection, bulk actions, and player profiles |
| [5. Extras, Profiles & Settings](settings-and-extras.md) | Engine benchmarks, engine duels, database backup and restore, About NeonDojo, configuration profiles, themes, error grades, and engine settings |
| [6. Learning Paths, Shortcuts & Help](reference-and-help.md) | Structured study paths by skill level, full keyboard reference, troubleshooting, and backgammon glossary |

---

## Finding your way around

Open **NeonDojo.app** in Finder. On first launch, NeonDojo creates your local library at `~/Library/Application Support/NeonDojo/library.sqlite3` (use **File → Library File…** at any time to create or switch libraries). **Home** offers quick match import, computer play, and resuming your last analysis.

- To try NeonDojo with a sample match right away, press **⌘O** and import a match file (`.xg`, `.mat`, `.txt`, `.sgf`, `.bgf`, or `.ogxm`). It opens straight in **Analysis**.
- **NeonGammon** (5.0.0) and **PureTD** (0.1.2) run directly inside the app. Open **Settings → Engines** and click **Check installation** to verify **GNU Backgammon (GNUbg)**, which is needed for GNUbg analysis, MAT conversion, and play rules. Optional **TachiAI** works automatically when BGBlitz is installed in `/Applications/BGBlitz`.

![The NeonDojo header with its seven workspaces, Help, the profile selector and Settings](images/header.webp)

| # | Header item | What you do there |
| --- | --- | --- |
| 1 | **Playing** | Play a point match or money session against NeonGammon, GNUbg, PureTD, or TachiAI — or play Two Humans with optional manual dice. |
| 2 | **Analysis** | Review a match move by move, compare candidates across engines, run rollouts, and inspect cube decisions and statistics. |
| 3 | **Study** | Review FSRS flashcards, exchange decks with Anki, read learning reports, and drill recurring mistakes. |
| 4 | **Positions** | Browse bookmarked positions, search every analyzed decision of a player, and find similar boards. |
| 5 | **Match database** | Import matches or folders, organize collections, filter, detect duplicates, export, and run bulk analyses. |
| 6 | **Player database** | Track players, merge aliases, create virtual profiles across online platforms, and view PR trends, stats and insights. |
| 7 | **Extras** | Run engine benchmarks and engine duels, and export or restore database backups. |
| 8 | **Help** | Open the **NeonDojo manual** or **NeonGammon manual** in your browser. |
| 9 | **Profile** | Switch configuration profiles and see whether your current settings differ from the saved profile. |
| 10 | **Settings** (gear) | Configure language, appearance, analysis defaults, playing defaults, board artwork, engines, AI provider, and profiles. |

### Workspace map

```mermaid
flowchart LR
  H["Header"] --> P["Playing"]
  H --> A["Analysis"]
  H --> S["Study"]
  H --> PO["Positions"]
  H --> M["Match database"]
  H --> PL["Player database"]
  H --> E["Extras"]
  H --> HELP["Help"]
  H --> SET["Settings"]

  A --> A1["Checker"]
  A --> A2["Statistics"]
  A --> A3["Cube"]
  A --> A4["Notes"]
  A --> A5["Study cards"]
  A1 --> A11["Candidate moves"]
  A1 --> A12["Compare moves"]
  A1 --> A13["Dice equity"]
  A1 --> A14["Game rolls"]

  S --> S1["Overview"]
  S --> S2["Flashcards & Anki"]
  S --> S3["Reports"]
  S --> S4["My recurring mistakes"]
  S --> S5["Practice history"]

  PO --> PO1["Saved positions"]
  PO --> PO2["All analyzed decisions"]

  E --> E1["Benchmark"]
  E --> E2["Engine duels"]
  E --> E3["Database backup"]
  E --> E4["Versions"]

  SET --> SET1["General · Appearance · Analysis · Playing · Board · Engines · AI provider · Profiles"]
```

### Quick navigation tips

- **Shortcuts:** Press **⌘0** (or click the NeonDojo logo) to return **Home**. Press **⌘1** through **⌘7** to jump to the seven workspaces in header order. Press **⌘K** to open the command palette and search for any workspace or action.
- **Tab bars:** Focus any header or workspace tab and use **Left**/**Right** to move between tabs, or **Home**/**End** for the first and last tab. Press **Tab** from the active workspace tab to reach **Help**, then **Enter** to open or **Escape** to close.
- **Visual cues:** The active tab uses the theme accent color and a 2 px underline. Icon-only buttons show a tooltip (with their keyboard shortcut, if any) on hover or keyboard focus.
- **Saved state:** NeonDojo remembers your last match, game, position, window bounds, and table/board widths locally in `~/Library/Application Support/NeonDojo/ui-state.json`. Preferences such as engines, depths, and error thresholds live in configuration profiles inside your library ([Configuration profiles](../reference/settings.md#configuration-profiles)).

### The typical study loop

Most players follow the same cycle — you can enter it at any step:

```mermaid
flowchart LR
  I["Import a match<br/>(Match database)"] --> AN["Analyze it<br/>(Analysis options / Bulk analysis)"]
  PL["Play an engine<br/>(Playing)"] --> AN
  AN --> R["Review errors<br/>(Analysis: Checker, Cube, Statistics)"]
  R --> SV["Save positions<br/>and create flashcards"]
  R --> RM["Find recurring mistakes<br/>(Study)"]
  SV --> ST["Study due cards<br/>(Study: Flashcards & Anki)"]
  RM --> PR["Practice a mistake group"]
  ST --> PL
  PR --> PL
```

---

**Next:** [Playing →](playing.md) · Looking for QA checklists? See the [Tester & QA Guide](../testing/README.md). Building from source? See [Architecture & Storage](../development/architecture.md).
