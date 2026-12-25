---
type: Reference
title: "Checker explanations and factual checks"
description: "Check prime descriptions, legal replies, repairs and local thinking budgets in a checker explanation."
tags: [neondojo, ai, checker, neonjudge, verification]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: facts
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_facts.rs"
    title: "Player-relative facts, tactical changes and score examples"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: prefix
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/match_assessment/prompts.rs#L7-L28"
    title: "Immutable prefix and coaching instructions"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T21:37:29Z"
  - id: template
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_explainer.rs"
    title: "Checker prompt and acceptance of a repair"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: verify
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/explainer_verify.rs"
    title: "Contradictions and limits of factual checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: trace
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/neonjudge_trace.rs"
    title: "Trace fields for explanation and repair"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T21:29:55Z"
  - id: runner
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/bin/neonjudge_eval.rs"
    title: "Evaluation options, credentials and repair counters"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T11:35:04Z"
  - id: provider
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/provider.rs"
    title: "Provider configuration, defaults and endpoint validation"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T21:29:55Z"
  - id: protocol
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/protocol.rs"
    title: "Request options and response completion checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T22:57:04Z"
  - id: legal
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/move_explanation.rs"
    title: "Legal reply counts and higher die example"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T07:33:59Z"
  - id: reply
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/explainer_verify/reply_rolls.rs"
    title: "Opponent roll counts and individual shots"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T07:33:59Z"
  - id: release
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/CHANGELOG.md#L7-L42"
    title: "Release history and pending changes after NeonDojo 3.1.2"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: wording
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_explainer_prompt.txt"
    title: "Prompt rules for short and long primes"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
---

The checker explainer builds facts for the player on roll before asking the model for an explanation. The system prompt starts with the same fixed prefix as [match assessments](assessments.md). In the source checkout after 3.1.2, the user prompt starts with facts schema 1.3. The default label is `neondojo-checker-explainer-v5+facts-v1.3` and the board representation is `neondojo_facts_v1_3`.[^prefix][^template][^facts][^release] For results with the earlier template, see the [cloud comparison](../metrics/cloud-coaching.md).

# Can the model see the best move?

* `engine_grounded` can include up to five candidates with supplied engine values. `position_only` omits this evaluation block. A request to explain or contrast moves can still identify the target in either mode.[^template]
* Use `choose_move` for blind selection. It requires `position_only`, omits target and contrast moves from the generated task and move changes, and asks the model to give its move first.[^template]

# When is a checker trapped?

Look for the opponent’s points in the prime description. A prime of two to four points can slow checkers behind it. The facts say `in front of opp on`. At five or six points the facts say `trapping opp on`. From directly behind a five-point prime a six can still jump it.[^facts][^wording]

For example, the test position with a four-point prime on 6–9 lists the opposing checker on the bar and those on 3 and 5. Opposing checkers on 12 have already passed the block.[^facts][^wording] For the historical routing criteria, see the [Stage 12 Snake specialist](../suite/stage-12.md).

# How do the tactical facts work?

NeonDojo computes before-and-after changes for labeled moves, including hits, opposing checkers behind a prime and chances to enter from the bar. With two opposing checkers on the bar and only point 1 open, 11 of the 36 ordered rolls enter at least one checker, 25 enter none and only double ones enter both. The last outcome is included in the 11.[^facts]

