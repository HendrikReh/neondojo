---
type: Reference
title: "Stratified rollouts and trial perspective"
description: "Check Stage 13 candidate filters, paired cube branches, trial horizons and stopping rules."
tags: [neongammon, rollout, dice, variance]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: ngroll
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md#4-variance-reduction-vr"
    title: "Trial phases and rollout statistics"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/engine.md"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: trial
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/rollout_trial.cpp#L319"
    title: "C++ trial and variance reduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:57:39Z"
  - id: dice
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/rollout_dice.cpp"
    title: "Stratified dice and multiplicities"
    author: "human:HendrikReh"
    last_modified: "2026-11-30T10:06:07Z"
  - id: model
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94"
    title: "Stage 13 inputs, specialist trunks and outputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: release
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43"
    title: "NeonGammon 6.0.0 model, ABI and API changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: paired
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/tests/test_paired_cube_gap_se.py"
    title: "Paired double gap regression tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T09:40:04Z"
  - id: desktop
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md#position-rollouts"
    title: "NeonDojo checker uncertainty"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: next
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L20-L77"
    title: "Unreleased Stage 13 and Stage 11R changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: stopping
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/rollout.md#L1667-L1681"
    title: "Batch limits and branch standard errors"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: cases
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L750-L874"
    title: "Stage 13 rollout option tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: options
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/facade.py#L415-L450"
    title: "Stage 13 rollout option validation"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: screen
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/rollout.md#L870-L892"
    title: "Stage 13 branch independence and initial move filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: limits
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/direct_cubeful.py#L505-L574"
    title: "Stage 13 depth pair validation and default screens"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: stops
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L1327-L1368"
    title: "Paired truncation values, invalid depths and checker screening"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: branches
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_rollout.cpp#L338-L695"
    title: "Branch states, expected replies and common dice"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: tests
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_rollout_branches.py"
    title: "Cube decisions on separate boards"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
---

A full rollout plays through to the result or an eligible shortcut such as a pass. Stage 11R can use a [bearoff lookup](bearoff.md). Stage 13 evaluates bearoffs in the network.[^model] A truncated rollout evaluates the remaining position at one or more configured half-move horizons. Record the trial count, seed, horizons, play settings and standard error with the estimate.[^ngroll][^engine]

# Which player moves first?

Checker comparisons start after the candidate move. At entry the trial flips the board, cube ownership and away scores for the opponent. A cube decision starts before the roll with the initial player still to act. Subsequent half-moves keep the cube context aligned with the [board](boards.md).[^ngroll][^trial]

# Which Stage 13 moves get a rollout?

In the standalone source checkout the initial checker screen depends on the level. Compare the candidate’s returned depth with the level requested.[^screen][^limits][^stops]

| Level | Screen depth | Default initial shortlist |
| --- | --- | --- |
| 1T | 1-ply | Up to 5 within 0.08 equity of the best |
| 2T and 3T | 3-ply | Up to 6 within 0.10 |
| `rollout` | 3-ply | Up to 5 within 0.08 |

An omitted play can still get a rollout if its screen value puts it among the top two after the initial rollouts. Otherwise it retains that earlier evaluation.[^screen]

Stage 13’s 3T preset averages the values at 7 and 21 half-moves within each of 360 trials. Stage 11R’s 3T stops at 7. A custom Stage 13 rollout accepts `truncation_depth=(7, 21)`. The two depths must increase and the first must be at least 2. See [Stage 13 measurements](../metrics/stage-13-rollouts.md) for the difference between the two versions of 3T.[^engine][^limits][^stops]

# Why the dice matter

Stratification balances dice sequences across trials. Variance reduction compares the sampled roll against an expectation across the [weighted roll set](../metrics/dice-equity.md) and corrects for estimated luck. The move-selection policy and the evaluation used for that correction can differ. The uncertainty of the estimated difference matters when interpreting a [saved comparison](../neondojo/rollouts.md).[^dice][^trial][^ngroll]

For Stage 13 cube rollouts in the standalone checkout, no double and double/take use the same dice for a given trial and half-move. They can choose different plays because the cube states differ. Each branch tracks its own board and corrects luck against its own mean over 21 rolls. A pass in one branch leaves the other branch’s dice sequence intact.[^screen][^branches][^tests]

# How uncertain is the cube gap?

Both Stage 13 and Stage 11R expose `equity_double_gap_se` for cube rollouts. It measures uncertainty in double/take minus no double using the differences within shared trials. Combining two marginal errors as if the trials were independent would lose their covariance. The [desktop checker comparison](../neondojo/rollouts.md) is a different calculation.[^release][^paired][^desktop]

# When does the next batch run?

In the unreleased standalone checkout, `target_se=0.0` disables adaptive stopping. For a positive target, Stage 13 continues until both `equity_nd_se` and `equity_dt_se` are at most the target or it reaches `max_batches` (default 50). Each rolled checker candidate has its own stopping test. With a multiple of 36 trials per batch, the batches follow one continuous trial sequence. Stage 11R checks the raw branch errors before scaling the double/take error. The truncated presets reject both options.[^stopping][^next]

The published Stage 13 implementation ignored these stopping options and ran one batch. The source checkout also rejects a numeric `prefilter_threshold` or `cubeful_trial_moves=False` on Stage 13. Record the [build](analyzer.md#which-extension-should-i-load) when reproducing a trial count.[^next][^cases][^options]

[NeonGammon](index.md) · [All topics](../index.md)

[^ngroll]: NeonGammon · [Trial phases and rollout statistics](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md#4-variance-reduction-vr) · `docs/rollout.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/engine.md) · `docs/engine.md`
[^trial]: NeonGammon · [C++ trial and variance reduction](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/rollout_trial.cpp#L319) · `cpp/src/rollout_trial.cpp`
[^dice]: NeonGammon · [Stratified dice and multiplicities](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/rollout_dice.cpp) · `cpp/src/rollout_dice.cpp`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
[^release]: NeonGammon · [NeonGammon 6.0.0 model, ABI and API changes](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43) · `CHANGELOG.md`
[^paired]: NeonGammon · [Paired double gap regression tests](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/tests/test_paired_cube_gap_se.py) · `tests/test_paired_cube_gap_se.py`
[^desktop]: NeonDojo · [NeonDojo checker uncertainty](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md#position-rollouts) · `docs/reference/analysis.md`
[^next]: NeonGammon · [Unreleased Stage 13 and Stage 11R changes](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L20-L77) · `CHANGELOG.md`
[^stopping]: NeonGammon · [Batch limits and branch standard errors](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/rollout.md#L1667-L1681) · `docs/rollout.md`
[^cases]: NeonGammon · [Stage 13 rollout option tests](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L750-L874) · `tests/test_stage13.py`
[^options]: NeonGammon · [Stage 13 rollout option validation](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/facade.py#L415-L450) · `python/neongammon/facade.py`
[^screen]: NeonGammon · [Stage 13 branch independence and initial move filters](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/rollout.md#L870-L892) · `docs/rollout.md`
[^limits]: NeonGammon · [Stage 13 depth pair validation and default screens](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/direct_cubeful.py#L505-L574) · `python/neongammon/direct_cubeful.py`
[^stops]: NeonGammon · [Paired truncation values, invalid depths and checker screening](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L1327-L1368) · `tests/test_stage13.py`
[^branches]: NeonGammon · [Branch states, expected replies and common dice](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_rollout.cpp#L338-L695) · `cpp/src/direct_cubeful_rollout.cpp`
[^tests]: NeonGammon · [Cube decisions on separate boards](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_rollout_branches.py) · `tests/test_rollout_branches.py`
