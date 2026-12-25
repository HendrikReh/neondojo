---
type: Reference
title: "AI match assessments and model settings"
description: "Choose a provider, cancel or retry a report and understand how NeonDojo handles missing evidence."
tags: [neondojo, ai, assessments, evidence, omlx]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: report
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/mod.rs"
    title: "Assessment availability and prompt version"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T08:27:59Z"
  - id: evidence
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/evidence.rs"
    title: "Decision coverage, first attempts and player-relative context"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T20:15:59Z"
  - id: facts
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_facts.rs"
    title: "Player-relative facts, tactical changes and score examples"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: prefix
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/prompts.rs#L7-L28"
    title: "Immutable prefix and coaching instructions"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T21:37:29Z"
  - id: provider
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/provider.rs"
    title: "Provider configuration, defaults and endpoint validation"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T21:29:55Z"
  - id: runner
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/bin/neonjudge_eval.rs"
    title: "Evaluation options, credentials and repair counters"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:35:04Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/reference/settings.md#ai-provider"
    title: "Desktop connection settings and fallback order"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T08:18:39Z"
  - id: presets
    resource: "https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/crates/neondojo-desktop/src/settings/provider.rs"
    title: "Preset buttons, field values and saved credentials"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T20:27:32Z"
  - id: startup
    resource: "https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/crates/neondojo-desktop/src/shell.rs#L1191-L1212"
    title: "Handling missing or unreadable desktop settings"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: selection
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/api.rs#L156-L159"
    title: "Desktop provider precedence"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T21:29:55Z"
  - id: runtime
    resource: "https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/backend/src/runtime.rs#L123-L150"
    title: "Loading dotenv layers and desktop configuration"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: protocol
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/protocol.rs"
    title: "Request options and response completion checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T22:57:04Z"
  - id: release
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/CHANGELOG.md#L7-L39"
    title: "Release history and pending changes after NeonDojo 3.1.2"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:53:15Z"
  - id: grounding
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/base_system_prompt.txt"
    title: "Grounding rules for describing opposing checkers"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: study
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/reference/study.md#ai-assessment"
    title: "Assessment controls, retries and provider limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:53:15Z"
  - id: queued
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/tests/native/assessments.rs"
    title: "Cancelling and restarting a queued prompt"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T21:29:55Z"
  - id: jobs
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/sqlite.rs#L104-L216"
    title: "Claim, renewal, cancellation and result ownership"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T21:29:55Z"
---

A [play session](play.md) needs a positive match length, a review with at least one evaluated human decision and a configured provider for an AI match assessment. The availability check distinguishes unsupported sessions, missing analysis and missing configuration in that order.[^report]

# What does the model see?

The report uses played choices and labels recorded first attempts separately. Check the counts of recorded decisions, evaluated decisions, missing aligned positions and selected examples before generalizing from the examples. For instance, different hit notation in the played and best moves can identify a hit decision, but it gives no denominator for all opportunities to hit.[^evidence]

For aligned positions NeonDojo builds facts from the perspective of the player on roll, moving from 24 toward 1. Checker examples can include changes from the best and played moves. The assessment uses prompt version 2. Default and custom coaching instructions both follow the fixed `base-v1` system prefix.[^evidence][^facts][^report][^prefix] In the source checkout after 3.1.2, the shared instructions reserve “trapped” for checkers behind a five- or six-point prime. The prefix still carries the `base-v1` label.[^grounding][^prefix][^release] See [single-position explanations](checker-explanations.md) for the separate checker template.

In the source checkout after 3.1.2, a topic loses a citation if the example exists but lacks the topic’s tag. For instance, an Anchor observation can keep its text while losing a link to a Prime example. A reference to a nonexistent example still invalidates the report.[^evidence][^release]

# How do I cancel or retry an assessment?

In the source checkout after 3.1.2, open **Study → Reports**, select the queued or running prompt and choose **Cancel assessment**. Select the prompt again to retry. Other queued prompts remain available. A remote provider may still charge for a request it received.[^study][^queued][^release]

The worker drops a running request when its claim is cancelled. Cancellation clears the claim, so a late reply cannot overwrite the result of a retry. The worker normally renews a 60-second lease every 10 seconds. If the app exits, the next worker marks an expired running job interrupted when claiming work.[^report][^jobs]

Loopback match assessments have no transfer time limit. Remote assessments have a 600-second limit. The plain-text path for [checker explanations](checker-explanations.md) and the NeonJudge runner retains the 600-second limit even on loopback.[^provider]

# Which provider receives a request?

**Settings → AI provider → Connection** offers three presets. Each fills in a URL, a model and a reasoning setting. The two cloud presets select `medium` effort. OpenAI uses `gpt-6.2-sol` through the Responses API and Anthropic uses `claude-sonnet-5-6` through Messages. Local oMLX uses `Qwen4-35B-A3B-4bit` through Chat Completions and leaves thinking settings to the server by default.[^settings][^presets][^provider][^protocol]

