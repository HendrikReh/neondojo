---
type: Reference
title: "Displayed analysis and missing results"
description: "Explain which source drives a decision, how comparison works and why a result can be partial."
tags: [neondojo, analysis, comparison, coverage]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#displayed-analysis"
    title: "Analysis scope, source selection and evidence"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221"
    title: "Analysis catalog, import and rollout entry points"
---

**Displayed analysis** is a persistent per-match selection. It controls Checker, Cube, Statistics, history colors and new [flashcards](study.md). **Automatic** prefers a complete current whole-match result, then meaningful imported evidence, then a completed scoped or partial analysis. Time and identity break ties. Selecting an entry explicitly preserves its gaps.[^analysis][^catalog]

# Read a disagreement

1. Confirm the [occurrence](positions.md), question, rules, source and [actual depth](../suite/depth.md). **Compare moves** aligns final boards, so notation differences can still describe the same move.[^analysis]
2. Check units. Equivalent Money Game (EMG) normalizes a single win to +1 at the current cube. Match Winning Chance (MWC) measures the chance of winning the match. A change from 55% to 54% costs one percentage point.[^analysis]
3. Distinguish a forced pass with zero loss from an unevaluated decision. For example, a recorded dead-cube double and response can leave a PureTD analysis partial and its [performance rating](../metrics/performance-rating.md) blank.[^analysis]

Use a separate [position rollout](rollouts.md) to investigate close choices while retaining the original evaluation.[^catalog][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#displayed-analysis) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221) · `backend/src/facade/analysis.rs`