The [Crawford flag](positions.md#when-does-tachiai-keep-the-crawford-flag) describes the current game. For gammon values during that game the facts builder uses post-Crawford equities for the scores that follow. In its seven-point test at 3-away against 1-away, the trailer’s gammon value is 0.025 and the leader’s is zero.[^facts]

Count legal replies when checking a claim about hits. For example, with 1–2 and a checker on the bar, an entry hit with the one can be illegal if only one die can be used and the two is playable. The verifier flags an explicit opponent roll count only when every applicable move contradicts it. Shots at one blot and the total chance of a hit can differ.[^legal][^reply]

# What happens when a check fails?

The local verifier flags specific contradictions such as reversed pip leads, impossible gammon claims after both players have borne off checkers and some illegal move descriptions. It also checks for missing target moves when supplied for explanation, raw field labels and leaked self-corrections. A clean result covers only those checks.[^verify]

The default call checks the answer without retrying. In `neonjudge_eval`, `--max-repairs` defaults to zero and is capped at two. Each repair asks the provider again with the same system prompt and rechecks the replacement text. A replacement must be nonempty and have strictly fewer violations. A failed repair leaves the best answer available. Check `verifier_repair_errors` separately. An initial generation failure returns an error with empty text, so an empty violation list alone cannot establish success.[^template][^runner][^verify]

For a comparison, check the exported facts, base prompt and template versions alongside the chosen prompt label. The runner records the repair limit, initially flagged samples, samples that became clean and total repair attempts. These counts distinguish first-pass results from corrected answers.[^trace][^runner]

# How do I interpret a local thinking budget?

The plain-text generation path used by the checker explainer and `neonjudge_eval` has a 600-second transfer limit, including on loopback. The exception for local [match assessments](assessments.md#how-do-i-cancel-or-retry-an-assessment) applies only to report generation.[^provider]

By default, `neonjudge_eval` leaves oMLX thinking settings to the server. An explicit `--thinking-budget 0` sends a request to disable thinking. A positive budget enables it and supplies a token limit. The runner records an explicit budget in trace metadata. This is separate from the completion limit (`--max-tokens`) and the number of correction attempts (`--max-repairs`).[^runner][^provider][^protocol]

For compatible chat endpoints, `--reasoning-effort` sets the effort in both the request and its chat template options. A budget recorded by the runner documents the request. Check the [local coaching comparison](../metrics/local-coaching.md) for what was measured on the repeated positions.[^runner][^provider][^protocol]

[NeonDojo](index.md) · [All topics](../index.md)

[^facts]: NeonDojo · [Player-relative facts, tactical changes and score examples](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_facts.rs) · `backend/src/position_facts.rs`
[^prefix]: NeonDojo · [Immutable prefix and coaching instructions](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/match_assessment/prompts.rs#L7-L28) · `backend/src/match_assessment/prompts.rs`
[^template]: NeonDojo · [Checker prompt and acceptance of a repair](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_explainer.rs) · `backend/src/position_explainer.rs`
[^verify]: NeonDojo · [Contradictions and limits of factual checks](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/explainer_verify.rs) · `backend/src/explainer_verify.rs`
[^trace]: NeonDojo · [Trace fields for explanation and repair](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/neonjudge_trace.rs) · `backend/src/neonjudge_trace.rs`
[^runner]: NeonDojo · [Evaluation options, credentials and repair counters](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/bin/neonjudge_eval.rs) · `backend/src/bin/neonjudge_eval.rs`
[^provider]: NeonDojo · [Provider configuration, defaults and endpoint validation](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/backend/src/match_assessment/provider.rs) · `backend/src/match_assessment/provider.rs`
[^protocol]: NeonDojo · [Request options and response completion checks](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/match_assessment/protocol.rs) · `backend/src/match_assessment/protocol.rs`
[^legal]: NeonDojo · [Legal reply counts and higher die example](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/move_explanation.rs) · `backend/src/move_explanation.rs`
[^reply]: NeonDojo · [Opponent roll counts and individual shots](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/explainer_verify/reply_rolls.rs) · `backend/src/explainer_verify/reply_rolls.rs`
[^release]: NeonDojo · [Release history and pending changes after NeonDojo 3.1.2](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/CHANGELOG.md#L7-L42) · `CHANGELOG.md`
[^wording]: NeonDojo · [Prompt rules for short and long primes](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/position_explainer_prompt.txt) · `backend/src/position_explainer_prompt.txt`
