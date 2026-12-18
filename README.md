<h1 id="neondojo">
  <img src="assets/neondojo-banner.svg" alt="NeonDojo — Backgammon study + play" width="100%">
</h1>

**[Download NeonDojo 2.12.0](https://github.com/HendrikReh/neondojo/releases/tag/v2.12.0)** ·
[Player handbook](https://hendrikreh.github.io/neondojo/) ·
[Try the opening 3–1](#analyze-your-first-match) ·
[What’s new](CHANGELOG.md) ·
[Build from source](#native-macos-desktop-app-gpui) ·
[License](#license)

**NeonDojo is a backgammon study app for Mac.** Play a match, revisit a tough
checker play or cube decision, then practice it as a flashcard. You can try
two moves side by side and give your opponent the same roll on both boards.

**Apple Silicon · macOS 14 or later · English and German**

[![Tutor mode shows White’s legal plays for a 6–1 against NeonGammon](docs/user-guide/images/playing-match.webp)](docs/user-guide/images/playing-match.webp)

<a id="requirements"></a>

## Quick start

[Download the Apple Silicon ZIP](https://github.com/HendrikReh/neondojo/releases/download/v2.12.0/NeonDojo-2.12.0-3ac2c3c6c745-arm64.zip) · [SHA-256 checksums](https://github.com/HendrikReh/neondojo/releases/download/v2.12.0/SHA256SUMS)

NeonDojo 2.12.0 is signed with Developer ID and notarized by Apple.
Unzip it and move **NeonDojo.app** to **Applications** before opening it.
On first launch, keep **Standard** selected and click **Continue**.
The app includes NeonGammon and PureTD. You can play and analyze locally
without installing Python or downloading weights.

- **Play now.** [Start a Tutor match](docs/user-guide/playing.md#starting-a-match) and ask for help with a move.
- **Review a match.** Press **⌘O** to open your own file or [try the short lesson below](#analyze-your-first-match).
- **Set up a board.** [Enter a position](docs/user-guide/library.md#build-a-position-without-a-match) from a book or a pair of GNUbg IDs.
- **Return home.** Press **⌘0** from any workspace.

## Analyze your first match

**Can Black hit after White plays the opening 3–1?** Save
[first-game.sgf](https://hendrikreh.github.io/neondojo/user-guide/first-game.sgf)
to your Mac. If the file opens as text, use **Save Link As** and keep the `.sgf` extension.

1. Press **⌘O**, open `first-game.sgf` and select White’s **3–1** in the move history.
2. Open **Analysis options** beside **Analyze**. Choose **NeonGammon**, **2-ply** and **Entire match**, then click **Start**.
3. Choose the result in **Displayed analysis**. Under **Checker → Candidate moves**, choose **Arrows**. Select **Played** and click **Pin A**, then **Best** and **Pin B**.
4. Click **Explore**. Choose **2–4** and click **Evaluate roll** on each board.

[![The same 2–4 for Black after two different opening plays by White](docs/user-guide/images/analysis-explore.webp)](docs/user-guide/images/analysis-explore.webp)

On **A**, White played `13/10 6/5`. The checker on point 5 stands alone, so
Black can hit with `24/20*`. On **B**, `8/5 6/5` puts two checkers on point 5
and blocks the hit. It’s the same point seen from opposite sides of the board.

[Follow the illustrated lesson](docs/user-guide/README.md#your-first-decision) ·
[Compare the replies](docs/user-guide/analysis.md#trying-two-lines) ·
[Save the decision as a card](docs/user-guide/analysis.md#study-cards)

## Features

| What you want to do | Where to start |
| --- | --- |
| Play a match or a money session | [Playing](docs/user-guide/playing.md) covers Competition, Training, Coach, Tutor and Two Humans with manual dice. |
| Find out why a move lost equity | [Analysis](docs/user-guide/analysis.md) lets you compare engines, inspect all 36 dice outcomes and run checker or cube rollouts. |
| Review your own games | [Import](docs/user-guide/library.md#importing) MAT, text transcripts, XG, SGF, BGF or OGXM files. Search by player or find [similar positions](docs/user-guide/library.md#similar-positions). |
| Practice recurring mistakes | [Study](docs/user-guide/study.md) schedules reviews with FSRS. Share `.ndeck` decks, import Anki `.apkg` or `.colpkg` files, or sync with AnkiConnect. |
| Track your progress | [Stats and Insights](docs/user-guide/library.md#stats-and-insights) show trends by player. [Worked examples](docs/user-guide/reading-results.md) explain ratings, luck and uncertainty. |

### Choose an engine

You can choose different engines for analysis and play. The footer shows
availability. **NeonDojo → About NeonDojo** shows installed versions.

| Engine | Analysis | Play |
| --- | --- | --- |
| **NeonGammon** · built in, default | 1–4 ply, checker and cube rollouts | 1–2 ply, 2-ply + Top-2 or four difficulty presets |
| **PureTD** · built in | Up to 3-ply checker and 4-ply cube, variance-reduced rollouts | 1–3 ply |
| **GNU Backgammon** · optional | 1–5 ply | 1–3 ply, requires GNUbg’s embedded Python |

NeonDojo counts a raw network evaluation as **1-ply**. For GNUbg, use
**Settings → Engines → Check installation** to verify the executable and weights.
[Engine settings and depth conventions](docs/reference/settings.md#engine-capabilities-at-a-glance)

## Configuration

### Library storage

Matches, analyses, notes and study history live in
`~/Library/Application Support/NeonDojo/library.sqlite3` by default.
Choose **File → Library File…** to switch libraries or create one for practice.
When upgrading an older library, choose **Upgrade and Open Copy…** to keep
the original usable in earlier versions. **Upgrade and Open** saves a snapshot
beside the original before upgrading it in place.
[Back up or restore a library](docs/reference/extras.md#database-backup)

### Board artwork and appearance

Mix surfaces, checkers, dice and cubes under **Settings → Board**.
Use **Save theme…** to keep a combination or **Import theme ZIPs…** for
BGBlitz artwork. [Board and interface themes](docs/reference/settings.md#board-artwork)

### Optional AI assessments

In a point-match report, **Create AI assessment** offers **Quick review**,
**Match coach** and **Practice plan**. Choosing a prompt sends a request to
the provider configured under **Settings → AI provider**. Reopening a saved
result sends no new request. [What data is shared](docs/reference/study.md#ai-assessment)

### Supported desktop resolutions

The app supports 1710×1112, 1920×1080, 2560×1440, 2560×1664, 3008×1692,
3360×1890 and 3840×2160 logical points, including macOS scaled sizes.
[Window size](docs/reference/settings.md#window-size)

## Native macOS desktop app (GPUI)

The native GPUI app runs its Rust backend and SQLite library in process.
For a source build, install Rust and Xcode with the Metal toolchain
(`xcrun -f metal`). From the repository root, prepare the dependencies once.

1. Place [PureTD v0.1.6](https://github.com/HendrikReh/puretd/releases/tag/v0.1.6) at `../puretd`. Both the backend and the NeonGammon engine require its Rust crates at the [pinned revision](tools/puretd/revision).
2. [Extract the verified NeonGammon 5.0.0 wheel](docs/neongammon-native.md#download-and-extract-the-verified-wheel) under `local-data/`.
3. To include PureTD at runtime, place its [exported assets and license](docs/reference/settings.md#puretd) in `local-data/puretd/` or set `NEONDOJO_PURETD_HOME`.

```sh
./tools/build_local_desktop.sh --locked
open target/local-desktop/NeonDojo.app
```

When rebuilding a running app, use `./tools/build_local_desktop.sh --restart --locked`
to quit it before replacing the signed bundle. For a debug launch, use
`cargo run --locked -p neondojo-desktop`. Pass `--main-library <path>`
to the executable to select a library for one launch.

Local builds open [Choose Library](docs/reference/library.md#choosing-a-library)
with the development library selected. Use **Open a Copy…** to test with your
matches while keeping the main library usable in the installed app. A launch
with `--main-library` skips the selector and can upgrade the named file.
Use a disposable path for automated tests.

### Environment variables

The [desktop startup code](crates/neondojo-desktop/src/app_context.rs) reads
`bootstrap.json` and `.env` in `~/Library/Application Support/NeonDojo/`.
Development launches can also use a checkout `.env`.

| Variable | Use |
| --- | --- |
| `NEONDOJO_NEONGAMMON_ASSETS` | Override the bundled Stage 11R networks and one-sided bearoff database. |
| `NEONDOJO_NEONGAMMON_MODEL` | Default to `stage11r` or opt into `stage12` at launch for new profiles. Saved jobs and sessions keep their original model. |
| `NEONDOJO_PURETD_HOME` | Point to the two 5L-Wide networks and `bg_bearoff_c.bin`. |
| `GNUBG_BIN` | Set a fallback GNUbg executable until a path is saved in Settings. |
| `NEONDOJO_ANKI_CONNECT_KEY` | Provide the local AnkiConnect key if required. |
| `OPENAI_API_KEY`<br>`NEONDOJO_ASSESSMENT_MODEL`<br>`NEONDOJO_ASSESSMENT_REASONING_EFFORT` | Supply fallback [AI provider settings](docs/reference/settings.md#ai-provider). |

### Try NeonGammon Stage 12 from source

**Stage 11R is the default.** [Stage 12](docs/neongammon-native.md#experimental-stage-12)
combines PureTD’s networks and bearoff table with NeonGammon’s Snake specialist,
search and cube rules. Selecting **PureTD** still runs the separate PureTD engine.

Build with both sets of assets. Open [Stage12.command](tools/neongammon/Stage12.command)
in Finder, select **NeonGammon** and look for `5.0.0+stage12.1` in **About NeonDojo**.
The launcher stores temporary settings and a disposable library in
`target/stage12/preview`. Cleaning `target/` removes both. Open the app normally
to return to Stage 11R.

### NeonGammonSuite training

[PureTD](https://hendrikreh.github.io/puretd/) trains the networks.
[NeonGammon](https://hendrikreh.github.io/neongammon/) supplies the reference
engine and specialists. NeonDojo validates their combined behavior in play and analysis.
Use the [shared experiment register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md)
and [reserve the Mac](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md#reserve-the-mac)
before a heavy run.

The [independent checker benchmark](docs/neongammon-native.md#stage-121-independent-checker-benchmark)
reports **0.670 PR** for Stage 12.1 (95% interval 0.629–0.712) on 31,365 raw
1-ply decisions from 800 games. GNUbg scored each legal play at its native
2-ply. The sample contained no Snake positions.
See the [specialist tests](docs/neongammon-native.md#stage-122-contact-experiment),
[contact and Snake studies](docs/development/stage126.md) and
[centered Jacoby cube experiments](docs/development/stage12-centered.md)
for those separate questions.

<a id="start-by-role"></a>

## Documentation

- **Players** · [Illustrated handbook](https://hendrikreh.github.io/neondojo/) · [Shortcuts and help](docs/user-guide/reference-and-help.md) · [Feature reference](docs/index.md#feature-reference)
- **Testers** · [Manual checks](docs/testing/README.md) · [Automated tests and packaging](docs/development/testing.md) · [Import checks](docs/import-corpus-results.md)
- **Developers** · [Architecture and storage](docs/development/architecture.md) · [Backend API](docs/development/api.md) · [Native engine](docs/neongammon-native.md) · [Contributor guidance](AGENTS.md)
- **Researchers** · [Suite knowledge base](knowledge/index.md) · [Engine duels](docs/engine-duel-cpu-budget.md) · [Stage 12 protocol](docs/neongammon-native.md#reproduce-the-stage-12-comparison)

## License

The [NeonDojo Noncommercial License 1.1](LICENSE) permits personal study, free unpaid instruction, and noncommercial modification and sharing.

You may not use NeonDojo to create materials for sale or paid access, including training decks, position analyses, diagrams, slides, or recordings. This applies even if someone else sells them. You also may not use NeonDojo to prepare or deliver paid lectures, coaching, or training sessions, even if you only use the app during preparation.

Separately licensed components retain their own terms, including the [MPL-2.0](backend/licenses/MPL-2.0.txt) engine code.
