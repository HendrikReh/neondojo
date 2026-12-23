---
type: Reference
title: "AI match assessments and model settings"
description: "Trace provider selection, assessment evidence and incomplete Anthropic responses."
tags: [neondojo, ai, assessments, evidence, omlx]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:08:48Z" }
status: stable
stale_after: "2027-03-23T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: report
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/mod.rs"
    title: "Assessment availability and prompt version"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:35:04Z"
  - id: evidence
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/match_assessment/evidence.rs"
    title: "Decision coverage, first attempts and player-relative context"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:27:32Z"
  - id: facts
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/position_facts.rs"
    title: "Player-relative facts, tactical changes and score examples"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T13:05:03Z"
  - id: prefix
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/match_assessment/prompts.rs#L7-L28"
    title: "Immutable prefix and coaching instructions"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T21:37:29Z"
  - id: provider
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/provider.rs"
    title: "Provider configuration, defaults and endpoint validation"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:35:04Z"
  - id: runner
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/bin/neonjudge_eval.rs"
    title: "Evaluation options, credentials and repair counters"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:35:04Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/docs/reference/settings.md#ai-provider"
    title: "Desktop connection settings and fallback order"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T20:27:32Z"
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
    resource: "https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/backend/src/api.rs#L167-L170"
    title: "Desktop provider precedence"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:55:30Z"
  - id: runtime
    resource: "https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/backend/src/runtime.rs#L123-L150"
    title: "Loading dotenv layers and desktop configuration"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: protocol
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/protocol.rs"
    title: "Request options and response completion checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:50:21Z"
---

A [play session](play.md) needs a positive match length, a review with at least one evaluated human decision and a configured provider for an AI match assessment. The availability check distinguishes unsupported sessions, missing analysis and missing configuration in that order.[^report]

# What does the model see?

The report uses played choices and labels recorded first attempts separately. Check the counts of recorded decisions, evaluated decisions, missing aligned positions and selected examples before generalizing from the examples. For instance, different hit notation in the played and best moves can identify a hit decision, but it gives no denominator for all opportunities to hit.[^evidence]

For aligned positions NeonDojo builds facts from the perspective of the player on roll, moving from 24 toward 1. Checker examples can include changes from the best and played moves. The assessment uses prompt version 2. Default and custom coaching instructions both follow the fixed `base-v1` system prefix.[^evidence][^facts][^report][^prefix] See [single-position explanations](checker-explanations.md) for the separate checker template.

# Which provider receives a request?

**Settings → AI provider → Connection** offers three presets. Each fills in a URL, a model and a reasoning setting. The two cloud presets select `medium` effort. OpenAI uses `gpt-6.2-sol` through the Responses API and Anthropic uses `claude-sonnet-5-5` through Messages. Local oMLX uses `Qwen4-35B-A3B-4bit` through Chat Completions and leaves thinking settings to the server by default.[^settings][^presets][^provider][^protocol]

The desktop prefers its saved provider. If the credentials file cannot be read, it marks the provider unavailable. If the file is absent, it uses environment settings. Process values take priority over dotenv values for the same variable. NeonDojo then selects a provider in this order.[^startup][^selection][^runtime][^provider]

1. `OMLX_BASE_URL` or `OMLX_API_KEY` selects the configured endpoint.[^provider]
2. Otherwise `ANTHROPIC_API_KEY` selects Anthropic with default effort `medium`.[^provider]
3. Otherwise `OPENAI_API_KEY` selects OpenAI with default effort `high`. This differs from the desktop preset.[^provider][^presets]
4. With none of these set, the default is local oMLX at `http://127.0.0.1:8000/v1`.[^provider]

Check `NEONDOJO_ASSESSMENT_MODEL` and `NEONDOJO_ASSESSMENT_REASONING_EFFORT` for overrides when reproducing a cloud result. For local evaluations, see the [explicit runner options](checker-explanations.md#how-do-i-interpret-a-local-thinking-budget).[^provider][^runner]

Only loopback hosts (`127.0.0.1`, `localhost` and `::1`) allow HTTP or an empty key. Remote endpoints require HTTPS and a nonempty key. When overriding a provider in `neonjudge_eval`, the existing key carries over only if the normalized base URL stays the same. A different remote destination needs its own key.[^provider][^runner]

For Anthropic Messages, check `stop_reason` even if the response contains text. NeonDojo expects `end_turn`. Reaching the token limit or the context window leaves the assessment incomplete and returns an error.[^protocol]

[NeonDojo](index.md) · [All topics](../index.md)

[^report]: NeonDojo · [Assessment availability and prompt version](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/mod.rs) · `backend/src/match_assessment/mod.rs`
[^evidence]: NeonDojo · [Decision coverage, first attempts and player-relative context](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/match_assessment/evidence.rs) · `backend/src/match_assessment/evidence.rs`
[^facts]: NeonDojo · [Player-relative facts, tactical changes and score examples](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/position_facts.rs) · `backend/src/position_facts.rs`
[^prefix]: NeonDojo · [Immutable prefix and coaching instructions](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/match_assessment/prompts.rs#L7-L28) · `backend/src/match_assessment/prompts.rs`
[^provider]: NeonDojo · [Provider configuration, defaults and endpoint validation](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/provider.rs) · `backend/src/match_assessment/provider.rs`
[^runner]: NeonDojo · [Evaluation options, credentials and repair counters](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/bin/neonjudge_eval.rs) · `backend/src/bin/neonjudge_eval.rs`
[^settings]: NeonDojo · [Desktop connection settings and fallback order](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/docs/reference/settings.md#ai-provider) · `docs/reference/settings.md`
[^presets]: NeonDojo · [Preset buttons, field values and saved credentials](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/crates/neondojo-desktop/src/settings/provider.rs) · `crates/neondojo-desktop/src/settings/provider.rs`
[^startup]: NeonDojo · [Handling missing or unreadable desktop settings](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/crates/neondojo-desktop/src/shell.rs#L1191-L1212) · `crates/neondojo-desktop/src/shell.rs`
[^selection]: NeonDojo · [Desktop provider precedence](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/backend/src/api.rs#L167-L170) · `backend/src/api.rs`
[^runtime]: NeonDojo · [Loading dotenv layers and desktop configuration](https://github.com/HendrikReh/neondojo/blob/2d2b058a0fe8c032476dd5e850c36b3486ddcad5/backend/src/runtime.rs#L123-L150) · `backend/src/runtime.rs`
[^protocol]: NeonDojo · [Request options and response completion checks](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/match_assessment/protocol.rs) · `backend/src/match_assessment/protocol.rs`
