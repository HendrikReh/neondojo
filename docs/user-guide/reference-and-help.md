# 6. Learning Paths, Shortcuts & Help

Structured study routines by playing level, the complete keyboard reference, common troubleshooting steps, and a backgammon glossary.

[← Extras, Profiles & Settings](settings-and-extras.md) · [Overview](README.md) · [Feature Reference](../index.md#feature-reference)

---

## Learning paths by level

```mermaid
flowchart LR
  subgraph N["Novice"]
    direction TB
    N1["Play 3- or 5-point matches in Tutor mode"] --> N2["Read the learning review in Study → Reports"]
    N2 --> N3["Save positions you got wrong"] --> N4["Study due cards daily<br/>(10 new cards per day)"]
  end
  subgraph A["Advanced"]
    direction TB
    A1["Import your online and tournament matches"] --> A2["Analyze them at 3-ply (bulk)"]
    A2 --> A3["My recurring mistakes:<br/>pick the costliest group"] --> A4["Practice the group,<br/>then play Coach or Competition"]
    A4 --> A5["Check the trend<br/>(Earlier → recent, PR chart)"]
  end
  subgraph P["Professional"]
    direction TB
    P1["Analyze key matches at 4-ply<br/>(5-ply with GNUbg)"] --> P2["Compare moves across XG, GNUbg,<br/>NeonGammon, TachiAI & PureTD"]
    P2 --> P3["All analyzed decisions:<br/>filter by score and cube"] --> P4["Build topic decks with tags;<br/>sync with Anki"]
    P4 --> P5["Transfer practice after 7–14 days"]
  end
  N ~~~ A ~~~ P
```

### Novice: learn by playing

1. Play short 3- or 5-point matches in **Tutor** mode. When a warning appears, choose **Try again** before revealing **Show solution**.
2. After each match, open **Study → Reports** and walk through *Decisions and attempts*.
3. Bookmark positions you want to remember and add them to a deck from **Positions** or **Analysis → Study cards**.
4. Spend five minutes a day in **Study → Overview → Review due cards**.
5. Look up unfamiliar terms in the [Glossary](#glossary) below.

### Advanced: find and fix your leaks

1. Import your online and tournament matches into a dedicated collection (for example *My Online Games*).
2. Set up your virtual profile and select it as **My player profile**. In **Player database**, open that virtual profile and click **Analyze unrated matches …**. [Set My player profile](library.md#set-my-player-profile)
3. Open **Study → My recurring mistakes**, prioritize the group with the highest *equity loss per 100 decisions*, and drill it.
4. Track progress via your PR chart in **Player database** and the *Earlier → recent* trend.
5. Open **Analysis → Cube** with **Inaccuracies only** to step through every cube mistake and compare take points against winning chances.

### Professional: precise preparation

1. Select **Displayed analysis** deliberately and use **Compare saved analyses** to check how deeper search alters PR and error counts.
2. Open **Compare moves** and sort by **|Δ|** to isolate engine disagreements, then run a [position rollout](analysis.md#position-rollouts) with NeonGammon, TachiAI, or PureTD.
3. Use **Positions → All analyzed decisions** with away-score and cube filters to assemble targeted drill sets.
4. Organize cards with hierarchical **topic tags** (`cube::take-point`), sync with Anki, and verify retention using **Transfer practice** after 7–14 days.
5. Use **Benchmark** and **Engine duels** to calibrate depths to your hardware and time budget.

---

## Keyboard reference

| Context | Shortcut | Action |
| --- | --- | --- |
| **Global (macOS)** | **⌘0**, **⌘1**–**⌘7** | Home, then Playing, Analysis, Study, Positions, Match database, Player database, Extras |
| | **⌘O** / **⌘⇧O** | Import match files / import folder |
| | **⌘N** / **⌘Enter** | Open New match / start match from setup |
| | **⌘K** / **⌘,** | Open command palette / Settings |
| | **⌘F** | Find (where a search field or report search is available) |
| **Header & tab rows** | **Left** / **Right**, **Home** / **End** | Previous/next tab, first/last tab |
| **Analysis** | **Left** / **Right** | Previous or next move (when no control is focused) |
| | **E** / **Shift+E** | Next or previous error in active review |
| **Candidate table & preview** | **Up** / **Down** | Previous or next candidate |
| | **Left** / **Right** | Switch board to *Initial* or *Final* |
| | **Enter** / **Space** | Preview selected move |
| **Resizable board divider** | **Left** / **Right** (+ **Shift**), **Home** / **End**, **Enter** | Resize board, jump to min/max width, reset to default width |
| **Playing** | **Enter** | Roll, confirm turn, or pass |
| | **Space** | Swap dice order before moving |
| | **D** | Offer double |
| | **H** | Request hint (unavailable in Competition) |
| | **Z** | Undo one unconfirmed checker step |
| | **Left** / **Right** | Show *Initial* or *Final* while reviewing move history |
| | **Escape** | Return from reviewed move to live game |
| **Practice & flashcards** | **N** / **D** / **T** / **P** | No double, Double, Take, Pass |
| | **Enter** | Check answer, then advance |
| | **A** | Show answer (self-assessment) |
| | **1**–**4** | Rate card: Again, Hard, Good, Easy |
| **Study reports** | **Left** / **Right**, **Escape** | Switch report tabs / return to archive |
| **Settings** | **Up** / **Down**, **Home** / **End** | Switch categories |
| **Dialogs & menus** | **Escape** | Close and return focus to triggering control |

Single-letter shortcuts apply to the active workspace and are ignored while typing in a text field. When a dialog button has keyboard focus, **Return** activates that button.

---

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| **Cannot open SQLite library** | Verify the file is on a connected local volume and no other NeonDojo process holds it. Use **File → Library File…** to open or create a library. |
| **Could not read `bootstrap.json`** | With malformed JSON, choose a library for this session using **File → Library File…**. NeonDojo preserves the file. Repair the JSON or restore file access, then select the library again to save your choice. |
| **GNUbg analyses or play fail** | Open **Settings → Engines → Check installation**. GNUbg requires its evaluation weights; Playing also requires GNUbg's embedded Python module. |
| **NeonGammon is unavailable or presets disabled** | NeonGammon uses weights bundled in `NeonDojo.app`. Reinstall the release app, or if building from source extract the NeonGammon 5.0.0 assets and rebuild ([NeonGammon setup](../neongammon-native.md#bundled-assets)). |
| **PureTD is unavailable** | PureTD needs `cubeful_money_768_768_512_256_256.bin`, `cubeless_prob5_768_768_512_256_256.bin`, and `bg_bearoff_c.bin` bundled in the app or pointed to by `NEONDOJO_PURETD_HOME` / `local-data/puretd` ([PureTD](../reference/settings.md#puretd)). |
| **TachiAI is unavailable** | Install BGBlitz in `/Applications/BGBlitz`, or set `NEONDOJO_BGBLITZ_HOME` before starting NeonDojo ([TachiAI](../reference/settings.md#tachiai)). |
| **Move shows `—` or `Not evaluated`** | The selected **Displayed analysis** does not cover that decision (for example, a partial game analysis or a dead-cube double left unevaluated by TachiAI/PureTD). Analyze the game under **Analysis options** or pick another saved analysis. |
| **No PR is shown** | Native PR requires a **complete** native GNUbg whole-match analysis. Partial, imported, NeonGammon, TachiAI, PureTD, or learning-aid bot matches do not produce a PR. |
| ***My recurring mistakes* is empty** | Check the selected player, database, minimum-loss cutoff, and *Only matches played without learning aids* toggle. Click **Analyze in Player database** to analyze unrated matches. |
| **Import rejected** | Check format rules and 16 MiB file limit under [Importing](library.md#importing). The error names the exact file and reason. |
| ***Apply* reports a settings conflict** | Another change saved newer settings. Note edits you want to keep, reload the latest settings, reapply, and click **Apply**. |
| **Engine work pauses during a benchmark** | Expected behavior — benchmarks claim exclusive engine access for accurate timing. Work resumes automatically when the benchmark finishes or is cancelled. |

---

## Glossary

| Term | Meaning |
| --- | --- |
| **Equity** | Expected value of a decision from the indicated player's perspective. In money play, `+1.000` at a 1-cube equals one point in expectation. Always check the unit beside the value when comparing analyses. |
| **Equity loss / normalized equity loss** | How much worse a play is than the engine's best choice. *Normalized* scales match-play values so they compare directly with money play (EMG). |
| **Error grades** | *Questionable*, *Error*, *Blunder*, and *Large Blunder*, set by your [error thresholds](settings-and-extras.md#error-grades). |
| **PR (Performance Rating)** | `500 × normalized equity loss per rated decision`. Lower is stronger; world-class play averages in the low single digits. Because GNUbg and XG count decisions differently, compare PR only within the same engine. |
| **Ply** | Search depth in XG numbering: **1-ply** is the direct neural-network evaluation, and each further ply searches one more roll ahead. GNUbg numbers the same levels one lower (`0-ply` = NeonDojo `1-ply`). |
| **Cubeful / cubeless** | Whether an evaluation accounts for future use of the doubling cube. |
| **MWC** | Match winning chances — the probability of winning the entire match. |
| **Take point** | The game-winning percentage where taking a double breaks even (25% in money play without gammons; score-dependent in match play via the Kazaross-XG2 table). |
| **Crawford game** | The first game after either player reaches 1-away from winning the match. Doubling is prohibited during the Crawford game. |
| **Jacoby rule** | In money play, gammons and backgammons count only if the cube has been turned. |
| **Position ID** | GNUbg's 14-character Base64 code identifying only the checker arrangement on the board. |
| **Match ID** | GNUbg's code capturing match context: match length, score, Crawford status, cube value/owner, dice, and player on roll. |
| **Displayed analysis** | The single saved analysis chosen for a match to drive Checker, Cube, Statistics, move colors, and new flashcards. |
| **Game plan** | NeonDojo's structural classification of each side: *Opening*, *Pure race*, *Racing (contact)*, *Attacking / blitz*, *Priming*, or *Anchoring*. |
| **FSRS** | Free Spaced Repetition Scheduler — the memory algorithm scheduling native flashcard reviews at 90% target retention. |
| **Pip count** | Total points a player's checkers must travel to bear off (checkers on the bar count 25 pips). |

---

[← Extras, Profiles & Settings](settings-and-extras.md) · [Overview](README.md)
