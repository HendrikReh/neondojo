---
type: Metric
title: "Local coaching quality and response time"
description: "Compare Gemma 4 judge decisions and mean response times on the same 18 checker positions."
tags: [metrics, neondojo, puretd, neonjudge, coaching]
generated: { by: "codex/gpt-6", at: "2026-12-21T17:04:38Z" }
status: stable
stale_after: "2027-01-22T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: comparison
    resource: "https://github.com/HendrikReh/puretd/blob/bc50acbf121095df46676dacaa8a6741d11d19ec/experiments/suite/README.md#L20-L22"
    title: "December 21 local coaching comparison and decision"
    author: "human:HendrikReh"
    last_modified: "2026-12-21T15:15:16Z"
  - id: defaults
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/provider.rs#L16-L24"
    title: "Local and cloud model defaults"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:35:04Z"
---

The PureTD register reports eight runs of `neonjudge-vev-01` on the same 18 positions. All 144 final answers passed the deterministic checks. OpenAI Judge #16 (`gpt-6.2-sol`, medium effort) accepted different numbers of explanations across settings.[^comparison]

# What changed with the thinking budget?

| Local model | Thinking setting | Judge accepted | Mean response time |
| --- | --- | ---: | ---: |
| Gemma 4 31B | Disabled | 13/18 | 34.6 s |
| Gemma 4 31B | 1,536 tokens | 16/18 | 79.4 s |
| Gemma 4 26B-A4B | 1,536 tokens | 8/18 | 32.9 s |

These are the three settings summarized in the register. At 1,536 tokens the 31B model gained three acceptances over its disabled setting and took 44.8 seconds longer per response on average. The register gives no uncertainty interval.[^comparison]

# What can the comparison establish?

The 144 answers cover only 18 distinct positions. The register calls for fresh games before changing defaults. The [desktop provider](../neondojo/assessments.md) still defaults to Qwen4 for an unconfigured local installation. For the meaning of the runner options, see [checker explanations](../neondojo/checker-explanations.md#how-do-i-interpret-a-local-thinking-budget).[^comparison][^defaults]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^comparison]: PureTD · [December 21 local coaching comparison and decision](https://github.com/HendrikReh/puretd/blob/bc50acbf121095df46676dacaa8a6741d11d19ec/experiments/suite/README.md#L20-L22) · `experiments/suite/README.md`
[^defaults]: NeonDojo · [Local and cloud model defaults](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/provider.rs#L16-L24) · `backend/src/match_assessment/provider.rs`
