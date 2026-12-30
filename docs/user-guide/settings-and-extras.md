# 5. Extras, Profiles & Settings

You can [try the opening lesson](README.md#your-first-decision) with the
defaults. Come back here when you want to keep your work safe, change how
the board looks or choose how much help to get.

| I want to… | Go to |
| --- | --- |
| Move my games and cards to another Mac | [Database backup](#database-backup) |
| Use the colors in these pictures | [Appearance](#appearance) and [Board](#board) |
| Keep two different sets of preferences | [Configuration profiles](#configuration-profiles) |
| Tell NeonDojo which games are mine | [General](#general) |
| Get fewer warnings | [Playing](#playing) and [Error grades](#error-grades) |
| Change the dice and checker sounds | [Sounds](#sounds) |
| Start playing or check a missing engine | [Engines on this computer](#engines-on-this-computer) |
| Find out how long deeper analysis takes | [Benchmark](#benchmark) |

## Extras

### Database backup

**Make a copy before a large import, a cleanup or a move to a new Mac.**
A library backup includes all your match databases, analyses, notes, profiles,
cards and study history. To share just one game, use a [match export](library.md#bulk-actions).

[![Database backup has separate controls to export a copy and choose a file to restore](images/extras-backup.webp)](images/extras-backup.webp)

1. Press **⌘7** and open **Database backup**. Check that the library you
   want to copy is open. Save any unfinished notes.
2. Choose **Export backup**. Give the file a date and keep the
   `.neondojo-sqlite` ending. Save a copy on a separate drive you control.
3. Wait for the export to finish. In Finder, check that you can locate the
   new file. You can continue working in the original library.

**Restoring replaces the active library.** Export the current library first
if it contains anything you want to keep. To combine matches from two
libraries, use [export and import](library.md#importing) instead.

1. Finish any benchmark, engine duel, AI assessment or Anki sync. Under
   **Restore backup**, click **Choose backup file**. Choose the snapshot.
2. In the preview, compare the date and counts of matches, positions and
   cards with what you expected. If anything looks wrong, cancel here.
3. Choose **Review database replacement** and compare both libraries. Only
   choose **Replace database** if you want to replace the current one.
   Wait for the workspaces to reload. Open a familiar match and check a deck.
4. To go back, use **Switch to Previous Library**. The library you leave
   becomes the previous one. Keep the exported file for long-term storage.

The receiving Mac keeps its own engine paths, CPU settings and opening-book
paths. Check these on the new Mac and opt back into automatic Anki sync if
you use it. [Backup compatibility, space and size limits](../reference/extras.md#database-backup)

### Benchmark

An engine is the program that evaluates decisions. A benchmark times it
on the same sample every time. Try this before analyzing a large folder.

1. With no game in progress, open **Extras → Benchmark**. Choose
   **NeonGammon**, **Match analysis** and one shallow depth, for example
   **2-ply**. Click **Start benchmark**.
2. Look for a completed row in **History**. Read the total time for the
   built-in WC2014 match and the average time per move. The average covers
   460 checker moves across ten games. Your own games will vary.
3. Repeat with **3-ply**. Is the extra wait worth it for the whole folder?
   You can analyze at the quicker depth and revisit a close choice later.
   Matching runs also help NeonDojo [estimate analysis time](../reference/analysis.md#analysis-time-estimates).

[![The 2-ply and 3-ply benchmarks for WC2014 with total time and average time per move in History](images/extras-benchmark.webp)](images/extras-benchmark.webp)

For the delay between your move and the bot’s response, choose **Play-turn
latency** and **Measure play-turn latency**. This times eleven sample turns.
**Comparison** shows the median and range after three comparable runs.
Deleting a finished run removes it from future comparisons.

Other engine work waits during a benchmark. **Cancel run** frees the engines
if you need to play. [What the timers include](../reference/extras.md#engine-benchmark)

### Engine duels

Use a duel to find a game in which two computer players chose different
moves. You can review it even if you have no matches of your own.

1. In **Extras → Engine duels → New series**, choose a playing strength for
   **Engine A** and **Engine B**. Try the same engine at two depths.
2. Choose **Point match**, five points, one pair and **Paired with sides
   swapped**. Click **Start series**. Each side gets a turn with the same
   dice sequence. Different moves can lead to different games.
3. Open **Analysis** on a completed match. Compare one decision with the
   corresponding one in the other game if they reached the same position.

[![New series with two playing strengths, a five-point match and one pair with sides swapped](images/extras-duels.webp)](images/extras-duels.webp)

A single pair gives you games to inspect. To estimate strength, run more
pairs and look at the win rate and its uncertainty. A wide **95% confidence
interval** means the estimate is still imprecise. For **Money games without
cube**, also look at points per game. Compare **CPU time per move** to see
what the extra search cost.

**Resume series** starts again after the last verified game. **Repeat series …**
reuses settings and the starting number for the dice sequence. **Delete
series** leaves the archived games under **Match database → Engine Duels**.
[How to compare speed and strength](reading-results.md#speed-and-engine-comparisons) · [Formats, limits and result calculations](../reference/extras.md#engine-duels)

### About NeonDojo (Versions)

If an engine is missing or your screen differs from the guide, open
**NeonDojo → About NeonDojo** in the Mac menu bar. Check the version at
the top and the availability of the engine you chose. Expand **Technical
details** for more information. Use **Copy version information** when
reporting a problem. Review the copied text for personal paths before sharing it.

[![About NeonDojo shows the app version and build identifier beside the app icon](images/extras-versions.webp)](images/extras-versions.webp)

## Profiles and Settings

### Configuration profiles

A **configuration profile** remembers how you want the app to behave. A
**player profile** groups the games you played. Changing the board for your
evening practice leaves your games and cards in the same library.

Try keeping a dark board for the evening while preserving your usual setup.

1. On launch choose **Standard → Continue**. The last profile you used is
   selected next time. **Create profile…** starts from the built-in defaults.
2. Open **Settings** with **⌘,**. Make the [Appearance](#appearance) and
   [Board](#board) changes below and click **Apply**.
3. Look for **modified** next to the profile in the header. **Apply** made
   those settings active. The saved preset still has the old values.
4. Open **Settings → Profiles**, enter `Evening` as the profile name and
   choose **Save as new profile**. Switch between your saved setups in the
   **Profile** menu. Check the name in the header.

With unsaved profile changes, **Show changes** lets you inspect and revert
individual settings. **Save and switch** updates the profile you are leaving.
**Discard and switch** leaves its saved version intact.

### Settings categories

Click the gear in the header or press **⌘,**. Choose a category on the left.
**Apply** saves your edits and leaves Settings open. When you close with edits
pending, choose **Apply**, **Discard draft** or **Keep editing**.

#### General

Set **Language** to **English** to match the screenshots. Under **Player name**,
enter the name you want to see in new games. Use the same spelling to find
your bot matches later.

[![Alex is the name for new games. The selected virtual profile below includes the Alex account from NeonDojo](images/settings-general.webp)](images/settings-general.webp)

If you also play online, [group your names](library.md#a-worked-example).
Choose that group under **My player profile** and check **Included player
profiles** before applying. This tells Study and Positions whose decisions
to find. It applies to every configuration profile in this library.

#### Appearance

Choose **Ocean** under **Interface theme** and **Dark** under **Display mode**
for the menus and panels in these pictures. Check the preview and click
**Apply**. **System** follows your Mac when it switches between light and dark.

[![The Appearance preview shows Ocean and Dark selected, with window size limits below](images/settings-appearance.webp)](images/settings-appearance.webp)

To leave space for another window, resize NeonDojo, choose **Use current
window size** and apply. **Window → Zoom** now fits those limits.
**Reset to Unlimited** and **Apply** remove them. [Window sizes](../reference/settings.md#window-size)

#### Board

Select **Pelagic**. Set **Checker set**, **Doubling cube** and **Dice** to
**Match board**. Check the preview and click **Apply**. If the arrows blend
into a point, change their color or opacity and check again.

[![The selected Pelagic tile, matching pieces and an orange move arrow in the board preview](images/settings-board.webp)](images/settings-board.webp)

You can mix pieces from different boards. **Match checkers** follows the chosen
set. Keep a combination with **Save theme…** or use **Import theme ZIPs…**
for a compatible archive. [Boards and imported artwork](../reference/settings.md#board-artwork)

#### Analysis

For the [opening lesson](README.md#your-first-decision), choose **NeonGammon**
and **2-ply**. Set **Analysis scope** to **Entire match** if you usually
want to review every game. Choose **Game analysis** for a quick look. Check the
scope again under **Analysis → Match → Analyze…** before starting a long job.

[![The saved 3-ply and Game analysis defaults can be changed to 2-ply and Entire match for the exercise](images/settings-analysis.webp)](images/settings-analysis.webp)

Keep the thresholds unchanged for the first few games. **Manage opening
books** lets you add [a reference for early moves](analysis.md#opening-book).

#### Playing

For regular practice choose your **Engine for future games**, strength,
**Tutor**, three points and your preferred color. The picture shows the
settings before switching from Coach and seven points. If the board faces the
wrong way, change **Bear-off direction**. Try one new match to check the
defaults. An existing match keeps the choices it started with.

[![Playing preferences with Coach and seven points selected. Choose Tutor and three points for the exercise](images/settings-playing.webp)](images/settings-playing.webp)

For fewer interruptions adjust the warning level or [change feedback mode](playing.md#play-modes).
In Training, turn off **Open training analysis automatically** to ask for
help only when you want it.

#### Sounds

Open **Settings → Sounds** to turn **Game sounds** on or off. Use **Preview**
to compare a roll and two moves without changing the selection. You can listen
even with game sounds off.

Select a pair and click **Apply** to use it for all games on this Mac.
Choose **Original** to restore the default. The switch in the match bar
still lets you mute a game immediately.

[![Sounds with Game room selected and a Preview button for each dice and checker pair](images/settings-sounds.webp)](images/settings-sounds.webp)

#### Engines

The footer shows only engines that have passed their availability check.
Click an indicator to open **Settings → Engines**. If an engine is missing,
check **NeonDojo → About NeonDojo** and [its installation requirements](#engines-on-this-computer).

#### AI provider

You can read reports and practice locally without setting this up. For an
optional assessment, NeonDojo defaults to local **oMLX** on this Mac
(`http://127.0.0.1:8000/v1`, `Qwen4-35B-A3B-4bit`), which needs no API key on
loopback and keeps match data local. If you prefer a remote HTTPS provider
(such as OpenAI), read [what gets sent](../reference/study.md#ai-assessment)
first and enter your [provider details](../reference/settings.md#ai-provider)
in **Connection**. Under **Assessment prompt**, expand **Show base prompt** to
view the immutable grounding rules, edit coaching instructions, and choose the
default for all libraries on this Mac. Keep passwords and private notes out of
your prompts. In a report, [choose a prompt](study.md#choosing-an-ai-assessment)
each time you use **Create AI assessment**.

#### Profiles

Select a preset to compare its saved values with the current settings.
In the picture, the board, display mode and interface theme have changed.
Use **Save in profile** to update the selected preset or **Save as new profile**
to keep both. **Reset all changes** brings back the values saved in the
active profile. The pencil renames a profile and the bin deletes an inactive one.

[![Standard compared with the current Pelagic board, Dark mode and Ocean interface](images/settings-profiles.webp)](images/settings-profiles.webp)

[What stays on this Mac when you switch profiles](../reference/settings.md#configuration-profiles)

### Error grades

A grade describes the value given up compared with the engine’s best choice.
A loss of `0.030` falls between `0.020` and `0.080`, so it counts as an
**Error**. It does not mean you lost three percentage points of winning chances.

| Grade | Loss starting at the default threshold |
| --- | ---: |
| Questionable | `0.005` |
| Error | `0.020` |
| Blunder | `0.080` |
| Large Blunder | `0.120` |

The four values in **Settings → Analysis** must be greater than zero,
in strictly increasing order and at most 1. Changing them can recolor past moves, change error counts, affect
practice grading and alter feedback. The original losses remain the same.
**Inaccuracies** in Statistics counts all four grades.

### Engines on this computer

| Your task | What you need |
| --- | --- |
| Analyze the example or compare replies | **NeonGammon** and **PureTD** come with the app. Both can analyze positions without GNUbg. |
| Play a live game | Choose **NeonGammon**, **PureTD** or **Two Humans**. NeonDojo supplies the rules, dice and scoring. |
| Import MAT or TXT | Open the transcript directly in NeonDojo. |
| Calculate a match PR | Run a complete analysis of an eligible match with any supported engine. |
| Use **GNU Backgammon** (GNUbg) | Install GNUbg with weights for analysis. Playing against it also requires embedded Python. |
| Get a second opinion | Try **PureTD**. |

If you want to use GNUbg and NeonDojo cannot find it, or if you move it, open
**Settings → Engines**. Enter the path to the GNUbg executable if needed,
then click **Check installation**. Once the check succeeds, click **Apply**
to save any change to the path.

The check verifies the GNUbg version and evaluates a real position.
NeonDojo checks for embedded Python separately when you play against GNUbg.

If the selected analysis engine fails, NeonDojo shows the problem. You can
select a different available engine for a new analysis yourself.

Leave **Simultaneous analysis jobs** at its default of one while learning.
If you process folders regularly, try two and compare total time. The engines
share the Mac’s processing capacity. [Depths, CPU settings and installation details](../reference/settings.md#engine-capabilities-at-a-glance)

[← Library, Positions & Players](library.md) · [Next → Learning Paths, Shortcuts & Help](reference-and-help.md)
