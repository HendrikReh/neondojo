# Changelog

All notable changes to NeonDojo are recorded in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/). Each release is tagged as `v<version>` matching the Rust workspace packages. The app asks before upgrading a library and saves a snapshot before applying migrations.

NeonDojo 1.0.0 is the first release under this name; BG Tutor 0.1.0 to 0.3.0 are its predecessors. From 1.0.0 on, a new major version marks changes that require user action: library or backup formats that are not migrated automatically, renamed or removed configuration such as environment variables, removed interfaces, or dropped engine support. New backward-compatible features raise the minor version, and fixes raise the patch version.

## [Unreleased]

### Added

- **Cancel an AI assessment.** A queued or running assessment under **Study → Reports** now has a **Cancel assessment** button. It stops the request at once, and you can start the same prompt again later. [AI assessment](docs/reference/study.md#ai-assessment)

### Changed

- **One list of mistakes.** The left side of **Analysis** now shows what went wrong in the whole match: every checker and cube mistake with its cost, game, move and player, **By cost** or **In order**. **E** and **⇧E** follow exactly this list, and a match opens at its costliest mistake. **All moves of game N** switches to the moves of one game. A number in **Statistics** limits the list to the mistakes it counts. The list replaces the grade filter, **Loss timeline**, **Review errors** with **Mark reviewed** and **Skip**, **Focus**, **Compact history** and the error arrows above the board. [Finding the mistakes](docs/reference/analysis.md#finding-the-mistakes)
- **One answer on the right.** **Checker** and **Cube** in **Analysis** are now one tab, **Review**. It names the better move, what the played one cost, the chances of both, up to two board facts for the better move and one for the played move, and two other moves. **All N moves** opens the full table with units, probabilities, pins and rollouts. Its rows repeat the search depth only when the depths differ, so the loss fits in the smallest window. **Engine data** holds **Compare moves**, **Dice equity**, **Game rolls**, **Recalculate position**, the opening book, the game plan and the IDs. **Test yourself** hides the answer in the same place. **Cube decision before this roll** opens a double that was rightly skipped. The list, the answer and the board caption now write a play the same way. **⌥1**–**⌥3** now switch **Review**, **Statistics** and **Notes**. [Reading the answer](docs/reference/analysis.md#reading-the-answer)
- **Add to deck, then the next mistake.** **Review** in **Analysis** has one filled button. **Add to “[deck]”** (**D**) saves the checker play or the cube decision, and the same button then leads to the **Next mistake**. **Undo** takes a card that was just added out of the deck again. The **Study cards** tab is gone. Choosing and creating decks, adding all errors of a match and the suggestions are under **Match → Collect cards…**. [Candidate comparison and decision review](docs/reference/analysis.md#candidate-comparison-and-decision-review)
- **A quiet board.** Above the board in **Analysis**, one sentence says who has to decide what, followed by game, move and score. Below it are **Position** (**1**), **Played** (**2**) and **Best** (**3**), the name of the move shown, and arrows through the mistakes with **2 of 15**. **Save position**, **Edit position…**, **Find a position** and **Copy GNUbg Position ID** are now in the **Match** menu. **[**, **]**, **V** and **Space** work as before. The score situation is in **Engine data**. This replaces the toolbar above the board, **Initial**, **Arrows** and **Final** with **Reset preview**, the second **Played** and **Best** on the right and the score badges. [Preview a move](docs/reference/analysis.md#preview-a-move)
- **One header row.** The top of **Analysis** now has the players, the result, **Review**, **Statistics** and **Notes** in one row, and one menu, **Match**. It holds **Match details…**, **Displayed analysis…**, **Analyze…** or **Analyze again…**, **Test yourself**, **Collect cards…**, **Study report**, the tools for the position, **Import match…** and **Export match…**. The date, the event, the PR of both players and the links to their profiles are under **Match details…**. A running analysis is one thin line with **Cancel**. **Import match…** opens the file dialog and keeps the open match on screen. [Analysis workspace](docs/reference/analysis.md#analysis-workspace)
- **Local models get the time they need.** Assessments by a model on this Mac no longer stop after 10 minutes. Remote providers keep that limit. If NeonDojo closes during an assessment, the job shows as interrupted about a minute later instead of after 11 minutes. [AI assessment](docs/reference/study.md#ai-assessment)
- **PureTD 0.1.8.** NeonDojo builds with the PureTD 0.1.8 crates. The engine, both 5L-Wide networks and the bearoff table are unchanged from 0.1.7, so profiles saved with 0.1.7 stay usable and analysis results stay the same. [PureTD](docs/reference/settings.md#puretd)
- **Trapped checkers in AI assessments.** The base prompt now tells the model to call opposing checkers trapped only behind a prime of five or six points. Before, it described every checker behind a block of two or more points as trapped. [Prompt pipeline](docs/development/ai-assessment-prompt-pipeline.md)

### Fixed

- **AI reports survive a mismatched example.** NeonDojo discarded a whole AI assessment when one topic, such as **Anchor**, cited a position that was not tagged with that topic. Now the topic only loses that reference. Reports that cite positions that do not exist are still rejected. [AI assessment](docs/reference/study.md#ai-assessment)
- **Flashcards after switching libraries.** If the deck you last selected is not in the library you open, **Flashcards & Anki** now shows **All flashcards**. Before, the card list only showed **Not found**. [Find and preview cards](docs/reference/study.md#find-and-preview-cards)
- **Board and answer show the same decision.** The right side of **Analysis** always rates the decision on the board. Before, leaving **Cube** for **Checker** kept the cube decision on the board while the table rated the checker play. [Reading the answer](docs/reference/analysis.md#reading-the-answer)
- **Unknown mistakes are no longer shown as zero.** **Analysis** now says when a match is **Not analyzed**, when its mistakes are still loading and when they could not be loaded. A count from an incomplete analysis is marked **Partial**. [Finding the mistakes](docs/reference/analysis.md#finding-the-mistakes)
- **No empty screen between games.** Opening a decision in another game keeps the current one on screen until the list, the board and the evaluation of the next one can change together.
- **Move numbers of cube decisions.** A double, take or pass in the list of moves now has the number of the move it belongs to instead of an internal count.
- **Game plan and game rolls.** In a small window, **Engine data** now shows the game plan of both players in full. In German, **Game rolls** names the expected number of rolls in German and with a decimal comma.
- **Keyboard focus you can see.** With **Tab**, the rows in the move list of **Analysis** now show which one has the focus. In switches such as **EMG** / **MWC**, the option with the focus stays readable. Before, it turned into a plain colored block.
- **The sort arrow no longer closes NeonDojo.** In **Match database**, clicking the small arrow in a column heading ended the app. It now sorts the column and reverses the order on the next click, like the heading itself. [Match table](docs/reference/library.md#table-and-metadata)
- **One sort button per column.** In **Match database**, VoiceOver found two buttons in every sortable column heading, and the one for the arrow was announced in English in the German app. The arrow is now part of the heading button, which has a German label. [Match table](docs/reference/library.md#table-and-metadata)

## [3.1.2] - 2026-12-23

### Changed

- **Claude Sonnet 5.6.** The Claude quick preset under **Settings → AI provider** and the default for `ANTHROPIC_API_KEY` now use `claude-sonnet-5-6` instead of `claude-sonnet-5-5`. A saved provider keeps its model until you choose the preset again. [AI provider](docs/reference/settings.md#ai-provider)

### Fixed

- **The move list follows the selected play.** In **Analysis**, stepping through **Review errors**, continuing a match or opening another game now scrolls the move list to the selected play. For a skipped double it shows the play the decision belongs to.
- **The Cube tab follows to another game.** After **Review errors** opened a cube decision, the **Cube** tab kept listing that game when you switched to another one. A list limited to one game now moves along with the open game. **All games in this analysis** stays as it is.

## [3.1.1] - 2026-12-23

### Fixed

- **Back to the checker move after reopening a match.** Continuing an analysis on a double, take, pass or skipped double, or opening one from the error review, left the button without effect and the **Checker** tab empty. Both now show the play that belongs to the decision.

## [3.1.0] - 2026-12-23

### Added

- **AI assessments on this Mac or with Claude.** **Settings → AI provider** has quick presets for OpenAI `gpt-6.2-sol`, Claude Sonnet 5.5 through Anthropic's Messages API, and a local oMLX server. A local server may use plain `http://` and needs no API key. [AI provider](docs/reference/settings.md#ai-provider)
- **Checked facts in every assessment.** NeonDojo computes the position and match facts itself and puts fixed grounding rules before every prompt, including your own. **Show base prompt** displays the rules. [AI assessment](docs/reference/study.md#ai-assessment)

### Changed

- **Clearer controls.** Main actions, secondary actions, links, switches and single choices look the same in every workspace. In **Analysis**, the tabs stay in place and the timeline, error review and self-test appear in their own row only while they are on. **Mixed errors** is now **Review errors**. Study, Positions and Players label their filters. [Analysis](docs/reference/analysis.md)
- **Default AI provider.** Without saved provider settings or a key in the environment, assessments go to a local oMLX server instead of asking for an OpenAI key. If both `ANTHROPIC_API_KEY` and `OPENAI_API_KEY` are set in the environment, Anthropic is used. Settings saved in the app take precedence. [AI provider](docs/reference/settings.md#ai-provider)
- **PureTD 0.1.7.** NeonDojo builds with the PureTD 0.1.7 crates. Both 5L-Wide networks and the bearoff table are unchanged from 0.1.6, so profiles saved with 0.1.6 stay usable. The faster money search in 0.1.7 covers a cube mode that NeonDojo does not use. [PureTD](docs/reference/settings.md#puretd)

### Fixed

- **Work saved for NeonGammon 5.0.0.** Unfinished matches, analyses and rollouts from NeonDojo 2.x now explain why they cannot continue and what to do, instead of showing `Unsupported NeonGammon package version`.
- **PureTD feedback in money games.** Live feedback at 3-ply failed for some money plays. It now evaluates all legal plays together, which is also faster in match play.
- **TachiAI after a double.** A position with a turned cube is no longer treated as the Crawford game.
- **Switching analyses.** The move list shows the error grades of the analysis you switched to.
- **Dialogs after an interrupted task.** They no longer stay locked, and actions that ended without a message now show an error.
- **Board thumbnails.** Position suggestions show the whole board in your board theme.
- **My player profile.** **Study** and **Positions → All analyzed decisions** follow a changed profile without a restart. **Add member** shows the site of players who share a name.
- **Two Humans games.** The status line names the player who doubled.
- **Move notes.** The dialog opens at the selected decision. In small windows, the comment, its buttons and the **Move notes** button stay in view.
- **Switching to Competition before your first decision.** A bot match that starts in Coach, Training or Tutor now counts as **Unassisted** when you switch it to **Competition** before your first move, cube decision or hint. It used to stay **Assisted · unrated** and never counted toward PR. Matches with manual dice, and matches already saved as assisted, are unchanged. [Playing feedback modes](docs/reference/playing.md#playing-feedback-modes)
- **About while choosing a profile.** **NeonDojo → About NeonDojo** opens while **Choose a profile** is showing at launch. Closing it returns to the profile choice. [Configuration profiles](docs/reference/settings.md#configuration-profiles)
- **Notes on cube decisions.** With a cube decision selected, **Notes → Position** showed and saved the note of an earlier checker move. It now uses the note of the selected double, take or pass. A skipped double shares the note of the checker play after it, and **Move notes** opens there. [Tags and comments](docs/reference/analysis.md#tags-and-comments)
- **PureTD money reviews.** A money play outside PureTD's 3-ply shortlist is now valued with the same reply search as the best plays, so its equity loss is consistent. New reviews and practice answers can differ slightly from saved ones.
- **Interrupted tasks.** When a background task stops before it answers, every view now shows the same message in the app language instead of an English technical text.
- **Candidate moves after a cube decision.** Selecting a double, take or pass and then opening **Checker** could list the candidates of a play selected earlier, and kept them for the play shown. The tab now loads that play's own candidates. Saved analyses were not affected.

### Removed

- **Retired Stage 12 research tools.** Removed the 47 Stage 12, Snake and suite scripts from `tools/neongammon/` and their 17 `tools/test_*.py` files. They built example binaries that 3.0.0 no longer has. Run them from a checkout of `v2.12.0`. [Experimental Stage 12](docs/neongammon-native.md#experimental-stage-12)

## [3.0.0] - 2026-12-19

### Changed

- **NeonGammon 6.0.0 (Stage 13 / DCFN v6.3).** Replaced the in-process NeonGammon 5.0.0 (`stage11r` and experimental Stage 12) Rust port with NeonGammon 6.0.0's unified direct-cubeful **Stage 13** C++ engine (`models/sl_s13_cubeful.dcfn`, SHA-256 verified), linked directly from the pinned sibling `HendrikReh/neongammon` checkout (`tools/neongammon/revision`) with zero Python or runtime bearoff-database dependencies. [NeonGammon](docs/neongammon-native.md)
- **Apple Silicon M2 or later required (breaking change for M1).** NeonGammon 6.0.0 compiles its INT8/FP16 inference kernels for `ARMv8.6-A` (`i8mm`), which is unavailable on Apple M1 (`ARMv8.5-A`). NeonDojo checks CPU support (`hw.optional.arm.FEAT_I8MM`) at runtime and reports a clear error on unsupported CPUs instead of crashing. Apple M1 users should stay on NeonDojo 2.12.0.
- **Stage 13 everywhere.** New analysis profiles, live play, cubeless money duels, dice luck (`neongammon_6.0.0_1ply_v1`), local checker/cube rollouts, and matches longer than 25-away (via Stage 13's analytic match equity table) all use Stage 13.
- **Recalibrated NeonGammon difficulty presets.** Updated `DifficultyPolicy` parameters and 5-point chooser estimates for Stage 13 (`Beginner` ≈ 25.8 PR, `Casual` ≈ 15.9 PR, `Intermediate` ≈ 7.6 PR, `Full Strength` ≈ 0.3 PR). [NeonGammon difficulty presets](docs/reference/playing.md#neongammon-difficulty-presets)

### Removed

- **Retired Stage 11R and experimental Stage 12.** Removed the Stage 11R Rust port, `NEONDOJO_NEONGAMMON_MODEL`, `NEONDOJO_SNAKE_V*_WEIGHTS`, `tools/neongammon/Stage12.command`, and the 5.0.0/4.1.0 fixture generators and archives.
- **No resume of NeonGammon work saved by 2.12.0 (breaking change).** Unfinished NeonGammon bot matches, analysis jobs, rollouts and engine duels saved by NeonDojo 2.12.0 or earlier pin NeonGammon 5.0.0 and fail with `Unsupported NeonGammon package version`. Finish them in 2.12.0 before upgrading, or start them again in 3.0.0.

## [2.12.0] - 2026-12-18

### Added

- **Choose Library.** Open **File → Library File…** to see each library’s path, schema version and whether another process is using it. **Open a Copy…** creates a verified, independent copy, including changes already saved in an open library. Builds outside the Applications folders start with **Development library** selected and can remember a choice for each build. [Choosing a library](docs/reference/library.md#choosing-a-library)
- **Player comparisons.** Choose **Shared matches** in a player profile to compare analysis profiles on the same matches. With **XG-style** performance ratings, **Only common decisions** narrows the comparison to checker plays and cube decisions that every selected profile counts. **Link XG folder…** adds ratings from matching XG files. [Player database](docs/reference/library.md#player-database)
- **Performance ratings.** Switch between **Classic** and **XG-style** in **Settings → Analysis → PR calculation**. NeonDojo recalculates ratings from saved evaluations. Classic remains the default. [PR calculation](docs/reference/settings.md#pr-calculation)
- **Sounds.** Preview the original dice and checker sounds or ten alternative pairs in **Settings → Sounds**. [Sound settings](docs/reference/settings.md#sounds)

### Changed

- **Library schema 21.** NeonDojo asks before upgrading a library in the app. **Upgrade and Open** saves a snapshot beside the library before updating it. **NeonDojo 2.11.0 cannot open a schema 21 library.** Choose **Upgrade and Open Copy…** to keep using the original in 2.11.0. Automated launches with `--main-library` still permit upgrades without prompting. [Database backup](docs/reference/extras.md#database-backup)
- **Engine availability.** Play, import matches and calculate performance ratings without installing GNU Backgammon. The footer shows available engines.

### Fixed

- **PureTD match analysis** evaluates the played move and the best move at the same depth.
- **XG imports and player profiles** use the cube depth recorded for each evaluation, including 2-ply decisions in a match analyzed at a requested depth of 3-ply.

## [2.11.0] - 2026-12-14

### Added

- **AI assessments.** Choose **Quick review**, **Match coach** or **Practice plan** for the same point-match report. Save one assessment per prompt, report version and language. Switch between saved results without sending another request. Edit, rename or duplicate prompts in **Settings → AI provider**. All profiles on this Mac share the prompt library. [AI assessment](docs/reference/study.md#ai-assessment)
- **Player database.** Pin favorites, revisit recent profiles, preview merges and compare your PR with your opponent’s. Filter Stats and Insights by analysis profile, choose a rolling average of 5, 10, 25 or 50 rated points, and export the sorted match list or displayed report to CSV. [Player database](docs/reference/library.md#player-database)
- **Analysis.** The loss timeline lists each checker or cube decision in match order. Filter it by player independently of move history. Click a row to open the position. Candidate tooltips explain EMG and match-winning chance with examples.

### Changed

- **Library schema v20.** Opening a v2.10.1 library writes a `NeonDojo-before-v18-to-v20-….neondojo-sqlite` snapshot beside the library before upgrading it. Queued assessments retain their instructions. Results without prompt names appear as **Earlier assessment**. To return to v2.10.1, open a separate copy of the snapshot. Older versions cannot open the upgraded library. [Database backup](docs/reference/extras.md#database-backup)
- **PureTD 0.1.6** batches match evaluations on Apple Silicon. Both 5L-Wide networks and the bearoff table are unchanged from 0.1.5. Existing profiles still require matching files. Restart a job if it reports changed weights. [PureTD](docs/reference/settings.md#puretd)
- **Handbook.** Start with a [playable opening 3–1](docs/user-guide/README.md#your-first-decision), follow the illustrated workflows and work through [examples of ratings, equity and uncertainty](docs/user-guide/reading-results.md). Publishing an unchanged handbook no longer triggers another deployment.

### Fixed

- **Analysis** refreshes saved engine comparisons and active jobs when you return to a match. Board drags release correctly and the selected move keeps its full outline. The match list shows import warnings after analysis status.
- **Player reports** apply the selected analysis profile before grouping trend points, keep the same figures in CSV exports and preserve manual PRs in merge previews. Returning to a profile restores its match range and scroll position.
- **Study** keeps forecast bars clear of review counts and flashcard tags inside their row. Assessment submissions survive refreshes and the report archive reflects saved results.
- **Engine status.** Reopening a window after ⌘W rechecks engine availability so the footer reflects the active library.
- **Packaged engines.** If the NeonGammon directory is missing, a release build reports it unavailable even on the build Mac. The verified NeonGammon 5.0.0 source and models are unchanged.

## [2.10.1] - 2026-12-14

### Fixed

- **Positions** stays responsive when selecting an analyzed checker decision. The preview follows the selected row.
- **Flashcard review** uses the grading engine’s best move for the grade, arrows and explanation, including when a saved solution differs.
- **Analysis** refreshes the time estimate as work starts between games. GNUbg availability checks update the footer and block starting analysis with a missing executable. Dead cubes no longer offer a rollout in the menu or command palette.
- **Study cards** refreshes suggestions when the displayed analysis changes. Evaluated standalone cube decisions can be added directly to a deck.
- **Recurring mistakes** responds to **View → Reset Pane Widths** during practice.
- **Library and export** show localized descriptions for the built-in Unsorted database, list all accepted date formats and keep the duplicate and Anki export explanations readable in smaller windows.
- **Startup recovery** can open a chosen library for the current session while preserving a malformed `bootstrap.json` for repair.

## [2.10.0] - 2026-12-14

### Added

- **Match review queue.** Mark matches **New**, **Reviewing**, **Reviewed** or **Revisit** and save a filtered collection to return to the queue. Existing matches start as **New**. [Match databases](docs/reference/library.md#match-databases)
- **Window size presets and custom limits.** Choose per-Mac window size presets or enter a **Maximum width** and **Maximum height** under **Settings → Appearance → Window size**, preserving zoomed frames and window placement across limit changes, fullscreen, and relaunch. [Window size](docs/reference/settings.md#window-size)
- **Expanded Player Stats and Insights.** Redesigned **Player database** with a bento **Stats** layout, interactive charts and PR trend, sticky headers, split **Insights** inspector, separate **Bearoff** tactical theme, cube bias and threshold analytics, and cross-workspace routing. [Stats and Insights](docs/reference/library.md#stats-and-insights)

### Changed

- **Library schema v18.** On first open of a 2.9.0 library, NeonDojo writes a `NeonDojo-before-v16-to-v18-….neondojo-sqlite` snapshot beside it, then applies both migrations. Schema v17 rebuilds `decision_index` on next use for the **Bearoff** theme and refined coach's notes. Schema v18 stores match review states. To return to 2.9.0, open a separate copy of the snapshot. The older app cannot open an upgraded library. [Database backup](docs/reference/extras.md#database-backup)
- **PureTD 0.1.5 with the 5L-Wide match-play network (`3084f468`).** Match play, cubeless analysis, and money outcome probabilities now use PureTD's 5L-Wide `cubeless_prob5_768_768_512_256_256.bin` network alongside the 5L-Wide cubeful money network (`20510cbd`). Saved results keep their recorded engine. Restart jobs that report changed weights after the switch from the earlier 4L match network. [PureTD](docs/reference/settings.md#puretd)
- **Four-workspace UX upgrades.** Upgraded **Analysis** (cube and candidate comparison, tactical themes, luck, gammon values and MWC), **Study & Recurring Mistakes** (match context, Flashcards, Inspector, FSRS), **Positions / Decision Search / Similar Positions / Editor**, and **Match Database / Library** (Engine Duels, filters, queue, Inspector), with synced reference and user-guide documentation. [Analysis workspace](docs/reference/analysis.md#analysis-workspace) · [Study](docs/reference/study.md#study) · [Match databases](docs/reference/library.md#match-databases)
- **SQLite, Study, and Play responsiveness.** Prioritized interactive SQLite writes ahead of background imports and checkpoints, moved match replay and Anki card preparation off the SQLite writer, replaced history scans with indexed queries for decision lookup, review streaks, deck counts, and Study queues (streaming only due Anki cards into preset ranking), and shared immutable review handles between Study and Play.

### Fixed

- **NeonGammon source link.** About NeonDojo now links to the [v5.0.0 tag commit](https://github.com/HendrikReh/neongammon/commit/4433ebe17ac9bf73a24a20a964ca0ec5c3d98d2f). The bundled models are unchanged.
- **Analysis navigation, Study scoring, and saved filters.** Fixed post-Crawford successor equity and net luck handling, ordered checker and cube decision stepping, Study target preservation and saved filter isolation, and the `player-insights.luck` i18n key in Analysis Statistics.

## [2.9.0] - 2026-12-12

### Added

- **Player Stats and Insights.** A profile in **Player database** has **Profile**, **Stats** and **Insights** tabs. **Stats** shows the record, PR over time, results and loss rates by match length, rivals, dice and the luck of each match, calculated with NeonGammon and kept in the library. **Insights** compares the player's equity loss with their opponents' by game plan, cube decision, checker theme and coach's note, ranks strengths and weaknesses, and opens the largest errors of a group for practice. Another profile can be overlaid for comparison. [Stats and Insights](docs/reference/library.md#stats-and-insights)

### Changed

- **Library schema v16.** On first open, NeonDojo 2.9.0 upgrades the library to schema v16 after writing a `NeonDojo-before-v15-to-v16-….neondojo-sqlite` snapshot beside it. NeonDojo 2.8.0 cannot open the upgraded library; to reopen it with 2.8.0, open a separate copy of that snapshot. [Database backup](docs/reference/extras.md#database-backup)
- **Player database.** The PR charts moved to **Stats**, and **Rivals** there replaces the opponent table of the current match page. Opening a library rebuilds its decision index once to add the checker themes.
- **Play scoreboard.** In **Play**, a scoreboard between the player cards shows both scores on large tiles around the match length, the points each player still needs, the game number, and the Crawford or post-Crawford game. Money games count points won. The player cards no longer repeat the score. [Playing feedback modes](docs/reference/playing.md#playing-feedback-modes)
- **Collapsible move history.** **Collapse move history** shrinks the **Play** move history to a slim rail with the move count, so the board gets the freed width. NeonDojo remembers the choice. [Playing feedback modes](docs/reference/playing.md#playing-feedback-modes)
- **PureTD 0.1.4 with the 5L-Wide money network.** PureTD runs on release 0.1.4, and cubeful money play and analysis use its wider 5L-Wide network (`20510cbd`). Match play keeps the 5-outcome cubeless network. Saved results keep their recorded engine. Work started on the earlier network, such as an unfinished analysis job, stops with a message that the PureTD weights changed; start it again. [PureTD](docs/reference/settings.md#puretd)
- **User guide screenshots.** The user guide shows the current app with the **Ocean** interface in **Dark** mode and the **Pelagic** board.

## [2.8.0] - 2026-12-12

### Added

- **Miami board.** Choose **Miami** in **Settings → Board** for a turquoise wood cabinet, coral-pink playing surface, butter-yellow and seafoam points, and ivory and cobalt marble checkers. [Board artwork](docs/reference/settings.md#board-artwork)

### Fixed

- **Board visibility during cube decisions.** When an opponent doubles in **Play**, the lighter backdrop lets you inspect the position before taking or passing. [Rolls, checker moves, and the cube](docs/reference/playing.md#rolls-checker-moves-and-the-cube)

## [2.7.0] - 2026-12-11

### Added

- **Player profile aliases and membership.** A player profile shows each alias with its platform. A virtual profile lists its included players with their aliases underneath. **Settings → General → My player profile** previews that membership before you click **Apply**. The handbook walks through a player with one NeonDojo alias and the same handle on two online platforms. [Player profiles and aliases](docs/user-guide/library.md#aliases-merges-and-virtual-profiles)

### Changed

- **Analysis status colors.** The **Match database** distinguishes **Completed**, **Imported**, **Not analysed**, and failed jobs by color. A failed batch job takes priority in the status column. [Match table](docs/reference/library.md#table-and-metadata)
- **Close, quit, and unsaved notes.** Confirmation and recovered-note dialogs use the NeonDojo theme and support Enter and Escape. Unsaved notes can be saved before exit or copied out after restoring a library. [Analysis notes](docs/reference/analysis.md#tags-and-comments)
- **Board theme imports.** The button in **Settings → Board** is called **Import theme ZIPs…**. [Board artwork](docs/reference/settings.md#board-artwork)

### Fixed

- **Exit confirmation during busy dialogs.** A backup restore retains its active dialog while the library is being restored. A pending quit confirmation can appear after the operation finishes. [Database backup](docs/reference/extras.md#database-backup)

## [2.6.1] - 2026-12-11

### Fixed

- **Older profiles load at startup.** The **Choose a profile** dialog now opens when a saved configuration profile predates **2-ply + Top-2**. The missing setting defaults to off and the profile keeps its other settings. [Configuration profiles](docs/reference/settings.md#configuration-profiles)

## [2.6.0] - 2026-12-10

### Added

- **Player profile details.** **Edit profile** in **Player database** stores a country (chosen by name or three-letter code and shown as a flag in the directory), a year of birth, a manually entered **Profile PR**, a comment and tags. Merging two profiles keeps the retained profile's values, fills its blank fields from the absorbed profile and combines both sets of tags. Existing libraries are migrated when they are opened. [Player database](docs/reference/library.md#player-database)
- **Year-only match dates.** **Played on** in **Edit match details** accepts a four-digit year such as `1998` as well as a full date. A match with only a year appears in every played-date range that overlaps that year. [Table and metadata](docs/reference/library.md#table-and-metadata)

### Changed

- **Profile choice at every launch.** NeonDojo opens **Choose a profile** before the workspace becomes usable, with the last-used configuration profile preselected. Confirm with **Continue**, switch to another profile, create a named profile from NeonDojo's defaults with **Create profile…**, or choose **Quit NeonDojo**. [Configuration profiles](docs/reference/settings.md#configuration-profiles)
- **Shared tag editor in Match database.** **Edit match details** uses the same searchable tag cloud as **Edit position tags**, with **Clear tags** to empty the field. **Tags** in the selection toolbar edits tags on their own: one selected match starts with its current tags, and several selected matches get separate **Add tags** and **Remove tags** clouds. [Bulk actions and exports](docs/reference/library.md#bulk-actions-and-exports)

### Fixed

- **No copy of a running Competition match.** **Copy** in **Match database** is unavailable for a Competition match that is still being played, and the library refuses such a copy. A copy made mid-match could be analyzed before the match ended and counted toward the performance rating next to the original. [Match database](docs/reference/library.md#match-databases) · [Playing feedback modes](docs/reference/playing.md#playing-feedback-modes)
- **Flashcard shortcuts only on the visible card.** **1**–**4**, **Enter**, **A**, **Z** and the cube keys act on a flashcard or practice card only while **Flashcards & Anki** shows it. With a review left open, a key pressed on another Study tab no longer checks, reveals or rates the hidden card. [Native card review and FSRS scheduling](docs/reference/study.md#native-card-review-and-fsrs-scheduling)
- **PureTD files in the app bundle.** The packager copies PureTD's two networks, `bg_bearoff_c.bin` and license into `NeonDojo.app`, and a release is not archived without them. The published 2.3.0, 2.4.0, 2.4.1 and 2.5.0 archives lack these files, so PureTD is unavailable there unless `NEONDOJO_PURETD_HOME` names a directory that holds them. A packaged app no longer reads PureTD files from the checkout it was built in. [PureTD](docs/reference/settings.md#puretd)

## [2.5.0] - 2026-12-10

### Added

- **Right-click tag deletion in Manage Tags.** Right-clicking any tag chip in **Manage Tags** opens a context menu to delete the tag with confirmation showing its usage count, without changing the current selection. [Manage tags](docs/reference/library.md#manage-tags)

### Changed

- **Unified desktop dialog layouts and UX.** Redesigned **Edit Position** and all remaining desktop dialogs across Library, Players, Analysis, Positions, Study, Live Play, Settings, and Extras with a shared card-based layout system, top-divided right-aligned footers, quick-preset chips (match lengths, rollout trial counts, timed-preview intervals), responsive widths that prevent German label overflow, dirty-state close guards, and wired keyboard shortcuts (`⌘↵` save/submit and practice hotkeys). [Position editor](docs/reference/library.md#position-editor)

### Removed

- **Retired `NeonDojo Standalone.app` and NDJ1 importer.** Removed the legacy standalone decision-reviewer binary, its embedded NDJ1 decision library, and the **Import from Standalone** workflow; all analysis, study, and practice workflows live in the main `NeonDojo.app`. [Database backup](docs/reference/extras.md#database-backup)

## [2.4.1] - 2026-12-10

### Changed

- **Refined 3D board theme grading, materials, and contrast.** Added subtle base-to-tip point fading, per-well studio softbox lighting with chroma-preserving recessed shadows, lifted felt-lined trays, outer cabinet bevel catch-lights for Dark Mode separation, mitered woodcraft rail grain with symmetrical point stitching, crisper lathe-turned wood checkers, centered medallion cubes, and silkier pearlized dice across all ten built-in board themes. Improved checker, point, and dark-dice contrast on `Forest`, `Slate`, `Pelagic`, `Viridian`, `Terra Rossa`, `Moonstone`, `Carbon`, `Ion`, and `Leonie`, harmonized `Pelagic` with the `Ocean` interface theme, aligned `>5` stack badges to the active checker theme with a translucent backing disc, and added a recessed shadow to rail point numbers. [Board artwork](docs/reference/settings.md#board-artwork)

## [2.4.0] - 2026-12-10

### Added

- **Native position editor.** Create or edit backgammon positions directly on the board with click placement, checker drag-and-drop, and GNUbg Position ID loading. [Position editor](docs/reference/library.md#position-editor)
- **Shared tag management and searchable tag clouds.** Manage reusable tags with shared colors across matches and saved positions, and filter collections with searchable tag clouds. [Manage tags](docs/reference/library.md#manage-tags)
- **Ocean and Leonie interface themes.** Choose the blue **Ocean** or the pink and plum **Leonie** under **Settings → Appearance** in Light, Dark, or System mode. [Interface appearance](docs/reference/settings.md#interface-appearance-and-language)
- **Leonie board.** Choose **Leonie** under **Settings → Board** for a pink playing field with a faint unicorn silhouette and matching cream and plum checkers. [Board artwork](docs/reference/settings.md#board-artwork)
- **PureTD in the footer.** Show the PureTD status indicator alongside GNUbg and NeonGammon in the main window status bar. [Engines on this computer and CPU budget](docs/reference/settings.md#engines-on-this-computer-and-cpu-budget)

### Changed

- **Refined interface themes and subtle surface grading.** Tuned all five interface palettes (`Graphite`, `Club`, `Paper`, `Ocean`, and `Leonie`) in Light and Dark modes for clearer family separation, surface elevation, and hover feedback; added subtle ambient gradients on the app shell, header, footer, primary buttons, and selected rows, translucent hairline borders on severity badges, card elevation shadows/catch-lights, and OKLab interpolation for equity heatmaps. [Interface appearance](docs/reference/settings.md#interface-appearance-and-language)
- **3D Material Families built-in boards and pieces.** Reworked all ten built-in boards (`Forest`, `Walnut`, `Slate`, `Moonstone`, `Viridian`, `Terra Rossa`, `Ion`, `Pelagic`, `Carbon`, and `Leonie`) with recessed 3D cabinets, wood/Alcantara/technical-felt surfaces, six checker variants per side with baked cast shadows, pre-rendered 3D doubling cubes placed in the left recessed tray, and 3D dice sprites. [Board artwork](docs/reference/settings.md#board-artwork)

## [2.3.0] - 2026-12-10

### Added

- **Configurable table page sizes.** Choose **50**, **75**, or **100** under **Rows per page** in Match database, Player Directory, player match lists, Saved Positions, analyzed-decision results, and Flashcards. Each table remembers its choice; changing the size returns to page 1 while keeping active filters and checked rows. [Library, positions and players](docs/reference/library.md) · [Flashcards](docs/reference/study.md#find-and-preview-cards)

## [2.2.0] - 2026-12-09

### Added

- **Match location column and filter.** Show saved locations with **Columns → Location**, filter by full or partial location with **Filters → Location**, and sort by location in **Match database**. [Match database](docs/reference/library.md#match-databases)

### Changed

- **Readable import reports.** Expand each import result row to fit its warnings and errors; long messages wrap cleanly inside a scrollable report. [Match database](docs/reference/library.md#match-databases)

## [2.1.0] - 2026-12-09

### Upgrade notes

- **SQLite schema v11.** On first open, NeonDojo upgrades the main library to SQLite schema v11 after writing a pre-upgrade snapshot beside the library. To reopen the library with 2.0.1, open a separate copy of that snapshot. [Database backup](docs/reference/extras.md#database-backup)

### Added

- **Single and bulk match editing.** Edit player names, event, played date, result, scores, comments, and tags via **Edit match details** (single match) or **Edit selected matches** (up to 100 matches). Bulk edits apply only checked fields, can add or remove tags across the selection, and clear manual PR overrides to restore calculated PR when available. [Bulk actions and exports](docs/reference/library.md#bulk-actions-and-exports)

### Changed

- **Audience-organized handbook.** Reorganized the documentation into an illustrated user guide, feature reference, testing & QA guide, and developer documentation. [Handbook](docs/index.md)

## [2.0.1] - 2026-12-08

### Upgrade notes

- **Embedded SQLite main library.** Moves the main desktop app onto a local SQLite 3.51.3 library (`~/Library/Application Support/NeonDojo/library.sqlite3`) accessed in process through `BackendFacade`, retiring PostgreSQL and the standalone HTTP/REST server. Before migrating an older main library on first open, NeonDojo writes a `NeonDojo-before-v…-to-v…-….neondojo-sqlite` snapshot beside the file and aborts if the snapshot cannot be written; older builds cannot open upgraded files. [Library storage](docs/development/architecture.md#library-storage) · [Database backup](docs/reference/extras.md#database-backup)
- **Built-in NeonGammon 5.0.0 & Python engine retirement.** Replaces the retired Python `bgsage` engine (`NEONDOJO_SAGE_PYTHON` removed) with built-in Rust **NeonGammon** (`neongammon`, 5.0.0 with bundled `stage11r` networks and bearoff DB). Settings and profiles pointing to `bgsage` switch to NeonGammon. Unfinished jobs, duels, rollouts, and sessions saved for earlier 4.1.x profiles require a fresh start. [NeonGammon](docs/neongammon-native.md) · [Retirement of the Python engine](docs/neongammon-native.md#retirement-of-the-python-engine)

### Added

- **Built-in NeonGammon 5.0.0 (Rust).** Ships in process with the `stage11r` networks and bearoff database (zero Python setup) as the default analysis and playing engine for new installations. Supports 1–4 ply analysis, 1–2 ply play, **2-ply + Top-2**, calibrated difficulty presets, checker and cube rollouts, engine duels, and benchmarks (`neongammon-match-v1-{depth}ply-4threads`, `neongammon-checker-turn-v1-{depth}ply-2threads-gnubg-rules`), with 5.0.0 parity including stricter legal-move notation and capped-cube Jacoby rollout gammons. GNUbg remains required for play rules, dice, and MAT imports. [NeonGammon](docs/neongammon-native.md#parity-with-the-500-wheel)
- **Embedded PureTD 0.1.2 (`puretd`).** Runs in process via `puretd-search` and `puretd-nn` with bundled production networks and `bg_bearoff_c.bin`. Supports 1–4 ply analysis (4-ply threshold-gated cube via `Analysis3PlyCube`, 3-ply checker), 1–3 ply play and duels, dice equity, practice grading, play feedback, benchmarks, and all-core stratified variance-reduced checker and cube rollouts (money and match). [PureTD](docs/reference/settings.md#puretd) · [PureTD rollouts](docs/reference/analysis.md#puretd-rollouts)
- **Native Rust Anki import & portable `.ndeck` decks.** Imports `.apkg` and `.colpkg` packages up to 1 GiB natively in Rust — preserving note fields, templates, CSS, tags, media, deck presets, optional due dates and review history, and interactive XG2Anki boards — and exports versioned `.ndeck` decks. Anki Desktop and AnkiConnect remain available for optional review sync. [Study and Anki](docs/reference/study.md#flashcards-and-anki)
- **Two Humans play, manual dice & take-back.** Play **Two Humans** matches with optional **Manual** dice entry, multi-step **Take back**, right-click board undo, and Spacebar dice swap. [Playing](docs/reference/playing.md#playing-against-an-engine)
- **Move-preview arrows & saved custom board themes.** Added chained hover move-preview arrows with configurable color and opacity, and saving named custom board combinations in **Settings → Board**. [Board artwork](docs/reference/settings.md#board-artwork)
- **Resizable Study & decision-practice boards.** Added a draggable, keyboard-accessible vertical divider beside the board in FSRS reviews, card practice, *Practice recurring mistakes*, and *All analyzed decisions → Practice* (including `NeonDojo Standalone.app`), plus proportional board scaling in Flashcards & Anki previews, persisted in `ui-state.json`. [Study](docs/reference/study.md) · [UI navigation](docs/ui-navigation.md#study-areas)
- **SQLite backup, previous-library switch & Standalone import.** Export and restore `.neondojo-sqlite` backups (enforcing the 16 GiB restore limit and protecting the active library, recovery generations, and sidecar files), switch back to the previous library, and import `NeonDojo Standalone` libraries. Documented which local settings restore keeps and which active tasks must finish first. [Database backup](docs/reference/extras.md#database-backup)
- **Quit and window-close confirmation.** ⌘Q, ⌘W, window close, Dock **Quit**, and macOS logout/restart now prompt before closing in both `NeonDojo.app` and `NeonDojo Standalone.app`, warning on running analyses and offering **Save / Don’t Save / Cancel** for unsaved notes, followed by a 5-second graceful backend shutdown. [Match analysis](docs/reference/analysis.md#moves-errors-and-statistics) · [Tags and comments](docs/reference/analysis.md#tags-and-comments)

### Changed

- **Dead-cube doubles & partial coverage.** PureTD continues analyzing a game past a recorded double with a dead cube, leaving that double and its take or drop unevaluated. Analysis shows such decisions as **Not evaluated**, **Statistics** reports **Partial coverage**, **Match database** marks analyses with skipped or unevaluated decisions as **Partial** (excluded from PR and **Analyze unrated matches**), and **Roll out cube decision** disables with an explanatory tooltip where doubling is unavailable.
- **Consistent German terminology & localization.** Standardized German terms across the interface (**Doppler**, **Dopplerentscheidung**, **Checker**, **Checkerzug**, **3-Ply**, *Mit/Ohne Doppler*) and localized remaining English validation strings, duration units, runtime search-depth labels, Engine Duels save messages, and fallback backend error prefixes. [Interface language](docs/reference/settings.md#interface-appearance-and-language)
- **Practice error threshold.** Study, similar-position practice, and recurring-mistake practice now grade answers using the **Error** threshold from **Settings → Analysis** (`0.020` default, replacing fixed `0.040`; `NeonDojo Standalone.app` uses `0.020`). [Study](docs/reference/study.md)
- **Localized date filters.** **Match database** date filters now accept `YYYY-MM-DD`, `D.M.YYYY`, and `M/D/YYYY`, format chips in the active locale, and report unreadable dates instead of showing an inert chip. [Match database](docs/reference/library.md)
- **Keyboard navigation & menu states.** Clickable rows in Study reports/history, Similar positions, Player database, and Playing feedback are Tab stops activated by Enter or Space; Return activates the focused button in Playing and Study; **Analysis** menu items, **Edit → GNUbg position ID**, **Edit → Find…**, **View → Reset Pane Widths**, and **Profile → Show changes…** disable where they have no effect. [Keyboard navigation](docs/ui-navigation.md#keyboard-shortcuts-in-practice-and-review)
- **Background folder scanning & library efficiency.** Match folder imports scan in the background without stalling the UI thread; deleting or clearing a match database checks saved positions in one query (`314–416 ms` → `1–2 ms` on 500 matches); **Analyze unrated matches …** scans all eligible matches rather than only the 2,000 most recent. [Match database](docs/reference/library.md) · [Player database](docs/reference/library.md#player-database)
- **About NeonDojo technical details.** Lists the PureTD version alongside NeonGammon and GNUbg.

### Fixed

- **Anki FSRS continuation & sync stability.** Replays Anki-only review histories through FSRS until NeonDojo rates a card so intervals continue seamlessly instead of resetting; skips unchanged review histories on sync; preserves edit ordering during concurrent deck exports. [Anki review sync](docs/reference/study.md#flashcards-and-anki)
- **Library switch, restore & Standalone import integrity.** Failed library switches keep the active library; cancelled restores finish reopening the library; concurrent transfers protect existing destinations; restored analyses resolve local engine weights; Standalone imports preserve match identity, cleared metadata, retained cube notes, and practice grades; Analysis note drafts stay protected across library changes.
- **Error reporting & retry in Analysis, Study, Settings & batch actions.** Failed match loads show an error with **Try again**, and deleting an open match returns Analysis to the start view; failed **Displayed analysis** switches, Study list/history loads, deletions, and interrupted practice saves report errors and allow retry instead of hanging or showing empty states; **Settings → Apply** no longer flags its own sequential saves as conflicts; **Match database** batch actions report per-match succeeded, failed, and skipped outcomes. [Analysis](docs/reference/analysis.md) · [Study](docs/reference/study.md#flashcards-and-anki) · [Settings](docs/reference/settings.md#settings-and-engines)
- **Bearoff blot rule & engine scheduling.** Bearing off the last checker requires using both dice when an opposing blot sits in the way (for example `3/1*/off` instead of `3/off` with 5-2); engine timeouts start only after CPU threads are acquired; PureTD checker practice and Dice Equity display the actual checker depth used; benchmarks retain exclusive engine leases cleanly, and AI assessments retry short storage interruptions instead of failing paid provider results. [Analysis jobs](docs/reference/analysis.md#analysis-jobs) · [AI assessments](docs/reference/study.md#ai-assessment)

### Removed

- **PostgreSQL, standalone HTTP server & Python engine/Anki helpers.** Removed the PostgreSQL driver (`sqlx`), standalone HTTP/REST server (`axum`, `tower-http`, OpenAPI), Python NeonGammon engine (`bgsage`, `NEONDOJO_SAGE_PYTHON`), and Python Anki helper (`NEONDOJO_ANKI_PYTHON`).

## [2.0.0] - 2026-12-02

### Upgrade notes

- **React browser client removed.** `NeonDojo.app` is now the only user interface. The backend no longer serves a web build, ignores `NEONDOJO_WEB_DIR`, and drops Vite dev-server CORS origins. [Client maintenance decision](docs/reviews/gpui-client-retirement.md)
- **AI credential storage.** AI assessment keys are now stored in a private local file (`0600`) to avoid macOS Keychain prompts; re-enter previously saved keys in **Settings → AI provider** (`.env` fallback remains supported). [AI assessments](docs/reference/study.md#ai-assessment)

### Added

- **Standalone SQLite decision review (`NeonDojo Standalone.app`).** Build with `./tools/build_local_desktop.sh --standalone-sqlite` to import XG files and folders into a standalone SQLite library, filter and review checker and cube decisions, search one player's imported mistakes across the library, manage **Saved Positions** and notes, edit or delete matches, back up and restore the library, and switch back to the previous library. [Standalone SQLite decision review](https://github.com/HendrikReh/neondojo/blob/2006b1e937c57dced379685ca165ec2437295b88/README.md#standalone-sqlite-decision-review)
- **OpenAI reasoning effort.** Choose the reasoning effort in **Settings → AI provider** or with `NEONDOJO_ASSESSMENT_REASONING_EFFORT` (default model `gpt-6.2-sol` with high effort; up to 10-minute request timeout; earlier assessments marked as low effort). [AI assessments](docs/reference/study.md#ai-assessment)
- **Sortable & resizable desktop tables.** Click headings to sort and drag borders to resize columns across desktop tables (persisted per table), with right-aligned numeric headings.

### Changed

- **Live Play layout & controls.** Moved match info, turn status, and Coach feedback into a side column so the board keeps its full size; unusable dice grey out; click dice or cube to continue Coach cube feedback; choose playing strengths with arrow keys, Home, and End; **New match** restores the latest saved engine and strength. [Playing feedback modes](docs/reference/playing.md#playing-feedback-modes)
- **Compact Analysis & Help links.** Kept candidate moves and depth on one line, compacted move-history filters and checker rows, clarified opening-book status, showed a single completion label in Match database, and linked the user guide and NeonGammon manual from **Help**.

### Security

- **Anki package limits.** Rejects third-party Anki packages exceeding 200 decks, 512 MiB of card records, or a 1 MiB manifest, rolling back cleanly and continuing with subsequent packages. [Study and Anki](docs/reference/study.md#flashcards-and-anki)

### Fixed

- Accepted negative-zero cube probabilities from GNUbg that stalled Coach money games before a roll, and updated the footer GNUbg connection indicator immediately after checks or **Apply**.
- Fixed bulk **Remove from collection** for multiple saved positions, snapshot-consistent notes and deck memberships in the position browser, NeonGammon availability reporting while a benchmark runs, repeated Right Arrow stepping in Analysis, and checker centering on BGBlitz board themes.

## [1.6.1] - 2026-12-01

### Changed

- **NeonGammon 4.0.1.** Pinned NeonGammon 4.0.1 for Apple Silicon, fixing bearoff evaluation in cubeless engine duels at very small win probabilities. [NeonGammon 4.0.1](docs/neongammon-native.md#neongammon-401--december-1-2026)

### Fixed

- Fixed keyboard activation in dialogs and engine/depth radio groups, as well as BGBlitz theme import and board preview selection.

## [1.6.0] - 2026-12-01

Build the native Apple Silicon app from source using the [macOS quick start](README.md#quick-start).

### Added

- **Native macOS desktop app (`NeonDojo.app`).** All seven workspaces, including Anki review and the ⌘K command palette, run natively on Apple Silicon as the maintained client (React client retained as browser reference). [Native macOS app](README.md#native-macos-desktop-app-gpui)
- **Position rollouts.** Inspect saved XG checker and cube rollouts in **Analysis** (trials, uncertainty, first-roll stats), and run local NeonGammon 4.0.0 checker comparisons (1–2 ply) or cube rollouts with settings and results stored on the decision. [Position rollouts](docs/reference/analysis.md#position-rollouts)
- **AI provider settings & BGBlitz theme import.** Configure AI assessment providers and API keys in **Settings → AI provider**, and import BGBlitz board archives from **Settings → Board**. [AI assessments](docs/reference/study.md#ai-assessment) · [Board artwork](docs/reference/settings.md#board-artwork)

### Changed

- Importing a single match in the native library opens it directly in **Analysis** (including duplicates); folder imports show each file's relative path and outcome. [Match library](docs/reference/library.md#match-databases)
- Engine duels persist completed games so interrupted series can resume. [Engine duels](docs/reference/extras.md#engine-duels)

### Fixed

- Paced Playing checker animations with Core Video on macOS while moves are in flight, returning to idle pacing afterward.
- Preserved candidate equity units and recorded depth in checker review, kept game and filters across cube review round-trips, weighted player PR components by decision count, and updated player-statistics eligibility when moving matches into or out of **Engine Duels**.

## [1.5.1] - 2026-11-27

### Changed

- **NeonGammon 4.0.0.** Pinned the official NeonGammon 4.0.0 Apple Silicon wheel with consistent engine fingerprints across virtualenv paths; existing 3.2.2 jobs and sessions keep their saved fingerprint. [NeonGammon 4.0.0](docs/neongammon-native.md#neongammon-400--november-27-2026)

## [1.5.0] - 2026-11-27

Migration `0097_retained_checker_equity_kind` runs at startup and repairs labels on saved cubeless checker analyses; 1.4.2 backups remain restorable.

### Added

- **Mix-and-match board artwork.** Choose board, checkers, doubling cube, and dice independently with live preview in **Settings → Board**. [Board artwork](docs/reference/settings.md#board-artwork)
- **Help manuals, forced-move explanations & shortcuts.** Open NeonDojo and NeonGammon manuals from **Help**; Playing identifies forced single-legal-move turns and explains why other checkers cannot move; reset Analysis board width from its splitter; undo the previous flashcard rating from the keyboard.

### Changed

- **Interface languages.** Scoped the interface to English and German (profiles saved in Spanish, French, Italian, or Polish open in English). [Themes and language](docs/reference/settings.md#themes-and-language)
- **NeonGammon 3.2.2.** Pinned the [NeonGammon 3.2.2 wheel](https://github.com/HendrikReh/neongammon/releases/tag/v3.2.2) (fixing post-Crawford cube decisions, capped money-cube evaluation, and one-turn bearoff gammon probabilities), reused duel workers across a series, and validated the engine's 25-away limit before submission. [NeonGammon 3.2.2](docs/neongammon-native.md#neongammon-322--november-27-2026)
- Play commits and cancelled jobs wake the browsing index worker; match inspection reads the catalog without mutating it (briefly returning HTTP 503 `index_preparing` while older matches index).

### Fixed

- Preserved checker equity type and depth labels on cubeless NeonGammon duel SGFs, eliminated repeated opening-book requests, restored Study thresholds on Settings discard, kept the app usable when BGBlitz artwork preloads fail, and improved dialog focus and dense desktop readability.

## [1.4.2] - 2026-11-26

### Added

- **Six original board finishes** with matching marbled checker sets, plus the **Home** page for resuming analysis and starting common tasks.

### Changed

- Supported NeonGammon 3.2.1 cooperative 3- and 4-ply checker batches (re-verifying SHA-256 on installation changes), ran GNUbg installation checks off the async request worker, cleaned up expired benchmarks while idle, and retried transient DB errors within Engine Duel leases.

### Fixed

- Respected game cube rules when showing and sorting Saved Positions decks, and flagged historical single-game analyses needing cube-rule reanalysis.

## [1.4.1] - 2026-11-25

### Fixed

- Extended the local-access guard to cover the web interface and its assets in addition to the API.
- Preserved open profile drafts when saving host-only settings or re-saving the same opening book while keeping concurrent-edit conflict detection intact.

## [1.4.0] - 2026-11-25

Migrations `0095_game_cube_rules` and `0096_analysis_selection_probes` run at startup; 1.3.0 backups remain restorable.

### Added

- **Cube-disabled games (`RU[NoCube]`).** Carries each game's cube rule through import, analysis, statistics, and practice with cubeless checker decisions and zero cube decisions; supports cubeless money play without Jacoby in NeonGammon and flags historical native analyses needing reanalysis. [Match analysis](docs/reference/analysis.md)
- **Engine verification & NeonGammon 3.2.0.** Displays verified depths from the real position probe in Settings and pins the 3.2.0 Apple Silicon wheel while keeping older installations working for saved matches. [NeonGammon 3.2.0](docs/neongammon-native.md#neongammon-320--november-25-2026)

### Changed

- **Analysis, duels & shared CPU budget.** NeonGammon prepares replays once per job, batches checker and cube evaluations, resumes from completed games, reuses duel workers, and shares a CPU budget with GNUbg across analysis and interactive requests.
- **Large libraries & job streams.** Indexed analysis selection lookups, on-demand language and board-artwork loading, lease-safe benchmark recovery on transient DB timeouts, and clean job-stream termination. [Engine benchmark](docs/reference/extras.md#engine-benchmark)

## [1.3.0] - 2026-11-25

Migrations `0090_job_event_notifications`, `0091_similar_position_pips`, `0092_matches_effective_database`, `0093_decision_search_indexes`, and `0094_duplicate_finder_and_job_history` run at startup; 1.2.0 backups remain restorable. Analysis time estimates return after running a new benchmark per engine.

### Added

- **Decision search to deck.** **All analyzed decisions** auto-populates for **My player profile**; **Add to deck** supports cube decisions and imported analyses; **Add page to deck** adds the current page in one step (`POST /api/decks/{id}/decisions`, up to 200 items). [Saved positions and searches](docs/reference/library.md#saved-positions-and-searches)

### Changed

- **NeonGammon 3.1.1 & 3.1.2.** Locked the official [3.1.1](https://github.com/HendrikReh/neongammon/releases/tag/v3.1.1) and [3.1.2](https://github.com/HendrikReh/neongammon/releases/tag/v3.1.2) ARM64 wheels (faster move generation, contact encoding, N-ply caches, and fixes for dead-cube batch equities, post-bearoff gammon probabilities, and concurrency faults) and recalibrated the five-point preset labels to ~20.3, 15.8, 9.3, and 1.0 PR. [NeonGammon 3.1.2](docs/neongammon-native.md#neongammon-312--november-25-2026) · [Five-point preset PR benchmark](docs/neongammon-native.md#five-point-preset-pr-benchmark)
- **Faster engine checks & new benchmark protocols.** Replaced repeated hashing and `gnubg --version` calls with metadata/executable-hash checks and skipped unused probability evaluation on bot/duel cube decisions. New benchmark protocols (`bgsage-match-v4-*`, `bgsage-checker-turn-v4-*`, `gnubg-checker-turn-v2`, `gnubg-match-v4-*`) keep earlier history separate and require a fresh run to calibrate time estimates. [Engine benchmark](docs/reference/extras.md#engine-benchmark)
- **Large-library & startup performance.** Reduced web startup bundle (`1,510 → 1,095 KB`) with lazy workspace loading, cut dice-animation script time in long games (`~7 → 2 ms`), moved heavy analysis/import parsing off request threads, expanded default DB pool to 32 connections, pruned progress events on job completion, batched bot-match archiving, and sped up saved-position browsing (`685 → 44 ms`), decision search (`315 → 95 ms`), and duplicate lookup (`13 → 8 ms`) on 10,000-match benchmarks. [Architecture](https://github.com/HendrikReh/neondojo/blob/861fe78f4d62c212c29fe562d4a252c84b8e8836/docs/development/architecture.md#web-client-layout)
- **Unified settings, API errors & localization.** Consolidated profile configuration ownership, standardized JSON API error bodies and OpenAPI query parameters, unified all 41 translation catalogs, localized profile/settings errors, and kept `npm run themes:prepare` from editing tracked options without `--update-options`. [Archived API errors](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/api.md#errors) · [Settings storage](docs/development/architecture.md#settings)
- **Workspace polish.** Followed running jobs over SSE instead of polling, added direct **Previous/Next error** (`⇧E`/`E`) in Checker, kept position scopes visible during similar-position search, collapsed profile warnings into one header badge, and aligned similar-position practice with the configured analysis engine and depth limit. [Analysis workspace](docs/reference/analysis.md#analysis-workspace)

### Security

- **Local API guard & untrusted file hardening.** Rejected non-loopback `Host` headers and cross-site state-changing requests (`Origin` / `Sec-Fetch-Site`) with HTTP 403; required JSON content type on `POST /api/benchmarks/play`; counted decompressed Anki ZIP bytes; opened SQLite opening books with `TRUSTED_SCHEMA=OFF` and `DEFENSIVE=ON`; capped MAT error recovery at 60 seconds. [Archived local access](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/api.md#local-access)

### Fixed

- **Responsive NeonGammon during 4-ply analysis.** Isolated interactive hints, Coach/Tutor evaluations, and Study answers into a dedicated worker (`10–60 s` / timeouts → `≤ 0.6 s`) and unblocked new-match startup (`32 s → 0.5 s`); fixed 4-ply analysis time estimates by avoiding synchronous worker startup. [Application adapter](docs/neongammon-native.md#application-adapter-and-numerical-limits) · [Analysis time estimates](docs/reference/analysis.md#analysis-time-estimates)
- **Analysis stability, restore speed & concurrency.** Stopped candidate tables from flashing loading placeholders and move lists from jumping while scrolled; removed table-wide locks on profile/topic/transfer edits; sped up database restores without job-event storms and refused restores immediately (HTTP 409) when exclusive tasks run; fixed Top-2 profile validation, Anki duplicate checks (HTTP 422), imported-analysis deck additions, translated time estimates, and WCAG AA text contrast across all six palettes.

## [1.2.0] - 2026-11-21

Migrations `0086_played_record_fingerprint`, `0087_match_import_warnings`, `0088_play_top_two`, and `0089_decision_source_revisions` run at startup.

### Added

- **Duplicate match finder.** Groups matches with identical played records across formats or swapped sides (`GET /api/library/duplicates`), marks byte-identical copies, and offers **Select copies** for bulk cleanup. [Duplicate match finder](docs/reference/library.md#duplicate-match-finder)
- **Folder & plain-text MAT imports with import notes.** Imports `.mat`, `.txt`, `.sgf`, `.xg`, `.bgf`, and `.ogxm` recursively via **Import folder** or drag-and-drop with progress and **Stop import**; preserves partial games from faulty MAT transcripts and records per-move **Import notes** (`GET /api/matches/{id}/import-warnings`). [Import formats](docs/reference/library.md#import-formats)
- **NeonGammon difficulty presets & 2-ply + Top-2.** Added **Beginner**, **Casual**, **Intermediate**, and **Full Strength** presets (via NeonGammon 3.1.0 `DifficultyPolicy`) plus **2-ply + Top-2 (10 mEq)** contact re-evaluation. [NeonGammon difficulty presets](docs/reference/playing.md#neongammon-difficulty-presets)
- **XG export.** Exports matches (single `.xg` or ZIP) in XG2 format via **Export → XG** (`POST /api/library/export`). [Bulk actions and exports](docs/reference/library.md#bulk-actions-and-exports)

### Changed

- Accepted NeonGammon 3.1.0 alongside 3.0.0; shared one CPU thread budget across NeonGammon analysis and play; loaded **Game rolls** and **Match rolls** on demand; batched GNUbg 21-roll dice equity into a single engine run (`5.13 → 0.58 s` at 1-ply, `6.67 → 1.83 s` at 3-ply) and batched analysis checkpoints. [NeonGammon 3.1.0](docs/neongammon-native.md#neongammon-310--november-21-2026)

### Fixed

- Stopped builds from dropping BGBlitz themes when archives are absent; assigned the lighter checker set to White on BGBlitz boards; refreshed decision indexes and Analysis views on in-place analysis updates; handled double-dance rolls without spurious 503s; included benchmark wait time in NeonGammon move deadlines; kept undated MAT imports undated; deduplicated GNUbg parse diagnostics; published wire enum values in OpenAPI. [Board artwork](docs/reference/settings.md#board-artwork) · [Archived API reference](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/api.md#api-reference)

## [1.1.0] - 2026-11-20

One schema baseline (`0001_schema.sql`) replaces migrations `0001`–`0084` with automatic adoption for 1.0.0 databases; migration `0085_bot_match_players` runs on top.

### Added

- **Virtual player profiles & catalogued bot matches.** Group multiple platform accounts reversibly under a virtual profile with consolidated PR, charts, matches, and opponents; set **My player profile** in Settings; catalogue the human side of NeonDojo bot matches under platform `neondojo` with `player_match_sides` excluding assisted and running matches from PR. [Virtual player profiles](docs/reference/library.md#virtual-player-profiles) · [Player database](docs/reference/library.md#player-database)
- **Per-match bot setup & legal checker paths.** Choose player name, bot engine, and strength per match in **New match** without altering saved defaults; display explicit **Bot**, **Analysis**, and **Rules** engine roles; expose complete legal checker paths (`legal_turns` / `POST /api/play/checker-turns`). [Playing against an engine](docs/reference/playing.md#playing-against-an-engine) · [Archived checker turns API](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/api.md#checker-turns)
- **Benchmark history management & NeonDojo branding.** Sort and delete finished benchmark runs in **Extras → Benchmark → History**; show build commit alongside version in **Extras → Versions**; introduced the NeonDojo torii logo. [Engine benchmark](docs/reference/extras.md#engine-benchmark) · [Version information](docs/reference/extras.md#version-information)

### Changed

- Consolidated migrations `0001`–`0084` into `backend/migrations/0001_schema.sql`; opened **New match** as an overlay dialog; imported XG transcripts with recorded irregularities as warnings; disambiguated identical player names with platform labels. [Database schema](docs/development/architecture.md#database-schema)

### Fixed

- Fixed NeonGammon 4-ply benchmark protocol validation, graceful recovery when a stored last match or play session was deleted, and PR coverage excluding assisted bot matches from **Analyze unrated matches …**.

## [1.0.0] - 2026-11-20

### Upgrade notes

- **Rename from BG Tutor to NeonDojo.** Breaking rename with no in-place migration from BG Tutor 0.3.0: packages (`neondojo` / `neondojo-web`), environment variables (`NEONDOJO_*`), PostgreSQL database/role/volume (`neondojo`), default data directory, `.neondojo-backup` format, browser storage keys, and Anki note type (`NeonDojo Decision v1`) all changed. Start with a fresh database and reimport matches.
- **NeonGammon 3.0.0 replaces Open Sage.** Requires `neongammon` 3.0.0 (installed from the hash-pinned GitHub release wheel); earlier `bgsage` packages are no longer accepted. Migrations `0082_review_hits` and `0083_neongammon_label` run at startup. [NeonGammon 3.0.0](docs/neongammon-native.md#neongammon-300--november-20-2026)

### Changed

- **Performance across Analysis, Playing & Library.** Separated NeonGammon playing and analysis workers (`3.9 s → ~33 ms` median bot move during 3-ply analysis); added derived `review_hits` for fast numbered error pages (`48 → 11 ms` on WC2014); shared SSE job watches to cut redundant job reads (`25 → 3`); checked single-game metadata in the catalog instead of reparsing SGF (`5 → 1 ms`); batched saved-position note lookups into one query. [Analysis workspace](docs/reference/analysis.md#analysis-workspace)

## [0.3.0] - 2026-11-19

Migrations `0080_decision_index_row_fingerprint` and `0081_catalog_native_lookup` run at startup.

### Changed

- **Open Sage fork release `2.0.20261119`.** Supported alongside `2.0.20260907` with updated money cube life and filtered 2-ply candidate lists ([#26](https://github.com/HendrikReh/neondojo/pull/26)). [Fork release 2.0.20261119](docs/neongammon-native.md#fork-release-2020261119--november-19-2026)
- **Analysis & index performance.** Replaced decision-index payload hashing with row counts/ID sums ([#21](https://github.com/HendrikReh/neondojo/pull/21)), avoided counting decisions when resolving displayed analyses ([#22](https://github.com/HendrikReh/neondojo/pull/22)), batched GNUbg 21-roll dice equity into one run (`7.6 → 0.6 s` at 1-ply, `6.9 → 1.8 s` at 3-ply; [#24](https://github.com/HendrikReh/neondojo/pull/24)), and preserved displayed analysis state while stepping between moves ([#25](https://github.com/HendrikReh/neondojo/pull/25)).

### Fixed

- Prevented concurrent decision-index rebuilds from overwriting newer analysis entries with stale data ([#23](https://github.com/HendrikReh/neondojo/pull/23)).

## [0.2.0] - 2026-11-18

No new database migrations (latest remains `0079_xg_ply_convention`).

### Added

- **Delete dice equity.** Permanently delete finished dice-equity calculations from **Checker → Dice equity** (`DELETE /api/positions/{id}/jobs/{job_id}`; [#17](https://github.com/HendrikReh/neondojo/pull/17)). [Analysis workspace](docs/reference/analysis.md#analysis-workspace)
- **Open engine duels in Analysis.** Open archived engine duel matches directly from **Extras → Engine duels** ([#14](https://github.com/HendrikReh/neondojo/pull/14)). [Engine duels](docs/reference/extras.md#engine-duels)

### Fixed

- Started the Dice Equity grid on the board's current roll ([#12](https://github.com/HendrikReh/neondojo/pull/12)), scoped Dice Equity results to the active analysis engine ([#13](https://github.com/HendrikReh/neondojo/pull/13)), and recognized Open Sage fork build `340fc53` in **Extras → Versions** ([#16](https://github.com/HendrikReh/neondojo/pull/16)).
- Documented Open Sage fork build `340fc53` and its post-Crawford cube fix ([#11](https://github.com/HendrikReh/neondojo/pull/11), [#15](https://github.com/HendrikReh/neondojo/pull/15)). [Post-Crawford cube](docs/neongammon-native.md#post-crawford-cube--november-18-2026)

## [0.1.0] - 2026-11-18

First tagged release (as BG Tutor), covering everything since the initial commit on 2026-11-08. Latest migration: `0079_xg_ply_convention`.

### Upgrade notes

- **Unified XG ply convention.** Stored, displayed, and compared depths follow XG/Open Sage numbering (1-ply = raw neural-net evaluation), converting only at the GNUbg boundary; migration `0079` raised stored GNUbg depths by one level ([#8](https://github.com/HendrikReh/neondojo/pull/8)). [Ply convention](docs/reference/settings.md#ply-convention)
- **macOS build profiles.** Workspace `Cargo.toml` keeps `strip = "none"` to avoid `mis-aligned LINKEDIT string pool` failures on macOS 27. [Verification and tests](docs/development/testing.md)

### Added

#### Match library and import

- Named match databases with protected system collections (**Unsorted**, **Bot Matches**, **Paused Matches**, **Engine Duels**).
- Transactional import of `.mat`, `.sgf`, XG2 `.xg` (save versions 24–40), BGBlitz `.bgf` 1.0, and HedgeHog `.ogxm` v2 with SHA-256 duplicate detection, metadata extraction, and preserved source analyses.
- Server-side filtering, sorting, numbered pagination, notes search, configurable columns, exact Position ID search, bulk actions (copy, move, tag, export, delete, analyze), Player database with aliases/merges/PR, Saved Positions with similar-position practice, and validated database backup/restore.

#### Analysis

- Persistent background analysis jobs with SSE progress, per-game checkpoints, lease recovery, and 1–8 simultaneous jobs ([#3](https://github.com/HendrikReh/neondojo/pull/3)), supporting GNUbg and Open Sage (up to 4-ply). [NeonGammon](docs/neongammon-native.md)
- Analysis workspace with ranked candidates, checker and cube review, move previews, cube context and explanations, unified analysis catalog (**Displayed analysis**, **Compare saved analyses**, **Delete analysis**), 21-roll **Dice equity**, match statistics and PR, time estimates, game-plan classification, opening books (XG and BackgammonDB), notes/tags, and library-wide decision search.

#### Playing

- Point matches (1–25) and money games against GNUbg or Open Sage in **Competition**, **Training**, **Coach**, and **Tutor** modes with learning reviews, first-attempt PR, resign/forfeit/pause/resume, checker animations, sounds, and keyboard shortcuts.

#### Study

- **Study** overview, saved reports, optional AI match assessments, recurring-mistake drills, FSRS flashcards with shared schedules, card tags/topics, active checker/cube/pip-count/score/timed exercises, and Anki package import/export and AnkiConnect review sync.

#### Extras, settings & docs

- **Extras → Versions**, **Benchmark** (WC2014 analysis and play-turn latency), and paired **Engine duels**; Settings with draft protection, configuration profiles, real engine probes ([#2](https://github.com/HendrikReh/neondojo/pull/2)), themes (**Graphite**, **Club**, **Paper**), board artwork (**Forest**, **Walnut**, **Slate**, BGBlitz themes), six-language localization, keyboard navigation, and the initial user and developer handbook ([#4](https://github.com/HendrikReh/neondojo/pull/4)–[#7](https://github.com/HendrikReh/neondojo/pull/7)).

### Changed

- Standardized workspace ordering, numbered pagination, dense desktop layouts, reorganized Settings sections, separated analysis setup from running jobs, warmed Open Sage play sidecars, and optimized library/position/note queries. [UI navigation](docs/ui-navigation.md)

### Fixed

- Fixed XG import edge cases (inactive cube placeholders, open money sessions, compact notation), GNUbg take/pass equity normalization, restore position context, terminal job status timestamps, GNUbg health checks during startup, archived duel evaluations, double/pause retention after checker errors, move-preview restoration, and preserving completed position analyses during recalculation.

[Unreleased]: https://github.com/HendrikReh/neondojo/compare/v2.9.0...HEAD
[2.9.0]: https://github.com/HendrikReh/neondojo/compare/v2.8.0...v2.9.0
[2.8.0]: https://github.com/HendrikReh/neondojo/compare/v2.7.0...v2.8.0
[2.7.0]: https://github.com/HendrikReh/neondojo/compare/v2.6.1...v2.7.0
[2.6.1]: https://github.com/HendrikReh/neondojo/compare/v2.6.0...v2.6.1
[2.6.0]: https://github.com/HendrikReh/neondojo/compare/v2.5.0...v2.6.0
[2.5.0]: https://github.com/HendrikReh/neondojo/compare/v2.4.1...v2.5.0
[2.4.1]: https://github.com/HendrikReh/neondojo/compare/v2.4.0...v2.4.1
[2.4.0]: https://github.com/HendrikReh/neondojo/compare/v2.3.0...v2.4.0
[2.3.0]: https://github.com/HendrikReh/neondojo/compare/v2.2.0...v2.3.0
[2.2.0]: https://github.com/HendrikReh/neondojo/compare/v2.1.0...v2.2.0
[2.1.0]: https://github.com/HendrikReh/neondojo/compare/v2.0.1...v2.1.0
[2.0.1]: https://github.com/HendrikReh/neondojo/compare/v2.0.0...v2.0.1
[2.0.0]: https://github.com/HendrikReh/neondojo/compare/v1.6.1...v2.0.0
[1.6.1]: https://github.com/HendrikReh/neondojo/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/HendrikReh/neondojo/compare/v1.5.1...v1.6.0
[1.5.1]: https://github.com/HendrikReh/neondojo/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/HendrikReh/neondojo/compare/v1.4.2...v1.5.0
[1.4.2]: https://github.com/HendrikReh/neondojo/compare/v1.4.1...v1.4.2
[1.4.1]: https://github.com/HendrikReh/neondojo/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/HendrikReh/neondojo/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/HendrikReh/neondojo/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/HendrikReh/neondojo/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/HendrikReh/neondojo/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/HendrikReh/neondojo/compare/v0.3.0...v1.0.0
[0.3.0]: https://github.com/HendrikReh/neondojo/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/HendrikReh/neondojo/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/HendrikReh/neondojo/releases/tag/v0.1.0
