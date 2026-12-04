# NeonGammon Rust port

Status: phase 1 complete (2026-12-04). Branch `claude/neongammon-rs`.

## Decisions

| Question | Decision |
| --- | --- |
| Scope | The runtime engine that `backend/src/engines/worker.py` uses: evaluation, 1–4 ply checker play and cube decisions, match equity, bearoff, rollouts, difficulty presets and the top-two search. Training (TD, MLX), simulation and the XG tools stay in NeonGammon. |
| Location | `crates/neongammon-engine` in this repository, called in-process by the backend. The ported files keep NeonGammon's MPL-2.0 licence and attribution. |
| Engine identity | A new engine ID next to `bgsage`, still displayed as NeonGammon. Saved `bgsage` snapshots, jobs and duels keep running on their pinned wheel. |
| Parity bar | Against NeonGammon 4.1.0: same move ranking and cube action on a reference corpus at 1–4 ply, equities within about 1e-5, and identical seeded rollouts. Where the wheel's arithmetic is reproducible, the port aims for bit-identical results. |

The source is NeonGammon tag `v4.1.0` (commit `913890d1`), the release NeonDojo pins in `shared/neongammon-releases.json`.

## Parity method

`tools/neongammon-rs/generate_fixtures.py` runs under the 4.1.0 interpreter (run the commands from the checkout that holds `local-data/`) and writes golden fixtures from the wheel's native module (`bgbot_cpp`). Floats are stored as IEEE-754 bit patterns, and the Rust tests in `crates/neongammon-engine/tests/` require exact equality.

```sh
local-data/neongammon-4.1.0/venv/bin/python -I tools/neongammon-rs/generate_fixtures.py \
  crates/neongammon-engine/tests/fixtures/core-4.1.0.json
NEONGAMMON_MODELS_DIR="$PWD/local-data/neongammon-4.1.0/venv/lib/python3.12/site-packages/neongammon/_assets/models" \
  cargo test -p neongammon-engine
```

Without `NEONGAMMON_MODELS_DIR`, the tests for network output and the bearoff database print a notice and skip. Move generation, routing and encoding run from the fixture alone.

### What bit-exactness required

The wheel is built with `-O3 -funsafe-math-optimizations`, so the C++ source alone does not determine its results. Three things had to match:

- **Reciprocal division.** clang compiles `x / 15.0f` as `x * (1/15)`. The encoder multiplies by the same `f32` reciprocals (`encoding::div`).
- **Reassociated bearoff gammon sums.** The machine code computes `fma(p_raw * SCALE², g_raw, acc)` with SCALE² folded to `0x2f800100`. The source form `acc += p * (g * SCALE)` gives a different result. The port follows the machine code.
- **Kernel order.** Hidden sums use FMAs over non-zero inputs in input order. The hidden sigmoid uses the NEON Cephes `exp` lane by lane, and outputs reduce four FMA lanes pairwise (`vaddvq_f32`). Groups of four or more boards call the same Accelerate `cblas_sgemm` the wheel links.

When a fixture fails by one ulp, disassemble the wheel function (`otool -tV -p <symbol> bgbot_cpp*.so`) before changing the Rust code.

## Phases

| Phase | Content | C++/Python source | Status |
| --- | --- | --- | --- |
| 1 | Board, move generation (first-seen order), Tesauro and extended encodings, network loading and inference, 24-network `stage11r` routing, bearoff database | `board`, `moves`, `encoding`, `game_plan`, `neural_net_*`, `bearoff_db`, `weights.py` | Done: bit-identical on 288 positions covering all 24 network slots and 800 bearoff lookups |
| 2 | 1-ply cubeful evaluation: match equity table, Janowski cube life, `cl2cf`, cube decision at 1-ply, bearoff-aware candidate scoring, analyzer `checker_play`, `cube_action`, `cube_decision` and `post_move_analytics` | `match_equity`, `cube`, `cube_eval`, `analyzer_session`, `bearoff_strategy`, `facade.py`, `cubeful.py`, `batch.py` | Next |
| 3 | 2–4 ply search: move filters, `force_boards`, root pinning, top-two promotion, thread budget | `multipy`, `cube_eval` | — |
| 4 | Rollouts: seeded stratified dice, variance reduction, truncation, cache, cancellation and progress | `rollout_*`, `rollout_vr.h`, `rollout.py` | — |
| 5 | Difficulty presets with the wheel's seeded sampling | `difficulty.py` | — |
| 6 | Backend integration: new engine provider and ID, asset location and integrity probe, settings, job and duel snapshots, documentation | `backend/src/engines/` | — |
| 7 | Parity corpus at 1–4 ply including cube decisions and match scores, performance comparison, then the decision to make it the default for new work | — | — |

Phases 2–5 each extend the fixture generator with the operations they port and keep the bit-exact standard where the wheel's path is reproducible. Multi-threaded search gives order-dependent results only if the C++ reduces in thread order. Check that before promising exact equality in phase 3.

## Assets

The networks and the bearoff database are loaded at runtime from a NeonGammon `models` directory and checked against the SHA-256 digests NeonGammon 4.1.0 pins (`model::STAGE11R_SHA256`, `bearoff::BEAROFF_SHA256`). The model fingerprint is the SHA-256 over the 24 slot digests in slot order. Phase 6 decides where the app finds these files and whether they ship with NeonDojo.
