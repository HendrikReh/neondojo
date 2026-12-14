# 3. Study & Flashcards

**Study** (named **Lernen** in German) turns your games and analyses into deliberate practice. It combines spaced-repetition flashcards (FSRS), Anki deck exchange, learning reports, recurring-mistake drills, and practice history across five tabs.

[← Analysis](analysis.md) · [Next: Library, Positions & Players →](library.md) · [Full Study reference](../reference/study.md)

---

## Overview

![Study overview with the next step, due flashcards and recurring mistakes](images/study-overview.webp)

- **Next step:** Recommends what to do right now. **Review due cards** opens the deck holding the oldest due card. If no cards are due, **Practice mistake group** (or **Practice top leak** in the hero bar) opens your costliest recurring mistake group (with at least 30 evaluable decisions across at least 2 matches).
- **Plan a session.** Choose **7 days**, **14 days** or **30 days** for upcoming reviews. The estimate uses 30 seconds per review. Hover over the activity cells for daily counts. **New cards per day** defaults to 10. Set it to zero to pause new native cards.
- **Track progress.** Compare checked decisions with the percentage of ratings other than Again. Revealing an answer and rating it counts toward activity only. Click **Accuracy goal** or **Loss limit** to cycle through personal targets or turn them off.
- **Test yourself.** Try **Blind mix** to practice up to ten checker and cube decisions without a game-plan hint. After a scored transfer baseline, look for a follow-up after seven days. It uses unseen positions from the same scope.
- **My recurring mistakes & recent activity:** Preselects **My player profile** (from Settings), shows up to three recurring mistake groups with links to **Open mistake overview** and **Players → Insights**, and surfaces **Recent reports** and **Recent practice** right on Overview.