NeonDojo 3.1.2 changed the Claude preset and the environment default to Sonnet 5.6. A saved provider keeps its model until you change it. Select the preset again to adopt the new default.[^release][^settings][^presets]

The desktop prefers its saved provider. If the credentials file cannot be read, it marks the provider unavailable. If the file is absent, it uses environment settings. Process values take priority over dotenv values for the same variable. NeonDojo then selects a provider in this order.[^startup][^selection][^runtime][^provider]

1. `OMLX_BASE_URL` or `OMLX_API_KEY` selects the configured endpoint.[^provider]
2. Otherwise `ANTHROPIC_API_KEY` selects Anthropic with default model `claude-sonnet-5-6` and effort `medium`.[^provider]
3. Otherwise `OPENAI_API_KEY` selects OpenAI with default effort `high`. This differs from the desktop preset.[^provider][^presets]
4. With none of these set, the default is local oMLX at `http://127.0.0.1:8000/v1`.[^provider]

Check `NEONDOJO_ASSESSMENT_MODEL` and `NEONDOJO_ASSESSMENT_REASONING_EFFORT` for overrides when reproducing a cloud result. For local evaluations, see the [explicit runner options](checker-explanations.md#how-do-i-interpret-a-local-thinking-budget).[^provider][^runner]

Only loopback hosts (`127.0.0.1`, `localhost` and `::1`) allow HTTP or an empty key. Remote endpoints require HTTPS and a nonempty key. When overriding a provider in `neonjudge_eval`, the existing key carries over only if the normalized base URL stays the same. A different remote destination needs its own key.[^provider][^runner]

For Anthropic Messages, check `stop_reason` even if the response contains text. NeonDojo expects `end_turn`. Reaching the token limit or the context window leaves the assessment incomplete and returns an error.[^protocol]

[NeonDojo](index.md) · [All topics](../index.md)

[^report]: NeonDojo · [Assessment availability and prompt version](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/mod.rs) · `backend/src/match_assessment/mod.rs`
[^evidence]: NeonDojo · [Decision coverage, first attempts and player-relative context](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/evidence.rs) · `backend/src/match_assessment/evidence.rs`
[^facts]: NeonDojo · [Player-relative facts, tactical changes and score examples](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_facts.rs) · `backend/src/position_facts.rs`
[^prefix]: NeonDojo · [Immutable prefix and coaching instructions](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/prompts.rs#L7-L28) · `backend/src/match_assessment/prompts.rs`
[^provider]: NeonDojo · [Provider configuration, defaults and endpoint validation](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/provider.rs) · `backend/src/match_assessment/provider.rs`
[^runner]: NeonDojo · [Evaluation options, credentials and repair counters](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/bin/neonjudge_eval.rs) · `backend/src/bin/neonjudge_eval.rs`
[^settings]: NeonDojo · [Desktop connection settings and fallback order](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/reference/settings.md#ai-provider) · `docs/reference/settings.md`
[^presets]: NeonDojo · [Preset buttons, field values and saved credentials](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/crates/neondojo-desktop/src/settings/provider.rs) · `crates/neondojo-desktop/src/settings/provider.rs`
[^startup]: NeonDojo · [Handling missing or unreadable desktop settings](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/crates/neondojo-desktop/src/shell.rs#L1191-L1212) · `crates/neondojo-desktop/src/shell.rs`
[^selection]: NeonDojo · [Desktop provider precedence](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/api.rs#L156-L159) · `backend/src/api.rs`
[^runtime]: NeonDojo · [Loading dotenv layers and desktop configuration](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/backend/src/runtime.rs#L123-L150) · `backend/src/runtime.rs`
[^protocol]: NeonDojo · [Request options and response completion checks](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/protocol.rs) · `backend/src/match_assessment/protocol.rs`
[^release]: NeonDojo · [Release history and pending changes after NeonDojo 3.1.2](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/CHANGELOG.md#L7-L39) · `CHANGELOG.md`
[^grounding]: NeonDojo · [Grounding rules for describing opposing checkers](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/base_system_prompt.txt) · `backend/src/match_assessment/base_system_prompt.txt`
[^study]: NeonDojo · [Assessment controls, retries and provider limits](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/reference/study.md#ai-assessment) · `docs/reference/study.md`
[^queued]: NeonDojo · [Cancelling and restarting a queued prompt](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/tests/native/assessments.rs) · `backend/tests/native/assessments.rs`
[^jobs]: NeonDojo · [Claim, renewal, cancellation and result ownership](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/sqlite.rs#L104-L216) · `backend/src/match_assessment/sqlite.rs`
