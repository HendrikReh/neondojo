# NeonDojo Documentation

NeonDojo is a native macOS backgammon study and play application for Apple Silicon Macs. Import matches, review checker plays and cube decisions across four engines (**NeonGammon**, **PureTD**, **GNUbg**, and optional **TachiAI**), run local rollouts, and drill mistakes with FSRS flashcards.

---

## Choose your path

| Audience | Start here |
| --- | --- |
| **Players & Learners** | [Illustrated User Guide](user-guide/README.md) — chapter-by-chapter tour of Playing, Analysis, Study, Library, Extras, Settings, learning paths, shortcuts, and glossary. |
| **Testers & QA** | [Tester & QA Guide](testing/README.md) — disposable libraries, manual release smoke checklists, opening-book and Anki checks, and [Automated Verification](development/testing.md). |
| **Developers** | [Architecture & Storage](development/architecture.md) · [Backend Facade & API](development/api.md) · [NeonGammon Engine](neongammon-native.md) · [UI Conventions](ui-navigation.md). |

---

## Getting started on macOS

1. Launch **NeonDojo.app**, open or create your SQLite library (**File → Library File…**), and verify **GNUbg** in **Settings → Engines**. [Installation & Quick Start](https://github.com/HendrikReh/neondojo/blob/main/README.md#quick-start)
2. Press **⌘O** to import a match and review your first game move by move. [Analyze your first match](https://github.com/HendrikReh/neondojo/blob/main/README.md#analyze-your-first-match)
3. Turn mistakes into flashcards: in **Analysis → Study cards**, pick or create a deck and click **Add current position**; then open **Study → Flashcards & Anki** and click **Review due cards**. [Study cards](user-guide/analysis.md#study-cards) · [Studying a card](user-guide/study.md#studying-a-card)
4. Press **⌘N** to start a match against an engine (try **Tutor** or **Coach** mode) or play **Two Humans**. [Playing](user-guide/playing.md)

---

## Feature reference

Exact behavior, limits, and edge cases for every workspace:

| To… | Open |
| --- | --- |
| Play matches or money sessions against an engine or another human | [Playing](reference/playing.md) |
| Review moves, compare engines, run rollouts, or analyze matches | [Analysis](reference/analysis.md) |
| Import matches, find duplicates/positions, or manage players | [Match Library, Positions & Players](reference/library.md) |
| Drill recurring mistakes, review flashcards, or sync with Anki | [Study & Anki](reference/study.md) |
| Configure engines, thread budgets, profiles, or board artwork | [Settings, Engines & Profiles](reference/settings.md) |
| Run benchmarks, engine duels, or SQLite library backups | [Extras & Backup](reference/extras.md) |
| Compare workflow concepts with HedgeHog | [HedgeHog Comparison](reference/hedgehog-comparison.md) |

---

## Testing & development

- **Testers & QA:** Start with the [Tester & QA Guide](testing/README.md), then run automated suites from [Verification & Tests](development/testing.md) or check [Import Corpus Results](import-corpus-results.md).
- **Developers:** Start with [Architecture & Storage](development/architecture.md), [Backend Facade & API](development/api.md), and [NeonGammon Engine](neongammon-native.md). UI conventions live in [UI Navigation](ui-navigation.md), [Typography](typography.md), and [Action Icons](design/action-icons-proposal.md).
