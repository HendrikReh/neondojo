---
type: Metric
title: "NeonGammon Benchmark PR samples and scoring"
description: "Count decisions in the historical rollout sample and distinguish generator fixes from cube scoring."
tags: [metrics, neongammon, benchmarking, checker, cube]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:13:11Z" }
status: stable
stale_after: "2027-01-24T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: sample
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/docs/benchmarking.md#L95-L144"
    title: "Rollout sample, terminal positions and selection limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:13:47Z"
  - id: checker
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/generate_benchmark_pr.py#L40-L55"
    title: "Checker generator stopping point"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T20:50:28Z"
  - id: cubeful
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/generate_cubeful_benchmark_pr.py#L49-L134"
    title: "Cubeful winner and score"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:13:47Z"
  - id: games
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_benchmark_pr_scripts.py"
    title: "Terminal moves, centered wins and doubled gammons"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:13:47Z"
  - id: errors
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/benchmark_common.py#L965-L990"
    title: "Offer and response equity loss"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:40:59Z"
  - id: cases
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_xg_benchmark_scoring.py#L17-L58"
    title: "Cube eligibility and numerical examples"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:40:59Z"
---

The archived NeonGammon rollout sample took every twentieth decision from 138,872 saved decisions. Of 6,944 sampled decisions, 1,804 had only one legal move. That left **5,140 scored decisions**. Stage 5 supplied the reference with 1,296 trials per rollout. Use `--decision-step 20` when scoring the sample to avoid including additional positions shared across games.[^sample]

# Did the game end on the winning move?

The old generator allowed the loser another turn. The archive includes 184 decisions after game end, eight of them in the scored sample. Excluding those eight raises Stage 11R PR by less than 0.01. Stage 5’s filter also restricted the reference moves. A pick outside that set received the worst rolled equity. No significance test was reported.[^sample]

Both corrected generators check the board immediately after the move. For a bearoff win the cubeful generator credits the mover with one point on a centered cube. After an accepted double it multiplies the cube value by one, two or three for a single, gammon or backgammon.[^checker][^cubeful][^games]

# Which cube errors count?

The XG benchmark scripts score the offer and response separately when `has_double` and `has_take` respectively are set. With reference equities of 0.5 for no double, 0.8 for double/take and 1.0 for double/pass, missing the double costs 0.3 equity. An incorrect pass costs the receiver 0.2. These are separate decisions.[^errors][^cases]

For checker comparisons, identify the [XG pick and reference set](../neongammon/search.md) and check the denominator used for the [historical Stage 12 results](checker-benchmark.md).

[Metrics and evidence](index.md) · [All topics](../index.md)

[^sample]: NeonGammon · [Rollout sample, terminal positions and selection limits](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/docs/benchmarking.md#L95-L144) · `docs/benchmarking.md`
[^checker]: NeonGammon · [Checker generator stopping point](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/generate_benchmark_pr.py#L40-L55) · `scripts/generate_benchmark_pr.py`
[^cubeful]: NeonGammon · [Cubeful winner and score](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/generate_cubeful_benchmark_pr.py#L49-L134) · `scripts/generate_cubeful_benchmark_pr.py`
[^games]: NeonGammon · [Terminal moves, centered wins and doubled gammons](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_benchmark_pr_scripts.py) · `tests/test_benchmark_pr_scripts.py`
[^errors]: NeonGammon · [Offer and response equity loss](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/benchmark_common.py#L965-L990) · `scripts/benchmark_common.py`
[^cases]: NeonGammon · [Cube eligibility and numerical examples](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_xg_benchmark_scoring.py#L17-L58) · `tests/test_xg_benchmark_scoring.py`