Details: [Study overview](../reference/study.md#study)

---

## Flashcards & Anki

![Flashcards & Anki with the Training deck selected, card search, and review actions](images/study-flashcards.webp)

### Organizing and searching cards

- **Decks:** Choose a deck (showing `{today} today / {total}` counts), **All flashcards**, or **Without a deck**. Open **Deck actions → Manage decks** to create, rename, or delete decks.
- **Scannable table, filters & preview:** Filter by text, player on roll, topic tags (`cube::take-point` matches subtopics), or **Filters** (card type, game plan, review status: **New**, **Due**, **Reviewed**, **Difficult**), pressing **Enter** to apply. Columns show the decoded position summary (with game plan and FSRS stability), color-coded due status (**New**, **Due**, **In <interval>**), **Reviews**, and merged **Tags** (card tags plus source tags); click headers to sort, step rows with **j**/**k** or **↑**/**↓**, and refresh with **R** / **⌘R**. The resizable preview shows match/away/cube context, decks, merged tags, comment excerpt, **Practice this card**, and **Open in Analysis**. Select up to 200 cards for bulk **Add to deck**, **Move cards**, **Remove from this deck**, or **Delete permanently**.
- **Review a deck.** The review button names the deck. It opens the next scheduled question, including a checked answer awaiting its rating. **All flashcards** uses the recommended deck.
- **Choose specific questions.** Use **Practice this card** in the preview or check up to 200 cards across pages and choose **Practice selection**. Neither changes due dates. **Related positions** finds the same checker arrangement across scores and rolls. **Difficult** finds repeated errors or repeated Again ratings.
- **Practice search results.** Choose **Round size** and start a round of 10 or 20 cards. Use **Sure** or **Unsure** before checking to see how your confidence matches your results. **Retry errors and marked cards** repeats misses. **Resume practice** reopens the latest filtered round.
- **Extra study tools:**
  - **Timed preview** steps through 10 or 20 cards with separate question and answer timers.
  - **Pip count practice** quizzes both sides' pip counts on the previewed card.
  - **Cube score variants** tests a cube card at money play and two match scores.
  - Expand **Transfer practice and saved topics** to store named filter sets (**Saved topics**, restoring both deck scope and filters) or run **Transfer practice** (baseline and follow-up rounds of unseen positions 7–14 days later).
- **Find duplicates:** Locates shared cards or separately stored copies of identical decisions so you can consolidate them.

### Exporting, importing, and syncing with Anki

NeonDojo reads and writes Anki packages natively in Rust — no Python setup required:

- **Portable NeonDojo decks (`.ndeck`):** Choose **Import / Export → Export NeonDojo deck (.ndeck)** (content only or with learning progress) for full-fidelity backup or sharing. Open `.ndeck` files directly from Finder or via **Import deck package**.
- **Third-party Anki packages (`.apkg` / `.colpkg` up to 1 GiB):** Choose **Import deck package** (new cards) or **Import deck package with learning progress** (keeps card states, presets, and review logs). Review the deck, card, media and possible duplicate counts and confirm the progress and merge settings. Choose **Skip file** to leave that package out. NeonDojo supports templates, CSS, cloze, image occlusion, typed answers, audio clips, and **XG2Anki** positions (which automatically open on the interactive native board, with **Show original Anki card** available at any time).
- **Anki-compatible export:** Export a native NeonDojo deck as a self-contained `.apkg` (**Anki-compatible copy**) with SVG diagrams, answers, tags, and comments, or reimport one with **Import NeonDojo Anki deck**.
- **Live sync via AnkiConnect:** With Anki Desktop open locally, use **Send to Anki**, **Sync Anki reviews**, or **Sync reviews automatically** to keep native NeonDojo decks and review logs in sync (including replaying Anki ratings through FSRS for cards not yet rated in NeonDojo). Check linked decks and retry errors under **Anki sync**.

### Studying a card

![A flashcard asking "What move would you play?" on the board](images/study-card.webp)

1. Read the match/away/cube context header above the board (match length or money/Jacoby/Beaver rules, away scores, Crawford status, player on roll, cube value/owner, and dice).
2. Answer on the board or with the keyboard:
   - **Checker card:** Play the full legal move on the board (**Z** or **Undo step** reverses a step).
   - **Cube card:** Choose **No double** (**N**), **Double** (**D**), **Take** (**T**), or **Pass** (**P**).
3. Click **Check move** / **Check answer** (**Enter**) to grade your play, or **Show answer** (**A**) for self-assessment.
   - A legal answer with an equity loss below your configured **Error** threshold in **Settings → Analysis** (`0.020` by default) counts as **playable**; losses at or above that threshold count as an error.
   - After checking a checker card, toggle **Best decision** and **Your answer** to compare both moves on the board, use **Edit tags** inline, or click **Open in Analysis**.
4. Rate how well you recalled it: **Again** (**1**), **Hard** (**2**), **Good** (**3**), or **Easy** (**4**) — a subtle **Suggested rating based on your answer** hint guides you without overriding your choice. Native cards use FSRS at 90% target retention.

Use **Focus** for a larger board. After checking a checker move, press **Space** with the workspace focused to switch between the two plays. **Undo last rating** can restore an unchanged native schedule before the next answer or Anki export. Imported schedules follow the displayed home preset. At the end, **Practice missed cards** lets you retry errors without changing intervals.

```mermaid
stateDiagram-v2
  [*] --> New: card created
  New --> Answering: due or daily new allowance
  Answering --> Checked: Check move (graded)
  Answering --> Revealed: Show answer (self-assessment)
  Checked --> Scheduled: Again · Hard · Good · Easy
  Revealed --> Scheduled: Again · Hard · Good · Easy
  Scheduled --> Answering: next due date
  note right of Scheduled
    Again = 60 seconds
    first Hard = 10 minutes
    later intervals in whole days (FSRS)
  end note
```

Drag the vertical divider between the board and the controls panel to resize the board smoothly (double-click the divider or choose **View → Reset Pane Widths** to reset). NeonDojo shares your saved board width across flashcard reviews and practice dialogs.

> **Novice:** Rate honestly. Choosing *Again* simply schedules the card sooner — it is not a penalty.
>
> **Advanced:** Rate *after* reading the explanation. Grading evaluates your play; the FSRS rating tracks your memory.

Details: [Flashcards and Anki](../reference/study.md#flashcards-and-anki)

---

## Reports

![Reports archive with a money-game session and its two saved game reports](images/study-reports.webp)

A **learning review** archives your decisions from **Playing**. Money games generate a review automatically after each game; for point matches, create one via **Learning review** in the move history or **Create AI assessment** when the match finishes.

- **Filter & badges:** Filter the archive by **All**, **Point matches**, **Money**, or **Assessed**. Matches with a saved AI assessment show an **AI assessed** badge; hovering `—` in the PR column explains why assisted or unrated matches have no PR.
- **Decisions and attempts:** Lists first attempts, retries, and corrections. Click any row (or press **Enter**/**Space**) to inspect the archived board with **Initial**, **Arrows**, and **Final** views.
- **AI assessment** *(optional, point matches only)*: Summarizes your match across ten topics, highlights up to three key decisions linked to their boards, and suggests practice tasks. Configure OpenAI (default `gpt-6.2-sol` with selectable reasoning effort) or a compatible Chat Completions endpoint in **Settings → AI provider → Connection**. In [**Assessment prompt**](../reference/settings.md#ai-provider), choose an example or write your own instructions and click **Apply**. The provider receives your prompt. The match data omits personal names, free-text notes and raw SGF.
- Use **Left**/**Right** to switch report tabs, **⌘F** to search within a report, and **Escape** to return to the archive.

Details: [Reports](../reference/study.md#reports) · [AI assessment](../reference/study.md#ai-assessment)

---

## My recurring mistakes

![My recurring mistakes grouped by game plan and mistake type with a Practice button per group](images/study-mistakes.webp)

Choose a **Player**, and optionally filter by **Database**, **Game plan**, **Theme** (including **Bearoff**), **Score situation**, and **Minimum equity loss** (defaults to the **Blunder** threshold in Settings, `0.080`). Switch between **By impact** and **By loss rate** ranking. NeonDojo groups errors by game plan and mistake type:

| Column | Meaning |
| --- | --- |
| **Game plan** | *Opening*, *Pure race*, *Racing (contact)*, *Attacking / blitz*, *Priming*, or *Anchoring*. |
| **Mistake type** | *Checker play*, *Missed double*, *Premature double*, *Wrong take*, *Wrong pass*, or unclassified cube errors. |
| **Decisions / Error rate** | Evaluable decisions (`N`) and how often they crossed the loss cutoff (small samples under 30 decisions are dimmed with a caution tooltip). |
| **Total normalized equity loss** | Cumulative equity lost across all matching errors in the group. |
| **Earlier → recent** | Error rate in the older half of matches compared with the newer half. |
| **Equity loss per 100 decisions** | Long-run cost of the mistake group — your best indicator of what to drill first. |

- **Sticky Group Inspector:** Click any row to inspect its `#1`–`#20` largest errors in the right-hand inspector (stacked below on narrower windows) with a live board, match/away/cube context, **Showing best** / **Showing played** toggle, **Practice**, **Add to deck**, and **Explore in Positions**. Each row also offers direct **Explore in Positions** and **Add to deck** actions.
- **Mistake practice:** Click **Practice** on any group to drill up to 20 saved examples (largest losses first) using full keyboard controls (**Enter** check/continue, **A** reveal, **Z** undo step, **N**/**D**/**T**/**P** cube actions, **Space** toggle your move / best play). Missed-double, wrong-take, and wrong-pass rounds mix in correct decisions so you cannot guess the answer from the topic. Feedback includes **What the plays do differently**, **Add to deck**, and **Open in Analysis**; finishing displays a **Session summary** comparing **Practice avg loss** against **Original avg loss** with one-click **Add missed positions to deck**.
- Tick **Only matches played without learning aids** to restrict statistics and drills to imported matches and Competition games played without hints.

> **Advanced:** Prioritize groups with the highest *equity loss per 100 decisions* across at least two matches. A frequent medium error costs more over time than a single rare blunder.
>
> **Pro:** Each match contributes only decisions from its **Displayed analysis** — NeonDojo never mixes evaluations from different analyses.

Details: [My recurring mistakes](../reference/study.md#my-recurring-mistakes)

---

## Practice history

![Practice history with checked answers per day, player, game plan and error type](images/study-history.webp)

**Practice history** logs checked answers from recurring-mistake drills, [All analyzed decisions](library.md#all-analyzed-decisions), **Similar positions**, and **Transfer practice**. Use the segmented chart switcher (**Mistakes**, **Practice similar positions**, **Transfer practice**) to inspect trend charts with hover tooltips, filter mistake sessions by player or group, click **Practice again** on any row to re-drill that group, and review Transfer rounds in their 6-column table.

---

[← Analysis](analysis.md) · [Next: Library, Positions & Players →](library.md)
