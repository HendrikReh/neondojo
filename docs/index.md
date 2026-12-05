# NeonDojo documentation

NeonDojo is a local backgammon study app for Apple Silicon Macs. Import matches, review checker plays and cube decisions, and practice positions from your own games.

## Getting started on macOS

1. Build and open the app, connect your PostgreSQL library, and check GNUbg in **Settings → Engines**. [Installation and first launch](https://github.com/HendrikReh/neondojo/blob/main/README.md#quick-start)
2. Press **⌘O** to import a match. The walkthrough uses an included tournament match and shows how to analyze one game and compare your move with the engine’s choice. [Analyze your first match](https://github.com/HendrikReh/neondojo/blob/main/README.md#analyze-your-first-match)
3. Keep a decision for practice. In **Analysis → Study cards**, choose or create a deck and select **Add current position**. In **Study → Flashcards & Anki**, select the deck and click **Review due cards**. Check your answer and rate the card to schedule its next review. [Creating cards](user-guide/README.md#study-cards) · [Studying a card](user-guide/README.md#studying-a-card)

To play against the computer, press **⌘N** and choose a play mode. **Tutor** can warn you before you commit a move. [Starting a match](user-guide/README.md#starting-a-match) · [Illustrated user guide](user-guide/README.md)

## Feature reference

| To… | Open |
| --- | --- |
| Play a match or money session against an engine | [Playing](reference/playing.md) |
| Review a move, compare candidates, or analyze a match | [Analysis](reference/analysis.md) |
| Import matches, find positions, or manage players | [Match library, positions and players](reference/library.md) |
| Practice recurring mistakes or review flashcards | [Study](reference/study.md) |
| Configure engines, profiles, or board artwork | [Settings](reference/settings.md) |
| Run an engine duel or back up your database | [Extras](reference/extras.md) |

## Development

Start with the [architecture overview](development/architecture.md), the [API reference](development/api.md), or the [testing guide](development/testing.md). For the built-in NeonGammon engine, its bundled assets and the developer setup, see [NeonGammon (native)](neongammon-native.md).
