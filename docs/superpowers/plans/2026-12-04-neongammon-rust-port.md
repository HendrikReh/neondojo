# NeonGammon Rust port

Status: phases 1–6 complete (2026-12-04); phase 7 parity and performance complete (2026-12-05). The default decision was made the same day: NeonGammon (native) replaces the Python engine ([Retirement of the Python engine](#retirement-of-the-python-engine-2026-12-05)). Phases 1–6 are on branch `claude/neongammon-rs`, phase 7 on `claude/neongammon-rs-phase7`.

## Decisions

| Question | Decision |
| --- | --- |
| Scope | The runtime engine that `backend/src/engines/worker.py` uses: evaluation, 1–4 ply checker play and cube decisions, match equity, bearoff, rollouts, difficulty presets and the top-two search. Training (TD, MLX), simulation and the XG tools stay in NeonGammon. |
| Location | `crates/neongammon-engine` in this repository, called in-process by the backend. The ported files keep NeonGammon's MPL-2.0 licence and attribution. |
| Engine identity | A new engine ID `neongammon` next to `bgsage`, displayed as **NeonGammon (native)** beside the Python **NeonGammon**. Saved `bgsage` snapshots, jobs and duels keep running on their pinned wheel. |
| Assets | Bundled in the app (`NeonDojo.app/Contents/Resources/neongammon`), copied from the locked 4.1.0 install when the app is packaged. |
| Integration scope | Everything the wheel serves at once: analysis, match jobs, practice, bot play with difficulty presets, duels, rollouts and benchmarks. |
| Parity bar | Against NeonGammon 4.1.0: same move ranking and cube action on a reference corpus at 1–4 ply, equities within about 1e-5, and identical seeded rollouts. Where the wheel's arithmetic is reproducible, the port aims for bit-identical results. |

The source is NeonGammon tag `v4.1.0` (commit `913890d1`), the release NeonDojo pins in `shared/neongammon-releases.json`.

## Parity method

`tools/neongammon-rs/generate_fixtures.py` runs under the 4.1.0 interpreter (run the commands from the checkout that holds `local-data/`) and writes golden fixtures from the wheel's native module (`bgbot_cpp`). Floats are stored as IEEE-754 bit patterns, and the Rust tests in `crates/neongammon-engine/tests/` require exact equality.

```sh
local-data/neongammon-4.1.0/venv/bin/python -I tools/neongammon-rs/generate_fixtures.py \
  crates/neongammon-engine/tests/fixtures/core-4.1.0.json
local-data/neongammon-4.1.0/venv/bin/python -I tools/neongammon-rs/generate_cube_fixtures.py \
  crates/neongammon-engine/tests/fixtures/core-4.1.0.json \
  crates/neongammon-engine/tests/fixtures/cube-1ply-4.1.0.json
local-data/neongammon-4.1.0/venv/bin/python -I tools/neongammon-rs/generate_nply_fixtures.py \
  crates/neongammon-engine/tests/fixtures/core-4.1.0.json \
  crates/neongammon-engine/tests/fixtures/nply-4.1.0.json
python3 tools/neongammon-rs/generate_dice_fixtures.py \
  crates/neongammon-engine/tests/fixtures/dice-4.1.0.json
local-data/neongammon-4.1.0/venv/bin/python -I tools/neongammon-rs/generate_rollout_fixtures.py \
  crates/neongammon-engine/tests/fixtures/core-4.1.0.json \
  crates/neongammon-engine/tests/fixtures/rollout-4.1.0.json
local-data/neongammon-4.1.0/venv/bin/python -I tools/neongammon-rs/generate_difficulty_fixtures.py \
  crates/neongammon-engine/tests/fixtures/core-4.1.0.json \
  crates/neongammon-engine/tests/fixtures/difficulty-4.1.0.json
NEONGAMMON_MODELS_DIR="$PWD/local-data/neongammon-4.1.0/venv/lib/python3.12/site-packages/neongammon/_assets/models" \
  cargo test --release -p neongammon-engine
```

Without `NEONGAMMON_MODELS_DIR`, the tests that need the networks or the bearoff database print a notice and skip. Move generation, routing, encoding, the match equity table and the scalar cube functions run from the fixtures alone.

The cube fixture takes its positions from the core fixture and gets checker play, cube action and post-move results from the public analyzer (`BgBotAnalyzer` at 1-ply), the same entry points NeonDojo's sidecar calls. The N-ply fixture does the same at 2, 3 and 4 ply, cubeful and cubeless, with some 2-ply cases forcing a board the filter drops, and adds the native `score_checker_endpoints` at 3-ply that `top_two_promote` calls. Run the N-ply comparison in release mode; `NEONGAMMON_MAX_PLIES` limits the depths it covers.

The rollout fixture runs the analyzer at `eval_level='rollout'` as NeonDojo's worker configures it: decision, truncation and late ply equal, no target standard error, no prefilter, and cube-aware trial moves when cubeful. It covers cubeful and cubeless post-move rollouts and cube actions over the cube contexts of the 1-ply fixture, with one thread and with eight, because the wheel sums threaded trials in a different order. It also records the single-threaded progress reports. The difficulty fixture runs `DifficultyPolicy` with the analyzers NeonDojo's worker injects. It records sequences of checker and cube choices, some continuing the policy's random stream and some after a reseed, plus Python's `random.Random` draws and weighted `choices` for a few seeds. The dice fixture comes from `dice_reference.cpp`, the 4.1.0 dice generator built against libc++. The rollout fixture checks the same dice against the wheel itself.

The analyzer passes every reported probability vector through `Probabilities`, which caps gammons at the wins, backgammons at the gammons, and the same for losses (`1 - win`), in double precision. The engine returns the native values and `nn::nested_probs` applies that rule; the tests compare through it, and the backend integration applies it too (`engines/native.rs`, since phase 7).

### What bit-exactness required

The wheel is built with `-O3 -funsafe-math-optimizations`, so the C++ source alone does not determine its results. These things had to match:

- **Reciprocal division.** clang compiles `x / 15.0f` as `x * (1/15)`. The encoder multiplies by the same `f32` reciprocals (`encoding::div`).
- **Reassociated bearoff gammon sums.** The machine code computes `fma(p_raw * SCALE², g_raw, acc)` with SCALE² folded to `0x2f800100`. The source form `acc += p * (g * SCALE)` gives a different result. The port follows the machine code.
- **Kernel order.** Hidden sums use FMAs over non-zero inputs in input order. The hidden sigmoid uses the NEON Cephes `exp` lane by lane, and outputs reduce four FMA lanes pairwise (`vaddvq_f32`). Groups of four or more boards call the same Accelerate `cblas_sgemm` the wheel links.
- **Search tree (phase 3).** `/ 36` becomes a multiplication by the `f32` reciprocal, and the match-play `1 - x / 36` and the pre-roll win `1 - p0 / 36` are fused into one FMA. Every `cubeless_equity` the tree inlines (dead-cube leaves and nodes, the play tiebreak) sums as `(((p0 + p0) + (-1 + p1)) + p2) - (p3 + p4)`. PubEval's double-precision sum runs in four two-lane FMA chains over input pairs `j mod 4`, combined as `(A3 + A2) + (A1 + A0)`, and folds the borne-off weight to `w[121] / 15`. `MultiPlyStrategy::set_bearoff_db` also wraps the search's networks in the database, so the cubeless tree reads exact bearoff values below its root.
- **Cube arithmetic (phase 2).** The Janowski blends compile to `fma(live - dead, x, dead)` instead of `dead * (1 - x) + live * x`. The money take and cash points share the denominator `(W + 0.5) + L`. For an opponent-owned match cube, the range `1 - (1 - opp_cp)` folds to `opp_cp`. `cubeless_mwc` pairs its first two products before accumulating the rest by FMA, and the race cube life is `fma(pp + op, 0.000625, 0.55)`. Each inlined copy of `cubeless_equity` sums in its own order, so `cube.rs` keeps one helper per call site.
- **Rollouts (phase 4).** Each call site reassociates its sums on its own:
  - **VR means.** The 21-roll means add the rolls in the vectorised loop's tree (two eight-roll halves, then the last five in order) and multiply by the `f64` reciprocal of 36. Their equity fuses `2 * mean0 - 1` into one FMA. The trial loop and the second half-move's cache group the remaining terms differently.
  - **Luck and results.** Luck, early-exit, terminal and truncation equities each have their own order. A truncated money branch multiplies the cubeful equity by the cube value in `f32`.
  - **VR fan.** The plays of all 21 rolls go through one network group routed by the pre-roll board, with duplicates removed in first-seen order. The batch size selects the network path, so the same batch is needed.
  - **Statistics.** Serial cubeless sums run in trial order with unfused squares for the win probability and the equity. Threaded cubeless sums use four interleaved lanes. Cube rollouts use two lanes in both modes.
  - **Finalisation.** Means use the reciprocal of the trial count, and the variances fuse in two forms.

  The wheel's caches only memoise and return what recomputation gives. The port keeps the first two half-moves' prefill and recomputes the rest.
- **Difficulty presets (phase 5).** The policies draw from CPython's `random.Random`, so the port reproduces it:
  - **Seeding.** `init_by_array` takes the seed's 32-bit words, least significant first.
  - **Draws.** `random()` builds each 53-bit draw from two outputs.
  - **Choices.** `choices` accumulates the weights in order and bisects at `random() * total`.
  - **Weights.** They use `f64::exp`, which calls the same system `exp` as Python's `math.exp`.

When a fixture fails by one ulp, disassemble the wheel function before changing the Rust code: `objdump -d --no-show-raw-insn --disassemble-symbols=<mangled names> bgbot_cpp*.so` (find the names with `nm bgbot_cpp*.so | grep <function>`). Read the inlined copy at the call site you port, not only the standalone symbol: the two can differ.

## Phases

| Phase | Content | C++/Python source | Status |
| --- | --- | --- | --- |
| 1 | Board, move generation (first-seen order), Tesauro and extended encodings, network loading and inference, 24-network `stage11r` routing, bearoff database | `board`, `moves`, `encoding`, `game_plan`, `neural_net_*`, `bearoff_db`, `weights.py` | Done: bit-identical on 288 positions covering all 24 network slots and 800 bearoff lookups |
| 2 | 1-ply cubeful evaluation: match equity table, Janowski cube life, `cl2cf`, cube decision at 1-ply, bearoff-aware candidate scoring, analyzer `checker_play`, `cube_action`, `cube_decision` and `post_move_analytics` | `match_equity`, `cube`, `cube_eval`, `analyzer_session`, `bearoff_strategy`, `facade.py`, `cubeful.py`, `batch.py` | Done: bit-identical on 672 checker plays (12,136 ranked moves, including the batched delta and GEMM network paths), 1,008 cube actions and 1,008 post-move evaluations over money, capped, match, Crawford and post-Crawford contexts, plus 1,184 scalar cube cases |
| 3 | 2–4 ply search: move filters, `force_boards`, root pinning, top-two promotion | `multipy`, `cube_eval`, `analyzer_session`, `pubeval`, `strategies.py`, `cubeful.py` | Done: bit-identical on 372 cubeful and 342 cubeless checker plays, 396 cube actions, 372 post-move evaluations and 32 three-ply endpoint pairs at 2–4 ply. The wheel adds its threads' per-roll results in roll order, so threads change speed, not values; phase 7 threads the port's search the same way |
| 4 | Rollouts: seeded stratified dice, variance reduction, truncation, cache, cancellation and progress | `rollout_*`, `rollout_vr.h`, `rollout.py` | Done: bit-identical on 150 rollouts (50 cubeful and 50 cubeless post-move rollouts, 50 cube actions) at 1 and 2 ply, truncated after 1, 2, 3 or 5 half-moves or played out, with 36–300 trials and with and without the bearoff database. Each rollout runs serially and on 8 threads, including the 36 whose threaded result differs from the serial one. Progress reports and cancellation are covered too. Not ported: per-phase `TrialEvalConfig` settings and inner cube rollouts, target standard error batches, the automatic thread count and rollout checker play (candidate filter and prefilter). NeonDojo's worker uses none of them: it rolls out each checker play as a single post-move position |
| 5 | Difficulty presets with the wheel's seeded sampling | `difficulty.py` | Done: identical choices in 350 checker and cube decisions over 25 policies (Beginner, Casual and Intermediate at 1-ply, Full Strength with 2- and 3-ply checker play and 2-ply cube decisions) and five seeds up to 2^64 - 1, half of the cube decisions within a preset's loss limit, with and without reseeding between calls. The fixture's choices include 37 plays and 14 cube decisions that differ from the engine's best. Python's random draws and weighted choices are bit-identical. Not ported: policies over rollout analyzers, which NeonDojo does not create |
| 6 | Backend integration: new engine provider and ID, asset location and integrity probe, settings, job and duel snapshots, documentation | `backend/src/engines/`, `text_export.py` | Done: the native runtime answers the sidecar protocol in process. 656 requests through both transports give identical JSON: checker play (plain, all legal, forced board, top two), cube actions and decisions, resignations, opponent presets, checker and cube rollouts and verified batches, at 1–4 ply cubeful and 1–3 ply cubeless. Move notation is bit-identical on 18,096 plays |
| 7 | Parity corpus at 1–4 ply including cube decisions and match scores, parallel roll evaluation and performance comparison, then the decision to make it the default for new work | `multipy`, `batch.py`, `worker.py` | Done: the WC2014 reference match (738 decisions over changing scores and cubes) analyses identically at 1–4 ply. The search threads its rolls, plays and batch rows deterministically and is as fast as the wheel or faster at every depth. The default decision is pending ([Performance](#performance)) |

Phases 2–5 each extend the fixture generator with the operations they port and keep the bit-exact standard where the wheel's path is reproducible.

## Assets

The networks and the bearoff database are loaded at runtime from a NeonGammon `models` directory and checked against the SHA-256 digests NeonGammon 4.1.0 pins (`model::STAGE11R_SHA256`, `bearoff::BEAROFF_SHA256`). The model fingerprint is the SHA-256 over the 24 slot digests in slot order. The fingerprint of an asset set is the SHA-256 of the model fingerprint and the bearoff digest, each followed by a newline. `Assets::pinned_fingerprint` derives it from the pinned digests, so a snapshot can be checked without loading the files.

The backend looks for the assets in this order:

1. `NEONDOJO_NEONGAMMON_ASSETS`, a directory laid out like the wheel's `_assets` (`models/*.weights.best`, `data/bearoff_1sided.db`).
2. `Contents/Resources/neongammon` next to the app's executable. `tools/package_macos_app.sh` copies the files there from the locked 4.1.0 install in this checkout or a parent checkout, or from `--neongammon-assets DIR`.
3. The locked install `local-data/neongammon-4.1.0/…/neongammon/_assets` in the checkout the backend was built from, for development runs.

The files are loaded and verified once per process. A failed load is not kept, so installing the assets needs no restart.

## Backend integration

- **Engine ID.** `EngineId::NeonGammonNative` (`neongammon`) has the capabilities of `bgsage`. Both runtimes share the NeonGammon thread settings. `SageSnapshot` carries `native: true` and no Python path. Existing snapshots serialise unchanged, so their fingerprints and saved jobs are unaffected.
- **Transport.** `process::Worker` has a sidecar or a native transport. Worker slots, verified batches, duel workers, timeouts, the CPU budget and response validation are shared. A native request runs on a blocking thread. Rollout progress comes through a channel, and dropping the request cancels a rollout.
- **Protocol.** `engines/native.rs` answers the worker's JSON operations with the same fields and the same order. Move notation is a port of `compute_move_notation` (`neongammon_engine::notation`).
- **Stores.** Migration `0109_neongammon_native_engine.sql` and the SQLite `schema_v1.sql` accept `neongammon` in the settings constraints and name it in the analysis catalog. 0109 changes only constraints and a view, so `.neondojo` archives keep their layout.

### Parity check

`native_matches_the_wheel` in `backend/src/engines/native_tests.rs` starts a sidecar and a native worker and sends both the same requests:

```sh
NEONDOJO_SAGE_PYTHON="$PWD/local-data/neongammon-4.1.0/venv/bin/python" \
  cargo test -p neondojo --lib native_matches_the_wheel -- --ignored
```

serde_json's default float parser can round a shortest decimal one ULP away from the value Python wrote. The comparison therefore passes the native result through the same JSON text and parser as the sidecar's.

`native_matches_the_wheel_on_the_reference_match` is the parity corpus. It analyses the ten games of the WC2014 reference match (`benchmarks/reference.sgf`, the benchmark's match: 460 checker and 278 cube decisions over changing match scores, cube values, owners and Crawford) through both runtimes as a match job does, in verified batches. Moves, rankings, notation and cube actions must be identical and numbers agree within two units in the last place, the serde_json rounding above. It also times both runtimes:

```sh
NEONDOJO_SAGE_PYTHON="$PWD/local-data/neongammon-4.1.0/venv/bin/python" \
  cargo test --release -p neondojo --lib native_matches_the_wheel_on_the_reference_match -- --ignored --nocapture
```

`NEONGAMMON_CORPUS_PLIES` (default `1,2,3,4`) selects the depths and `NEONGAMMON_CORPUS_THREADS` (default 8) the threads of both. Its first run found the one difference so far: the native transport reported the network's raw probabilities where the analyzer nests them, so a bear-in against a checker on the bar failed. The differential test now includes that position.

### Performance

The search evaluates a node's 21 rolls, the plays of a checker decision and the rows of a verified batch on a rayon pool of the profile's thread count, the CPU seats each request reserves. Each node still adds its rolls in roll order and each play and row is independent, so the results are the same for any thread count. The oracle tests run on four threads by default (`NEONGAMMON_SEARCH_THREADS`). Rollouts keep their own trial threads and search serially within a trial. Three changes made the port as fast as the wheel:

- **Single-threaded BLAS.** Accelerate threads `cblas_sgemm` itself unless told otherwise, which competes with the search threads. The sidecar sets `VECLIB_MAXIMUM_THREADS=1`. In process, each thread calls `BLASSetThreading`, which is looked up at runtime because the app still starts on macOS 14.
- **Interleaved output layer.** The five output dot products advance together in NEON registers, so their FMA chains overlap. Each lane still accumulates in hidden-unit order.
- **Threaded batches.** Like `batch_checker_play` and `batch_cube_action_nply`, a verified batch scores its rows in parallel. Before this the native engine took 18.5 s at 3-ply against the wheel's 12.0 s.

WC2014 reference match, both runtimes on 8 threads, M4 Pro, interleaved game by game on a loaded machine (load average 20–45):

| Depth | Wheel | Native | Native speed |
| --- | --- | --- | --- |
| 1-ply | 1.2 s | 0.1 s | 8.6× |
| 2-ply | 1.3 s | 0.3 s | 4.4× |
| 3-ply | 9.2 s | 8.2 s | 1.12× |
| 4-ply | 157.2 s | 152.4 s | 1.03× |

Each figure is the time of one match job, including the wheel's process exchange. A single search costs about the same CPU in both. On 20 positions of the core fixture at 3-ply, checker play took 3.6 s of CPU serially in the port and 3.3 s in the wheel, and 0.69 s and 0.59 s wall time on 8 threads. To repeat:

```sh
cargo run --release -p neongammon-engine --example search_bench -- \
  "$PWD/local-data/neongammon-4.1.0/venv/lib/python3.12/site-packages/neongammon/_assets/models" 3 8 20
VECLIB_MAXIMUM_THREADS=1 local-data/neongammon-4.1.0/venv/bin/python -I \
  tools/neongammon-rs/bench_search.py crates/neongammon-engine/tests/fixtures/core-4.1.0.json 3 8 20
```

### Known limitations

- Cancelling native work other than a rollout stops waiting for it, but the computation finishes on its blocking thread. Its runtime is then discarded. The CPU reservation ends when the request is abandoned, not when that thread finishes.
- The reported engine cost is the process's CPU time during the request (`getrusage`), so it includes other threads' work.

## Retirement of the Python engine (2026-12-05)

Phase 7 showed the port giving the wheel's results at 1–4 ply and running as fast or faster at every depth, so NeonDojo retired the Python engine instead of keeping both runtimes. The decision reverses the engine-identity row above: saved `bgsage` work no longer runs on its pinned wheel.

- **Default.** NeonGammon (native) is the default analysis and playing engine of new installations. GNUbg stays required for play rules, dice and imports. Explicit choices are kept, except that settings and configuration profiles that chose `bgsage` now choose `neongammon`.
- **Removed.** The Python sidecar `backend/src/engines/worker.py`, the **Settings → Engines** Python path card, `/api/engines/bgsage`, the probe `tools/probe_open_sage.py` with its tests and reports, `tools/open-sage/verify_game_batches.py`, `shared/neongammon-releases.json`, the variables `NEONDOJO_SAGE_PYTHON`, `OPEN_SAGE_TEST_PYTHON` and `OPEN_SAGE_322_TEST_PYTHON`, the one-NeonGammon-analysis-at-a-time job claim and the `bgsage-*` benchmark protocols. The native protocols are `neongammon-match-v1-{N}ply-4threads` and `neongammon-checker-turn-v1-{N}ply-2threads-gnubg-rules`.
- **Assets.** Builds still take the networks and bearoff database from the locked 4.1.0 wheel under `local-data/`, which developers install only as the asset source.
- **Parity evidence.** Before the sidecar was removed, `record_wheel_answers` in `backend/src/engines/native_tests.rs` (commit `45fae45c`) recorded the wheel's answers to the differential requests and the WC2014 reference match in `backend/tests/fixtures/neongammon-4.1.0`. `native_matches_the_recorded_wheel` and `native_matches_the_recorded_reference_match` replace `native_matches_the_wheel` and `native_matches_the_wheel_on_the_reference_match` and need only the assets.
- **Migration 0113.** `0113_retire_python_neongammon.sql` defines and runs `retire_bgsage()`. It deletes the analysis jobs with their results, benchmark runs, engine duels with their archived matches, play sessions and cached score-practice profiles saved on `bgsage`, and the library matches of unfinished bot sessions; matches that hold saved positions stay. Finished bot matches, learning cards and their review history are kept. It maps settings, configuration profiles and the current configuration to `neongammon`, makes `neongammon` the column default, drops the `bgsage` depth constraints and the `engine_installations` table. A database restore runs `retire_bgsage()` after loading, and a trigger maps archived settings rows as they arrive, so backups from before 0110 restore into the same state. The SQLite library schema (`schema_v1.sql`) no longer accepts `bgsage` and has no `engine_installations` table.

User documentation: [NeonGammon (native)](../../open-sage-local.md).
