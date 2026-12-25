# AI Assessment Prompt Pipeline (Developer & Tester Reference)

This document specifies every phase of NeonDojo's AI assessment prompt generation, deterministic position-facts computation, local **oMLX + Splash + DFlash2 + Qwen4** transport, and **[NeonJudge](https://hendrikreh.github.io/NeonJudge/)** trace export/verification loop.

Both AI workflows share one deterministic grounding kernel and one immutable system-prompt layer:

- **Match-level AI Assessment** (`backend/src/match_assessment/`): produces a structured JSON coaching report (`Assessment`) for a saved match report (`PlaySession`). `backend/src/bin/match_assessment_eval.rs` runs it outside the app to [compare models on whole matches](#4-compare-models-on-whole-matches).
- **Single-position Checkerplay Explainer** (`backend/src/position_explainer.rs` + `backend/src/bin/neonjudge_eval.rs`): explains individual checkerplay decisions (and runs blind `choose_move` tests) against **NeonJudge** benchmarks using the exact same Rust facts and grounding code.

---

## End-to-End 6-Phase Pipeline

```mermaid
flowchart TD
    P1["Phase 1: Raw Data Extraction\n(Board, MatchId, SGF History, Engine Candidates)"]
    P2["Phase 2: Deterministic Facts Kernel\n(backend/src/position_facts.rs · v1.0)"]
    P3["Phase 3: System Prompt Composition\n(BASE_SYSTEM_PROMPT + Coaching Instructions)"]
    P4["Phase 4: User Payload Assembly\n([CANONICAL_FACTS] + Optional Engine Data + Task)"]
    P5["Phase 5: Provider Transport & Parsing\n(oMLX + Splash + DFlash2 + Qwen4 · Telemetry)"]
    P6["Phase 6: Validation & NeonJudge Trace Export\n(evidence::accept / POST /api/experiments/import-traces)"]

    P1 --> P2 --> P4
    P3 --> P5
    P4 --> P5 --> P6
```

---

## Phase 1 — Raw Data Extraction & Coordinate Normalization

| Source | Module | Data Extracted |
| :--- | :--- | :--- |
| **Saved Match Report (`PlaySession` + SGF)** | `backend/src/match_assessment/evidence.rs` | Aligned pre-action `Position`, `MatchId` (length, scores, Crawford, cube log2, cube owner), dice, played vs. best move, equity loss, severity, recorded first attempts |
| **Standalone Benchmark Position (`NeonJudge`)** | `backend/src/neonjudge_trace.rs` | `NeonJudgeExportManifest` (`schema_version: "1.0"`): `benchmark_item_id`, `dataset_split`, `framing_mode`, `xgid`, `dice`, `match_length`, `away_player`, `away_opp`, `crawford`, `cube_value`, `cube_owner`, `target_move`, `contrast_move`, canonical 26-slot `board.points`, expanded `candidates` |

### Canonical Orientation Invariant

Before entering Phase 2, every board is normalized to **player-on-roll coordinates** via `backgammon::board::local_board(board, player)`:

- `local[0] <= 0`: opponent checkers on the bar.
- `local[1..=24]`: positive counts belong to the **player on roll** (moving `24 -> 1`, home board `1..=6`); negative counts belong to the **opponent** (moving `1 -> 24`, opponent home board `19..=24`).
- `local[25] >= 0`: player checkers on the bar.

Because `NeonDojo` never sends raw `absolute_board` arrays or raw `XGID=` strings to the LLM, models never need to mentally mirror coordinates when Black is on roll and reasoning models never waste thinking tokens decoding XGID characters.

---

## Phase 2 — Deterministic Facts Computation (`backend/src/position_facts.rs`)

`position_facts.rs` (`FACTS_SCHEMA_VERSION = "1.3"`) computes three deterministic fact layers in pure Rust (zero network or database I/O), reusing `move_explanation::facts`, `game_plan::classify`, `after_checker_play`, and `cube_context::current_stake_gammon_values` (Kazaross-XG2 MET):

### Layer 1: Pre-Move Board Snapshot (`PositionSnapshotFacts`)

| Field | Deterministic Computation | Failure Mode Prevented |
| :--- | :--- | :--- |
| `player_points`, `opponent_points_in_player_numbering` | Exact non-zero points in `24 -> 1` order | `CODE_NO_GHOST_CHECKER`, `BOARD_HALLUC` |
| `player_bar`, `opponent_bar`, `player_borne_off`, `opponent_borne_off` | Derived from `local[25]`, `-local[0]`, and `15 - on_board` | Bar/bear-off hallucinations |
| `player_pips`, `opponent_pips`, `pip_diff` | Exact `backgammon::board::pip_counts(&local)`; `pip_diff = player_pips - opponent_pips` | `CODE_PIP_MATH_OK` |
| `race_status` | `"ahead by N pips"` (`pip_diff < 0`), `"behind by N pips"` (`pip_diff > 0`), or `"tied"` | `CODE_PIP_DIRECTION_OK` (`PIP_RACE_FLIP`) |
| `game_plan`, `opponent_plan`, `contact`, `can_bear_off` | Open Sage rules (`game_plan::classify`) + `has_contact` | Race vs. contact confusion |
| `player_blots`, `opponent_blots`, `player_made_points`, `player_anchors`, `longest_prime` | Point-level structural scan on `local` | Structural hallucinations |
| `hitting_rolls_faced`, `hit_pips_faced` | Complete legal opponent turns across 36 weighted outcomes, including the higher-die rule, via `move_explanation::facts` | Shot-count errors |
| `player_backgame_candidate`, `opponent_backgame_candidate` | `contact && behind_in_pips && anchors >= 2` | False backgame claims |

### Layer 2: Before → After Move Deltas (`MoveDeltaFacts`)

Computed via `position_facts::move_delta_from_local(local_before, dice, notation)` for each legal move under discussion (e.g., `best` and `played`/`contrast`; **empty in blind `choose_move` mode**):

- `after_player_pips`, `after_opponent_pips`, `after_pip_diff`, `after_race_status`
- `hits_opponent_on`, `opponent_on_bar_after`, `entered_from_bar_count`, `borne_off_count`
- `points_made`, `points_broken`, `blots_after`, `blots_delta`
- `hitting_rolls_faced_after`, `hit_pips_faced_after`, `longest_prime_after`, `home_points_made_after`, `contact_after`

### Layer 3: Match, Cube & Score Context (`MatchContextFacts`) + Optional Game Context

- `match_length`, `is_money_game`, `away_player`, `away_opponent`, `crawford`, `post_crawford`
- `cube_value`, `cube_owner` (`"centered"` | `"player"` | `"opponent"`), `dead_cube`
- `score_situation` (`money`, `crawford`, `post_crawford`, `dmp`, `gammon_go`, `gammon_save`, etc.)
- `gammon_value_player`, `gammon_value_opponent` from the embedded **Kazaross-XG2** match equity table at the current live cube stake (`0.5 / 0.5` in money play)
- Optional `GameContextFacts` (`game_no`, `decision_no`, `checker_no`, `previous_cube_action`) — populated for match reports and omitted cleanly on standalone benchmark positions so live and benchmark prompt distributions stay aligned.

---

## Phase 3 — System Prompt Composition (KV-Cache-Stable Layering)

Implemented in `backend/src/match_assessment/prompts.rs` (`compose_system_prompt`):

```text
[NEONDOJO_CANONICAL_GROUNDING v1.0]        <-- Immutable BASE_SYSTEM_PROMPT (byte 0, always present)
...perspective, authoritative facts, pip-direction & domain rules...

[COACHING_INSTRUCTIONS]                    <-- Selected default or user-custom prompt
...coaching tone, report structure, length, focus...
```

### Version Constants Emitted to NeonJudge

`neonjudge_trace::build_import_request` records exact provenance constants in every imported run so prompt ablations stay reproducible across releases:

- `BASE_SYSTEM_PROMPT_VERSION = "base-v1"` (`metadata.base_system_prompt_version`)
- `EXPLAINER_TEMPLATE_VERSION = "neondojo-checker-explainer-v5"` (`metadata.explainer_template_version`)
- `DEFAULT_BOARD_REP = "neondojo_facts_v1_3"` (`board_rep`)
- `FACTS_SCHEMA_VERSION = "1.3"` (`metadata.facts_schema_version`)
- `neondojo_version = "3.1.2"` (`CARGO_PKG_VERSION`, `metadata.neondojo_version`)
- Default `prompt_label`: `"neondojo-checker-explainer-v5+facts-v1.3"` (`position_explainer::default_prompt_label()`)

### Why This Split Matters

1. **Mandatory Guardrails on User-Custom Prompts:** Even if a user writes a 2-line custom prompt in **Settings → AI provider → Assessment prompt**, `BASE_SYSTEM_PROMPT` is always prepended at execution time (and displayed read-only in Settings). Custom prompts control coaching style and focus without losing factual grounding.
2. **Maximum Splash Prefix-Cache Reuse:** Because dynamic position facts never enter the `system` message, every byte of `system_prompt` stays identical across every position in a match or benchmark run. Splash reuses its cached KV pages (up to 24 GiB SSD cache + RAM) and skips prefilling the system prefix on subsequent calls.

---

## Phase 4 — User Payload Assembly & Mode Isolation

### Single-Position Checkerplay Explainer (`backend/src/position_explainer.rs`)

The `user` message is assembled in strict order:

1. **`[CANONICAL_FACTS v1.3] ... [/CANONICAL_FACTS]`** (always first, non-removable, rendered by `CanonicalPositionFacts::render_canonical_block()`, including tactical deltas `trapping opp on [...]` (primes of five or six points) or `in front of opp on [...]` (two to four points), `opp_bar_entry`, `opp_home_points`, `opp_longest_prime`, and match-winning `Cube stakes`).
2. **Optional `Output language: <lang>`**.
3. **`[ENGINE_EVALUATION] ... [/ENGINE_EVALUATION]`** — included **only** when `prompt_mode == engine_grounded`. Lists top candidate moves, equities, diffs, and win/gammon/BG percentages.
4. **`[TASK]`** — framing-specific instruction (`single_best`, `contrast`, or blind `choose_move`).

The local explanation verifier checks explicit opponent entry, complete failure to enter, and hitting counts out of 36 against the supplied move deltas. Only points 1–6 can block entry. An open die lets at least one checker enter. With two checkers on the bar, entering both needs two open dice. For hits, the rules engine enforces bar priority and the maximum playable dice before counting the roll once. If several plays are plausible, the verifier accepts a count that fits any of them. A contradiction can trigger the existing bounded repair loop. The verifier skips unsupported wording and makes no additional request when repairs are disabled.

### Isolation Invariants

| Mode / Framing | `[CANONICAL_FACTS]` | `move_deltas` | `[ENGINE_EVALUATION]` | Target/Contrast Named |
| :--- | :---: | :---: | :---: | :---: |
| `engine_grounded` + `single_best`/`contrast` | Yes | Yes | Yes | Yes |
| `position_only` + `single_best`/`contrast` | Yes | Yes | **No (stripped)** | Yes |
| `position_only` + `choose_move` | Yes | **No (stripped)** | **No (stripped)** | **No (blind)** |
| `engine_grounded` + `choose_move` | **Rejected (`Err`)** | — | — | — |

### Match-Level Assessment (`backend/src/match_assessment/evidence.rs`)

The `user` message is the compact JSON snapshot containing `match_context`, `analysis`, `coverage`, `category_summaries`, and up to 24 `decision_evidence` entries—each embedding `context.canonical_facts` (player-relative `CanonicalPositionFacts`) with raw `absolute_board` and `pips_white_black` removed. `PROMPT_VERSION` is bumped to `2`.

---

## Phase 5 — Provider Transport (`oMLX + Splash + DFlash2 + Qwen4` & Anthropic / OpenAI Cloud)

Provider settings and requests are implemented in `backend/src/match_assessment/provider.rs`, the request and reply formats of each API in `protocol.rs` next to it, and the curl call they share with NeonJudge in `backend/src/curl.rs`:

### Default Provider Resolution Order

1. **Desktop saved settings** (`~/Library/Application Support/NeonDojo/assessment-provider.json`) if present. **Settings → AI provider → Connection** offers 1-click quick presets for **OpenAI `gpt-6.2-sol` (Top Cloud · `effort: medium`)**, **Claude Sonnet 5.6 (Cloud · `effort: medium`)**, and **Local oMLX (`$0` · Offline)**.
2. **Environment / `.env` oMLX settings:** If either `OMLX_BASE_URL` or `OMLX_API_KEY` is set, it wins over cloud keys and targets oMLX (default URL `http://127.0.0.1:8000/v1`, optional key on loopback, default model `Qwen4-35B-A3B-4bit`, overridable via `NEONDOJO_ASSESSMENT_MODEL`).
3. **Environment / `.env` Anthropic cloud:** `ANTHROPIC_API_KEY` → `https://api.anthropic.com/v1` (Messages API `/v1/messages`, `x-api-key` + `anthropic-version: 2023-06-01`, default model `claude-sonnet-5-6`, default reasoning effort `medium` via `thinking: {type: "adaptive"}` + `output_config: {effort}` for Claude 4.7+/5.x, overridable via `NEONDOJO_ASSESSMENT_MODEL` and `NEONDOJO_ASSESSMENT_REASONING_EFFORT`).
4. **Environment / `.env` OpenAI cloud:** `OPENAI_API_KEY` → `https://api.openai.com/v1` (default model `gpt-6.2-sol`, Responses API; model and reasoning effort overridable via `NEONDOJO_ASSESSMENT_MODEL` and `NEONDOJO_ASSESSMENT_REASONING_EFFORT`).
5. **Zero-config local fallback:** `AssessmentProvider::local_omlx_default()` → `http://127.0.0.1:8000/v1`, `Qwen4-35B-A3B-4bit`, empty key (still honoring `NEONDOJO_ASSESSMENT_MODEL` if set).

### Realistic Local vs. Cloud Role Split (NeonJudge Benchmark #5 Evidence)

These results use `v4 + facts v1.2`. The current `v5 + facts v1.3` and the base prompt describe opponent checkers as trapped only behind primes of five or six points. This version has not been benchmarked yet.

- **Top Cloud Coach (`OpenAI gpt-6.2-sol · effort: medium`):** With NeonDojo's deterministic `v4 + facts v1.2`, `gpt-6.2-sol` at `effort: medium` achieves **`18/18 (100%)`** code checks and **`17/18 (94.4%)`** calibrated Judge PASS (`11/12 = 91.7%` `dev+test`, `6/6` `test`) in **6.3 s** at **~$0.0086/position**—matching `claude-opus-5-5 · high` (`17/18`, `17.2 s`, `~$0.049/pos`) at 2.7× lower latency and 5.7× lower cost.
- **Recommended Anthropic Cloud Coach (`Claude Sonnet 5.6 · effort: medium`):** Achieves **`18/18 (100%)`** code checks in **11.2 s** at **~$0.0205/position** and passes more positions than its predecessor under the same judge. See [Cloud models compared under one judge](#cloud-models-compared-under-one-judge).
- **Local `oMLX + Qwen4-35B-A3B-4bit` (`$0` offline / experimental):** Fast and private (~15–18 s, ~125–140 tok/s, keep oMLX `model_settings.json` on `low / 1536`—raising `thinking_budget` to `6144` only moves calibrated Judge PASS from `0/18` to `1/18` while increasing latency 2.5×). Even with `v4 + facts v1.2 + repair1`, 3B active 4-bit parameters reach `17/18 (94.4%)` code checks and `3/18 (16.7%)` calibrated Judge PASS.

#### Cloud models compared under one judge

All three models answered the 18 positions of Benchmark #5 at `effort: medium` with `v4 + facts v1.2`, one answer per position. On 2026-12-24 `claude-sonnet-5-6` (`effort: medium`) judged the three sets with the same rubric.

| | Sonnet 5.6 | `gpt-6.2-sol` | Sonnet 5.5 |
|---|---:|---:|---:|
| Code checks | 18/18 | 18/18 | 18/18 |
| PASS, Sonnet 5.6 judge | 17/18 | 14/18 | 10/18 |
| PASS, Sonnet 5.6 judge, `dev+test` | 12/12 | 10/12 | 8/12 |
| PASS, calibrated Sonnet 5.5 judge | not run | 17/18 | 14/18 |
| Mean time per position | 11.2 s | 6.3 s | 6.3 s |
| Mean cost per position | $0.0205 | $0.0086 | $0.0140 |

Sonnet 5.6 passed every position that either of the other two passed. Read the scores with these limits:

- **Compare within one judge.** The Sonnet 5.6 judge has not been validated against the human ratings. Its scores do not compare with the calibrated Judge PASS figures.
- **The judge graded its own model.** It may favour Sonnet 5.6 answers. Every FAIL was checked by hand against the board.
- **Sonnet 5.6 and `gpt-6.2-sol` are close.** The only Sonnet 5.6 FAIL (item 59) is wrong: the judge counted 15 hitting rolls where 13 are legal. The `gpt-6.2-sol` FAIL on item 63 is wrong too: the judge rejected the gammon-save score that the facts state correctly. On item 69 it failed `gpt-6.2-sol` for calling checkers behind a three-point prime trapped, and passed Sonnet 5.6 for saying that the prime holds them back. Its FAILs on items 59 and 70 rest on imprecise wording and are arguable. Correcting the first two gives 18 to 15. Treating item 69 alike as well gives 18 to 16 or 17 to 15. That is too small a difference to rank them on 18 positions.
- **Sonnet 5.6 is ahead of Sonnet 5.5.** Seven positions passed only with Sonnet 5.6. Each of the eight Sonnet 5.5 FAILs has at least one real error behind it, though three are minor enough to dispute. On item 63 the judge failed Sonnet 5.5 partly for a claim it accepted from Sonnet 5.6. Correcting items 59 and 63 leaves 18 to 11 or 17 to 10.
- **One prompt differed.** The `gpt-6.2-sol` and Sonnet 5.5 runs predate a correction to the shot count, so their prompt for item 59 said 15/36 instead of 13/36. The other 17 prompts are identical.

### Transport & Parsing Rules for oMLX + Splash + DFlash2

- **Loopback security:** `http://` and empty API keys are allowed **only** for `127.0.0.1`, `localhost`, and `::1` (invoked with `curl --proto =http,https --noproxy '*'`). Any non-loopback host requires `https://` and a non-empty API key (`curl --proto =https`).
- **DFlash2 & Thinking Budget:** NeonDojo targets `Qwen4-35B-A3B-4bit` (never the helper drafter `Qwen4-35B-A3B-Dflash2`) and sends **no per-request thinking override** so oMLX's `model_settings.json` (`external_engine: "splash"`, `thinking_budget_enabled: true`, `thinking_budget_tokens: 1536`, `reasoning_effort: "low"`) governs reasoning cleanly.
- **Token Budgets:** `max_tokens: 4096` for single-position explanations and `max_tokens: 6144` for full match assessments (`temperature: 0.2`), leaving ample visible-output headroom above the 1,536-token thinking cap.
- **Time limit & cancellation:** Match assessments on a loopback address have no time limit; every other request stops after 600 s. The worker renews its 60 s job lease every 10 s. Cancelling clears the lease, so the worker drops the request, curl hangs up and oMLX aborts the generation.
- **Output Cleaning & Telemetry (`GenerationTelemetry`):**
  - `extract_think_tags` splits `message.reasoning_content` and inline `<think>...</think>` blocks into `thinking_trace`.
  - `strip_markdown_json_fence` strips optional ```` ```json ... ``` ```` wrappers before strict `serde_json::from_str` + `evidence::accept`.
  - `evidence::accept` rejects a report that breaks the schema, cites an example that does not exist or exceeds the limits. A topic that cites an existing example without that topic's tag only loses the reference.
  - Captures `latency_ms`, `input_tokens`, `output_tokens`, `thinking_tokens`, and `tokens_per_sec` (reading oMLX's `usage.generation_tokens_per_second` when present).

---

## Phase 6 — Tester Guide & NeonJudge Evaluation Loop

### 1. Automated Unit & Contract Tests (No Network Required)

Run focused tests for every phase from the NeonDojo repo root:

```sh
# Phase 2: Deterministic position facts (White/Black symmetry, hits, race direction, Kazaross-XG2 gammon values)
cargo test --locked -p neondojo --lib position_facts::

# Phases 3, 4 & 5: Base system prompt, match evidence, oMLX loopback/env defaults, <think> + fence + telemetry parsing
cargo test --locked -p neondojo --lib match_assessment::

# Phase 4 & Local Verify -> Self-Repair: Single-position prompt assembly, isolation, and deterministic fact verifier
cargo test --locked -p neondojo --lib position_explainer::
cargo test --locked -p neondojo --lib explainer_verify::

# Phase 6: NeonJudge export-inputs deserialization & import-traces contract serialization
cargo test --locked -p neondojo --lib neonjudge_trace::

# Desktop Settings UI: local oMLX loopback save & prompt library tests
cargo test --locked -p neondojo-desktop --lib settings::
```

### 2. Verifying Local oMLX + Splash + DFlash2 Readiness

Before running live evaluations, verify oMLX and Splash/DFlash2 on port `8000`:

```sh
curl -sS --noproxy '*' http://127.0.0.1:8000/health
pgrep -fal splash
grep 'Done · request' "$HOME/.omlx/logs/splash/omlx--Qwen4-35B-A3B-4bit-"*.log | tail -n 5
```

Confirm `tok/cycle > 1.0` (typically `2`–`5+`) on multi-sentence completions to verify active DFlash2 speculative decoding.

### 3. End-to-End `NeonDojo` → `NeonJudge` Benchmark Run

With **[NeonJudge](https://hendrikreh.github.io/NeonJudge/)** running locally (default FastAPI port `http://127.0.0.1:8001`) and local oMLX + Splash + DFlash2 listening on `http://127.0.0.1:8000/v1` (NeonDojo's default; note that NeonJudge's own `config.py` fallback default is `http://127.0.0.1:8080/v1`, so set `OMLX_BASE_URL=http://127.0.0.1:8000/v1` in NeonJudge if running native NeonJudge experiments against the same oMLX server):

```sh
# Option A: Fetch benchmark #5 directly, run NeonDojo's production explainer, save traces.json, and push to NeonJudge
cargo run --locked -p neondojo --bin neonjudge_eval -- \
  --fetch http://127.0.0.1:8001 \
  --benchmark-id 5 \
  --prompt-mode engine_grounded \
  --out /tmp/neondojo_bm5_traces.json \
  --push http://127.0.0.1:8001

# Option B: Offline file round-trip
# In NeonJudge UI: open "2. Experiment Runner" -> "External System Traces (NeonDojo -> NeonJudge)"
# -> "Export Inputs (.json)", run neonjudge_eval, then upload via "Import Traces (.json)"
curl -sS http://127.0.0.1:8001/api/benchmarks/5/export-inputs -o /tmp/benchmark_5_inputs.json
cargo run --locked -p neondojo --bin neonjudge_eval -- \
  --inputs /tmp/benchmark_5_inputs.json \
  --prompt-mode engine_grounded \
  --max-repairs 1 \
  --prompt-label neondojo-checker-explainer-v5+facts-v1.3+repair1 \
  --out /tmp/neondojo_bm5_traces.json
```

With `--max-repairs`, the local verifier sends a draft that contradicts the facts back to the model, up to twice. The draft with the fewest violations is exported; a repair that is no better is discarded, but its time and tokens still count. If a repair request fails, the best draft so far is kept and the failure is listed in `metadata.verifier_repair_errors`.

#### `POST /api/experiments/import-traces` Payload Contract

Each file written by `--out` (and uploaded via `--push` or NeonJudge's **Import Traces (.json)** button) uses the following top-level envelope:

| Field | Example / Contract |
| :--- | :--- |
| `benchmark_id` | Target NeonJudge benchmark ID (integer) |
| `source_app` | `"neondojo"` |
| `model_provider` | `"omlx"`, `"openai"`, or `"openai_compatible"` |
| `model_id` | e.g. `"Qwen4-35B-A3B-4bit"` |
| `effort` | Omitted / `null` for local oMLX (server-side `model_settings.json` applies); string effort for OpenAI |
| `prompt_label` | `"neondojo-checker-explainer-v5+facts-v1.3"` (or custom `--prompt-label`) |
| `prompt_mode` | `"engine_grounded"` or `"position_only"` |
| `board_rep` | `"neondojo_facts_v1_3"` |
| `framing_mode` | `"item_default"` (default), `"contrast"`, `"single_best"`, or `"choose_move"` |
| `metadata` | `{"neondojo_version": "3.1.2", "facts_schema_version": "1.3", "base_system_prompt_version": "base-v1", "explainer_template_version": "neondojo-checker-explainer-v5"}`, plus `max_repairs`, `verifier_initial_flagged`, `verifier_repaired_clean`, `verifier_repair_calls` and `verifier_repair_errors` (`[{"benchmark_item_id", "sample_index", "error"}]`) |
| `traces[]` | Per-item entries (`benchmark_item_id`, `xgid`, `sample_index`, `rendered_prompt_text`, `response_text`, `thinking_trace`, `latency_ms`, `tokens_per_sec`, `input_tokens`, `output_tokens`, `thinking_tokens`, `cost_usd`, `error_message`) |

### 4. Compare Models on Whole Matches

`match_assessment_eval` writes the AI report of one finished match with the same evidence, prompts, request and checks as the app. It needs no library and saves nothing in one. The result file also keeps what the app discards: the input, the raw reply, the telemetry and the error code of a rejected report.

```sh
# Only what the model would be told. Sends nothing.
cargo run --locked -p neondojo --bin match_assessment_eval -- \
  --match match.json --input-only --out input.json

# One report by a local model
cargo run --locked -p neondojo --bin match_assessment_eval -- \
  --match match.json --provider-url http://127.0.0.1:8000/v1 \
  --model Qwen4-35B-A3B-4bit --out result.json

# Apply the current rules to a saved reply, without asking the model again
cargo run --locked -p neondojo --bin match_assessment_eval -- \
  --recheck result.json --out rechecked.json
```

- `match.json` is `{"session": …, "sgf": …}`: the `state` and `sgf` columns of a finished, analyzed match in `play_sessions`. Read them from a copy of the library.
- `--prompt` takes the name of a default prompt, `--language` takes `en` or `de`, and `--reasoning-effort` overrides the effort. Without `--provider-url` and `--model`, the provider comes from the environment and the `--dotenv` file as in [Phase 5](#default-provider-resolution-order). The provider saved in the app is not read.
- Remote providers charge for every run, also for a report that is rejected.
- The files contain the match and its players' decisions. Keep them out of Git.

### 5. QA Verification Checklist for Testers

- [ ] **No raw coordinates leaked:** Inspect `rendered_prompt_text` in NeonJudge (`Inspect LLM Input`) and verify `[NEONDOJO_CANONICAL_GROUNDING v1.0]` starts the system prompt, `[CANONICAL_FACTS v1.1]` starts the user prompt, and neither `XGID=` nor raw `absolute_board` appears.
- [ ] **NeonJudge deterministic code checks:** Confirm `CODE_NON_EMPTY`, `CODE_NO_ILLEGAL_MOVE`, `CODE_NO_GHOST_CHECKER`, `CODE_TARGET_MENTIONED`, `CODE_PIP_MATH_OK`, `CODE_PIP_DIRECTION_OK`, and the reply-roll checks in [NeonJudge](https://hendrikreh.github.io/NeonJudge/methodology/) run on imported traces.
- [ ] **Custom prompt protection in Desktop UI:** Open **Settings → AI provider → Assessment prompt**, expand **Show base prompt** to confirm the read-only grounding layer is visible, create a short custom prompt, and verify the backend still prepends `BASE_SYSTEM_PROMPT`.
- [ ] **Loopback vs. Remote safety:** Confirm `http://127.0.0.1:8000/v1` saves with or without an API key, while `http://example.org/v1` is rejected with `providerInvalid` (*"Enter an HTTPS URL (or local http://127.0.0.1 / localhost for oMLX), model ID, and API key (optional on loopback)."*).
- [ ] **Prompt ablation tracking:** Compare `neondojo-checker-explainer-v3+facts-v1.1` against `v1`/`v2` and NeonJudge baseline runs in a **Blinded Open Coding Review** session and verify `prompt_label` stays hidden until finalize and groups cleanly in **Analytics → Prompt Version Ablation**.
