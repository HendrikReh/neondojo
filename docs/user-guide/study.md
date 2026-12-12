# 3. Study & Flashcards

**Study** (named **Lernen** in German) turns your games and analyses into deliberate practice. It combines spaced-repetition flashcards (FSRS), Anki deck exchange, learning reports, recurring-mistake drills, and practice history across five tabs.

[← Analysis](analysis.md) · [Next: Library, Positions & Players →](library.md) · [Full Study reference](../reference/study.md)

---

## Overview

![Study overview with the next step, due flashcards and recurring mistakes](images/study-overview.webp)

- **Next step:** Recommends what to do right now. **Review due cards** opens the deck holding the oldest due card. If no cards are due, **Practice mistake group** opens your costliest recurring mistake group (with at least 30 evaluable decisions across at least 2 matches).
- **Due flashcards:** Shows today's due reviews and new cards separately. **New cards per day** (0–1,000, default 10) caps daily new native cards; set to `0` to pause new cards while keeping due reviews active.
- **My recurring mistakes:** Preselects **My player profile** (from Settings) and shows up to three recurring mistake groups. Click **Open mistake overview** for the full table.

Details: [Study overview](../reference/study.md#study)

---

## Flashcards & Anki

![Flashcards & Anki with the Training deck selected, card search, and review actions](images/study-flashcards.webp)

### Organizing and searching cards

- **Decks:** Choose a deck, **All flashcards**, or **Without a deck**. Open **Deck actions → Manage decks** to create, rename, or delete decks.
- **Search & filters:** Filter by text, player on roll, topic tags (`cube::take-point` matches subtopics), game plan, card type, or review status (**New**, **Due**, **Reviewed**). Select up to 200 cards for bulk **Add to deck**, **Move cards**, **Remove from this deck**, or **Delete permanently**.
- **Study now:** Starts FSRS review for the selected deck (or the recommended deck when viewing All flashcards).
- **Practice results:** Runs a shuffled extra round of 10 or 20 cards matching your current filters without affecting FSRS schedules. **Retry errors and marked cards** repeats misses; **Resume practice** reopens the latest round.
- **Extra study tools:**
  - **Timed preview** steps through 10 or 20 cards with separate question and answer timers.
  - **Pip count practice** quizzes both sides' pip counts on the previewed card.
  - **Cube score variants** tests a cube card at money play and two match scores.
  - Expand **Transfer practice and saved topics** to store named filter sets (**Saved topics**) or run **Transfer practice** (baseline and follow-up rounds of unseen positions 7–14 days later).
- **Find duplicates:** Locates shared cards or separately stored copies of identical decisions so you can consolidate them.

### Exporting, importing, and syncing with Anki

NeonDojo reads and writes Anki packages natively in Rust — no Python setup required:

- **Portable NeonDojo decks (`.ndeck`):** Choose **Deck actions → Export NeonDojo deck (.ndeck)** (content only or with learning progress) for full-fidelity backup or sharing. Open `.ndeck` files directly from Finder or via **Import deck package**.
- **Third-party Anki packages (`.apkg` / `.colpkg` up to 1 GiB):** Choose **Import deck package** (new cards) or **Import deck package with learning progress** (keeps card states, presets, and review logs). Supports templates, CSS, cloze, image occlusion, typed answers, audio clips, and **XG2Anki** positions (which automatically open on the interactive native board, with **Show original Anki card** available at any time).
- **Anki-compatible export:** Export a native NeonDojo deck as a self-contained `.apkg` (**Anki-compatible copy**) with SVG diagrams, answers, tags, and comments, or reimport one with **Import NeonDojo Anki deck**.
- **Live sync via AnkiConnect:** With Anki Desktop open locally, use **Send to Anki**, **Sync Anki reviews**, or **Sync reviews automatically** to keep native NeonDojo decks and review logs in sync (including replaying Anki ratings through FSRS for cards not yet rated in NeonDojo). Check linked decks and retry errors under **Anki sync**.

### Studying a card

![A flashcard asking "What move would you play?" on the board](images/study-card.webp)

1. Read the match length (or money/Jacoby status), score, player on roll, and cube context.
2. Answer on the board or with the keyboard:
   - **Checker card:** Play the full legal move on the board (**Z** or **Undo step** reverses a step).
   - **Cube card:** Choose **No double** (**N**), **Double** (**D**), **Take** (**T**), or **Pass** (**P**).
3. Click **Check move** / **Check answer** (**Enter**) to grade your play, or **Show answer** (**A**) for self-assessment.
   - A legal answer with an equity loss below your configured **Error** threshold in **Settings → Analysis** (`0.020` by default) counts as **playable**; losses at or above that threshold count as an error.
   - After checking a checker card, toggle **Best decision** and **Your answer** to compare both moves on the board.
4. Rate how well you recalled it: **Again** (**1**), **Hard** (**2**), **Good** (**3**), or **Easy** (**4**). Native cards use FSRS at 90% target retention.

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

- **Decisions and attempts:** Lists first attempts, retries, and corrections. Click any row (or press **Enter**/**Space**) to inspect the archived board with **Initial**, **Arrows**, and **Final** views.
- **AI assessment** *(optional, point matches only)*: Summarizes your match across ten topics, highlights up to three key decisions linked to their boards, and suggests practice tasks. Configure OpenAI (default `gpt-6.2-sol` with selectable reasoning effort) or a compatible Chat Completions endpoint in **Settings → AI provider**. Requests omit personal names, free-text notes, and raw SGF.
- Use **Left**/**Right** to switch report tabs, **⌘F** to search within a report, and **Escape** to return to the archive.

Details: [Reports](../reference/study.md#reports) · [AI assessment](../reference/study.md#ai-assessment)

---

## My recurring mistakes

![My recurring mistakes grouped by game plan and mistake type with a Practice button per group](images/study-mistakes.webp)

Choose a **Player**, and optionally filter by **Database**, **Game plan**, and **Minimum equity loss** (defaults to the **Blunder** threshold in Settings, `0.080`). NeonDojo groups errors by game plan and mistake type:

| Column | Meaning |
| --- | --- |
| **Game plan** | *Opening*, *Pure race*, *Racing (contact)*, *Attacking / blitz*, *Priming*, or *Anchoring*. |
| **Mistake type** | *Checker play*, *Missed double*, *Premature double*, *Wrong take*, *Wrong pass*, or unclassified cube errors. |
| **Evaluable decisions / Error rate** | How often the situation occurred and how often it crossed the loss cutoff (small samples under 30 decisions are marked). |
| **Earlier → recent** | Error rate in the older half of matches compared with the newer half. |
| **Equity loss per 100 decisions** | Long-run cost of the mistake group — your best indicator of what to drill first. |

- Click **Practice** on any group to drill up to 20 saved examples (largest losses first). Missed-double, wrong-take, and wrong-pass rounds mix in correct decisions so you cannot guess the answer from the topic.
- Tick **Only matches played without learning aids** to restrict statistics and drills to imported matches and Competition games played without hints.

> **Advanced:** Prioritize groups with the highest *equity loss per 100 decisions* across at least two matches. A frequent medium error costs more over time than a single rare blunder.
>
> **Pro:** Each match contributes only decisions from its **Displayed analysis** — NeonDojo never mixes evaluations from different analyses.

Details: [My recurring mistakes](../reference/study.md#my-recurring-mistakes)

---

## Practice history

![Practice history with checked answers per day, player, game plan and error type](images/study-history.webp)

**Practice history** logs checked answers from recurring-mistake drills and [All analyzed decisions](library.md#all-analyzed-decisions) grouped by local calendar day, player, game plan, and error type (showing count, exact matches, and mean equity loss). Rounds from **Similar positions** practice appear in their own section with a rolling-average chart.

---

[← Analysis](analysis.md) · [Next: Library, Positions & Players →](library.md)
