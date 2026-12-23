---
type: Reference
title: "Stratified rollouts and trial perspective"
description: "Trace checker and cube trials, their standard errors and the stopping rules for each model."
tags: [neongammon, rollout, dice, variance]
generated: { by: "codex/gpt-6", at: "2026-12-23T15:07:43Z" }
status: stable
stale_after: "2027-03-23T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: ngroll
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md#4-variance-reduction-vr"
    title: "Trial phases and rollout statistics"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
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
    resource: "https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/CHANGELOG.md#L20-L77"
    title: "Unreleased Stage 13 and Stage 11R changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T14:15:16Z"
  - id: stopping
    resource: "https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/docs/rollout.md#L1640-L1654"
    title: "Batch limits and branch standard errors"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T07:06:40Z"
  - id: cases
    resource: "https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/tests/test_stage13.py#L620-L721"
    title: "Stage 13 rollout option tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T14:15:16Z"
  - id: options
    resource: "https://github.com/HendrikReh/neongammon/blob/59bc5a4d763dfd50750c0198b12efb3596d06cf1/python/neongammon/facade.py#L537-L587"
    title: "Stage 13 rollout option validation"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T14:32:24Z"
---

A full rollout plays through to the result or an eligible shortcut such as a pass. Stage 11R can use a [bearoff lookup](bearoff.md). Stage 13 evaluates bearoffs in the network.[^model] A truncated rollout evaluates the remaining position at a configured half-move horizon. Record the trial count, seed, horizon, play settings and standard error with the estimate.[^ngroll][^engine]

# Which player moves first?

Checker comparisons start after the candidate move. At entry the trial flips the board, cube ownership and away scores for the opponent. A cube decision starts before the roll with the initial player still to act. Subsequent half-moves keep the cube context aligned with the [board](boards.md).[^ngroll][^trial]

# Why the dice matter

Stratification balances dice sequences across trials. Variance reduction compares the sampled roll against an expectation across the [weighted roll set](../metrics/dice-equity.md) and corrects for estimated luck. The move-selection policy and the evaluation used for that correction can differ. The uncertainty of the estimated difference matters when interpreting a [saved comparison](../neondojo/rollouts.md).[^dice][^trial][^ngroll]

# How uncertain is the cube gap?

Both Stage 13 and Stage 11R expose `equity_double_gap_se` for cube rollouts. It measures uncertainty in double/take minus no double using the differences within shared trials. Combining two marginal errors as if the trials were independent would lose their covariance. The [desktop checker comparison](../neondojo/rollouts.md) is a different calculation.[^release][^paired][^desktop]

# When does the next batch run?

In the unreleased standalone checkout, `target_se=0.0` disables adaptive stopping. For a positive target, Stage 13 continues until both `equity_nd_se` and `equity_dt_se` are at most the target or it reaches `max_batches` (default 50). Each rolled checker candidate has its own stopping test. With a multiple of 36 trials per batch, the batches follow one continuous trial sequence. Stage 11R checks the raw branch errors before scaling the double/take error. The truncated presets reject both options.[^stopping][^next]

The published Stage 13 implementation ignored these stopping options and ran one batch. The source checkout also rejects a numeric `prefilter_threshold` or `cubeful_trial_moves=False` on Stage 13. Record the [build](analyzer.md#which-extension-should-i-load) when reproducing a trial count.[^next][^cases][^options]

[NeonGammon](index.md) · [All topics](../index.md)

[^ngroll]: NeonGammon · [Trial phases and rollout statistics](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md#4-variance-reduction-vr) · `docs/rollout.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md) · `docs/engine.md`
[^trial]: NeonGammon · [C++ trial and variance reduction](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/rollout_trial.cpp#L319) · `cpp/src/rollout_trial.cpp`
[^dice]: NeonGammon · [Stratified dice and multiplicities](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/rollout_dice.cpp) · `cpp/src/rollout_dice.cpp`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
[^release]: NeonGammon · [NeonGammon 6.0.0 model, ABI and API changes](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43) · `CHANGELOG.md`
[^paired]: NeonGammon · [Paired double gap regression tests](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/tests/test_paired_cube_gap_se.py) · `tests/test_paired_cube_gap_se.py`
[^desktop]: NeonDojo · [NeonDojo checker uncertainty](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md#position-rollouts) · `docs/reference/analysis.md`
[^next]: NeonGammon · [Unreleased Stage 13 and Stage 11R changes](https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/CHANGELOG.md#L20-L77) · `CHANGELOG.md`
[^stopping]: NeonGammon · [Batch limits and branch standard errors](https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/docs/rollout.md#L1640-L1654) · `docs/rollout.md`
[^cases]: NeonGammon · [Stage 13 rollout option tests](https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/tests/test_stage13.py#L620-L721) · `tests/test_stage13.py`
[^options]: NeonGammon · [Stage 13 rollout option validation](https://github.com/HendrikReh/neongammon/blob/59bc5a4d763dfd50750c0198b12efb3596d06cf1/python/neongammon/facade.py#L537-L587) · `python/neongammon/facade.py`
