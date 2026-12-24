# 3. Study & Flashcards

Can you find the move again without the arrows? Try one question, explain
your answer and decide when you want to see it again. You can use
every exercise here with NeonDojo cards alone.

| What you want to do | Where to start | Effect on the next review |
| --- | --- | --- |
| Learn an idea over several days | [Review due cards](#studying-a-card) | Rating the card sets the next date. |
| Try a particular position right now | [Practice this card](#organizing-and-searching-cards) | The date stays the same. |
| Find a costly pattern in your matches | [My recurring mistakes](#my-recurring-mistakes) | The drill records attempts separately. |
| See what you originally tried while playing | [Reports](#reports) | Reading a report leaves cards alone. |

## Overview

**First visit?** [Make a card from the opening 3–1](analysis.md#study-cards)
and put it in a deck called `Openings`. A **deck** is a collection of questions.
Open **Study → Overview**. Look for one new card and the next step at the top.

[![Overview recommends reviewing Openings and shows one new card with no earlier reviews](images/study-overview.webp)](images/study-overview.webp)

Click **Review due cards** to start with the recommended deck. On later visits,
this can be the deck containing the oldest due card. To choose another one,
open **Flashcards & Anki** and select its name.

**Nothing due?** You may have finished today’s reviews. To see the card now,
[practice it directly](#organizing-and-searching-cards). For new cards, check
deck membership and **New cards per day**. The default is ten. Setting zero
pauses new native cards while allowing scheduled reviews to continue.

## Flashcards & Anki

### Studying a card

[![The opening question with White on roll, dice 3–1, the board and the Check move control](images/study-card.webp)](images/study-card.webp)

1. Read the question above the controls. Check the player, dice, match score
   and cube. The strip says **Money game** for the opening example, so there is
   no target score.
2. On the example card, use the 3 from point 8 and the 1 from point 6.
   Click the checkers on **8** and **6** in that order with 3 first.
   You should see two checkers on point 5. **Undo step** or **Z** lets you
   try again before checking. You can also use **Choose a checker move**.
3. Click **Check move** or press **Enter**. On a cube card choose
   **No double**, **Double**, **Take** or **Pass**, then **Check answer**.
   **Show answer** (**A**) reveals the solution without scoring an attempt.
4. Read the result before rating yourself. Switch **Best decision** and
   **Your answer** with **Space** to spot differences. If your move was
   correct, try to say why. In this example, a pair on the 5-point prevents
   the opponent from hitting there.

[![The answer 8/5 6/5 earns Best and zero loss. The four rating buttons below still await a choice](images/study-checked.webp)](images/study-checked.webp)

**Checking evaluates your decision. Rating schedules your next review.**
If you leave after checking, the same answer may be waiting for its rating
when you return. The suggested rating is a hint. Choose what fits your recall.

| If you… | Choose |
| --- | --- |
| Needed the answer or want to try again soon | **Again** · 1 |
| Retrieved it with considerable effort | **Hard** · 2 |
| Remembered the idea and could explain it | **Good** · 3 |
| Recognized it immediately and confidently | **Easy** · 4 |

After you rate, look for the next question or the end of the session.
**Undo last rating** can restore the latest unchanged native schedule before
you check or reveal another card or export it to Anki. **Practice missed cards**
starts a separate drill after the review queue is empty.

NeonDojo uses **FSRS**, a scheduling method that adjusts the time between
reviews based on previous ratings. A new native card rated **Again** returns
in one minute. A first **Hard** gives ten minutes. Later dates depend on your
history. Cards imported with an Anki schedule can follow different rules.

#### Why a good move can differ from the answer

An engine may prefer another play by a tiny amount. At the default settings,
a loss of 0.012 is below the **Error** threshold of 0.020 and counts as
playable. A loss of 0.020 reaches the threshold. Compare the engine and depth
when a checked answer differs from the saved solution you saw on reveal.

**Focus** enlarges the board. Drag the divider to adjust the width, or
double-click to reset. Review and practice share this width.

[Grading, scheduling and limits](../reference/study.md#native-card-review-and-fsrs-scheduling)

### Organizing and searching cards

Select **Flashcards & Anki → Openings**, then the 3–1 row. After a rating
you can see the new due status and the number of reviews. **Practice this
card** in the preview lets you answer it again today without rescheduling it.

[![A reviewed opening card selected in the list, with its due status, deck, note and practice controls](images/study-flashcards.webp)](images/study-flashcards.webp)

- **Find a card.** Search by player, comment, position ID or tag and press
  **Enter**. **Filters** narrows the list by question type, game plan and
  review status. **Difficult** finds cards with at least two local Again
  ratings or two checked review errors. **Related positions** finds the same
  arrangement across different scores and rolls.
- **Organize a topic.** Use **Edit tags** on a card. A tag such as
  `cube::take-point` lets you search the wider `cube` topic later. Under
  **Transfer practice and saved topics**, save a useful search. Opening it
  restores both the filters and deck. **Deck actions → Manage decks** creates
  and renames decks.
- **Keep one schedule.** A question can belong to both `Openings` and
  `Review this week`. Rate it once. Each deck counts its own cards, but
  the collection counts a shared question once. **Find duplicates** helps
  distinguish a shared card from separately stored copies.
- **Move or remove cards carefully.** Check up to 200 rows across pages.
  **Add to deck**, **Move cards** and **Remove from this deck** keep review
  history. Deleting a deck removes memberships. Look in **Without a deck**
  for cards that have lost their last membership. **Delete permanently**
  removes the cards and their review history.

### Practice without changing review dates

**Try a short round.** Filter to a topic, set **Round size** to 10 or 20
and start a practice round. Or check particular rows and use **Practice
selection**. Before checking, choose **Sure** or **Unsure** when offered.
A confident miss is a good reason to revisit your thinking. Try **Retry
errors and marked cards** or return later with **Resume practice**.

| Question | Tool | What to compare |
| --- | --- | --- |
| Can I recognize the idea without a topic hint? | **Overview → Blind mix** | Up to ten mixed checker and cube cards with the game plan hidden. |
| Do I see the race correctly? | **Pip count practice** | Count each side’s remaining distance before revealing the totals. |
| Does the score change my take? | **Cube score variants** | Answer the same cube card in money play and at two match scores. |
| Can I recall it quickly? | **Timed preview** | Set separate times for question and answer. Predict before the switch. |
| Can I use the idea on unfamiliar boards? | **Transfer practice** | Complete a scored baseline, then repeat in 7–14 days on unseen decisions from the same scope. You need eligible analyzed games beyond the matches used for cards. |

### Plan your week

[What Checked, Non-Again and mean loss tell you](reading-results.md#overview-and-practice-history)

In **Overview**, select **7 days**, **14 days** or **30 days**. The forecast
uses 30 seconds per scheduled review. Twenty reviews therefore suggest about
ten minutes. New cards and repetitions you create by rating today can add time.

Compare **Checked** accuracy with the share of ratings other than **Again**.
You can reveal and rate a card without getting a scored check. These measures
answer different questions. **Accuracy goal** and **Loss limit** set personal
targets without changing grading or scheduling.

## My recurring mistakes

Use this once several of your matches have analyses. For a first drill,
one analyzed game can be enough. Treat a small sample as a source of examples.

1. Choose **Player**. For several accounts, [set up your player profile](library.md#set-my-player-profile).
   Start with all game plans and databases. The initial minimum loss usually
   selects blunders (0.080). Try 0.020 for smaller mistakes.
2. Look at **Decisions**, the number of mistakes and the number of matches.
   For example, one wrong take in two chances gives 50%. That is too little
   evidence to conclude that taking doubles is your biggest weakness.
3. Choose **By impact** to see the largest total loss first. **By contribution**
   ranks groups with enough examples by loss per 100 decisions. Look for a group
   that costs you points in more than one match. Select a row to compare
   **Showing played** and
   **Showing best** in the inspector.
4. Choose **Practice**. Give a real answer before checking. A double or take
   drill can include correct decisions too. Use **Explore in Positions** to
   find more examples or **Add to deck** to schedule one for later.

[![Mistakes grouped by game plan and type. The first wrong take is based on just two opportunities](images/study-mistakes.webp)](images/study-mistakes.webp)

At the end compare **Practice avg loss** with **Original avg loss** for the
same checked decisions. Lower practice loss means you gave up less value
this time. A reveal has no score. **Add … missed positions to deck** lets you
keep the questions that still need work.

[![A one-question practice round with the same original and practice loss and an option to add the missed position](images/study-recap.webp)](images/study-recap.webp)

If the list is empty, check the selected player, minimum loss, active filters
and **Displayed analysis** for your matches. **Only matches played without
learning aids** can exclude your Tutor games. Recommendations on Overview
need more evidence than a manual drill, including at least 30 evaluable
decisions across at least two matches for the suggested practice group.

[Calculate error rate and loss per 100 decisions](reading-results.md#my-recurring-mistakes) · [Which results count and how to read Earlier → recent](../reference/study.md#my-recurring-mistakes)

## Practice history

[![A checked wrong-take exercise under My recurring mistakes with the date, number correct and average loss](images/study-history.webp)](images/study-history.webp)

Choose the type of drill you completed. Compare rounds for the same player
and topic, then try **Practice again** where available. To see whether
you can apply an idea elsewhere, check **Transfer practice** separately.
For the next date of an individual card, return to **Flashcards & Anki**.

## Reports

[![A money session with one finished game and an Open report action](images/study-reports.webp)](images/study-reports.webp)

Reports preserve decisions from **Playing**. After a point match, open
**Learning review** to create a report. A money game produces one automatically
when it ends. For an imported file, use [Analysis](analysis.md) instead.

1. In **Study → Reports**, choose **Point matches** or **Money**. For a money
   session find the game within it. Choose **Open report**.
2. Inspect **Decisions and attempts** where available. Compare the first choice
   with the final play. Click a decision to see its archived board and switch
   between **Initial**, **Arrows** and **Final**.
3. Write down one thing you would check before making the decision again.
   **Escape** returns to the archive. A first-attempt PR needs complete analysis and rated choices,
   so a dash can appear beside a useful report.

[Read a sample report](reading-results.md#reading-a-learning-report) to see
what **Pass → Take**, first-attempt loss and the retry count mean.

### Choosing an AI assessment

Open a point-match report with at least one evaluated decision of your own.
Select **AI assessment**. With the default local **oMLX** provider, match data
stays on your Mac; if you configure a remote HTTPS provider, it receives your
prompt and anonymized match data. Check your
[provider settings](settings-and-extras.md#ai-provider) before you start.

1. Click **Create AI assessment** to see your prompts. Opening the menu sends
   nothing. The default from Settings appears first.
2. Choose **Quick review** for a short debrief, **Match coach** for detailed
   feedback or **Practice plan** for drills. Each choice sends one request
   to your provider. You can choose another prompt while the first runs.
3. Click a prompt name beside the button to see its progress or read its
   result. A prompt marked **Saved** in the menu already has a result.
   **Cancel assessment** stops a queued or running one. A model on your Mac
   can take as long as it needs; remote providers have 10 minutes.
4. To return later, go to **Study → Reports → Assessed** and choose
   **Open report**. Reading a saved result sends no new request. Older
   results without a prompt name appear as **Earlier assessment**.

NeonDojo keeps one result per prompt for each report version and interface
language. Editing or renaming a prompt leaves its saved result unchanged.
To inspect the immutable grounding rules (**Show base prompt**) or try a
variation on the same report, go to
[**Settings → AI provider → Assessment prompt**](../reference/settings.md#ai-provider),
choose **Duplicate**, edit the copy and click **Apply**. Then choose the copy
from **Create AI assessment**.

## Exporting, importing, and syncing with Anki

In **Study → Flashcards & Anki**, select a deck and open **Import / Export**.
Choose the destination first.

| Goal | Use |
| --- | --- |
| Move a deck between NeonDojo libraries | **Export NeonDojo deck (.ndeck)**. Include learning progress for yourself, or share content alone. Open the file in Finder or choose **Import deck package**. |
| Study an Anki deck here | **Import deck package** for fresh cards or **Import deck package with learning progress** to keep states, presets and logs. Select a `.apkg` or `.colpkg` up to 1 GiB. |
| Send a copy to someone using Anki | **Anki-compatible copy** creates a `.apkg` with board diagrams, answers, tags and comments. Review personal comments first. **Import NeonDojo Anki deck** reads a structured NeonDojo export back. |
| Exchange ratings regularly with Anki Desktop | Use the AnkiConnect steps below. |
| Preserve all games and decks together | [Export a library backup](settings-and-extras.md#database-backup). |

Before importing a third-party package, check the preview of decks, cards,
media and possible duplicates. Check the progress choice and what should
happen to existing notes. Choose **Import package** or **Skip file**.
Open a sample card afterwards. Recognized XG2Anki boards are interactive.
**Show original Anki card** brings back the original presentation.

**Sync a small deck first.** Open Anki Desktop with AnkiConnect installed
and the intended Anki profile active. Choose **Send to Anki** in NeonDojo.
Check the deck in Anki. After rating a card, choose **Sync Anki reviews**
and check **Anki sync** for errors. Enable **Sync reviews automatically**
only for decks you want to keep linked. Once you rate a card in NeonDojo,
the two apps can show different due dates even when they share the reviews.

[Packages, merge rules and sync troubleshooting](../reference/study.md#review-cards-and-export-to-anki)

[← Analysis](analysis.md) · [Next → Library, Positions & Players](library.md) · [Study reference](../reference/study.md)
