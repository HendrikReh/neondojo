# Playing workspace review

Reviewed on December 13, 2026 at `965a6e4d`. This records the findings and proposals before implementation. See [Playing](../reference/playing.md) for the updated controls.

![The Playing workspace with move history, board and turn controls](../user-guide/images/playing-match.webp)

## What to preserve

Keep the board central, player orientation stable, and the action column at a fixed width. Keep keyboard play, VoiceOver, explicit confirmation, silent undo and the existing isolation of animation frames from history rendering. In Competition, keep hints, pip counts, assessments and engine suggestions hidden until review is permitted.

## Priorities

| Priority | Observed behavior | Recommendation |
| --- | --- | --- |
| P0 | A checker preview in Final uses the resulting board but the side cards count the initial board. | Resolve one displayed position for pips and borne-off counts. For 13/10 13/11, White goes from 167 to 162. Test hits and bear-offs as well. |
| P0 | Retry on a failed history read reloads the session and can discard local steps. | Retry the revision-specific read, preserve selection and dice order, and ignore stale results. |
| P1 | Each checker flight and pause locks input for 325 ms. Four steps cost 1.3 seconds. | Separate human and opponent timing, support Reduce Motion, allow one legal step ahead, and let players skip opponent animation. |
| P1 | A tall toolbar and changing help text compete with turn controls at 1200 × 720. | Compact the toolbar, move resignation under More, prioritize the current action and offer compact scores and a distraction-free layout. Keep the existing scoreboard available. |
| P1 | Coach puts Try again behind Details. Busy messages can attribute all work to the bot. | Put Continue, Try again and Explain together. Identify the operation, engine where known, and time for long waits. |
| P1 | One click can permanently affect ratings. A checker assessment can hide a missed double on the same row. | Warn before leaving unassisted Competition, display assistance separately from mode, and show both decision kinds and original attempts. |
| P2 | Preview generation rescans paths on hover. Long games build rows outside the viewport. | Cache stable previews, virtualize variable-height history, retain compatible snapshots, and instrument turn latency. |

## Interaction and visualization

Show the next die, remaining steps on doubles, current notation, forced moves and pass status. Distinguish the immediate arrow from its continuation, mark hits and destinations and allow legal source highlights. Use the player's perspective for the pip difference. Let players step through history with the keyboard, filter errors, blunders, cube decisions and marks, and see the latest move with history collapsed. Show loss magnitude as well as severity text. Keep missing evaluations distinct from zero.

Separate calibrated difficulty from depth, explain the presets, emphasize common lengths, and offer repeat settings, rematch and reversed colors. Use the same supported strengths as the engine configuration.

## Study and play proposals

- Mark a specific decision for later study without revealing an answer. Preserve its match, game and move occurrence across revisions.
- Replay the previous turn and explore legal alternatives on a temporary board with an explicit return to the original draft.
- Focus Coach interruptions on checker, cube or race decisions.
- Offer an optional delay and reserve clock. Expiration must have a clearly stated effect.
- Surface three high-loss decisions after play and provide a route to study cards. Preserve first attempts and avoid leaking feedback into Competition.

## Performance evidence

An isolated optimized Rust harness on Apple Silicon timed `interaction_state_at` and `dice_usage_with_blocked` before the first step, cycling through legal sources. Five repeat runs each used one warm-up and eleven timed batches of 100 operations. The table gives the median of run medians. It excludes drawing, engine work and persistence.

| Position | Roll | Legal paths | Time per operation |
| --- | --- | ---: | ---: |
| After White 13/10 13/11 and Black 24/18 13/11 | 4–2 | 74 | 6.6 µs |
| Same checker arrangement | 2–2 | 1,549 | 96 µs |
| Synthetic position | 2–2 | 9,154 | 1.00 ms |

The synthetic board has one white checker on each point from 3 through 12, five on 13, and black stacks of 3, 5, 4 and 3 on 17, 19, 22 and 24. White is on roll. A cold run took 3.2 ms in this case. Measure input to next playable turn separately from this calculation.

### Comparison after implementation

A follow-up run alternated the original checker code at `ea9b1832` and the updated code five times with the same release libraries and batch sizes. The values below are medians of the five batch medians for each version.

| Roll and legal paths | Before | After |
| --- | ---: | ---: |
| 4–2, 74 paths | 7.47 µs | 3.97 µs |
| 2–2, 1,549 paths | 112.35 µs | 59.88 µs |
| 2–2, 9,154 paths | 1.89 ms | 1.12 ms |

The machine was also compiling the workspace. The synthetic case varied most, with run medians between 0.45 and 1.59 ms after the change. These measurements cover a full preview rebuild. Hovering over a different source now reuses the already computed previews. Neither measurement includes time waiting for a bot reply.

## Verification targets

Exercise English and German at minimum and large desktop sizes. Cover partial turns, doubles, manual dice, both colors, two humans, history failure and recovery, cube responses, Crawford, paused and finished money games, and switching modes. Verify that learning aids never restore rating eligibility after a return to Competition. Keep any imported or user-owned examples outside the repository.

## Implementation decisions

Classic retains the original scoreboard by default. Compact and Focus are optional. The practice clock warns on overtime and lets the game continue. Its preset is local and its elapsed time is transient. Neither time nor layout is part of match scoring.

Playing stores study marks by session, game and history index. The learning review ranks actual played decisions and links to the recorded occurrence for the existing Analysis and deck workflow. A Playing review alone does not provide an Analysis job ID.

History now prepares row indices once per revision or filter change. At 40 matching rows it switches to GPUI’s variable-height list. Checker previews reuse the source choices and board interaction state. Debug timings distinguish decision analysis, the native turn and persistence. The original measurements above cover preview calculations only.

See [Playing controls](../reference/playing.md#layout-and-practice-controls) and the [guide](../user-guide/playing.md#practise-and-review) for operation and shortcuts.
