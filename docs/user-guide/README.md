# NeonDojo User Guide

**What would you play with an opening 3–1?** Try one move, see what the opponent
can do next, then turn the position into a question you can answer tomorrow.
You can do this with the practice game below, even with an empty library.

## Choose your starting point

| What do you have? | What to do first |
| --- | --- |
| Just the app | [Try the opening 3–1](#your-first-decision) with the example file. |
| A match file | [Open it and find one decision](analysis.md#opening-a-match). |
| A board from a book or a match ID and a position ID | [Set up a position](library.md#build-a-position-without-a-match). |
| Time for a game | [Play a short match with Tutor](playing.md#starting-a-match). |
| A collection of analyzed games | [Pick a recurring mistake](study.md#my-recurring-mistakes) and try it again. |
| Numbers I do not understand | [Choose a report or metric](reading-results.md) and work through an example. |
| An Anki deck | [Preview and import your cards](study.md#exporting-importing-and-syncing-with-anki). |

## First launch

1. On an Apple Silicon Mac (**M2 or later**) running macOS 14 or later (Apple M1 is not supported by NeonGammon 6.0.0; M1 users should stay on NeonDojo 2.12.0), double-click the release ZIP
   in Finder. Move **NeonDojo.app** to **Applications** and open it there.
   In **Choose a profile**, keep **Standard** and click **Continue**.
   A profile here is a group of settings. You can play and study before setting up a player identity.
2. On **Home**, look for the workspace names across the top. Click the NeonDojo
   logo or press **⌘0** to come back here. **⌘** means the Command key.
3. For this lesson, use the built-in **NeonGammon** engine. An engine is the
   program that evaluates possible plays. You can leave the other engines alone.
   You can also play matches and import MAT files straight away.

[![The profile chooser on first launch with Standard selected and Continue available](images/startup.webp)](images/startup.webp)

NeonDojo creates a **library** on your Mac to hold your matches, analyses,
notes and cards. The default file is
`~/Library/Application Support/NeonDojo/library.sqlite3`.
To keep exercises separate, use **File → Library File…** to create a practice
library. You can return to your original library from the same menu.

If you open the app from Downloads or a build folder, [Choose Library](../reference/library.md#choosing-a-library)
starts with **Development library** selected. To try the new version with your
matches and keep your original library usable in an older version, select
**Main library** and choose **Open a Copy…** or **Upgrade and Open Copy…**.

## Your first decision

A **checker** is one of your playing pieces. A **point** is a numbered
triangle on the board. In this example you play White. Follow the numbers
along the bottom edge toward 1. [How to read moves](reference-and-help.md#reading-a-move)

**Start with a short recording.** Save [first-game.sgf](first-game.sgf) to
your Mac. If your browser shows text, use **Save Link As** on the link and
keep the `.sgf` extension. This invented game contains one checker move,
a double and a pass. It ends early so you can examine both kinds of decision.
The recording is deliberately imperfect.

1. In NeonDojo, press **⌘O** and choose `first-game.sgf`. **Analysis** opens.
   Look for **Lesson White** and **Lesson Black**. Importing the same file
   again into the same collection opens the existing copy.
2. Select White’s **3–1** in the move history. Under **Checker**, choose
   **Initial** to see the board before White moved. Which two checkers would
   you move to put a pair on point 5?
3. Click the **Analysis options** gear beside **Analyze**. Choose **NeonGammon**,
   **2-ply** and **Entire match**, then **Start**. The depth controls how far
   the engine looks ahead. This shallow search is enough for the exercise.
4. When the job finishes, choose its result in **Displayed analysis**.
   In **Checker → Candidate moves**, select **Played**, then **Best**.
   Use **Final** to count White’s checkers on point 5 after each play.

**Check your answer.** White played `13/10 6/5`. The 3 moved a checker
from 13 to 10 and the 1 moved another from 6 to 5. Only one checker landed
on 5. Try `8/5 6/5` instead. Now **two** checkers occupy point 5. Black
cannot land there. You have found a reason for preferring a move that you
can recognize on another board.

[![White’s best move with 3–1. Both green arrows point to 5, one from 8 and the other from 6](images/first-move.webp)](images/first-move.webp)

Select **Arrows** to see the paths shown here. The green arrows meet on
point 5. Switch to **Final** to see the pair there.

**Try the next roll.** Use **Pin A**, **Pin B** and **Explore** to
[give Black 4–2 on both boards](analysis.md#trying-two-lines).
Which board leaves a checker open to a hit?
Then [make a card](analysis.md#study-cards) and [answer it](study.md#studying-a-card)
without looking at the solution. If you cannot download the file, you can
[recreate the opening](library.md#build-a-position-without-a-match) and compare
candidates without a recording.

## Finding your way around

[![The workspace tabs on the left and Help, the active profile and Settings on the right](images/header.webp)](images/header.webp)

To match the screenshots, choose **English** under **Settings → General →
Language**. **Analysis → Checker** means open Analysis, then select its
Checker tab. The pictures use **Ocean** in **Dark** mode with the **Pelagic**
board. A different theme keeps the same controls.
Click any screenshot to view it at full size. Use your browser’s Back button
to return to the instructions.

### Workspace map

| Control | Shortcut | What you can do there |
| --- | --- | --- |
| **Playing** | ⌘1 | Play a game and ask for help with a turn. |
| **Analysis** | ⌘2 | Find a mistake and compare two ways to play. |
| **Study** | ⌘3 | Answer saved questions and review your progress. |
| **Positions** | ⌘4 | Return to a board, set one up or find others like it. |
| **Match database** | ⌘5 | Find a recording, resume a match or import a folder. |
| **Player database** | ⌘6 | Bring your accounts together and track results. |
| **Extras** | ⌘7 | Back up the library or measure engine speed. |
| **Help** | — | Open this guide or the separate NeonGammon manual. |
| **Profile** | — | Switch saved settings. |
| **Settings** | ⌘, | Change the language, board, sounds or engines. |

### Quick navigation tips

Hover over an icon to read its name. Press **⌘K** to search for a command.
When a tab has focus, use **←** and **→** to change tabs or **Home** and **End**
to reach the ends of the row. If a shortcut types a letter, click outside
the text field first.

### The typical study loop

After a game, find one decision you were unsure about. Predict the opponent’s
reply before looking at **Best**. Write down what you missed, then revisit the
position later. If the answer feels familiar, [test it on a similar board](library.md#similar-positions).

## Chapters

| Chapter | What you will be able to do |
| --- | --- |
| [1. Playing](playing.md) | Finish a turn, respond to a double and retry a choice. |
| [2. Analysis](analysis.md) | Explain a move, try other rolls and keep a useful question. |
| [3. Study & Flashcards](study.md) | Check a decision, schedule a review and practice a recurring mistake. |
| [4. Library, Positions & Players](library.md) | Find a game or position again and combine your player names. |
| [5. Extras, Profiles & Settings](settings-and-extras.md) | Protect your work, tune the board and choose an engine. |
| [6. Learning Paths, Shortcuts & Help](reference-and-help.md) | Plan a session, fix a problem or look up a term. |
| [7. Reading Numbers and Reports](reading-results.md) | Interpret a comparison, see what the numbers leave out and choose a practice topic. |

The [feature reference](../index.md#feature-reference) explains exact limits,
calculations and exceptions. The exercises work locally. An optional
[AI assessment](study.md#choosing-an-ai-assessment) sends your instructions and game data to
the provider you choose (local oMLX on this Mac by default, or a remote HTTPS provider).

[Next → Play a short match](playing.md)
