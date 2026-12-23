---
hide:
  - navigation
  - toc
---

<div class="handbook-hero" id="neondojo-documentation" markdown="1">

Player handbook

# NeonDojo

Play backgammon on your Mac, review tricky moves and make flashcards from your own matches.

[Open the player guide](user-guide/README.md) [Try the opening 3–1](user-guide/README.md#your-first-decision)

</div>

<div class="paths" markdown="1">

## Choose your path

- [Play a match](user-guide/playing.md#starting-a-match) Start a Tutor match and try a second move before you reveal the best play.
- [Review a decision](user-guide/analysis.md#opening-a-match) Open a match, compare two moves and see how your opponent could reply.
- [Study with flashcards](user-guide/study.md#studying-a-card) Play a saved position from memory and rate how well you knew the answer.

</div>

<div class="directory" markdown="1">
<div markdown="1">

## Getting started on macOS

[Download NeonDojo 3.1.1](https://github.com/HendrikReh/neondojo/releases/tag/v3.1.1)
for Apple Silicon (**M2 or later**) and macOS 14 or later (Apple M1 Macs are not supported by NeonGammon 6.0.0 and should stay on [v2.12.0](https://github.com/HendrikReh/neondojo/releases/tag/v2.12.0)). The app is signed with Developer ID
and notarized by Apple. [Check the SHA-256 sums](https://github.com/HendrikReh/neondojo/releases/download/v3.1.1/SHA256SUMS)
or [follow the first-launch guide](user-guide/README.md#first-launch).
The practice game works with an empty library and the built-in NeonGammon engine.

**Can your opponent hit a checker?** Play the [opening 3–1](user-guide/README.md#your-first-decision),
then [give Black a 4–2](user-guide/analysis.md#trying-two-lines) on both boards.
[Save the decision as a card](user-guide/analysis.md#study-cards) to try it again later.

## Common tasks

- [Set up a position without a match](user-guide/library.md#build-a-position-without-a-match)
- [Search analyzed decisions](user-guide/library.md#all-analyzed-decisions) or [find similar boards](user-guide/library.md#similar-positions)
- [Read equity, luck and player ratings](user-guide/reading-results.md)
- [Back up your library](user-guide/settings-and-extras.md#database-backup)
- [Find shortcuts, troubleshooting and the glossary](user-guide/reference-and-help.md)

</div>
<div markdown="1">

## Feature reference

- [Playing](reference/playing.md) covers feedback modes and match rules.
- [Analysis](reference/analysis.md) explains move, dice and cube evaluations.
- [Library and players](reference/library.md) lists import formats and rating rules.
- [Study and Anki](reference/study.md) explains scheduling and sync.
- [Settings and engines](reference/settings.md) compares profiles and search depths.
- [Extras](reference/extras.md) covers backups, benchmarks and engine duels.
- [HedgeHog comparison](reference/hedgehog-comparison.md) maps familiar workflows to NeonDojo.

## Testing & development

Start with the [QA guide](testing/README.md), [automated checks](development/testing.md)
or [import results](import-corpus-results.md). For implementation details, see
[architecture and storage](development/architecture.md), the
[AI Assessment Prompt Pipeline](development/ai-assessment-prompt-pipeline.md),
the [backend API](development/api.md) and
[NeonGammon in NeonDojo](neongammon-native.md).

[UI navigation](ui-navigation.md) · [Typography](typography.md) · [Action icons](design/action-icons-proposal.md)

</div>
</div>
