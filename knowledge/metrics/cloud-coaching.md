---
type: Metric
title: "Cloud coaching on Benchmark 5"
description: "Compare three cloud models under a single judge and identify the prompt and grading limitations."
tags: [metrics, neondojo, neonjudge, coaching, cloud]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:14:09Z" }
status: stable
stale_after: "2027-01-24T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: comparison
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/development/ai-assessment-prompt-pipeline.md#L155-L182"
    title: "Benchmark 5 prompts, scores, costs and manual review"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
---

On 24 December 2026 a Sonnet 5.6 judge graded one response per model on each of 18 checker positions. The three models used medium effort, template v4 and facts 1.2. Every model passed the deterministic checks on all 18 positions. The report gives no benchmark result for the newer [v5 checker template](../neondojo/checker-explanations.md) with facts 1.3.[^comparison]

# What did the judge accept?

| Model | Accepted out of 18 | Accepted on development and test positions | Mean seconds per position | Mean USD per position |
| --- | ---: | ---: | ---: | ---: |
| Sonnet 5.6 | 17 | 12/12 | 11.2 | 0.0205 |
| `gpt-6.2-sol` | 14 | 10/12 | 6.3 | 0.0086 |
| Sonnet 5.5 | 10 | 8/12 | 6.3 | 0.0140 |

The table shows the original judgments and the reported mean time and cost per position.[^comparison] The calibrated Sonnet 5.5 judge had accepted 17/18 for `gpt-6.2-sol` and 14/18 for Sonnet 5.5. It did not grade Sonnet 5.6. Compare scores within a single judge.[^comparison]

# How much confidence do the counts support?

Sonnet 5.6 graded its own answers and lacked calibration against human ratings. On item 59 the two earlier runs received 15 hitting rolls out of 36 where only 13 were legal. The other 17 prompts matched. Manual checks identified grading errors for Sonnet 5.6 on item 59 and `gpt-6.2-sol` on item 63. The report gives no uncertainty interval. The raw three-position gap between Sonnet 5.6 and `gpt-6.2-sol` alone cannot establish a reliable advantage.[^comparison]

Check the [provider settings](../neondojo/assessments.md) and the identity of the judge before comparing these results with the [local thinking-budget study](local-coaching.md).

[Metrics and evidence](index.md) · [All topics](../index.md)

[^comparison]: NeonDojo · [Benchmark 5 prompts, scores, costs and manual review](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/development/ai-assessment-prompt-pipeline.md#L155-L182) · `docs/development/ai-assessment-prompt-pipeline.md`
