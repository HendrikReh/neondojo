# 1. Playing

Try a three-point match. Your first goal is to **finish a turn, reconsider
one choice and find that turn again**. The computer can warn you before you
commit a costly move.

[First turn](#moving-checkers) · [Tutor and Coach](#play-modes) · [Doubling](#the-doubling-cube) · [Pause and resume](#hints-resigning-pausing-and-forfeiting)

## Starting a match

You can play immediately with **NeonGammon**, **PureTD** or **Two Humans**.
NeonDojo handles legal moves, dice and scoring. No extra installation is needed.

1. Press **⌘N** or open **Playing → New match**. Choose **vs Bot**, enter
   your name and choose **White**. Use the same name next time to keep your games together.
2. Select **NeonGammon → Beginner**. This adjusts how strongly the computer
   plays. The separate analysis engine can still give strong advice.
3. Choose **3 points**, **Automatic** dice and **Tutor**. The first player to
   reach three points wins the match. A match can take several games.
4. Click **Start match** or press **⌘Enter**. Wait for the opening dice.
   The player with the higher die uses both numbers. The bot may move first.

[![New match settings for White with three points, automatic dice and Tutor selected](images/playing-setup.webp)](images/playing-setup.webp)

These choices apply to this match. Change [Playing defaults](settings-and-extras.md#playing)
to reuse them. A paused game keeps its original engines and playing strength.

**Choosing GNU Backgammon (GNUbg)?** Only this opponent needs GNUbg with
embedded Python. If NeonDojo cannot find it, use **Settings → Engines →
[Check installation](settings-and-extras.md#engines-on-this-computer)**.
If you also selected GNUbg for analysis, switch that setting to a bundled
engine to play and get advice without GNUbg.

## The match screen

[![White’s turn in Tutor with a 6–1 roll, legal steps from point 8 and the turn controls on the right](images/playing-match.webp)](images/playing-match.webp)

- **Middle** · Your checkers are at the bottom in a bot match. Follow the
  point numbers from 24 toward 1. Hover over a checker to preview its legal steps.
- **Right** · Check whose turn it is and which action is available. In
  **Classic**, your score is on the left. **Needs** tells you how many
  more points each player needs. A pip count is the remaining distance
  to bring that side’s checkers off. A smaller number means less distance.
- **Left** · The history records the moves. Click an earlier turn to inspect
  it. If the board seems stuck, look for **Return to game** or press **Escape**.
- **Top** · Change feedback, animation speed, sound and layout or pause the match.

### Moving checkers

1. **Look at the dice.** If the dice are already rolled, start moving. When
   **Roll dice** is available, click it or press **Enter**.
2. Hover over a checker and follow the numbered arrows. One click moves it
   one step. If either die works, the first die has priority. Press **Space**
   or click the dice before moving to swap them.
3. Try a step, then press **Z**, right-click the board or choose **Undo step**.
   The checker returns and the die becomes available again. Play your full turn.
4. Click **Confirm turn**, click the dice pair or press **Enter**. If Tutor
   pauses, [review the warning](#play-modes). If nothing is playable, choose
   **Pass**. Once confirmed, find your move in the history.

**Example from the picture.** On 6–1, clicking point 8 uses the 6 to reach
point 2 and hits the lone checker there. Clicking your checker again uses the 1
to hit on point 1. Each asterisk in `8/2*/1*` marks a hit. That sequence is
legal. Tutor will show why another play is preferable here. Your own opening roll will vary.

**Prefer the keyboard?** Tab to **Choose a checker move**, press **Return**,
choose a step with the arrow keys and press **Return** again. Repeat and
confirm. VoiceOver can read the board, dice, cube, score and checker counts.

#### When a checker will not move

| What you see | What to try |
| --- | --- |
| A checker on the bar in the center | Enter that checker in the opponent’s home board first. For example, a 1 enters on your 24-point if it is open. |
| Two or more opposing checkers on the destination | That point is blocked. A lone opposing checker can be hit and sent to the bar. |
| Only some steps are offered | You must use both dice when possible. If only one can be used, the higher one has priority when either could be played alone. Undo and try a different order. |
| Two equal dice | A double gives four steps of that number. Play as many as are legal. |
| You want to take a checker off | Bring all your checkers into points 1–6 first. Hover to see legal bear-offs. The first player to bear off all 15 wins the game. |

### Set up your view

Use **Moves** for your checkers and **⋯ → Bot moves** for the computer.
Slow the bot down if you keep missing its last step. **S** skips playback.
**Replay last turn** shows it again. In learning modes, **⋯ → Legal sources**
marks checkers you can move.

**Layout** cycles from **Classic** to **Compact** to **Focus** and back.
Focus hides history. You can also collapse just the history panel.
**⋯ → Practice clock** adds a reserve and a delay per turn. If you run
overtime, play continues and the score stays the same.

## Play modes

| What you want | Choose | What to do next |
| --- | --- | --- |
| A second chance before a mistake counts | **Tutor** | Choose **Try again** and find a different move. Use **Show solution** if stuck or **Play anyway** to keep your choice. |
| Brief interruptions | **Coach** (default) | **Explain** (**E**) shows alternatives. **R** retries and **Enter** continues. Under **⋯ → Coach**, focus feedback on checker play, cube decisions or races. |
| Detailed numbers | **Training** | Compare winning chances and the cost of each play. Use **Hint** on demand if automatic analysis is off. |
| A test without assistance | **Competition** | Finish before reviewing. During play, the app hides hints, pip counts, error marks and performance ratings. |

[![Tutor shows the cost of 8/2*/1* with Try again and Play anyway next to the solution](images/playing-tutor.webp)](images/playing-tutor.webp)

In the example, look at the two green arrows. The suggested `24/18 24/23*`
hits one opposing checker and gets both of your back checkers moving. Your
move hit two and still costs 0.147. More hits do not always make a better play.
When you retry, the learning review keeps the first attempt so you can see
what changed.

The **Error** setting starts at 0.020 in normalized equity, a measure of
how much value a decision gives up. Tutor starts with this warning level.
Lower it to catch smaller differences or raise it for fewer interruptions.
Coach also discusses explicit doubles, takes and passes by default.

You can switch modes without losing your current steps. If you started in the
wrong mode, switch to **Competition** before your first decision and the match
still counts. **After that, leaving unassisted Competition affects rating
eligibility.** Switching back later cannot remove assistance already used. For
a clean test, start a fresh Competition match.

### Practise and review

- In a learning mode, try **⋯ → Explore** while composing a move. Try another
  way to use the **same roll**, then press **Escape** or **Return to draft**.
  Your earlier steps and dice order return. To commit the alternative, play
  it on the live board. To test **future rolls** on two boards, use
  [Analysis → Pin A, Pin B and Explore](analysis.md#trying-two-lines).
- Press **M** or **Mark for study** on a doubtful turn. Cycle the history
  filter to **Marked**, select a turn and use **↑** and **↓** to review.
  A mark helps you find the turn in this session. A [study card](analysis.md#study-cards)
  will ask you the question again later.

## The doubling cube

Before rolling, you may be able to raise the stakes. Click the cube,
**Double** or **D**. If the bot offers a double, move the dialog by its title
bar to see the board and decide whether to accept.

[![Alex can take the offered cube at 2 or pass at its current value of 1 in a Two Humans game](images/playing-double.webp)](images/playing-double.webp)

In this **Two Humans** example Alex has received an offer. Which number
matters if Alex passes? Read **Current cube** first.

| With the cube currently worth 1 | Consequence |
| --- | --- |
| **Take double** | The game continues at 2. The player who accepted owns the cube and can offer the next double. |
| **Pass double** | The game ends. The player who offered earns 1, the value before the offer. |

A **Pass** because you cannot move simply ends your turn. **Pass double**
concedes the game. When **Double** is disabled, read the explanation.
The opponent may own the cube, doubling may no longer affect the outcome,
or this may be the **Crawford game**, when doubling is barred.

[Try both sides of an offer in Analysis](analysis.md#cube)

## Hints, resigning, pausing, and forfeiting

- **Hint** (**H**) opens a separate preview in learning modes. Predict a move
  first, then compare the top suggestion with your idea. Close the preview
  to play your choice. Asking for a hint counts as assistance.
- **Pause match** keeps the last confirmed state. If you have unfinished
  steps, choose whether to continue playing or discard them. Resume under
  **Match database → Paused Matches → Resume match**.
- **⋯ → Resign game** offers a single, gammon or backgammon loss.
  Read the proposed score before offering. The bot can decline.
  **⋯ → Forfeit match** ends the entire unfinished point match after confirmation.

## After a game or match

Check the result calculation. A gammon at cube 2 scores **2 × 2 = 4** points.
In a point match, start the next game if neither player has reached the target.

Open **Learning review** to see the largest evaluated losses and marked
turns. Compare your first attempt with the play you eventually made.
Choose **Open in Analysis** to [investigate one mistake](analysis.md#reviewing-a-match).
You can find saved reviews in [Study → Reports](study.md#reports).
[Read the attempts, arrows and rating in a sample report](reading-results.md#reading-a-learning-report).

**Rematch** starts again with the same settings or swapped colors.
Bot games are archived in **Match database → Bot Matches**.
**Download SGF** exports a recording for later use.

## Other ways to play

- **Two Humans** lets two people share the Mac. Enter both names. White
  stays at the bottom as the point numbers change with the player on roll.
  Find these games under **Unsorted**.
- **Manual** dice let you record a real board game. Enter two digits from
  1 to 6 and press **Enter**. **Backspace** clears them. The opening dice must
  differ. With a bot, enter its dice too. In Two Humans or Manual games,
  **Take back** reverses one committed action at a time, including a roll.
- **Money game** keeps a running point total without a target. The Jacoby
  rule applies. Each finished game creates a report. **Next game** carries
  the points forward, **Pause match** lets you return, and **End session**
  closes the session while keeping the games.
- **Playing strength** can use a fixed depth or a NeonGammon preset.
  Try **Casual** after **Beginner**. **2-ply + Top-2** looks deeper at the
  two leading checker moves in close contact positions.
  [Depths and difficulty estimates](../reference/playing.md#neongammon-difficulty-presets)

[← Quick start](README.md) · [Next → Analysis](analysis.md) · [Playing reference](../reference/playing.md)
