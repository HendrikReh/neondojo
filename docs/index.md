# NeonDojo Documentation

NeonDojo helps you play and study backgammon on an Apple Silicon Mac.
Start with a single question. **Can your opponent hit a checker after your move?**

## Getting started on macOS

[Open the illustrated user guide](user-guide/README.md) to choose your first
profile and try a [short practice game](user-guide/README.md#your-first-decision).
The example works with the built-in analysis engine and an empty library.
Once you have tried the 3–1, use [Pin A, Pin B and Explore](user-guide/analysis.md#trying-two-lines)
to see the opponent’s reply.

## Choose your path

| I want to… | Try this |
| --- | --- |
| Play against the computer | [Start a Tutor match](user-guide/playing.md#starting-a-match) and try a second move before asking for the solution. |
| Understand my last game | [Open a match](user-guide/analysis.md#opening-a-match) and [compare two replies](user-guide/analysis.md#trying-two-lines). |
| Remember an idea | [Make one card](user-guide/analysis.md#study-cards) and [answer it from memory](user-guide/study.md#studying-a-card). |
| Find other examples | [Search analyzed decisions](user-guide/library.md#all-analyzed-decisions) or [look for similar boards](user-guide/library.md#similar-positions). |
| Keep my work safe | [Export a library backup](user-guide/settings-and-extras.md#database-backup). |
| Understand a number or a report | [Read real examples of equity, ratings, luck and practice results](user-guide/reading-results.md). |
| Find a control or fix a problem | [Shortcuts, troubleshooting and glossary](user-guide/reference-and-help.md) |

## Feature reference

Use these pages for exact rules and exceptions after trying a task in the guide.

| Question | Reference |
| --- | --- |
| What does each feedback mode reveal? | [Playing](reference/playing.md) |
| How are moves, dice and cube decisions evaluated? | [Analysis](reference/analysis.md) |
| Which files import and which matches count? | [Match library, positions and players](reference/library.md) |
| What changes a review date or syncs with Anki? | [Study and Anki](reference/study.md) |
| Which engines, depths and settings are available? | [Settings, engines and profiles](reference/settings.md) |
| What happens during a backup, benchmark or duel? | [Extras](reference/extras.md) |
| Where can I find a familiar HedgeHog workflow? | [HedgeHog comparison](reference/hedgehog-comparison.md) |

## Testing & development

- **Testers** can follow the [Tester & QA Guide](testing/README.md), [automated verification](development/testing.md) and [import corpus results](import-corpus-results.md).
- **Developers** can start with [Architecture & Storage](development/architecture.md), [Backend Facade & API](development/api.md) and the [NeonGammon engine](neongammon-native.md). For desktop conventions see [UI navigation](ui-navigation.md), [typography](typography.md) and [action icons](design/action-icons-proposal.md).
