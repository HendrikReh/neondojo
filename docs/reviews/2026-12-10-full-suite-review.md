# Full-Suite Review: NeonDojo, NeonGammon, PureTD

Read-only, evidence-backed audit of the three Apple Silicon repositories and the seams between them, across six pillars: Performance, Modularity, Clean Architecture, Extensibility, Correctness / Cross-Engine Parity / Local Security, and UX/UI.

## 1. Audit Metadata

| Item | Value |
| --- | --- |
| Report date | 2026-12-10 (work ran 2026-12-07 to 2026-12-10, interrupted three times by usage limits) |
| NeonDojo, audited snapshot | `f1b9a996f993` (v2.3.0 plus shared tag management; clean detached worktree `target/worktrees/full-suite-review`; library schema v1–v12, `latest_unreleased: false`) |
| NeonDojo, `main` at report time | `8747252e7268` (v2.4.1 + 3 commits; clean apart from two untracked `__pycache__` folders). `main` advanced 20 commits and 452 files during the audit: position editor, footer engine switch, tag clouds, two new palettes, all board themes reworked, **Standalone app and NDJ1 importer removed**, schema **v13**. |
| NeonGammon (`bgsage`) | `main` at `519eadbc6364`, clean (neongammon 5.0.0, `stage11r`) |
| PureTD (`puretd`) | `main` at `88b64a24c58d`, clean (C ABI v7). A second worktree on `15ce941` (`codex/puretd-release-0.1.2`) was not read. |
| Prior reviews tracked | `docs/reviews/2026-12-02-review.md`, `docs/reviews/http-openapi-decoupling.md`, PR #600 review points, NeonGammon performance handoff and issues #182–#185 |

**How findings relate to today's `main`.** Every NeonDojo finding was written against `f1b9a996` and then re-checked against `8747252e` by diffing the cited files. Engine adapters, play, jobs, storage, Study and the exit guard are byte-identical between the two commits, so those findings apply unchanged. Where `main` differs, the finding says so in its last line ("Cross-check and status on `main`"). Line numbers always refer to the snapshot.

**Read-only boundaries that were kept.**

- No file in any repository was edited, created or deleted except this report. Nothing was committed.
- Nothing was built, tested or launched: no `cargo build/test/clippy`, no packaging script, no `cmake`, no `zensical build`, no app start. The verification gates in section 7 are therefore commands to run, not results.
- The user libraries under `~/Library/Application Support/NeonDojo*/`, `bootstrap.json` and `assessment-provider.json` were not opened. The live `NeonDojo.app` was not touched.
- A PureTD Control Room was running on `127.0.0.1:8765` with a `train_batch.py` job during the audit. No request was sent to it, and no process, checkpoint, run folder or log was modified.
- No release archive was downloaded. Published asset names and sizes were listed with `gh release view`; local ZIPs were listed with `unzip -l` without extracting.

**What was measured, and how everything else is tagged.**

- `[Measured]`: the job-claim query plan (`EXPLAIN QUERY PLAN` on an in-memory SQLite 3.53.1 with the `jobs` table and `jobs_active_claim` index; the app bundles 3.51.3), and the contents and sizes of release archives.
- `[Confirmed-Code]`: read in source at the cited lines, by the subsystem reviewer and, for every P0 and P1, again by a second reviewer or the coordinator.
- `[Plausible-Needs-Run]`: follows from the code but needs a build, a timing or a browser to settle.

**Process, and where it departed from the plan.**

- Phase 1: eight reviewers with disjoint scopes produced 35 findings. They stopped at 3 to 6 findings each instead of the 6 to 8 the plan allowed, because they filed only what they could support with line evidence.
- Phase 2: the plan was to resume the same eight reviewers. Usage limits made that impossible twice, so the five cross-checks were run by five fresh, narrowly scoped reviewers who read the Phase 1 reports and then tried to disprove them, plus coordinator spot-checks of every P0/P1. All five finished. Outcome: one finding raised to P0, eight P1s upheld (four of them narrowed), one P1 lowered to P2, one P2 lowered to P3 because `main` overtook it, and two new findings added (EPS-07, NDD-05).
- Not covered, by the reviewers' own account: rendered layout at 1710×1112 and 3840×2160, VoiceOver, German label overflow, the six sprite boards' contrast, TachiAI crate internals (`fdlibm.rs`, `java_sin.rs`, `cube.rs`, `rollout.rs`), `backend/src/engine_matches/` storage, NeonGammon's `xg_file.py`/`gnubg.py`/`puretd.py` helpers, and the code added on `main` after the snapshot (position editor, tag clouds, schema v13).

## 2. Executive Summary

The suite is in good shape where it matters most: the storage layer, job leasing, restore, the NeonGammon and TachiAI ports and the UI foundations all held up under a deliberate attempt to break them, and most of the 2026-12-02 review has been fixed. The defects found are few, specific and mostly small to fix. Ten of them are worth doing first:

- **One P0**, in a developer tool: the PureTD Control Room accepts state-changing requests from any web page open in the same browser (PTO-01). It needs a running dashboard and a hostile page, and no code execution was found, but one request can overwrite any file in the PureTD repository or kill a training run.
- **Nine P1s.** Three are one-day fixes in NeonDojo with direct user impact: a copied running Competition match counts toward the performance rating (NDB-01, open since 2026-12-02), flashcard rating keys act on a card that is not on screen (NDU-01), and the last three published releases ship without PureTD's networks (NDD-01). Two concern what PureTD numbers mean inside NeonDojo: mixed search depths under one "3-ply" label (EPS-01) and an approximate bearoff value at every depth in match play (PTR-01). The rest are the CPU budget that PureTD and TachiAI bypass (EPS-02), two PureTD training-run hazards (PTO-02, PTO-03) and the unpinned definition of NeonGammon's reference bits (NG-01).

Totals after Phase 2: **37 findings: 1 P0, 9 P1, 21 P2, 6 P3.**

### Health scorecard

1 = unsafe to build on, 3 = sound with known debt, 5 = exemplary. Scores are the reviewers' own, adjusted for the Phase 2 outcome.

| Pillar | NeonDojo | NeonGammon | PureTD | Cross-repo seams |
| --- | :-: | :-: | :-: | :-: |
| Performance | 3 | 4 | 4 | 3 |
| Modularity | 3 | 4 | 3 (Rust) / 2 (tools) | 3 |
| Clean Architecture | 4 | 4 | 3 | 3 |
| Extensibility | 3 | 3 | 3 | 3 |
| Correctness, Parity & Local Security | 3 | 3 | 3 (Rust) / 2 (tools) | 3 |
| UX/UI | 4 | n/a (library) | 3 (dashboard) | n/a |

What moves each low score:

- **NeonDojo Performance 3:** unmeasured but structural costs: a GNUbg process per Play action (EPS-03), 159 MB hashed per engine listing (EPS-04), job claims that scan (NDS-01), engines outside the CPU budget (EPS-02).
- **NeonDojo Correctness 3:** NDB-01, NDU-01 and NDD-01 are each small, but each breaks a promise the app makes (rating scope, Check-versus-Rate separation, engine availability).
- **PureTD tools 2:** the dashboard's trust boundary (PTO-01), job lifetime tied to the dashboard (PTO-02), silent resume (PTO-03) and two 1,650-line lifecycle copies (PTO-04).
- **Seams 3:** every seam is typed and fails closed, but PureTD's contract is held by convention (EPS-06, NDD-01) and its depth labels are not what they say (EPS-01, PTR-01).

### Prior Review Delta Rollup

Status of every `2026-12-02-review.md` item, as verified in code at `f1b9a996`. Per-item evidence is in the delta tables of section 5.

| Item | Status | Note |
| --- | --- | --- |
| P1-1 two runtimes | Resolved (desktop) | One runtime; engine-side `runtime_id` residue remains in `backend/src/engines/process.rs:142-200` |
| P1-2 quitting uses up job attempts | Resolved | Leases released on quit, attempt refunded (`backend/src/jobs.rs:215-240`); see NDD-05 for the time budget |
| **P1-3 copy of a running Competition match** | **Still open** | NDB-01 |
| P1-4 | Resolved | |
| P1-5 Return on a focused button | Resolved | `keybindings.rs:190-204` |
| P2-1 CPU budget | Resolved for GNUbg and NeonGammon, open for PureTD and TachiAI | EPS-02 |
| P2-2, P2-3, P2-5, P2-9, P2-10 | Resolved | |
| P2-4 stale workspaces after library changes | Resolved for Analysis only | NDD-02 |
| P2-6 restore | Obsolete | Restore is now a staged generation |
| P2-7 keyboard-unreachable rows | Resolved | `ui/table.rs:102-105` |
| P2-8 exit handling | Resolved except while connecting | NDD-04 |
| P3-2, P3-4, P3-7, P3-8, P3-9, P3-11 | Resolved | P3-5 resolved for reports |
| P3-3 locale leaks | Partial | NDU-04 |
| P3-12 | Partial | |
| P3-1, P3-10, P3-13, P3-15 | Obsolete | |
| P3-16 | Still open (not re-verified) | |
| PR #600: `latest_unreleased` | Resolved | `backend/src/library/mod.rs:70` is `false`; fingerprint checked regardless |
| PR #600: backup before upgrade | Resolved | Commit `227a279f`; see NDS-02 for pruning |
| PR #600: template filters | Partial | NDB-03 |
| PR #600: ease 0, `.ndeck` capacity and namespace, XG2Anki grading | Resolved | |
| `http-openapi-decoupling.md` | Stale | Router and OpenAPI are gone; the handler layer was not converted (NDB-02) |
| NeonGammon performance handoff (12 items) | Resolved | |
| NeonGammon #182 | Partial | About 350 unloadable legacy weight files still tracked in `models/` |
| NeonGammon #183–#185 | Resolved | |
| PureTD prior items | Mixed | See the delta tables in 5.2 and 5.3 |

### Verified Healthy / Do Not Churn

These were examined and should be left alone. The full lists with line references are in section 5.

- **Storage:** single-writer `Store::write` discipline (`backend/src/sqlite_store/mod.rs:742-776`), schema identity and upgrade checks, lease fencing against stale workers, staged restore, the single-owner lock. No blocking SQLite or file I/O was found on a Tokio async worker.
- **Untrusted input:** `untrusted_sqlite` opens immutable and read-only with `TRUSTED_SCHEMA` off and `DEFENSIVE` on; match-file parsers are bounded in size, count and depth; `.ndeck` validation; BGBlitz theme ZIP handling; the assessment provider key is written `0600` and never debug-logged.
- **Engines:** ply conversion confined to `engine::gnubg_plies` and `backend/src/engines/puretd.rs`; no silent engine fallback anywhere, including when PureTD assets are missing; NeonGammon assets digest-pinned with `to_bits()` oracle comparisons; GNUbg subprocess hygiene (controlled arguments, bounded output, kill on drop).
- **NeonGammon port parity:** the C++ ↔ Rust trace of 2-ply cubeful checker play with Top-2, a match cube decision and one truncated rollout trial found no rule or value mismatch (filter constants, PubEval entry filter, MET, Crawford, cube life, probability clamping, dice generator).
- **Desktop:** the Tokio bridge, the quit guard, the WKWebView lifecycle, UI palette contrast (every text token ≥ 4.56:1 at the snapshot), EN/DE catalogues with 2,244 keys each and no mismatch.
- **PureTD:** transposition cache, BGBO/BGNV loaders, deterministic rollout commit, the dashboard's no-shell process start, tool allowlist and `weights_only=True`.
- **NeonGammon:** thread pool, cache keys, rollout determinism by construction, file loaders.
- **Study:** Check and Rate are two separate writes; a quit between them loses nothing and counts nothing twice.

### One open product question

The mission lists "no accidental single-key cube triggers" as a deliberate interlock. In Playing, `D` doubles at once: `keybindings.rs:169` binds it, and `double_cube` (`workspaces/play/mod.rs:1190-1203`) checks only phase, turn, `can_double` and open prompts before dispatching the action. The handbook documents the key (`docs/ui-navigation.md:118-120`, `docs/user-guide/reference-and-help.md:77`). It was not filed as a finding because it is documented behaviour; whether it should need a confirmation is a product decision.

## 3. Top 12 Highest-Leverage Improvements

Ranked by impact over effort. Effort: S ≤ 1 day, M 2–5 days, L 1–2+ weeks.

| # | Finding | Sev · Effort | Evidence | Owner | What it buys | Depends on |
| --: | --- | --- | --- | --- | --- | --- |
| 1 | **PTO-01** Control Room accepts cross-origin state-changing requests | P0 · S | `[Confirmed-Code]` | PureTD `tools/dashboard/` | Closes the only path by which a web page can overwrite repository files or kill a run | None |
| 2 | **NDB-01** Copy of a running Competition match counts as rated | P1 · S | `[Confirmed-Code]` | NeonDojo `backend/src/databases/actions/` | Restores the single performance-rating scope; closes 2026-12-02 P1-3 | None |
| 3 | **NDU-01** Study rating keys act on a hidden card | P1 · S | `[Confirmed-Code]` | NeonDojo `workspaces/study/`, `keybindings.rs` | Stops irreversible FSRS writes from another tab | None |
| 4 | **NDD-01** Releases 2.3.0–2.4.1 lack PureTD assets | P1 · S | `[Measured]` | NeonDojo `tools/package_macos_app.sh`, `tools/verify_local.sh` | Releases match README and changelog; build host stops reading the training repo | Fixes most of EPS-06 |
| 5 | **EPS-01** PureTD match checker analysis mixes depths under a 3-ply label | P1 · S | `[Confirmed-Code]` | NeonDojo `backend/src/engines/puretd.rs` | Honest depth per candidate, list sorted by equity | None |
| 6 | **PTO-03** `--auto-resume` adopts a leftover sidecar | P1 · S | `[Confirmed-Code]` | PureTD `train_batch.py`, `tools/metrics_log.py` | A new run cannot silently continue an old one with other settings | None |
| 7 | **PTR-01** Match-play bearoffs return the Janowski estimate at every depth | P1 · M | `[Confirmed-Code]` | PureTD `rust/puretd-search/src/match_play/`, `rollout/` | Deep labels mean deep values; rollouts stop reporting SE 0 on an approximation | Decide exact-only versus documented approximation; interim adapter switch in NeonDojo |
| 8 | **EPS-02** PureTD and TachiAI bypass the host CPU budget | P1 · M | `[Confirmed-Code]`, slowdown `[Plausible-Needs-Run]` | NeonDojo `backend/src/engines/` | Foreground reserve holds on the M4 Pro; one runner replaces two copies | First step of the Phase C scheduler |
| 9 | **PTO-02** Managed training job dies with the dashboard | P1 · M | `[Confirmed-Code]` | PureTD `tools/dashboard/runner.py` | Restarting the dashboard no longer ends a run or misreports it | None |
| 10 | **NG-01 + EPS-07** Reference bits unpinned upstream; bit-exact oracle tests skip silently downstream | P1 · M and P2 · S | `[Confirmed-Code]` | NeonGammon `cpp/CMakeLists.txt`, `scripts/`; NeonDojo `crates/neongammon-engine/tests/` | The parity gate actually runs, and a rebuild cannot change the reference unnoticed | EPS-07 first (one day) |
| 11 | **NDS-01** Job claims cannot use `jobs_active_claim` | P2 · S | plan `[Measured]`, latency `[Plausible-Needs-Run]` | NeonDojo `backend/src/jobs/sqlite.rs` | Claim cost stops growing with job history | None |
| 12 | **NG-03** Missing or damaged bearoff database is dropped silently and cached | P2 · S | `[Confirmed-Code]` | NeonGammon `python/neongammon/strategies.py`, `batch.py` | Results never change quality without an error | None |

Runners-up: EPS-04 (hash 159 MB once, not per listing), NDS-02 (prune pre-upgrade snapshots), NDD-02 (refresh all workspaces after library changes), and EPS-03, which is the largest structural item and is planned in Phase C.

## 4. Cross-Repo Seams, 4-Engine Parity, M4 Pro Budget and Local Security

### Seams

| Seam | How it is held | State | Findings |
| --- | --- | --- | --- |
| NeonGammon C++ (wheel 5.0.0) → NeonDojo Rust port | Wheel pinned by SHA-256, assets digest-pinned, golden fixtures compared bit for bit | Sound. No rule or value mismatch in three traced paths. Weak points: the reference bits depend on one compiler's fast-math code generation, and the port's oracle tests skip when `NEONGAMMON_MODELS_DIR` is unset. | NG-01, EPS-07 |
| PureTD Rust crates → NeonDojo adapter | Path crates in a sibling checkout, a typed-in `ENGINE_VERSION = "0.1.2"`, assets found at runtime | Works, held by convention. Ply conversion, Crawford, Jacoby, cube owner and EMG normalization match. Depth labels do not (EPS-01, PTR-01). | EPS-01, EPS-06, NDD-01, PTR-01, PTR-03, PTR-04 |
| BGBlitz → TachiAI port | Weights loaded from the local install; `tools/verify_local.sh --tachiai` fails if any check cannot run | Sound at the adapter level; crate internals were not audited in depth | EPS-02 |
| GNUbg → NeonDojo | Subprocess with controlled arguments; embedded Python for play rules and `.mat` import | Sound as a boundary; costly as the only rules engine for native play | EPS-03 |
| NeonDojo desktop → facade → SQLite | Typed facade, single writer, version checks | Sound. Play turn, Study Check, Study Rate and note save each end in one transaction. | NDD-02, NDD-05, NDS-03 |

Seam observations from Phase 2 that are not filed as findings, because their size is unknown without a run:

- NeonDojo runs PureTD's cubeful money engine with `clamp_cubeful_leaves = true` at every depth (`backend/src/engines/puretd.rs:262`); PureTD's own presets set it only for the 3-ply cube (`rust/puretd-search/src/expectimax/types.rs:779-786`).
- The six probabilities NeonDojo shows beside a PureTD 3-ply match equity are static or table values (`puretd.rs:784-787`).
- Cube values above 64 are capped, not rejected (`puretd.rs:581`).
- `BearoffStore::open` accepts `ts_max` up to 15, which the zero-gammon mapping does not support; the BGNV parser accepts trailing bytes and non-finite weights. Truncated files fail safely.
- NeonGammon's cubeless rollout mean and standard error differ between one thread and several on both the C++ and the Rust side, because the wheel's two reductions differ; the port reproduces both (`crates/neongammon-engine/src/rollout.rs:1847-1851`), but its comment "results do not depend on it" (`:85-86`) is too strong. Decisions do not change.
- NeonDojo defaults beavers off; the NeonGammon Python facade defaults them on. This is deliberate.

### Four-engine parity

| Engine | Reference | Gate | Verdict |
| --- | --- | --- | --- |
| GNUbg | The installed binary itself | Weights verified by a real evaluation; plies converted only in `engine::gnubg_plies` | Healthy |
| NeonGammon | 5.0.0 wheel binary | Fixtures with `to_bits()` equality; `tools/verify_local.sh --neongammon` compares live analysis with recorded wheel answers | Healthy; make the crate's oracle tests mandatory (EPS-07) and pin the reference build (NG-01) |
| TachiAI | Installed BGBlitz | `tools/verify_local.sh --tachiai`, no skips allowed | Healthy at the boundary; internals not audited in depth |
| PureTD | PureTD's own Rust tests (0-ULP across thread counts) | No cross-repo parity gate in NeonDojo; version is a typed constant | Values are PureTD's, but labels mislead in match play (EPS-01, PTR-01) |

### M4 Pro CPU budget

The host budget on the Mac mini M4 Pro is 9 seats: 7 for background work and 2 reserved for foreground play, hints and practice. GNUbg and NeonGammon take seats. PureTD and TachiAI do not: a PureTD rollout runs 14 threads at user-initiated QoS, n-ply analysis for both engines goes straight to the blocking pool, and position analysis, dice-equity and rollout jobs for these engines also skip the shared engine gate. Up to 8 jobs run at once. A dropped PureTD n-ply call keeps computing because its cancel token is local. The handbook says all engines share one budget (`docs/reference/settings.md:49`, `:63`). The size of the resulting slowdown for a NeonGammon bot move has not been measured (EPS-02). Related costs on the same machine: one GNUbg process per Play action (EPS-03), 159 MB hashed per engine listing (EPS-04), and a duel CPU metric that counts the whole process (EPS-05).

### Local security

All trust boundaries found, with their residual risk after Phase 2. The Standalone rows of the original rollup are omitted because `main` removed that code.

| Boundary | Guard | Residual risk | Severity |
| --- | --- | --- | --- |
| Browser → PureTD Control Room HTTP API | None on origin, host or content type; path guard confines to the repository only | Cross-origin request starts jobs, replaces any file in the repository, force-stops a run | **P0** (PTO-01) |
| Control Room request fields | Tool allowlist, environment allowlist, list-form argv | Bad numbers kill the request thread, not the server | P2 (PTO-05) |
| NeonDojo → PureTD C move generator | Caller-side checks only; the safe wrapper has `debug_assert!` | A new caller that skips the adapter checks gets out-of-bounds indexing | P2 (PTR-03) |
| Anki `.apkg`/`.colpkg` and `.ndeck` | Size caps, validated tables | Up to 1 GiB in one writer transaction; one bad card aborts a package | P2, availability (NDB-03, NDB-04) |
| Anki card HTML/JS → WKWebView | CSP, sandbox, navigation and popup blocks, non-persistent store | Egress outside CSP (WebRTC, DNS prefetch) not removed and not verified | P3 (NDD-03) |
| `.neondojo-sqlite` restore, Anki `collection.anki2` | Immutable read-only open, defensive flags, integrity check | No `sqlite3_limit`, progress handler or interrupt on untrusted connections: a crafted file can hold a blocking thread | P3 hardening, not filed |
| Assessment provider key | `0600` temp file and rename on every write; never debug-logged | Mode not checked on read; plain text, not Keychain | P3 hardening, not filed |
| Match files (`.xg`, `.sgf`, `.bgf`, `.ogxm`, `.mat`) | In-memory parsers with caps; `.mat` goes to the GNUbg subprocess | None reported; `.mat` parsing by third-party C code relies on process isolation | None |
| BGBlitz theme ZIP, `neondojo-anki://` handler, page → native message | Bounded, grammar-checked | None material | None |

## 5. Subsystem Deep Dives

Each subsection gives the reviewer's health scores, the prior-review delta for that scope, the findings in the uniform format, and what was verified healthy. The text is the subsystem reviewer's own, so "I" means that reviewer, and reviewers refer to each other by scope name (given under each heading). "The coordinator" is the session that ran the audit, re-checked the P0 and P1 findings and wrote this report. The last bullet of every finding records what the Phase 2 cross-check and the coordinator's re-check against `main` (`8747252e`) established. Paths are relative to the repository named in the subsection heading. Mentions of NeonDojo Standalone describe the audited snapshot; `main` has since removed that app.

### 5.1 NeonGammon engine (`bgsage`: C++ core, pybind, Python package)

Reviewer scope name in the text below: `ng-engine`.

**Coverage limits.** Not audited in depth: `xg_file.py`, `xg_compare.py`, `gnubg.py`, `puretd.py` and the Modal x86-64 path. Phase 2 traced three paths against the Rust port by reading only; port and C++ bodies it did not open are listed under NG-01.

**Health scores**

- **Performance — 4.** Batched Accelerate kernels, budgeted cooperative pool, per-thread and
  shared caches; one unpinned external thread pool (NG-02).
- **Modularity — 4.** v5.0.0 split holds; `cube_eval.cpp` (1.7k) is one cohesive recursion.
  Residue is data and comments (delta table), not code.
- **Clean Architecture — 4.** Python facade → pybind → `AnalyzerSession` → tree is a single
  path for single and batch calls. Rule defaults differ by layer but are documented
  (`AGENTS.md:72`).
- **Extensibility — 3.** New stage or encoder means a cross-repository checklist (NG-04).
- **Correctness, Parity & Security — 3.** Internals are careful and well tested; the parity
  contract with the port rests on compiler behaviour (NG-01) and one asset fails open (NG-03).
  No untrusted-input issue found in the parts read.
- **UX/UI — n/a.** CLI and library only; not assessed.

**Prior review delta**

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| H1 §1 Cubeless pre-pass at 3-ply+ | Resolved | Unfiltered depths go straight to the cube tree: `cpp/src/analyzer_session.cpp:293-296`. The 2-ply cubeless pass remains on purpose (`:314-341`). |
| H1 §2 Batch model construction | Resolved | `python/neongammon/batch.py:146-233` (`BatchModels`: lazy base, N-ply built around it, `:225`); construction loads nothing (`:166-180`). |
| H1 §3 Mixed-batch rules | Resolved | Per-row rules: `batch.py:457-461`; native `money && jacoby` per row `cpp/pybind/bindings_eval.cpp:451-455`. No `has_match` left in `python/`. |
| H1 §4 Batch 2-ply filter parity | Resolved | Both entry points call `AnalyzerSession::score_checker_position`: `bindings_eval.cpp:263`, `:839`. |
| H1 §5 Details path | Resolved (structure only, numbers not re-run) | `cube_decision_nply_with_details` (`cpp/src/cube_eval.cpp:1538`) records the engine's own tree through `NodeCapture` (`:644-658`); dispatch `analyzer_session.cpp:70-75`. |
| H1 §6 Cache clearing | Resolved | Legacy `PosCache` gone; clear is a generation bump (`cube_eval.cpp:228-233`), table allocated on first insert (`:263`). |
| H1 §7 Move generator | Resolved (not diffed line by line) | Sorted overload delegates to the unsorted one: `cpp/src/moves.cpp:274-287`. |
| H1 side: batch bearoff DB | Resolved | `batch.py:156-160`, `:230-231`. Residual: silent omission (NG-03). |
| H2 §1 Bearoff in cache identity | Resolved | `cpp/src/bearoff_strategy.cpp:241-243`; per-load identity `cpp/src/bearoff_db.cpp:584`; fingerprint seed `cube_eval.cpp:703-704`. |
| H2 §2 Decision-only N-ply cube path | Resolved | `python/neongammon/facade.py:794`; `analyzer_session.cpp:68` (`probs_out = nullptr`). |
| H2 §3 Model reuse in analyzer | Resolved | `python/neongammon/strategies.py:420` (`create_multipy_from_base`), `facade.py:266`. |
| H2 §4 Thread budget of one | Resolved | Inline path `cpp/src/multipy.cpp:51-57`, `bindings_eval.cpp:108-116`; test `tests/test_batch_checker_play_parity.py:392-439`. Residual: unreachable branch `multipy.cpp:340-341` and a comment about blocking `parallel_for` deadlocks (`:343-347`) that the cooperative pool (`:126-187`) made stale. |
| H2 §5 One scoring routine | Resolved | `analyzer_session.cpp:265-372`. |
| #182 legacy models/strategies | Partial | Code: only `stage11r` registered (`weights.py:20-58`), factory accepts only `backgame_pair_phased` (`cpp/pybind/bindings_core.cpp:25-35`). Data: 371 files still tracked under `models/`, 21 loadable; ~350 (131 `s8_gpw_scan`, 69 `td_s8`, Stage 4 196-input contact nets no build can load) are referenced only from `docs/model-history.md`, `docs/model-benchmarks.md:106-110`, `docs/training.md`. |
| #183 legacy `PosCache`, split `bindings*`/`neural_net_*`/`rollout_*` | Resolved | File set in `cpp/src`, `cpp/pybind`. Residue: `docs/performance-handoff-2.md` regression command names `tests/test_cubeful_full_width.py` and `tests/test_legacy_pos_cache.py`, which no longer exist; `cpp/include/bgbot/neural_net.h:76-83` still says the Accelerate path differs from the delta path "by up to ~1e-4" through a "NEON lookup table" that `neural_net_kernels.cpp:108-112` and `AGENTS.md:68` say is gone. |
| #184 compat shims / `analyzer.py` | Resolved | No `analyzer.py` in `python/neongammon/`. |
| #185 scripts / C++ apps | Resolved | `cpp/apps` has 4 files; `scripts/archive` is only ignored cache on disk. 18 patch-based experiment files remain tracked under `scripts/experiments/` (deliberate records). |

**Findings**

#### [NG-01] The reference's exact numbers are defined by clang's fast-math choices for one wheel binary, not by the C++ source

- **Severity / Effort / Pillar / Verification:** P1 · M · Parity · `[Confirmed-Code]`
- **Evidence:** `cpp/CMakeLists.txt:33` (arm64) and `:37` (x86-64) compile every engine file with
  `-O3 -funsafe-math-optimizations -fno-math-errno`. With clang that flag turns on
  reassociation, reciprocal math and cross-statement contraction. The flag is old and
  deliberate (`git log -S`: `7820752` Stage 7, re-touched in `81f49aa` #177); `AGENTS.md:68`
  only forbids `-ffast-math`. Producer → consumer: the wheel built from this is the oracle of
  NeonDojo's port, and the port documents that it copies the *machine code*:
  `bgtutor:crates/neongammon-engine/src/cube.rs:9-13` ("contracts and reassociates several of
  the source formulas ... The functions below follow the machine code"),
  `encoding.rs:133-137` (`x / c` becomes `x * (1/c)`), `match_equity.rs:8-10`,
  `tree.rs:74-76` (`INV_36` bit pattern), `bearoff.rs:213`, `:225`. So expressions such as
  `-arCf[i] / 36.0f` (`cpp/src/cube_eval.cpp:1096-1102`) do not mean what they say.
  Second layer of the same problem: a candidate's probabilities depend on the kernel chosen by
  group size — 1 board `forward`, 2–3 boards base + delta, ≥4 boards `cblas_sgemm`
  (`cube_eval.cpp:378-399`, `cpp/src/neural_net_kernels.cpp:1138-1187`) — so they also depend
  on Accelerate's implementation ("SME on M4, AMX on earlier Apple chips",
  `cpp/include/bgbot/neural_net.h:76-79`). Nothing in `bgsage` pins either dependency: the
  serial-vs-parallel rollout tests compare with `abs=1e-4` / `abs=1e-5`
  (`tests/test_batch_eval_null_and_bearoff.py:299-302`, `tests/test_contact_cube_life.py:286-298`),
  and the only bit-exact gate is `tests/test_encoding_golden.py`. The docs disagree about the
  flags: `scripts/modal_rollout.py:26` and `docs/training.md:126` say the Modal build uses
  `-ffast-math`; `cpp/CMakeLists.txt:35-37` says it does not.
- **Impact:** Any rebuild with a different Apple clang, any refactor of `cube.cpp`,
  `match_equity.cpp`, `encoding.cpp` or `bearoff_db.cpp`, and possibly a macOS/Accelerate or
  chip change, can move last bits with no source diff and no failing `bgsage` test. Each such
  move forces NeonDojo's port to be re-derived from disassembly. This is the largest drift
  risk between the two repositories, and it grows with every `bgsage` release after 5.0.0.
- **Recommendation:** Make the source say what the binary does, then remove the flag from the
  value-defining files. Step 1: write the reciprocals, summation orders and `std::fma` calls
  explicitly where the port's comments mark a difference (the port is the list). Step 2: build
  `cube.cpp`, `match_equity.cpp`, `encoding.cpp`, `bearoff_db.cpp`, `bearoff_strategy.cpp`,
  `cube_eval.cpp` with `-fno-unsafe-math-optimizations -ffp-contract=on`; the NN kernels are
  hand-written intrinsics and Accelerate, so the flag buys them little. Step 3: add an export
  script that writes exact (hex-float) fixtures for a fixed position set — 1-ply probs, 2-ply
  checker lists, money and match cube decisions, a 2T rollout at 1 and 8 threads — and
  compare them with `==` in `tests/`. Delete the hand-kept "follows the machine code"
  divergences in the port once step 2 holds. Correct the two Modal doc lines either way.
- **Verification & Risk Guardrail:** After step 1 alone, the wheel must be bit-identical:
  `PYTHONPATH="$PWD/build:$PWD/python" python -m pytest -q tests/test_encoding_golden.py`
  plus the new fixture test against values exported from the unmodified 5.0.0 wheel, and
  NeonDojo's NeonGammon oracle checks against the pinned wheel (owner: `engine-ports-seam`).
  After step 2 the same fixtures must still match; time `scripts/bench_3t.py` and
  `scripts/benchmark_multi_ply.py` before and after with `VECLIB_MAXIMUM_THREADS=1`. Do not
  re-pin goldens to make a step pass.
- **Cross-check and status on `main`:** Upheld, narrowed. Keep P1 as a coupling and maintenance risk, not a live parity defect. bgsage has no compiler pin and no bit gate (`scripts/release_local.sh:67`), and `AGENTS.md:68` bans only `-ffast-math`, so the flag breaks no written rule. NeonDojo pins the wheel by SHA-256 and names the wheel binary as the oracle (`tools/neongammon/wheel-macos-arm64.sha256`, `docs/neongammon-native.md:136`), so drift cannot reach it unnoticed as long as its oracle tests run; see EPS-07 for why they may not. The coordinator read `cpp/CMakeLists.txt:26-40`. The three-path trace against the port found no rule or value mismatch. Open: whether a rebuild with another clang gives the same bits, and whether fixtures written on one chip hold on another (both need a run). Port bodies not read in the trace: `score_checker_1ply`, `cube_efficiency`, the candidate kernel choice, variance reduction; C++ not read: `cubeful_probs_and_equity_nply`, the cubeful rollout runner.

#### [NG-02] The library never pins Accelerate's BLAS threading; every benchmark and the Rust port do

- **Severity / Effort / Pillar / Verification:** P2 · S · Performance · `[Plausible-Needs-Run]`
- **Evidence:** Groups of four or more candidates go through `cblas_sgemm`
  (`cpp/src/neural_net_kernels.cpp:1174-1178`), called concurrently from the shared pool of
  `hardware_concurrency()` threads (`cpp/src/multipy.cpp:233-237`) and from caller threads.
  `rg VECLIB|BLASSetThreading` over `cpp/` and `python/` finds nothing. What does set it:
  every documented measurement (`docs/benchmarking.md:56`, `:276`, `:305`, `:341`;
  `data/multi_ply_benchmark/README.md:20`), all `scripts/experiments/*/measure.py`, and
  `tests/test_batch_checker_play_parity.py:402-406`, whose comment records that Accelerate
  starts "libdispatch BLAS workers" that otherwise disturb a thread-count assertion. The
  port pins it in code per thread: `bgtutor:crates/neongammon-engine/src/nn.rs:332-360`
  ("Accelerate's own threads would only compete with them").
- **Impact:** A plain `pip install neongammon` user, the CLI and `simulate_match` run in a
  configuration no published timing was taken in. If Accelerate threads these small products
  (at most a few dozen rows × 244 × 400), 14 search threads compete with BLAS workers. Size
  of the effect is unmeasured. A separate question the run must answer: whether pinned and
  unpinned runs return identical bits; if not, results depend on an environment variable.
- **Recommendation:** Under `BGBOT_USE_ACCELERATE`, call
  `BLASSetThreading(BLAS_THREADING_SINGLE_THREADED)` once per thread before the first
  `cblas_sgemm` (resolved with `dlsym`, as the port does, so macOS 14 still loads). Then drop
  the `VECLIB_MAXIMUM_THREADS=1` prefixes from docs and scripts, or keep them only for
  macOS 14.
- **Verification & Risk Guardrail:** Coordinator run, twice, once with
  `VECLIB_MAXIMUM_THREADS=1` and once without:
  `PYTHONPATH="$PWD/build:$PWD/python" build/venv/bin/python -c "import time,neongammon as ng; a=ng.BgBotAnalyzer(eval_level='3ply'); b=list(ng.STARTING_BOARD); a.checker_play(b,3,1); t=time.perf_counter(); r=[a.checker_play(b,i,j) for i in range(1,7) for j in range(i,7)]; print(time.perf_counter()-t); print(repr(r)[:400])"`.
  Compare wall time, thread count (`ps -M <pid>`), and the printed results for exact
  equality. After the fix both runs must match the pinned run bit for bit.
- **Cross-check and status on `main`:** Not challenged in Phase 2. Remains `[Plausible-Needs-Run]`. The parity reviewer found no record of the `VECLIB_MAXIMUM_THREADS` setting used when the oracle fixtures were generated.

#### [NG-03] A bearoff database that is missing, damaged or mistyped is dropped without an error, and the failure is cached for the process

- **Severity / Effort / Pillar / Verification:** P2 · S · Correctness · `[Confirmed-Code]`
- **Evidence:** `load_bearoff_db` returns `None` when `BearoffDB.load` fails and is wrapped in
  `functools.lru_cache(maxsize=None)` (`python/neongammon/strategies.py:90-96`).
  `BearoffDB::load` returns `false` for a missing file, wrong magic/version/size or a bad
  index (`cpp/src/bearoff_db.cpp:533-577`). Consumers treat `None` as "off":
  `BatchModels.base` (`python/neongammon/batch.py:203-204`), `BatchModels.multipy`
  (`:230-231`), `BgBotAnalyzer` (`python/neongammon/facade.py:304`, `:399-405`), rollout
  probability overrides (`python/neongammon/rollout.py:73`, `:386`). This holds for the
  default `bearoff_db=True` (`weights.py:179-182` returns `None` when the file is absent) and
  for an explicit path (`batch.py:171-172`): a typo yields neural estimates. The docstring
  states it ("a missing file leaves it out silently", `batch.py:157-160`). The project's own
  scripts guard against it by hand (`scripts/probe_five_ply.py:158-160`). Size of the effect,
  from the archived baseline: the same 2-ply money position is +0.3049 without and +0.1085
  with the database (`docs/performance-handoff-2.md`, section 1 table).
- **Impact:** Bearoff equities, cube decisions and rollout results change by tenths of a
  point with no signal. For the engine's role as oracle this is the one asset whose absence
  does not stop a run; a fixture set generated from a checkout without `data/bearoff_1sided.db`
  would be wrong and look valid.
- **Recommendation:** Raise when a database was requested and did not load: `FileNotFoundError`
  for a missing file, `ValueError` for a rejected one, for both `True` and a path. Keep
  `bearoff_db=False` as the only way to run without it. Do not cache failures. Report
  `bearoff_db_loaded` (not only `bearoff_db_available`, `python/neongammon/runtime.py:109`)
  in `neongammon info --json`. Delete the per-script guards afterwards.
- **Verification & Risk Guardrail:** New test:
  `BgBotAnalyzer(eval_level="2ply", bearoff_db="/nonexistent.db")` and
  `BatchModels(bearoff_db="/nonexistent.db").base()` raise; then
  `PYTHONPATH="$PWD/build:$PWD/python" python -m pytest -q tests/test_bearoff.py tests/test_bearoff_cache_identity.py tests/test_batch_models.py tests/test_python_hardening.py tests/wheel_contents.py`.
  Results with the database present must not change.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed.

#### [NG-04] A Stage 12 model or new encoder touches seven hand-synchronised places, and the weight header cannot tell encoders apart

- **Severity / Effort / Pillar / Verification:** P2 · M · Extensibility · `[Confirmed-Code]`
- **Evidence:** (1) Weight format. All 21 bundled files start with the legacy 12-byte header
  (`xxd` of `models/sl_s11r_bg_snake.weights.best`: `9001 0000 f400 0000 0500 0000` = 400,
  244, 5). The versioned `NGWT` format exists and is tested (`tests/test_weight_format.py`)
  but both writers default to legacy (`cpp/pybind/bindings_core.cpp:156`,
  `python/neongammon/sl_train.py:144`) and the trainer never passes `versioned=True`
  (`sl_train.py:322-325`). Its encoder id is a pure function of the input width
  (`cpp/src/neural_net_io.cpp:23-29`; mirrored by hand in `sl_train.py:102`), so two encoders
  of the same width — the repository already has `tests/test_extended_inputs_v2.py` — are
  indistinguishable. The legacy path also skips the trailing-bytes check
  (`neural_net_io.cpp:99`). (2) Topology. The factory accepts one type and exactly 24 nets
  (`bindings_core.cpp:25-33`); slot 0 is Tesauro and every other slot is the 244-input
  encoder by index test (`cpp/src/neural_net_routing.cpp:369`, `:396`, `:455-463`,
  `:470-476`; `cube_eval.cpp:359`). (3) Manifests kept in step by hand: routing in Python
  (`python/neongammon/weights.py:36-44`) and C++ (`cpp/include/bgbot/neural_net.h:308`);
  file list in `weights.py:20-58`, `pyproject.toml:92-115`, the SHA table
  `weights.py:88-111` with its count pinned in `tests/test_python_hardening.py:51`; plus the
  wheel digest and routing copy in NeonDojo.
- **Impact:** A new stage is a checklist across two languages and two repositories with no
  single test that fails when one place is missed. A weight file trained for a different
  encoder of the same width loads and evaluates without complaint.
- **Recommendation:** One model manifest (JSON beside the weights) holding slots, per-slot
  encoder name, hidden sizes, routing and digests. `WeightConfig.from_model`, the pybind
  factory, the CMake install list and NeonDojo's asset extraction read it; delete
  `stage11r_routing()`, the `MODELS` routing block, the `== 22` assertion and the width-based
  encoder table. Give the header an encoder id that names the encoder generation, write
  `versioned=True` from both trainers, and convert the 21 files once (payload unchanged).
- **Verification & Risk Guardrail:** Converted files must evaluate bit-identically:
  `PYTHONPATH="$PWD/build:$PWD/python" python -m pytest -q tests/test_weight_format.py tests/test_routing_manifest.py tests/test_encoding_golden.py tests/wheel_contents.py tests/sdist_contents.py`,
  then `scripts/verify_local.sh --package`. The digests change by design, so NeonDojo's
  pinned wheel manifest must move in the same release.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed.

**Verified healthy / do not churn**

- **Shared thread pool.** Cooperative: callers take work themselves, late helpers see a
  closed job, first exception is rethrown after all started workers drain
  (`cpp/src/multipy.cpp:65-124`, `:126-187`, `:194-216`). Batch code spends one budget through
  it rather than spawning threads (`cpp/pybind/bindings_eval.cpp:107-129`).
- **Cache keys.** The per-thread cube cache compares key, cube fingerprint, board, plies,
  state count and `fTop` (`cpp/src/cube_eval.cpp:236-253`); the fingerprint folds in evaluator
  id, bearoff identity, deep-prefilter settings, entry filter, root pin and every `CubeInfo`
  field (`:185-198`, `:685-723`); `can_cache` bounds the 16-slot value array (`:973`).
  `SharedPosCache` claim/publish/abandon is sound (`cpp/include/bgbot/multipy.h:152-218`).
  The rollout VR table compares all cube fields (`cpp/src/rollout_internal.h:95-104`).
- **Rollout determinism by construction.** Dice are precomputed per trial index
  (`cpp/src/rollout_dice.cpp:48-85`), results are stored by index and reduced in trial order
  in both serial and parallel paths (`cpp/src/rollout_runner.cpp:57-68`, `:107-114`,
  `:347-356`). I found no thread-dependent input. The tests only assert it to 1e-4 (NG-01).
- **File loaders.** Weights and bearoff database validate fully before replacing live state
  (`cpp/src/neural_net_io.cpp:72-104`, `cpp/src/bearoff_db.cpp:533-586`); the Python reader
  checks the exact file size (`python/neongammon/sl_train.py:120-126`) and writes atomically
  (`:160-176`).
- **The 2-ply double search is a decision, not waste.** Survivors get a cubeless N-ply pass
  that only decides promotions, then the cube tree (`cpp/src/analyzer_session.cpp:314-344`).
  `docs/performance-handoff.md` §1 ties any change to paired accuracy measurements.

### 5.2 PureTD Rust engine and C API (`puretd`: `rust/`, `c_api/`)

Reviewer scope name in the text below: `ptd-rust-capi`.

**Coverage limits.** Error size of PTR-01 at real match scores, and cost and one-thread/many-thread equality with the bearoff switches on, need a run. The second worktree on `15ce941` was not read.

**Health scores**

- **Performance: 4** — 0-ULP sparse NEON kernel, allocation-free search and bearoff paths; each engine builds and discards a default pool and a 32 MiB cache in the builder chain.
- **Modularity: 3** — clear crates, but 6.5k- and 4.9k-line files and four hand-synchronised playout state machines in `rollout/analysis.rs`.
- **Clean Architecture: 4** — clean layering `sys → nn → search`; the FFI mirrors are hand-maintained (PTR-04).
- **Extensibility: 3** — thread pools and QoS are not injectable; depth policy is split between presets and the embedder.
- **Correctness & Security: 3** — strong parity and determinism gates, offset by the match bearoff approximation (PTR-01), the rollout hang (PTR-02) and an unsound safe wrapper (PTR-03).
- **UX/UI: n/a (library)** — as an embedder API about 3: typed errors and streaming callbacks, but panicking builders (`with_threads`) and silent MET clamping.

**Prior review delta**

Baseline: `experiments/rust_nply/PLAN.md` (risks table `:365-367`, routing rules `:165`), `CHANGELOG.md`, `docs/developer-guide.md`, `AGENTS.md:57`.

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| Sparse NEON kernel is 0-ULP row-exact; `u16` prescaled offsets must not overflow | Resolved | `rust/puretd-nn/src/neon.rs:78-80` (`MAX_PRESCALED_IN_DIM`), guards `:1824`, `:1864`; safe entry asserts `:231-256`, `:299-321` |
| Terminals are scored before any bearoff short-circuit | Resolved | `rust/puretd-search/src/expectimax/leaves.rs:340`, `:438`; `expectimax/engine.rs:1501`; `rollout/analysis.rs:4919`, `:5966`; `bearoff/store.rs:917-921` |
| Money gammon-possible bearoffs expand above `d = 0` | Resolved | `bearoff/store.rs:444-468` (Hazard needs `off_me != 0 && off_opp != 0`; TS by `sum6 <= ts_max`) |
| Match play never routes to money `race_equity` / `TIER_HAZ` | Resolved | `match_play/engine.rs:1012`; test `tests/phase5_rollout_gate.rs:1011` |
| Match `TIER_TS` → `ts_win_prob` → MET + Janowski "only where exact" (`AGENTS.md:57`, `PLAN.md:165`) | Partial | Routing implemented as planned, but exact only for a dead cube; live-cube contexts get the heuristic at every depth. See PTR-01 |
| 3-ply is cube-only | Partial | Enforced in presets only: `expectimax/types.rs:531-535` (`checker_max_depth`), `expectimax/engine.rs:3628-3637`, `match_play/engine.rs:762-766`. Explicit-depth `analyze_moves(.., 3)` still runs checker 3-ply (`expectimax/engine.rs:873-879`, `:3523`; `match_play/engine.rs:470-476`); NeonDojo caps it itself (`backend/src/engines/puretd.rs:709`) |
| Ban non-thread-safe `get_legal_plays_encoded_21` from Rust (`PLAN.md:366`) | Resolved | Not bound in `rust/puretd-sys/src/ffi.rs:1-12`; the static still exists at `c_engine/bg_engine.c:803` for C callers |
| Zero inner-loop malloc for bearoff lookups | Resolved | `bearoff/lookup.rs:47-75` (`BearoffScratch`), closed-form chain in `bearoff/store.rs` |
| 32 MB transposition cache with 128-bit tags | Resolved | `expectimax/cache.rs:267-417`, `:423-510` (seqlock, verifies packed board words) |
| 1 thread == N threads, 0 ULP | Resolved | `tests/phase5_rollout_gate.rs:310`; `src/rollout/analysis/tests.rs:49`, `:167`; `tests/phase3_2ply_parity.rs:16` |
| Cross-engine drift guarded by ABI three-file lockstep (`PLAN.md:367`) | Partial | Rust side mirrors 5 of 13 structs and checks 7 of 13 sizes. See PTR-04 |
| `puretd-sys` built with "cc + bindgen" (`PLAN.md:53`) | Partial | `rust/puretd-sys/build.rs` uses `cc` only; `ffi.rs` is hand-written (439 lines) |
| "`get_legal_plays` keeps ~0.5 MB on the stack, use ≥1 MB stacks" (`c_api/puretd.h:13`, `c_api/README.md:230`, `docs/developer-guide.md:192`) | Obsolete | Movegen tables are `_Thread_local` now (`c_engine/bg_engine.c:356-360`, about 192 KB TLS per thread); the advice is harmless but no longer describes the code |
| Phase 6 pruning acceptance (0.02 PR criterion) | Still Open | `PLAN.md:412` onward: single-position check; the plan itself records that all four paired CIs include zero |
| Unbounded cubeful outputs distort `d >= 2` (`PLAN.md:365`) | Resolved | `expectimax/leaves.rs:227-234` (`clamp_cubeful_leaf_board`), enabled by NeonDojo at `backend/src/engines/puretd.rs:262` |

**Findings**

#### [PTR-01] Match-play two-sided bearoffs return the static Janowski estimate at every depth and in rollouts

- **Severity / Effort / Pillar / Verification:** `P1` · `M` · `Parity` · `[Confirmed-Code]`
- **Evidence:** In match mode every search entry returns as soon as `ts_win_prob(board)` hits, converting the exact cubeless win probability through `match_janowski_mwc[_folded]` with `x = 0.76`: `rust/puretd-search/src/match_play/engine.rs:1012-1027` (pre-cube entry), `:1175-1191`, `:1238-1250`, `:1560-1570`, root children `:2099-2100`, `:2370-2372`. `analyze_match_cube_impl` (`:2409-2470`) still reports the requested `plies` as the result depth. Rollout trials stop the same way: `rollout/analysis.rs:5990-6013` (per-trial) and `:4458-4519` (micro-batch); a root already inside the table ends every trial at `t = 0` with the same value, so the reported standard error is 0. `match_play/met.rs:645-761` returns the exact dead-cube MWC only when the cube is dead; otherwise `(1 - x) * mwc_dead + x * mwc_live`. The only recurrence test covers dead-cube scores (DMP, Crawford) and sets `bearoff_leaves_only = true` (`tests/phase4_match_parity.rs:860-915`). `AGENTS.md:57` says short-circuits "apply only where exact". NeonDojo leaves `bearoff_leaves_only` at its default `false` for the match engine (`backend/src/engines/puretd.rs:273-278`) and `disable_playout_bearoff: false` for rollouts (`:1698`). Money play is not affected: it uses exact cubeful tables.
- **Impact:** For any match score with a live cube, cube decisions and checker equities in bearoffs of up to 8 checkers a side are a 0-ply heuristic labelled as 2-ply, 3-ply or rollout. Hand calculation of the code's blend in the long-match limit, last-roll position with 60% to win, centered cube: true values are No double 0.20, Double/take 0.40; the blend gives No double about 0.30, Double/take about 0.10, so a mandatory double is shown as a 0.2 error. The size at real scores was not measured.
- **Recommendation:** In match mode short-circuit only when every requested context `is_cube_dead()`. Otherwise recurse down to terminals and `exact_prob5_with_ts` leaves; these nodes need no network call. Apply the same rule in match rollouts (play the bearoff out, or cut off only for a dead cube). Add a live-cube recurrence test.
- **Verification & Risk Guardrail:** Add a case at 5-away/5-away, centered cube, comparing default config against `bearoff_leaves_only = true` at `d = 1, 2, 3`, then run `cargo test --release --manifest-path rust/Cargo.toml -p puretd-search --test phase4_match_parity -- --nocapture` (needs `local-exports/` assets). Keep `two_sided_bearoff_recurrence_dmp_and_crawford`, `match_rollout_never_calls_money_bearoff_equity` and `rollout_bit_exact_1t_vs_14t_all_modes` green. Risk: match results and rollout values in TS bearoffs change, so the cache key (`match_config_hash`, `match_play/engine.rs:484-489`) and any stored-result version must change with it. The fix has to be made in all six search sites and both rollout paths; a partial change breaks 1-thread/N-thread equality.
- **Cross-check and status on `main`:** Upheld (P1). The coordinator read the six search sites and `met.rs`. The seam reviewer confirmed there is no cube-dead guard at the six search sites or the two rollout paths, that the behaviour is a documented design (`experiments/rust_nply/PLAN.md:165`, `:191`) which the Python Janowski agent shares (`janowski_agent.py:128-134`), and that it contradicts `AGENTS.md:57` ("short-circuits apply only where exact") in spirit. NeonDojo reaches it in match analysis, practice and rollouts; a rollout whose root is inside the table reports a standard error of 0. An interim switch in the NeonDojo adapter (`bearoff_leaves_only`, `disable_playout_bearoff`) is valid, but stored provenance would not tell old results from new ones, and the switch must not reach the cubeless engine or money rollouts. Open: the size of the error at real match scores.

#### [PTR-02] A panic in a parallel rollout worker hangs the rollout instead of failing it

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Correctness` · `[Confirmed-Code]`
- **Evidence:** `run_branches_generic` (`rust/puretd-search/src/rollout/analysis.rs:2777-3027`) spawns workers inside `pool.in_place_scope` (`:2867`). A worker decrements `active_workers` only after its loop ends normally (`:2909-2911`); there is no drop guard and no `catch_unwind`. The committer loop on the calling thread leaves only on full completion, cancellation, `first_err`, or `active_workers == 0` (`:2916-2977`), otherwise it re-parks every 2 ms (`:2976`). rayon stores a job's panic and re-raises it only after the scope body returns (`rayon-core-1.13.0/src/scope/mod.rs:667-675`). So after a worker panic the trial it held is never committed, the counter never reaches zero, and the body never returns. `rollout/analysis.rs` has 31 `expect` calls. No test covers a panicking trial (`tests/phase5_rollout_gate.rs`, `src/rollout/analysis/tests.rs`).
- **Impact:** A single internal invariant failure turns into a rollout that spins forever on the caller's thread with the pool otherwise idle, and no error is reported. In NeonDojo that is a background job that never finishes until it is cancelled; the panic then surfaces only after the cancel.
- **Recommendation:** Give each worker an RAII guard that, on unwind, sets `aborted`, decrements `active_workers` and unparks the caller; or wrap `eval_trial` in `catch_unwind` and store a `SearchError` in `first_err`.
- **Verification & Risk Guardrail:** Unit test in `src/rollout/analysis/tests.rs` with an `eval_trial` closure that panics for one item, asserting the call returns or propagates within a timeout. Run `cargo test --release --manifest-path rust/Cargo.toml -p puretd-search rollout`. The guard must not change commit order: keep `rollout_bit_exact_1t_vs_14t_all_modes` green.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed.

#### [PTR-03] The safe `puretd_sys::get_legal_plays` wrapper can write out of bounds on unvalidated input

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Security` · `[Confirmed-Code]`
- **Evidence:** The wrapper is a safe `pub fn` whose preconditions (dice in 1..=6, `turn` in {0, 1}) are `debug_assert!` only (`rust/puretd-sys/src/lib.rs:219-231`); `BoardState` fields are public. The C move generator indexes with those values unchecked: `cb->f.bar[player]`, `target = 24 - die` / `die - 1` / `src ± die` in `single_moves_compact` (`c_engine/bg_engine.c:205-279`), then `out->f.points[m->dst]`, `out->f.bar[player]--` and `1u << m->dst` in `apply_move_compact` (`:283-316`). `get_legal_plays` itself validates nothing (`:630-738`). `puretd-search` checks dice only in `analyze_moves_impl` (`expectimax/engine.rs:3710-3714`) and the match equivalent (`match_play/engine.rs:1993`), never the board or `turn`. NeonDojo calls the raw wrapper (`backend/src/engines/puretd.rs:1670`) and relies on its own checks upstream (`:338-362`, `:597-600`).
- **Impact:** In release builds a die of 0 or 7, or a `turn` outside {0, 1}, causes out-of-bounds stack reads and writes in C from 100% safe Rust. Today NeonDojo's adapter is the only thing preventing that; any new embedder path, import or fuzz input that skips those checks corrupts memory instead of getting an error.
- **Recommendation:** Turn the two `debug_assert!`s into real checks (`assert!` or a `Result`), or make `BoardState` construction validated. The cost is two comparisons per call.
- **Verification & Risk Guardrail:** New test that out-of-range dice and `turn` are rejected in a release build; `cargo test --release --manifest-path rust/Cargo.toml -p puretd-sys`. Move order must stay identical: `tests/test_movegen_order_stable.py` and the Rust parity gates unchanged.
- **Cross-check and status on `main`:** Upheld (P2). `debug_assert!` only (`rust/puretd-sys/src/lib.rs:219-221`); NeonDojo's adapter validates before calling (`backend/src/engines/puretd.rs:339-340`, `:597-600`), so today's only caller is safe.

#### [PTR-04] The ABI v7 "three-file lockstep" is only partly checked on the Rust side

- **Severity / Effort / Pillar / Verification:** `P2` · `M` · `Architecture` · `[Confirmed-Code]`
- **Evidence:** `rust/puretd-sys/src/ffi.rs` is hand-written (no bindgen, contrary to `PLAN.md:53`) and mirrors 5 of the 13 public structs (`:131`, `:158`, `:179`, `:186`, `:194`); `bgc_collect_opts`, the struct the v6→v7 change touched, is not bound. `bgc_struct_sizes` reports 13 sizes (`c_api/puretd.c:932-941`); the Rust test reads 11 and asserts 7 (`rust/puretd-sys/src/oracle.rs:620-632`). The version assert (`oracle.rs:689`) compares against C compiled from the same tree, so it cannot detect a stale mirror. Function signatures are not checked anywhere. The `backend_neon.c` externs (`c_api/backend_neon.c:13-70`) and `rust/puretd-capi-neon/src/lib.rs` (`:420`, `:485`, `:545`, `:586`, `:679`, `:735`) are likewise matched by hand; they agree today.
- **Impact:** A field or argument change that keeps the size, or touches an unchecked struct, compiles and links cleanly and then passes misaligned data across the boundary. The ABI number gives a false sense of coverage for Rust consumers.
- **Recommendation:** Check every bound struct's size and field offsets and every bound function signature mechanically: bindgen in a test-only build, or a C file of `_Static_assert`s generated from `ffi.rs`. Extend the size test to all 13 slots. Fix the "cc + bindgen" statement in `PLAN.md`.
- **Verification & Risk Guardrail:** `cargo test --release --manifest-path rust/Cargo.toml -p puretd-sys --features oracle`; the new check must fail when a field of `BgcCubeEval` is reordered in `ffi.rs`. No runtime behaviour changes.
- **Cross-check and status on `main`:** Not assessed in Phase 2 (not a trust-boundary claim); stands as filed.

**Verified healthy / do not churn**

- **Transposition cache.** Atomics-only seqlock, 128-bit tag plus full packed-board verification, keyed by config, filter and context hashes; no `unsafe` (`rust/puretd-search/src/expectimax/cache.rs:267-417`, `:423-510`).
- **BGBO v1 loader.** Magic, version, table dimensions, checked size arithmetic, exact file length and rank-table completeness are validated before the read-only private mmap is used (`rust/puretd-search/src/bearoff/store.rs:168-327`, `:92-136`).
- **Terminal payoff and Jacoby.** Terminals are scored before bearoff everywhere; gammons count only when `!jacoby || owner != Centered` (`expectimax/types.rs:212`), with the forced-double rule in `money_cube_decision` (`:226`) and exact payoffs in `expectimax/leaves.rs:99-127`.
- **Deterministic rollout commit.** Workers write to uniquely owned slots and the calling thread commits trials strictly in index order (`rollout/analysis.rs:2916-2932`), covered by 1-thread vs 14-thread bit-equality tests (`tests/phase5_rollout_gate.rs:310`).
- **BGNV v2 parsing and NEON entry points.** Header fields are range-checked, sizes use `checked_mul`, reads are bounded by the file length (`rust/puretd-nn/src/bgnv.rs:510-650`, `:1001-1010`); safe NEON entry points assert slice lengths before the `unsafe` kernels (`rust/puretd-nn/src/neon.rs:231-256`). Every `extern "C"` function in `puretd-capi-neon` is wrapped in `catch_unwind`.

### 5.3 PureTD training and Control Room (`puretd`: `train_batch.py`, `tools/`, `tools/dashboard/`)

Reviewer scope name in the text below: `ptd-train-ops`.

**Coverage limits.** The live Control Room was not probed. Browser behaviour for PTO-01 and the restart race in PTO-02 were not run. `play_models.py` and the arena tools were not audited in depth.

**Health scores**

| Pillar | Score | Justification |
| --- | :---: | --- |
| Performance | 4 | Thread caps, QoS, L2-aware worker sizing and zero-copy arenas are deliberate and consistent; I found no cliff by reading, and measured nothing. |
| Modularity | 2 | Two ~1,650-line lifecycle functions plus a third copy in `distill.py` (PTO-04); `registry.py` mixes checkpoint parsing, run parsing, system probing and pipeline definition in one 2,651-line module. |
| Clean Architecture | 3 | The dashboard reaches trainers only through argv and `metrics.jsonl`, which is a clean seam; process ownership through a stdout pipe is the weak joint (PTO-02). |
| Extensibility | 3 | A new tool is one allowlist entry plus an `estimate_job` branch; a new trainer flag must be wired in up to four places (CLI, second trainer, runner, composer), as `88b64a2` shows. |
| Correctness & Local Security | 2 | Pickle and subprocess handling are careful, but the HTTP layer has no origin gate (PTO-01), job state does not survive the server (PTO-02) and auto-resume trusts any sidecar (PTO-03). |
| UX/UI | 3 | Dense, informative composer and linter; failures in PTO-02/03/05 surface as silent or misleading states (phantom "running", dropped requests, a single log line for a resume). |

**Prior review delta**

Baseline = `CHANGELOG.md` (Unreleased, 0.1.2, 0.1.1, 0.1.0, Wave 2) and `AGENTS.md` guardrails,
restricted to my scope.

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| Net2WiderNet zero-sum neuron splitting replaces zero-outgoing padding (`f68d5a9`) | Resolved | `model.py:52-138`: rows replicated round-robin, outgoing columns divided by replication count, per-row noise made zero-sum across twins (`model.py:133`), so pre-activations of the next layer are unchanged; layer 0 gets no noise (`model.py:107-108`), so the induction holds. Both `TDNetwork.width_expand` (`model.py:233`) and `ProbNetwork.width_expand` (`model.py:473`) use it |
| Control Room survives a detached PTY (`f68d5a9`) | Partial | `tools/dashboard/server.py:79-84` swallows `OSError` in `log_message`. The same detachment still kills managed jobs through their stdout pipe: see PTO-02 |
| `--expand-noise-std` and `epochs_per_round` wired through CLI and Control Room (`88b64a2`) | Partial | CLI flag `puretd/training/train_cli.py:334`, used at `:124`; API passes both for `train_batch` only (`tools/dashboard/runner.py:433-434`, `:477-479`). `train_prob5.py:3276` also accepts `--epochs-per-round` but the dashboard drops it silently for that tool. No composer field exists (`rg expand_noise_std\|epochs_per_round tools/dashboard/static/` is empty), and `CHANGELOG.md` has no entry for `88b64a2` |
| `--cube-plies 1` refused with the vectorized collector (0.1.2) | Resolved | `trainer.py:1192-1196` |
| Exact-state resume restores the saved architecture (0.1.1) | Resolved | `train_batch.py:480-485`; `train_prob5.py:3434-3439` has the equivalent |
| Queue/DAG survives pause and resume; 60 s grace for 1-ply (0.1.1) | Resolved (in-process only) | `tools/dashboard/runner.py:1068-1080`, `:1820-1931`, `:34-35`, `:1717-1723`. Nothing is reconciled after a dashboard restart: PTO-02 |
| Dashboard variance jobs get `--out`, `--pair-start`, `--seed` (`77831c6`) | Resolved | `tools/dashboard/runner.py:748-775` |
| `VECLIB_MAXIMUM_THREADS` capped in multi-worker entry points (Wave 2) | Resolved | `trainer.py:577-579`, `train_prob5.py:623-625`, `:902-904`, `tools/collect_positions.py:132-136`, `play_models.py:911-914`, dashboard `runner.py:501`, `:1354`; in-process `cblas` collector is capped in C (`c_api/backend_cblas.c:105`) |
| Checkpoints never overwritten; atomic `.resume.pt` | Resolved | `trainer.py:662-674`, `:745-753`; `tools/metrics_log.py:182-193` |
| Import-time `torch.set_grad_enabled(False)` in benchmark helpers (AGENTS gotcha) | Still Open (documented, outside my scope) | `experiments/benchmarks/bench_common.py:80`, `experiments/benchmarks/fixedpool_bench.py:59`; tests restore grad mode (`tests/test_c_api.py:254`, `tests/test_sage_bench.py:23`). No in-scope module toggles grad at import (`puretd/training/gpu_eval_server.py:186`, `:306` are inside functions) |
| `experiments/rust_nply/PLAN.md` | Obsolete for this scope | No Python-training or dashboard items; only names `play_models.py`/`variance.py` as the parity harness |

**Findings**

#### [PTO-01] Control Room accepts cross-origin state-changing requests and lets a request overwrite any file in the repo

- **Severity / Effort / Pillar / Verification:** `P0` · `S` · `Security` · `[Confirmed-Code]`
- **Evidence:**
  - *No request-origin gate.* `DashboardRequestHandler.do_POST` (`tools/dashboard/server.py:321-366`) reads the body with `_read_json_body` (`:107-122`), which parses JSON whatever the `Content-Type` is. Neither `do_POST` nor `do_GET` (`:209-315`) looks at `Origin`, `Host` or `Referer`; there is no token and no `do_OPTIONS`. `rg -n "Origin|Host|csrf|cors" tools/dashboard/*.py tests/test_training_dashboard.py docs/dashboard.md` returns nothing. A `text/plain` POST is a CORS "simple request", so a page on any origin can send it to `http://127.0.0.1:8765` without a preflight; it cannot read the answer, but the action runs. With no `Host` check, a DNS-rebinding page becomes same-origin and can also read every GET (`/api/jobs`, `/api/runs/<id>/log`, `/api/system`).
  - *Handler → validation → sink, job start.* `/api/jobs/start` → `JobManager.start_job` (`runner.py:1106`) → `estimate_job` (`:234`) → `_safe_rel_path` (`:154-173`) → `subprocess.Popen(est["argv"], …)` (`:1373-1382`, list argv, no shell). `_safe_rel_path` only requires that the path resolves inside the repo root. It is applied alike to inputs and to the output `save_path` (`:302`).
  - *Overwrite sink.* For `tool: "export_bgnv"` the argv is `[python, tools/export_bgnv_stdlib.py, in_pt, out_bin]` with `out_bin = save_path` (`runner.py:813-817`), and `export_pt_to_bgnv` ends in an unconditional `os.replace(tmp_path, out_path)` (`tools/export_bgnv_stdlib.py:321`). So one request can replace any repo-relative file with a BGNV binary: a curated `best_models/*.pt`, a source file, or the `.resume.pt` sidecar / newest checkpoint of the running job in git-ignored `working_models/`.
  - *Stop sink.* `/api/jobs/<id>/stop` with `force` → `os.killpg(pgid, SIGKILL)` (`server.py:351-357`, `runner.py:1763-1772`). Default run IDs are `%Y%m%d_%H%M%S_<tool>` (`runner.py:1042-1043`), i.e. guessable, and readable outright after rebinding.
  - *Resource sink.* `allow_concurrent: true` in the payload skips the CPU/GPU conflict check (`runner.py:1122`, `:1265`), so extra heavy jobs can be stacked on a live run.
  - *Bind address.* Default `127.0.0.1` (`tools/training_dashboard.py:27`), the live instance listens on loopback only. `--host 0.0.0.0` is accepted with no warning and no authentication (`:27-37`).
  - *What I could not turn into code execution.* argv is a list; checkpoints load with `torch.load(..., weights_only=True)` everywhere; `.npz` with `allow_pickle=False`; the tool set is an allowlist (`runner.py:40-49`). `GNUBG_CMD` is in the env allowlist (`runner.py:146`) and reaches `subprocess.run([cmd, "--version"])` (`third_party_opponents/gnubg/gnubg_eval.py:44`), which lets a request run any existing executable with fixed arguments but not attacker-supplied code. The reviewer first rated this `P1` because there is no code execution or secret exfiltration and the attack needs the user to open a hostile page while the dashboard runs. Phase 2 raised it to `P0`; see the last bullet.
  - *XSS.* Reviewed all 27 `innerHTML` sites in `static/app.js`: request- and file-derived strings go through `esc` (`charts.js:81-87`) inside double-quoted attributes or `textContent`. One unescaped interpolation remains, `"R" + ck.round` (`app.js:669`), fed from `metrics.jsonl`. No CSP or `X-Content-Type-Options` header is sent (`server.py:99-105`).
- **Impact:** While the Control Room is running (it is, right now, with a multi-hour training job), a web page in another tab can destroy untracked training artifacts, hard-kill the run, or start competing jobs. `working_models/` is git-ignored, so an overwritten sidecar or checkpoint is gone. Anyone on the LAN can do the same if the server is ever started with a non-loopback `--host`.
- **Recommendation:** In `DashboardRequestHandler`, before routing: (1) reject any request whose `Host` is not the bound `host:port` or `localhost:port`; (2) for POST require `Content-Type: application/json` (the bundled UI already sends it, `app.js:92`) and, when `Origin` is present, require it to equal the server origin. In `estimate_job`, split `_safe_rel_path` into an input variant and an output variant that only allows `working_models/`, `local-exports/`, `runs/`, `logs/` and refuses an existing file. Drop `GNUBG_CMD` from `ALLOWED_ENV_KEYS`. Print a warning and require an explicit flag for a non-loopback `--host`. Escape `ck.round`.
- **Verification & Risk Guardrail:** Add to `tests/test_training_dashboard.py`: POST `/api/jobs/start` with `Content-Type: text/plain` → 4xx; with `Origin: http://evil.example` → 403; GET `/api/jobs` with `Host: evil.example:8765` → 403; `export_bgnv` with `save_path` equal to an existing `.pt` or to `train_batch.py` → 400 `invalid_path`. Then `.venv/bin/pytest -q tests/test_training_dashboard.py` must stay green, which proves the bundled UI flows (start, chain, stop, resume, SSE) still work.
- **Cross-check and status on `main`:** **Raised from P1 to P0.** The security reviewer confirmed the absence of any Origin, Host or Content-Type gate and widened the finding: `{"tool":"export_bgnv","save_path":…}` is a complete request because the default input checkpoint exists (the coordinator confirmed the 4.3 MB file is present), no estimate or validation step looks at the output path, and `.git/**` and `.venv/**` are valid targets. The replace happens at `tools/export_bgnv_stdlib.py:321`. Run ids are guessable at one request per second of start time, with no rate limit. No code execution was found. Likelihood is low and targeted: the dashboard must be running and the user must open a hostile page in the same browser; with a non-loopback `--host` it is P0 without qualification. The Phase 1 remark that Chromium blocks such requests is too strong: Local Network Access is a prompt, and a top-level `text/plain` form post probably bypasses it (needs a browser run). The coordinator read `server.py:107-122`, `:321-332` and `runner.py:154-173`, `:790-818`. The Control Room that was live during the audit was not probed.

#### [PTO-02] A managed training job lives and dies with the dashboard process, and a restarted dashboard misreports it

- **Severity / Effort / Pillar / Verification:** `P1` · `M` · `Correctness` · `[Confirmed-Code]`
- **Evidence:**
  - *Coupling.* Jobs are spawned with `stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True` (`tools/dashboard/runner.py:1373-1382`). The only reader is the daemon thread `_watch_process` (`:1932-1943`, started `:1444-1448`). `start_new_session` keeps the child alive when the dashboard dies, but its stdout is then a pipe with no reader.
  - *Uncontrolled exit.* `tools/training_dashboard.py:40-57` handles only `SIGTERM` and `KeyboardInterrupt`. On `SIGHUP`, `SIGKILL` or a crash no child is signalled. The trainer's next `print(..., flush=True)` (round log at `trainer.py:2546`) raises `BrokenPipeError`, which `train_batch.py:691-694` catches as `BaseException`, writes `run_end(status="error")` and re-raises. The run ends without an interrupt checkpoint; work since the last timed autosave (15 min default, `runner.py:395-398`) is lost and nothing restarts it.
  - *Controlled exit (Ctrl+C / SIGTERM).* `DashboardServer.shutdown` (`server.py:69-72`) → `JobManager.shutdown` (`runner.py:2136-2147`) → `stop_job`, which sends `SIGTERM` and returns at once; the escalation watchdog and the log reader are daemon threads (`:1798`, `:1444`), so the process exits within milliseconds. The trainer then finishes its round with a dead pipe: `InterruptGuard._handle` itself prints (`tools/metrics_log.py:413-417`), and the round-log print at `trainer.py:2546` sits before the interrupt-checkpoint block at `:2627-2662`. Either print raises before the checkpoint is written, or (if both are skipped) the print after it at `:2644` raises, and the run is recorded as `error`, not `interrupted`.
  - *Reader can stop draining.* `_watch_process` wraps the read loop in `except Exception: pass` (`runner.py:1934-1945`). Any failure of `lf.write(line)` (volume full or unmounted; the repo is on an external volume) or a decode error ends the loop, after which `proc.wait()` (`:1946`) blocks while the child blocks on a full pipe. The job then shows "running" forever.
  - *Stale state after restart.* `job_meta.json` is written with `"active": True` at spawn (`runner.py:1391-1422`) and only rewritten by `_watch_process` when the child exits (`:1976-1980`). `stop_job` does not persist anything for a running job (`:1764-1769`). `JobManager.__init__` (`:980-989`) reconciles nothing. After a restart `scan_runs` reads the file (`registry.py:1624-1629`) and `parse_metrics_jsonl` reports `running` because `active` is tested first (`registry.py:1435-1437`). The run is then not resumable (`registry.py:1201`) and not stoppable (`runner.py:1758` → 404), and the conflict check only knows in-memory jobs (`runner.py:1014-1036`), so a second job can start on the same save path while an orphan may still be alive.
  - *Phantom reservation.* `start_job` reserves `{"status": "starting", "active": True}` (`runner.py:1304-1311`) before `_spawn_job_process`. `run_dir.mkdir` (`:1342`) is outside the `try`, and the `try` only catches `OSError` (`:1383`). A full disk, or a NUL byte in the unvalidated `device` string (`:384`, `:497`; `Popen` raises `ValueError`), leaves that entry in place: every later CPU/GPU job gets 409 until the server restarts.
  - *Tests.* `tests/test_training_dashboard.py` covers stop/resume inside one manager and a fresh manager resolving dependencies (`:1654-1667`), not a run left `active` on disk or a child outliving the server.
- **Impact:** The dashboard is the single point of failure for the multi-day runs it launches. A closed terminal, a crash or a plain Ctrl+C ends the training job without the "Save & Pause" guarantee the UI advertises, and the next session shows a run that looks alive but can be neither stopped nor resumed until `job_meta.json` is edited by hand.
- **Recommendation:** Give the child its log file directly (`stdout=open(runs/<id>/stdout.log, "ab")`) and tail that file for SSE the way `_tail_metrics` already tails `metrics.jsonl` (`runner.py:2096-2134`); this deletes the pipe, the reader thread's failure modes and the coupling. On shutdown, wait for children up to the existing grace period before exiting, or leave them running on purpose and say so. On start, reconcile every `job_meta.json` with `active: true`: probe the recorded pid/pgid; adopt it if alive, otherwise mark it `interrupted`/`failed` from the last `run_end` and the sidecar. Wrap `_spawn_job_process` so any exception releases the reservation.
- **Verification & Risk Guardrail:** New tests in `tests/test_training_dashboard.py` with the existing stand-in trainer (`:687-721`): (a) start a job, discard the `JobManager` without `shutdown`, let the child print, assert it is still running and its log grows; (b) build a new `JobManager` on a run dir whose meta says `active: true` with a dead pid → status `interrupted`, `resumable` true; (c) `device: "\u0000"` → 4xx and `active_jobs() == []`. Keep `tests/test_gm_tooling.py::test_train_batch_sigterm_interrupt_and_auto_resume` green so the SIGTERM flush contract is unchanged.
- **Cross-check and status on `main`:** Upheld (P1). `PYTHONUNBUFFERED=1` is set (`runner.py:1370`), shutdown does not wait for the job, start-up reconciles nothing, and no test covers a restart. Two corrections: the loss is bounded by the 15-minute autosave, and starting a new job on the same save path does resume the run (the Stop and Resume buttons do not). Open: the timing of the pipe-close race was not run.

#### [PTO-03] `--auto-resume` adopts any leftover sidecar for the save path, overriding the requested base weights and schedule

- **Severity / Effort / Pillar / Verification:** `P1` · `S` · `Correctness` · `[Confirmed-Code]` (end-to-end reproduction not run; command below)
- **Evidence:**
  - *Producer.* Every timed autosave and interrupt writes `<save>.resume.pt` (`tools/metrics_log.py:182-193`). It is removed only after normal completion (`train_batch.py:734-736`, `train_prob5.py:2748`, `:3610`), so a failed, killed or crashed run leaves it behind.
  - *Consumer.* `train_batch.py:564-574`: the network is first built from `--resume`/`--expand`/`--hidden`, then, if `--auto-resume` is set and the sidecar exists, `net.load_state_dict(resume_state["model_state_dict"])` replaces those weights. `train_prob5.py:3484-3495` and `tools/distill.py:457` do the same. Optimizer moments and the schedule position follow (`trainer.py:1816-1824`, `:1880-1884`).
  - *Only guard.* `validate_resume_model_meta` compares architecture fields only (`tools/metrics_log.py:264-272`). The sidecar stores `tool`, `train_params` (game mode, 1-ply, `cube_plies`, Jacoby, LR, episode budget) and `paths` (`:366-387`), but nothing compares them with the current command.
  - *Why this is reachable.* The Control Room adds `--auto-resume` by default (`tools/dashboard/runner.py:392`, `:505-506`; checkbox pre-checked at `static/index.html:644`) and the composer falls back to one fixed save path, `working_models/gm_run.pt` (`static/app.js:1100`); pipeline stage presets also reuse fixed paths. Second run, same width, same save path, different base checkpoint or settings: it silently continues the first run. If the new episode budget is at or below the old `episodes_done`, the round loop does not execute (`trainer.py:1876-1884`) and the old weights are saved as the new result.
  - *Signal to the user.* One console line, "Resumed from sidecar …" (`train_batch.py:583-589`), which in the dashboard is a line in the log pane. The estimator has no lint for it (`rg "resume\.pt" tools/dashboard/runner.py` finds only the post-exit check at `:1966`).
  - *Tests.* The auto-resume tests rerun the identical command (`tests/test_gm_tooling.py:796-798`, `:870`, `:955`); none changes the command against an existing sidecar.
- **Impact:** A training or distillation run can report a lineage it does not have: wrong starting weights, Adam state from another run, LR curve entered mid-way, possibly a different game mode. The resulting checkpoint looks normal and would go on to evaluation and BGNV export.
- **Recommendation:** Store a run fingerprint in the sidecar (tool, game mode, Jacoby, 1-ply and `cube_plies`, encoder, base-checkpoint MD5 or `--expand` source, total episodes, LR pair) and make `--auto-resume` refuse on mismatch with a message naming the differing fields and the two ways out (`--resume-state <path>` to force, or delete the sidecar). Put this in one helper in `tools/metrics_log.py` used by all three tools. In `estimate_job`, add a blocking lint when `<save_path>.resume.pt` exists and the job is not a resume.
- **Verification & Risk Guardrail:** New test beside `test_train_batch_sigterm_interrupt_and_auto_resume`: interrupt run A; start run B with the same `--save` and `--hidden` but a different `--resume` checkpoint and `--auto-resume`; assert it exits non-zero with the mismatch message (today it resumes A). The existing same-command resume tests and the bitwise resume tests (`tests/test_train_step_bitwise.py`, `tests/test_train_prob5_step_bitwise.py`) must stay green.
- **Cross-check and status on `main`:** Upheld, narrowed (P1). The architecture check also compares `output_mode` and `model_type`, so DMP against money and TD against prob5 are rejected. Base checkpoint, learning rate, budget, ply settings, Jacoby and cubeless against cubeful money still pass silently. The documentation assumes the exact same command is repeated. The coordinator read `train_batch.py:560-590` and `tools/metrics_log.py:262-273`.

#### [PTO-04] The run-lifecycle state machine exists twice, as two ~1,650-line functions kept in sync by hand

- **Severity / Effort / Pillar / Verification:** `P2` · `L` · `Modularity` · `[Confirmed-Code]`
- **Evidence:** `Trainer.train` is one method from `trainer.py:1068` to `:2707`; `train_prob5.train` is one function from `train_prob5.py:1076` to `:2770`. Both contain the same non-learning responsibilities interleaved with the learning step: resume-schedule restore (`trainer.py:1876-1884` / `train_prob5.py:1608-1615`), pipelined pending-round submission, worker-death pool rebuild (`train_prob5.py:2139-2165`; 22 `WorkerDied`/`shutdown_pool`/`_new_pool` sites across the two files), the SIGTERM `_shutdown` handler (`trainer.py:1536-1560` and `train_prob5.py:1576-1600`, identical apart from indentation), timed/periodic/interrupt checkpointing (the interrupt block appears twice in each file: `trainer.py:2294-2325` and `:2627-2662`; `train_prob5.py:2221-2250` and `:2633-2660`; twice more in `tools/distill.py:736-745`, `:915-924`), live-weight export (`trainer.py:1661-1662` / `train_prob5.py:1623-1624`) and metrics emission. `_unique_ckpt_path` is byte-identical in both (`trainer.py:662-674`, `train_prob5.py:1030-1042`). Drift is already visible: `--expand-noise-std` exists only on the `train_batch` side (`train_cli.py:334`; `train_prob5.py:2928` hard-codes the default), and PTO-02/PTO-03 each need the same fix in three places.
- **Impact:** Every lifecycle fix or flag is a multi-site edit that tests catch only where a bitwise test happens to exist. The two functions are too long to review as a unit, which is where the print-before-checkpoint ordering in PTO-02 hides.
- **Recommendation:** Extract one `RunLoop` module under `puretd/training/` that owns: round scheduling and resume position, collector-pool supervision and restart, the checkpoint policy (periodic, timed, interrupt, final) on top of the existing `AsyncCheckpointWriter`, and metrics/log emission. It takes three callables from the caller: collect a round, train on a round, snapshot a payload. `Trainer.train` and `train_prob5.train` shrink to building those callables. Delete the duplicated `_unique_ckpt_path`, `_shutdown` and the six interrupt blocks. The invariant the seam protects: a checkpoint and its sidecar are written before any optional I/O, in exactly one place.
- **Verification & Risk Guardrail:** The bitwise suites are the regression gate and must pass unchanged: `.venv/bin/pytest -q tests/test_train_step_bitwise.py tests/test_train_prob5_step_bitwise.py tests/test_train_prob5_shm_bitwise.py tests/test_row_transport_bitwise.py tests/test_gm_tooling.py tests/test_tier_a_mlx.py`, then `.venv/bin/pytest --slow`. Do the extraction in steps (checkpoint policy first), one tool at a time.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed.

#### [PTO-05] Request fields reach `int()`, `float()` and argv unvalidated, so bad input drops the connection instead of returning 400

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Correctness` · `[Confirmed-Code]`
- **Evidence:** `estimate_job` converts payload fields with bare `int(float(...))`/`float(...)` (`tools/dashboard/runner.py:371-398`, `:435`, `:449`, `:477`, `:575-579`, `:611-613`, `:636-641`, `:743-744`, `:751`) and `do_GET` does `int(qs["tail"])` (`server.py:265`). `"abc"` raises `ValueError`, `1e999` raises `OverflowError`; neither `do_POST` nor `do_GET` has a handler, so the request thread dies and the client sees a dropped connection, which `apiPost` reports as a generic failure (`static/app.js:89-100`). `device` and `game_mode` are free strings passed straight to argv (`runner.py:284`, `:384`, `:418`, `:497`, `:618`); `--device` has no `choices` (`train_cli.py:325`), so a typo is only found when the child fails after launch. `epochs_per_round` is silently dropped for `train_prob5` although that tool supports it (`runner.py:478` vs `train_prob5.py:3276`).
- **Impact:** The estimator panel fails without a message on a mistyped number, and API callers (the DAG chain, scripts) cannot tell a bad field from a dead server. Unvalidated strings also feed the phantom-reservation path in PTO-02.
- **Recommendation:** One small schema table per tool (name, type, range or choices) applied at the top of `estimate_job`, appending to the existing `errors` list, which the UI already renders (`app.js:1271-1273`). Validate `device` against `{mlx, cpu, mps, cuda}` and `game_mode` against `modes.py`. Wrap both routers in a `try` that returns a JSON 400/500. Pass `--epochs-per-round` for `train_prob5` too, or report it as unsupported like `boltzmann_unsupported` (`runner.py:463-469`).
- **Verification & Risk Guardrail:** Tests: POST `/api/estimate` with `episodes: "abc"`, `lr: "x"`, `device: "gpu0"` → 200 with `ok: false` and a named error each; GET `/api/runs/x/log?tail=abc` → 400. `.venv/bin/pytest -q tests/test_training_dashboard.py` stays green (the argv-shape assertions there pin current valid behaviour).
- **Cross-check and status on `main`:** Upheld (P2), as an availability defect, not a security one: the threaded server survives a failed request (`server.py:48-52`).

#### [PTO-06] Checkpoint metadata reader raises on `set`/`frozenset`/`slice`/`complex`, and the model then vanishes from the inventory

- **Severity / Effort / Pillar / Verification:** `P3` · `S` · `Correctness` · `[Confirmed-Code]`
- **Evidence:** `tools/dashboard/registry.py:293-294`: `return getattr(__builtins__, name) if isinstance(__builtins__, dict) else getattr(__builtins__, name)`. Both branches are the same expression. In an imported module CPython binds `__builtins__` to a dict, so `getattr(dict_obj, "set")` raises `AttributeError`. `scan_models` swallows it and skips the file (`registry.py:846-849`); `estimate_job` falls back to default sizes (`runner.py:310-314`). Nothing in the current trainers writes those types into `train_params`, so this is latent. The stricter sibling in `tools/export_bgnv_stdlib.py:176-183` rejects unknown globals outright, which is the better pattern; the dashboard reader instead maps every unknown global to a function returning `None` (`registry.py:296`).
- **Impact:** A checkpoint carrying such a value would silently disappear from the Models tab, lineage and advisor, with no error shown.
- **Recommendation:** Replace the line with `import builtins` and `getattr(builtins, name)`. Record skipped files with their error in the `/api/models` response so the UI can show them.
- **Verification & Risk Guardrail:** Unit test: `torch.save` a checkpoint whose `train_params` holds a `set`, call `read_pt_metadata_stdlib`, assert it returns metadata. Existing `tests/test_training_dashboard.py` inventory tests stay green.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed.

**Verified healthy / do not churn**

1. **No shell, allowlisted tools, traversal-safe run IDs.** `subprocess.Popen` takes a list (`tools/dashboard/runner.py:1373`), tools come from `ALLOWED_TOOLS` (`:40-49`), run IDs are reduced to `[A-Za-z0-9_.-]` (`:1040`), and every read by run ID rejects `/`, `\` and `..` (`registry.py:1775`, `:1832`; `runner.py:1060`). Static serving resolves and checks containment (`server.py:134-142`).
2. **Untrusted-pickle hygiene.** Every `torch.load` in scope uses `weights_only=True` (`model.py:217`, `:452`, `:580`; `train_cli.py:180`, `:235`; `train_prob5.py:2785`; `tools/metrics_log.py:211`; `tools/average_checkpoints.py:126`). Position banks load with `allow_pickle=False` (`tools/distill.py:218`, `play_models.py:1963`). The stdlib exporter's unpickler rejects unknown globals (`tools/export_bgnv_stdlib.py:176-183`).
3. **Atomic, non-overwriting checkpoint writes.** `_atomic_torch_save` and `save_resume_state` write to a temp name and `os.replace` (`trainer.py:745-753`, `tools/metrics_log.py:182-193`); final names go through `_unique_ckpt_path` (`trainer.py:662`); the BGNV exporter does the same (`tools/export_bgnv_stdlib.py:283-302`).
4. **Arena lifecycle.** Slots are anonymous `mmap`s owned through NumPy buffer references (`puretd/training/threaded_collect.py:478-491`), a replaced slot stays alive as long as a view exists, chunk overflow is detected by pointer comparison and falls back to engine-owned buffers (`:585-611`), the replay window copies rows out of the reusable slot (`train_prob5.py:2298-2316`), and each MLX round ends in an `mx.eval` barrier before the slot can be rewritten (`mlx_trainer.py:1023`, `:1030`, `:1400`, `:1410`).
5. **SSE fan-out cannot stall publishers.** Each subscriber has a 256-entry queue with drop-oldest on overflow (`runner.py:860-883`); the stream sends a heartbeat every 10 idle seconds and unsubscribes in `finally` (`server.py:188-203`).
6. **Net2WiderNet expansion** preserves the source function by construction (see delta table) and has a regression test (`tests/test_prob5.py`, added in `f68d5a9`).

### 5.4 Engine ports and cross-repo seam (NeonDojo: `backend/src/engines/`, `backend/src/play/`, `crates/neongammon-engine/`, `crates/neondojo-tachiai/`)

Reviewer scope name in the text below: `engine-ports-seam`.

**Coverage limits.** Not audited in depth: `crates/neondojo-tachiai` internals (`fdlibm.rs`, `java_sin.rs`, `cube.rs`, `rollout.rs`), `backend/src/engine_matches/` storage, `backend/src/benchmarks/estimate.rs`, `backend/src/engine/parse.rs`. No latency was measured. All cited files are identical on `main`.

**Health scores**

| Pillar | Score | Justification |
| --- | :---: | --- |
| Performance | 3 | GNUbg and NeonGammon admission is careful and tested; PureTD and TachiAI bypass it (EPS-02) and PureTD re-hashes 159 MB on common paths (EPS-04). |
| Modularity | 3 | Port crates are clean and source-mapped; `puretd.rs` and `tachiai.rs` duplicate their adapter scaffolding, and `process.rs` (859 lines, plus 1,964 of tests) still models an in-process library as a sidecar protocol with runtime affinity. |
| Clean Architecture | 3 | `EngineId` and `AnalysisEngine` centralize capability decisions well; Play still routes all rules through GNUbg's Python (EPS-03). |
| Extensibility | 3 | A fifth engine is a compile error at each exhaustive match (18 arms in 8 files for PureTD/TachiAI), which is good, but it would copy a third adapter and inherit EPS-02; PureTD's pinning is by convention (EPS-06). |
| Correctness, Parity & Security | 4 | Bit-exact oracles for NeonGammon and TachiAI, fail-closed snapshots, bounded subprocess I/O. One real parity defect (EPS-01) and one wrong metric (EPS-05). No `unsafe` concerns found in scope beyond `getrusage` and the Accelerate threading shim (`crates/neongammon-engine/src/nn.rs:282-391`, not audited line by line). |
| UX/UI | n/a | Out of scope; doc statements that contradict code are listed in EPS-02 and EPS-06. |

**Prior review delta**

Baseline: `docs/reviews/2026-12-02-review.md` (v2.0.0, `8c02fd92`).

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| P2-1 NeonGammon batch start (120 s) times CPU waiting | Resolved | `backend/src/engines/process.rs:374-375`: seats are acquired before the 120 s timeout starts; same for per-exchange batches (`:297-301`) |
| P2-1 30-minute rollout limit counts waiting | Resolved | `backend/src/engines/process.rs:623-626`: worker lock and seats first, then the 1800 s timeout |
| P2-1 GNUbg installation check (10 s) starves behind background jobs | Resolved (by a different route) | `backend/src/engine.rs:299-322`: the check runs on `interactive()` = Foreground reserve; the timeout still includes the wait for a foreground seat, which only other foreground work holds |
| P2-1 GNUbg analyses | Unchanged, healthy | `backend/src/engine.rs:449-451` reserves CPU before spawn; the run timeout wraps only the process |
| P2-1 scope not covered by the fix | Still Open (new engines) | PureTD and TachiAI take no seats at all: see EPS-02 |
| P1-1 engine side: workers restart on runtime switch (`process.rs` `reap_other_runtime`, `Worker::checkout`) | Partial | The runtime affinity is still there (`backend/src/engines/process.rs:142-153`, `:181-196`), but a "worker" is now an in-process `native::Runtime`, so a switch costs a rayon pool plus one opening evaluation (`backend/src/engines/native.rs:195-240`), not a Python start. The affinity now protects nothing. Desktop side belongs to `nd-desktop-arch` |
| P2-8 engine children outlive the app | Obsolete for NeonGammon | No NeonGammon child process exists; GNUbg children use `kill_on_drop(true)` (`backend/src/engine.rs:460`, `backend/src/play/rules_process.rs:89`) |
| P3-10 second backend fails a live benchmark | Obsolete | `backend/src/benchmarks/sqlite.rs:339-350`: recovery relies on the exclusive library file lock |
| P3-15 staged opening Match ID marks cubeless money as Jacoby | Not re-verified | Relevant consumer: `backend/src/engines/puretd.rs:561` and `backend/src/engines/context.rs:97` both read `NO_JACOBY`; cubeless paths ignore the flag |
| Issue #580 (PureTD 3-ply checker shown as 4-ply), closed | Resolved | `backend/src/engines/puretd.rs:709-710`, `:755`, `:797`; but the per-move depth in match play is still wrong: EPS-01 |

**Findings**

#### [EPS-01] PureTD match-play checker analysis mixes search depths and labels every candidate 3-ply

- **Severity / Effort / Pillar / Verification:** `P1` · `S` · `Parity` · `[Confirmed-Code]`
- **Evidence:** At NeonDojo 3-ply and 4-ply, `checker_plays` calls `analyze_match_moves_streaming` for match play (`backend/src/engines/puretd.rs:769-777`). PureTD returns **every** legal move, each with the depth it was actually evaluated at: `MatchScoredMove.depth` (`puretd/rust/puretd-search/src/match_play/engine.rs:55-57`). Moves outside the root filter (`analysis_2ply_root`: min 2, max 8, thresh 0.16, `expectimax/types.rs:317-323`) keep their PureTD 1-ply or 0-ply screening value (`match_play/engine.rs:2030-2033`, `:2089-2091`, `:2165-2175`) and are sorted behind the deep ones (`:2177-2182`). The adapter never reads `m.depth`: it stamps `plies: Some(checker_neondojo_plies)` on all of them (`puretd.rs:782-797`). Consumer trace: `with_played` finds the played move in that list (`puretd.rs:1053`), so a played move that was screened out is graded as best(PureTD 2-ply) minus played(PureTD 1-ply or 0-ply) and stored as a 3-ply decision; `legal_plays` (practice, `puretd.rs:1243-1270`) and `analyze_checker_choices` return the same list. The money branch does the opposite: it drops unevaluated moves (`puretd.rs:738-739`) and evaluates the played move alone at full depth (`puretd.rs:1053-1076`). No test reads `m.depth` or `.evaluated` in match mode (`rg '\.depth' backend/src/engines/puretd.rs` has no hit). Issue #580 (closed) fixed the 4-ply cap label only. `docs/reference/settings.md:82` says candidates are "recorded as 3-ply".
- **Impact:** In PureTD match analyses at 3-ply or 4-ply, the moves most likely to be errors (ranked 9th or worse, or far behind at the screening pass) get an equity loss computed across two depths, labelled as 3-ply. This feeds error classes, PR and Study grading for matches, and differs from how the same engine grades money games. The candidate list is also not ordered by equity.
- **Recommendation:** Treat the match branch like the money branch: keep only moves with `m.depth == checker_depth` (plus terminal and bearoff-exact ones), and let `with_played` evaluate a missing played move with `evaluate_successor` at full depth. Alternatively carry `m.depth + 1` into `Candidate.plies`, but then equity loss must not compare across depths. Delete nothing else.
- **Verification & Risk Guardrail:** Add a test next to `backend/src/engines/puretd.rs` tests: a match position with more than 8 legal plays at 3-ply; assert every returned candidate's value equals `evaluate_successor(.., depth 2, ..)` for its board, and that a played move ranked last gets the same loss as a direct depth-2 evaluation. Run `cargo test --locked -p neondojo --lib engines::puretd` and PureTD's own `cargo test --release --manifest-path rust/Cargo.toml` (no PureTD change needed, 0-ULP unaffected).
- **Cross-check and status on `main`:** Upheld (P1). The coordinator read `puretd.rs:720-800`, `:1040-1080` and PureTD's `match_play/engine.rs:2021-2185`. The seam reviewer added: moves beyond the 8 that are searched keep their shallower value and depth, the adapter never reads `depth`, `with_played` never re-evaluates in match mode, and `ranked` numbers the list without sorting, so rank 1 need not have the highest equity. Open: which consumers read `Candidate.plies`. Cited files are identical on `main`.

#### [EPS-02] PureTD and TachiAI run outside the host CPU budget that the docs say all engines share

- **Severity / Effort / Pillar / Verification:** `P1` · `M` · `Performance` · `[Confirmed-Code]` for the mechanism, `[Plausible-Needs-Run]` for the size of the slowdown
- **Evidence:** `HostCpuBudget::acquire` has exactly these callers: GNUbg (`backend/src/engine.rs:193-197`, `:340-343`, `:449-451`; `backend/src/play/rules_process.rs:80`, `:157`) and NeonGammon (`backend/src/engines/process.rs:297`, `:374`, `:563`, `:573`, `:624`, `:672`, `:689`, `:718`). PureTD and TachiAI go straight to the blocking pool: `PureTdEngine::run` (`backend/src/engines/puretd.rs:1146-1157`) and `TachiEngine::run` (`backend/src/engines/tachiai.rs:456-464`). Their thread counts are only *clamped* to the background capacity (`backend/src/settings.rs:407-431`), never reserved. PureTD rollouts are set to all physical cores, 14 on the M4 Pro (`backend/src/position_rollouts.rs:218-219`, `puretd.rs:1613-1617`, `puretd/rust/puretd-search/src/parallel.rs:83-91`). PureTD search pools run at `QOS_CLASS_USER_INITIATED` (`parallel.rs:114-121`, used by `expectimax/engine.rs:520-529`), while NeonGammon's foreground Play threads are plain rayon threads. `AnalysisEngine::interactive()` is a no-op for both (`backend/src/engines/dispatch.rs:117-118`). Position analysis, dice-equity and rollout jobs for these engines also skip the shared engine gate (`backend/src/jobs.rs:491-541`, `backend/src/position_rollouts/worker.rs:212-235`, `:331-355`); only match jobs and bot turns take it (`backend/src/match_jobs.rs:110`, `backend/src/play/external.rs:196`). Up to 8 jobs run at once (`shared/configuration-options.json:91-95`, `backend/src/jobs.rs:280`, `:305`). A timed-out call abandons its blocking task, which keeps computing because its `CancelToken` is local (`puretd.rs:712`, `:830`, `:924`; practice timeout `backend/src/practice/evaluation.rs:875-883`). The docs state the opposite: "All engines draw from a single CPU budget" (`docs/reference/settings.md:49`), TachiAI "within the host CPU budget" (`:63`), `docs/user-guide/settings-and-extras.md:151`.
- **Impact:** On the M4 Pro the budget is 9 seats (7 background, 2 foreground). A PureTD rollout adds 14 unaccounted threads; parallel PureTD or TachiAI analysis jobs add one unaccounted search pool per engine mode and thread count (engines are cached per thread count, so N jobs do not add 4N threads), PureTD's at a higher QoS than a NeonGammon bot move that holds its two reserved seats. The foreground reserve that #293 and #274 built therefore does not hold once either newer engine works in the background. Benchmark timing is protected only by the job scheduler draining jobs, not by the gate.
- **Recommendation:** Put admission in one place. The two adapters share the same scaffolding (`Snapshot::probe/installed`, `fingerprint`, `cache`, `load`, `run`, `check_depth`, and an 80-line `game()` loop that differs only in names: `puretd.rs:1463-1545` vs `tachiai.rs:608-690`). Extract one in-process runner that takes `(threads, Workload)`, acquires seats and the shared gate, owns a cancel token that fires when the caller drops, and then calls `spawn_blocking`. Make `interactive()` select `Workload::Foreground` for both. Size PureTD rollouts with `clamp_background_threads` like NeonGammon (`process.rs:619-621`) or reserve the whole background pool. Then delete the duplicated `run`/`game` copies. If the bypass is intended, correct the three doc statements instead.
- **Verification & Risk Guardrail:** Unit test in `backend/src/engine/cpu.rs` style: with the background semaphore exhausted, a PureTD background `run` stays pending and a foreground one is admitted. Measurement (needs the app): start a PureTD rollout, then time NeonGammon bot moves via the play benchmark with and without it. Thread counts do not change PureTD results (0-ULP across thread counts) or TachiAI results, so `tools/verify_local.sh --tachiai` and PureTD's Rust tests must stay green unchanged.
- **Cross-check and status on `main`:** Upheld, narrowed (P1). No seat is acquired, PureTD rollouts run 14 threads at user-initiated QoS, and the only other gate is the benchmark shared/exclusive gate. Corrected in the text above: the Phase 1 figure of "4N threads" for N jobs was wrong, because engines are cached per thread count and jobs share one pool per engine mode. A dropped caller leaves n-ply analysis computing; rollouts do cancel. Open: the size of the slowdown, and TachiAI beyond `run`. Cited files are identical on `main`.

#### [EPS-03] Every Play action against a native engine starts GNUbg with embedded Python and replays the match

- **Severity / Effort / Pillar / Verification:** `P2` · `L` · `Architecture` · `[Confirmed-Code]`
- **Evidence:** `EngineId::is_rules_engine` is true only for GNUbg (`backend/src/engines/provider.rs:96-101`); a saved rules snapshot of any other engine is rejected (`backend/src/engines/dispatch.rs:98-105`). For a NeonGammon, TachiAI or PureTD bot, each human action calls `RulesProcess::start(rules, previous sgf)` (`backend/src/play/external.rs:227`), which writes `adapter.py`, `rules_worker.py`, `commands.txt` and the SGF to a temp directory, checks the installation, reserves a seat and spawns `gnubg -t -q -r -c commands.txt` with `load python rules_worker.py` (`backend/src/play/rules_process.rs:51-90`), under a 180 s limit (`:16`). Dice, legal-move application, cube state, scoring, Crawford and resignation live in 409 lines of Python driving `gnubg.nextturn()`, `gnubg.posinfo()`, `gnubg.match()` (`backend/src/play/native.py:59-325`). Engine duels do the same per game (`backend/src/play/engine_match.rs:277`). `docs/reference/playing.md:14` documents the dependency. The 2026-12-02 review recorded one unexplained "GNUbg timed out after 180 seconds" on a rules call (`docs/reviews/2026-12-02-review.md:46`).
- **Impact:** Three in-process Rust engines cannot play a game unless a GNUbg build with Python is installed, and each move pays a process start, a Python load and an SGF replay that grows with the match. Rule behaviour in Play is untestable without GNUbg, and it is a second rules implementation beside `crates/neondojo-rules` (`backgammon/rules.rs`, `cube.rs`, `ids.rs`), which the adapters already trust for legality (`backend/src/engines/dispatch.rs:49-58`, `puretd.rs:1004-1008`).
- **Recommendation:** Add a Rust game loop in `neondojo-rules` (roll or accept dice, apply a checker turn, cube offer/take/drop, resignation, game and match scoring with Crawford and Jacoby, SGF emission) behind the same `NativeRequest`/`NativeSnapshot` contract that `RulesProcess::execute` serves. Use it when no side is GNUbg; keep `RulesProcess` for GNUbg bots and as the differential oracle. Once equal, `native.py`'s rule half and the per-action spawn go away for native engines. This is the mission's Phase C item; it is listed here with its concrete seam.
- **Verification & Risk Guardrail:** Differential test over recorded sessions and seeded duel games: the Rust loop and `RulesProcess` must produce identical `NativeSnapshot` sequences and SGF (positions, Match IDs, scores, Crawford flag) for money and match play, including forced passes, bar entry, bear-off and dead cubes. Gate with `cargo test --locked -p neondojo --test library_facade -- --test-threads=1`. Do not change stored session formats.
- **Cross-check and status on `main`:** **Filed as P2; both reviewers rated it P1 · L.** The falsification pass found no persistent process, pool or cache: one GNUbg start per human action (reused for up to 32 chained bot replies inside that action), one per duel game, one more for `inspect` (`backend/src/play/external.rs:227-240`, `:329`). `neondojo-rules` has checker legality, turn application, ID codecs and `can_double`, but no dice, turn flow, cube transitions, resignation, scoring, Crawford, Jacoby or SGF emission, so effort L is right. The coordinator lowered the severity because the dependency is a stated current invariant of the project and no latency has been measured; it becomes P1 if a play-latency run (`backend/src/benchmarks/play_latency.rs`) shows a material per-move cost. It is Phase C item 2. Cited files are identical on `main`.

#### [EPS-04] PureTD re-reads and hashes about 159 MB on every engine listing, job submission and practice answer

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Performance` · `[Confirmed-Code]` for the flow, `[Plausible-Needs-Run]` for the latency
- **Evidence:** `PureTdSnapshot::probe` always calls `fingerprint(&home)` (`backend/src/engines/puretd.rs:139-155`), which does `std::fs::read` plus SHA-256 over the two networks and `bg_bearoff_c.bin` (`:182-191`); the bearoff file is 155,050,458 bytes in `/Development/puretd/local-exports`. The load cache does not cover this path. Callers: `settings::list_engines` (`backend/src/settings.rs:701-707`, with the comment "the probe hashes the weights"), reached from ten desktop sites (`shell.rs:1147`, `workspaces/play/mod.rs:744`, `workspaces/analysis/jobs.rs:241`, `analysis/rollouts/local.rs:260`, `library/dialogs.rs:774`, `settings/mod.rs:747`, `extras/benchmark.rs:560`, `extras/versions.rs:163`, `extras/engine_matches.rs:919`); `snapshot_for` (`settings.rs:365-369`) for every analysis or rollout submission and Play session; `snapshot_for_practice` for every Study answer check (`backend/src/practice/evaluation.rs:689`, `:880`, `backend/src/learning/exercises.rs:178`) inside a 15 s limit. `load` also hashes while holding the global cache mutex (`puretd.rs:236-246`), so a first load blocks every other PureTD call. TachiAI has the same shape (`backend/src/engines/tachiai.rs:65-82`, `:133-142`). NeonGammon already replaced this pattern with a stat guard (issue #144, closed).
- **Impact:** Each of those actions allocates and hashes ~159 MB even when PureTD is not the selected engine (the engine list always probes it). Expected cost is in the range of a few hundred milliseconds per call on a warm page cache and more on a cold external volume; it scales with nothing useful.
- **Recommendation:** Cache the fingerprint per `(path, size, mtime, inode)` of the three files and re-hash only when a stat changes; hash with a streaming reader instead of `fs::read`; compute it outside the cache mutex. Let `list_engines` use the existing cheap `installed()` (`puretd.rs:159-176`) and leave the full probe to selection and submission.
- **Verification & Risk Guardrail:** Coordinator measurement: time `facade.list_engines()` twice on a temporary library with PureTD assets present (`cargo test --locked -p neondojo --test library_facade engine_installation -- --nocapture` with a timing print). Keep the fail-closed test that a changed weight file fails a saved job (`settings.md:84` behaviour).
- **Cross-check and status on `main`:** Not challenged in Phase 2; latency remains `[Plausible-Needs-Run]`. Cited files are identical on `main`.

#### [EPS-05] NeonGammon's duel "CPU time per move" measures the whole NeonDojo process

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Correctness` · `[Confirmed-Code]`
- **Evidence:** `process_cpu_us` reads `getrusage(RUSAGE_SELF)` (`backend/src/engines/native.rs:94-103`) and `Runtime::dispatch` takes the difference around each request (`native.rs:288`, `:301-304`). That was the engine's own process while NeonGammon was a Python sidecar; the comment still says "every thread of the engine process" (`backend/src/engines/dispatch.rs:10-12`). In process, it now includes the GPUI thread, the SQLite writer, job workers, and any PureTD or TachiAI job running at the same time (which EPS-02 shows is not excluded). The value is summed per side (`backend/src/play/engine_match.rs:131-151`) and stored as `engine_match_results.cpu_us_a/b` (`backend/src/engine_matches/runner.rs:392-397`, `backend/src/library/schema_v1.sql:460-471`). `docs/reference/extras.md:75` calls it the "primary comparability metric"; `docs/engine-duel-cpu-budget.md:34` describes the measuring point without this caveat. PureTD and TachiAI report no cost at all (`backend/src/play/engine_match.rs:182`), and GNUbg's is measured inside its own process (`backend/src/play/native.py:256-281`).
- **Impact:** NeonGammon's CPU per move in Engine Duels is inflated by unrelated work in the app and is not comparable with GNUbg's per-process figure; two of four engines have no figure. A fair-budget comparison, the purpose of the feature, is not available across the four engines.
- **Recommendation:** Measure the threads that do the work: sum `clock_gettime(CLOCK_THREAD_CPUTIME_ID)` over the engine's rayon pool (`pool.broadcast`) plus the dispatching thread, before and after. Offer the same helper to PureTD and TachiAI through the shared runner of EPS-02 so all four report a cost. Fix the stale comment and the doc sentence.
- **Verification & Risk Guardrail:** Test: run a NeonGammon checker request while a busy loop spins on another thread; the reported `cpu_us` must stay within a small factor of `threads × wall_us`. Stored columns keep their meaning and units; no schema change.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed. Cited files are identical on `main`.

#### [EPS-06] PureTD's contract with NeonDojo is held by convention: unpinned path crates, a typed-in version, and assets the packager does not bundle

- **Severity / Effort / Pillar / Verification:** `P2` · `M` · `Extensibility` · `[Confirmed-Code]`
- **Evidence:** (a) `backend/Cargo.toml:23-25` depends on `../../puretd/rust/puretd-{nn,search,sys}` by path; `Cargo.lock:6149-6166` records only `version = "0.1.2"`, no commit or checksum. The main checkout and the worktrees already build against two different PureTD checkouts (Discovery Metadata). (b) The version stored in every snapshot is a literal, `ENGINE_VERSION = "0.1.2"` (`backend/src/engines/puretd.rs:56`), not derived from the linked crate, and `load` accepts profiles saved as `0.1.0` (`:218-224`). TachiAI by contrast requires `port_version == neondojo_tachiai::VERSION` exactly (`backend/src/engines/tachiai.rs:155-160`). Only the weight files are fingerprinted, not the search code. (c) `tools/package_macos_app.sh:264-268` copies NeonGammon assets only; no script in `tools/` mentions PureTD (`rg -i puretd tools/*.sh` hits one comment in `verify_local.sh:236`; `git log --all -S'Resources/puretd' -- tools` is empty). Yet `README.md:36`, `CHANGELOG.md:26` and `docs/reference/settings.md:78` say release bundles include the two networks and the bearoff table. At run time `puretd_home` therefore skips step 2 and walks the ancestors of the compile-time `CARGO_MANIFEST_DIR` (`puretd.rs:78-105`), finding the developer's `puretd/local-exports`.
- **Impact:** A PureTD commit that changes search results changes NeonDojo's analyses with no version change and no failing job; "immutable job snapshot" holds for weights only. A packaged app works with PureTD only on the Mac that built it and reads a directory the training pipeline rewrites, so a fresh export invalidates every saved PureTD session and queued job with "weights changed". On another Mac PureTD is simply absent, contrary to the release notes.
- **Recommendation:** Pin the crates by `git` + `rev` (or a tag) in `backend/Cargo.toml`, or have `tools/verify_local.sh` assert the sibling checkout's commit against a recorded one. Derive `ENGINE_VERSION` from the crate (export a `VERSION` const from `puretd-search`) and add a results-version rule like TachiAI's. Bundle the three files in `package_macos_app.sh` with pinned SHA-256 digests, as NeonGammon does (`crates/neongammon-engine/src/model.rs:55-162`), and drop the `CARGO_MANIFEST_DIR` fallbacks from release builds (also for `backend/src/engines/native.rs:60-65`).
- **Verification & Risk Guardrail:** Inspection: `ls NeonDojo.app/Contents/Resources/puretd` after `tools/build_local_desktop.sh --locked` (one build at a time, outside the shared checkout); `cargo metadata --locked` shows a pinned source. Existing snapshots with `0.1.0`/`0.1.2` must still load when results are unchanged; confirm with `ptd-rust-capi` whether 0.1.0 → 0.1.2 changed any analysis value before keeping that acceptance.
- **Cross-check and status on `main`:** Not challenged separately; NDD-01 is its release-side consequence. On `main` no script bundles PureTD either.

#### [EPS-07] The NeonGammon port's bit-exact oracle tests skip silently, and no verification command gives them their models

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Parity` · `[Confirmed-Code]`
- **Evidence:**
  - The oracle tests in `crates/neongammon-engine/tests/` return early with a notice when `NEONGAMMON_MODELS_DIR` is unset: `tests/common/mod.rs:143-144` ("analysis comparison skipped"), `tests/oracle_rollout.rs:58-59`, `tests/oracle_core.rs:129-130`, `:170-171`, `:205-206`. The unit test `loaded_assets_carry_the_pinned_fingerprint` (`src/assets.rs:76-78`) returns without a notice. A skipped test is reported as passed.
  - `rg NEONGAMMON_MODELS_DIR` over the repository (outside `target/`) finds the variable only in that crate and in a dated plan (`docs/superpowers/plans/2026-12-04-neongammon-rust-port.md:39-43`). No script sets it.
  - `tools/verify_local.sh --neongammon` (`check_neongammon`, `:150-177`) verifies the wheel digest, extracts the assets and then runs three backend tests with `NEONDOJO_NEONGAMMON_ASSETS` (`native_checker_cube_and_match_analysis`, `native_matches_the_recorded_wheel`, `a_library_worker_runs_…`). It does not run the crate's `oracle_*` tests with models. The default `cargo test --locked --workspace` runs them without models.
  - The fixture generators accept any installed NeonGammon whose version string is `5.0.0` (`tools/neongammon-rs/generate_rollout_fixtures.py:79-81`); they do not compare the wheel's digest with `tools/neongammon/wheel-macos-arm64.sha256`. A local 5.0.0 build would be accepted as the oracle, which matters because of NG-01.
  - Contrast: the TachiAI step states that its oracle tests skip in a clean worktree and "here they must all run" (`tools/verify_local.sh:179-181`), and `--tachiai` fails if one cannot run.
- **Impact:** The layer-by-layer bit comparison of the port with the wheel (network outputs, bearoff, cube, n-ply, rollouts) runs only when a developer remembers to export a variable that no document outside a dated plan mentions. A change to the port's arithmetic can pass every documented gate as long as the three backend tests, which cover far fewer positions, still agree. Found in Phase 2 by the NeonGammon parity reviewer; the skip paths and the script were confirmed by the coordinator.
- **Recommendation:** In `check_neongammon`, run `cargo test --locked --release -p neongammon-engine` with `NEONGAMMON_MODELS_DIR="$assets/models"` and an environment switch (as `--tachiai` uses) that turns every "skipped" into a failure. Give the generators a digest check against the wheel manifest. Document the variable in `docs/neongammon-native.md` and `docs/development/testing.md`, and correct the comment at `crates/neongammon-engine/src/rollout.rs:85-86`, which says results do not depend on the thread count although the cubeless mean and standard error use two different reductions (`:1847-1851`).
- **Verification & Risk Guardrail:** `tools/verify_local.sh --neongammon` must fail when the assets folder is renamed and pass when it is present, with zero "skipped" lines in the output. The fixtures themselves must not change: `git diff --stat crates/neongammon-engine/tests/fixtures` stays empty.
- **Cross-check and status on `main`:** New in Phase 2. `crates/neongammon-engine` and `tools/neongammon` are identical on `main`; `tools/verify_local.sh` lost only its Standalone step there.

**Verified healthy / do not churn**

1. **Ply conversion is confined to the two boundaries.** PureTD: `puretd_plies` (`backend/src/engines/puretd.rs:110-118`) is the only mapping, with the depth caps beside it (`:709-710`, `:923`, `:1632-1637`); GNUbg: `engine::gnubg_plies` at the process boundary (`backend/src/match_analysis/native.rs:22`). Config depths agree (`shared/configuration-options.json:156-175`).
2. **NeonGammon assets and port parity are pinned and bit-checked.** Every model file and the bearoff database are verified against digests in source (`crates/neongammon-engine/src/model.rs:200-212`, `bearoff.rs:79-86`, `assets.rs:25-33`), loaded once (`backend/src/engines/native.rs:67-84`). Oracle tests compare `to_bits()` against committed 5.0.0 fixtures (`crates/neongammon-engine/tests/common/mod.rs:108-119`, `tests/fixtures/*-5.0.0.json`). bgsage has no `cpp/` or `python/` change since the tag.
3. **No silent engine fallback.** Unknown IDs fail (`backend/src/engines/provider.rs:45-58`); TachiAI rejects another port version and changed weights (`backend/src/engines/tachiai.rs:155-176`); PureTD rejects changed weights (`puretd.rs:243-246`); NeonGammon rejects another version or fingerprint (`native.rs:200-209`). TachiAI oracle tests fail rather than skip under `TACHIAI_ORACLE_REQUIRED` (`crates/neondojo-tachiai/tests/common/mod.rs:9-15`, `tools/verify_local.sh:182-190`).
4. **GNUbg subprocess hygiene.** Fixed argv, `LC_ALL=C`, null stdin, 8 MiB output caps, `kill_on_drop`, CPU reserved before spawn, timeout around the process only, version fenced by the startup banner (`backend/src/engine.rs:415-527`; rules worker frames capped at 64 KiB, `backend/src/play/rules_process.rs:15`, `:33-45`).
5. **Benchmark gate and budget semantics.** The benchmark writer does not starve foreground readers (`backend/src/engine/gate.rs:42-56`), and foreground requests borrow idle background seats without queueing (`backend/src/engine/cpu.rs:86-120`), both with tests. Extend them to the newer engines (EPS-02); do not redesign them.

### 5.5 NeonDojo backend architecture (`backend/src/`: facade, domains, imports, Study and Anki)

Reviewer scope name in the text below: `nd-backend-arch`.

**Coverage limits.** The large modules were read at their seams, not line by line. Code added on `main` after the snapshot (position editor backend, tag clouds, schema v13) was not audited.

**Health scores**

| Pillar | Score | Justification |
| --- | --- | --- |
| Performance | 3 | No UI-thread work in scope and imports are bounded, but the Anki package import holds the single writer for its whole duration (NDB-04, unmeasured). |
| Modularity | 3 | Modules are small and owned, with few mega-files; the Study layer is doubled by HTTP-shaped handlers plus service wrappers (NDB-02). |
| Clean Architecture | 3 | The typed facade and store boundary hold; the error model and handler signatures still depend on the retired transport. |
| Extensibility | 4 | A new import format plugs into `MatchFormat`; a new error category currently needs an HTTP status first. |
| Correctness & Local Security | 4 | Rules, parsers, foreign SQLite and credentials are solid; one rating/review-gate hole (NDB-01) and one import robustness gap (NDB-03). |
| UX/UI | n/a | Out of scope; backend messages such as "Internal server error; see backend log" reach the UI (NDB-02). |

**Prior review delta**

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| 2026-12-02 **P1-3** copy of a running Competition match can be reviewed and rated | **Still Open** | `backend/src/databases/actions/sqlite.rs:50-62` blocks only Paused Matches and Engine Duels; `:117-159` copies `play_mode`, `play_assisted`, `play_human_side` under a new id; gate and rating key on `play_sessions.library_match_id` (`play/review_gate.rs:56-65`, `library/schema_v1.sql:1324-1337`). The old HTTP test is gone and no library test covers it. See NDB-01. |
| 2026-12-02 P1-2 quitting uses up job attempts | Not audited (owner `nd-sqlite-jobs`) | — |
| 2026-12-02 P2-6 restore reports failure after commit | Obsolete path (owner `nd-sqlite-jobs`) | `backend/src/database_backup/restore.rs` no longer exists; restore lives in `backend/src/library/backup.rs` |
| 2026-12-02 P3-1 pre-0104 matches lack `max_cube_value` | Obsolete | PostgreSQL migrations removed; the column is part of the SQLite schema and is carried by copies (`databases/actions/sqlite.rs:139,145`) |
| 2026-12-02 P3-2 one retention query per match on database delete | Resolved | `backend/src/databases/sqlite.rs:166-168` preserves only `saved_sources(tx, &ids)` |
| 2026-12-02 P3-7 practice verdict uses fixed 0.04 | Resolved | `backend/src/practice/evaluation.rs:163-190` grades with `ErrorThresholds` |
| 2026-12-02 P3-8 Anki-only reviews counted as new cards | Resolved | `backend/src/learning/scheduler.rs:50` uses `review_count + anki_review_count` (issue #435 closed) |
| 2026-12-02 P3-9 one-die final bear-off accepted | Resolved | `crates/neondojo-rules/src/backgammon/rules.rs:98-103` keeps a short play only when a full play reaches the same board; tests at `:424`, `:460` |
| 2026-12-02 P3-10 second backend fails a live benchmark | Obsolete | One process owns the library through `<library>.lock` (`backend/AGENTS.md`, "Running on a library"); `benchmarks/sqlite.rs:341-352` still ignores `lease_until`, which is now unreachable from a second process |
| 2026-12-02 P3-11 batch actions stop at first database error | Resolved (by design) | `backend/src/databases/routes.rs:122-165` reports committed, failed and skipped items per match |
| 2026-12-02 P3-12 AI assessment drops a paid result if the final write fails | Partial | Rationale recorded at `backend/src/match_assessment/mod.rs:300-302`; a failed save at `:329-336` still only logs and the result is lost |
| 2026-12-02 P3-13 startup cube-rule recovery | Obsolete | `backend/src/schema_migrations.rs` removed |
| 2026-12-02 P3-15 staged opening Match ID marks cubeless money as Jacoby | Obsolete | no `jacoby` handling remains in `backend/src/play/service.rs` (was "not reproducible") |
| 2026-12-02 P3-16 BGBlitz `ply` stored unconverted | Still Open (unverified) | `backend/src/imported_analysis.rs:230-236` stores the BGF `ply` as `depth_plies`. TachiAI passes NeonDojo plies 1:1 to the BGBlitz port (`backend/src/engines/tachiai.rs:447-453`), which suggests equal numbering; see cross-check |
| `http-openapi-decoupling.md` (stages 1–3) | Partial; the document is stale | Router, `local_origin`, `utoipa`, OpenAPI and HTTP tests are gone, so stage 3 was decided as "retire". The handler layer was not converted: see NDB-02. The document still says the `:8787` server exists. |
| PR #600: `latest_unreleased: true` on the last schema step | Resolved | `backend/src/library/mod.rs:70` |
| PR #600: no backup before a schema upgrade | Not audited (owner `nd-sqlite-jobs`) | — |
| PR #600: unsupported Anki template filters abort the whole import | **Partial** | `hint`, `furigana`, `kana`, `kanji`, `text`, `cloze` are implemented and unknown filters pass through (`learning/anki/template.rs:212-225`); `{{CardID}}` exists (`:91`). Text-to-speech, an unknown field and template syntax errors still abort the whole package. See NDB-03. |
| PR #600: reimported already-studied cards get ease 0 | **Resolved** | `backend/src/learning/reviews/preset.rs:44` yields NULL unless `s.ease>0` or `i.factor>0`; `:100-102` falls back to `preset.initial_ease` (commit `7869c247`) |
| PR #600: `.ndeck` merge skips the 1,000-card limit | Resolved | `backend/src/learning/anki/ndeck/merge.rs:329` calls `check_deck_capacity` |
| PR #600: `.ndeck` can plant source rows for any package hash | Resolved | `ndeck/merge.rs:195-209` scopes every package reference to the verified snapshot (`source_namespace`) |
| PR #600: XG2Anki alternatives always graded by NeonGammon | Resolved | `backend/src/practice/evaluation.rs:686-698` uses the selected practice engine and refuses when it cannot honour the card's cube cap or beaver rule |

**Findings**

#### [NDB-01] A copy of a running Competition match bypasses the review gate and counts toward the performance rating

- **Severity / Effort / Pillar / Verification:** `P1` · `S` · `Correctness` · `[Confirmed-Code]`
- **Evidence:**
  - Producer. A running bot match is in the library from its first move:
    `backend/src/play/sqlite.rs:118-147` inserts the session and its library match in Bot
    Matches (or the default collection) and links them through `library_match_id`.
  - `backend/src/databases/actions/sqlite.rs:36-62` (`action_one`) refuses a copy only for
    Paused Matches (`:50`) and Engine Duels (`:57`). It never calls `review_blocked`.
  - `copy_match` (`:117-159`) inserts a new match id and copies `play_mode`, `play_assisted`,
    `play_human_side` (`:138`, `:144`), then `derived::catalog_match_players` and
    `copy_children` (positions get new ids).
  - Consumers, all keyed on a session with `library_match_id = <match id>`, which the copy
    does not have:
    - review gate `backend/src/play/review_gate.rs:56-65`, used by job submission, match reads,
      Study and rollouts (`store/matches/sqlite.rs:503-633`, `jobs/sqlite.rs:99`,
      `learning/reviews/sqlite.rs:206`, `learning/exercises.rs:92-216`,
      `review_decisions/sqlite.rs:37`, `imported_analysis/sqlite.rs:78-157`);
    - rating eligibility, view `player_match_sides.rated`
      (`backend/src/library/schema_v1.sql:1324-1337`), read through
      `player_scope/sqlite.rs:21-38`;
    - PR display and manual PR override, `can_display_pr_sql`
      (`backend/src/databases/match_edit.rs:161-171`, used at `:230`).
  - The desktop sends the batch unchanged (`crates/neondojo-desktop/src/workspaces/library/dialogs.rs:426-441`).
  - Tests: `backend/src/library/play_tests.rs:397-415` builds copies with raw SQL to test
    resume blocking only; `backend/tests/native/match_reads.rs:192` covers the gate for the
    original. Nothing asserts the gate or `rated` for a copy. The test the 2026-12-02 review
    cited was deleted with the REST suite. `git log -S'review_blocked' -- backend/src/databases`
    shows no fix. No issue in the issue-tracker snapshot (the 184 most recent issues) covers it (#297 and #319 are different defects).
- **Impact:** The user can analyse a running Competition match mid-game through its copy, which
  the mode exists to prevent. After a whole-match analysis the unfinished copy is a rated side
  of the human profile, and once the real match ends both count. This breaks the invariant that
  running bot matches are excluded from ratings.
- **Recommendation:** In `action_one`, refuse `copy` while `crate::play::review_blocked(tx, id)`
  holds, with a typed `LibraryActionErrorCode`, next to the paused-match refusal. Do not add a
  second eligibility rule. Separately decide whether `can_display_pr_sql` should read
  `player_match_sides.rated` instead of repeating its predicate.
- **Verification & Risk Guardrail:** Add a case to `backend/src/library/play_tests.rs` (or
  `backend/tests/native/match_reads.rs`): start a Competition session, call
  `facade.copy_matches`, expect an `invalid` item, and assert no second row in
  `player_match_sides ... AND rated`. Run `cargo test --locked -p neondojo --lib library::play_tests`
  and `cargo test --locked -p neondojo --test library_facade`. Copies of finished and imported
  matches must still succeed.
- **Cross-check and status on `main`:** Upheld (P1); 2026-12-02 P1-3 is still open. The coordinator read `databases/actions/sqlite.rs:30-66`, `play/review_gate.rs:45-70` and `library/schema_v1.sql:1318-1340` and found no gate on the copy path. The desktop reviewer confirmed that the Library enables Copy for a running Competition row (`workspaces/library/table.rs:661-671`, `library/state.rs:1329-1341`), that the copy gets no `play_sessions` link, and that no trigger, test or later schema step ties the copy to the session. Open: whether the rating queries additionally require a finished result. Cited files are identical on `main`.

#### [NDB-02] The Study domain still speaks HTTP: Axum extractor handlers behind every facade call, and a status-code error core that loses categories

- **Severity / Effort / Pillar / Verification:** `P2` · `M` · `Architecture` · `[Confirmed-Code]`
- **Evidence:**
  - `backend/Cargo.toml:11` keeps `axum = { version = "0.8", features = ["multipart"] }`. No
    router exists; the only `Router`/`axum::serve` use is a test mock
    (`backend/src/learning/anki/connect/review_sync_tests.rs:13,293`). `Multipart` has no user.
  - 65 handler signatures in `backend/src/learning/` still take `State<AppState>`, `Json<_>`,
    `Path<_>`, `Query<_>` (`rounds.rs` 16, `management.rs` 15, `exercises.rs` 9, `topics.rs` 8,
    `anki/auto_sync.rs` 8, `suggestions.rs` 6, `transfer.rs` 3). Each has a `*_service` wrapper
    that builds the extractors and unwraps the response again, for example
    `learning/rounds.rs:63-67` and `:139-153` (returns `(StatusCode::CREATED, Json(round))`),
    `learning/topics.rs:44-75`, `learning/management.rs:137-179`, `learning/exercises.rs:44-69`.
  - The error core is `ApiError(StatusCode, ErrorBody)` (`backend/src/api.rs:273`), still with
    `IntoResponse` (`api.rs:296-300`, `configuration.rs:441-444`). `DomainError` is derived from
    it through `ErrorKind::from_status` (`backend/src/domain_error.rs:28-44`, `:131-138`), whose
    catch-all maps unknown statuses to `Internal`.
  - Lossy case: AnkiConnect failures are `StatusCode::BAD_GATEWAY`
    (`learning/anki/connect.rs:115-117`, 10 call sites). `ErrorKind` has no such variant, so the
    facade reports `Internal`, and the German UI prefixes the AnkiConnect message with the
    "internal error" summary (`crates/neondojo-desktop/src/i18n.rs:222-239,256`). The sync code
    needs the distinction and keeps its own `From<StatusCode>` (`anki/auto_sync.rs:65-76`).
  - Residue: `backend/src/json_errors.rs` (101 lines of extractors), `clippy.toml` bans on Axum
    types, `backend/AGENTS.md:7-8` still instructing contributors to use them, `axum::body::Bytes`
    as a buffer type (`api/matches.rs:9`, `learning/anki/import.rs:18,65`), a facade method with
    no production caller that builds an `/api/anki-media/` document
    (`facade/study.rs:751-767`, `learning/anki/flashcards.rs:272-288`), and the user-visible text
    "Internal server error; see backend log" (`domain_error.rs:146-150`).
- **Impact:** A desktop-only product compiles an HTTP stack to pass arguments between two Rust
  functions. Every Study operation has two entry points to keep in step, and a new error
  category must be invented as an HTTP status before the UI can tell it apart. The repository
  guidance directs new backend code toward the retired transport.
- **Recommendation:** Make `DomainError`/`ErrorKind` the only error type and add the missing
  category (`Upstream`). Convert the `learning/` handlers to plain functions
  (`&AppState`, typed arguments, `Result<T, DomainError>`) and delete the `*_service` wrappers,
  `json_errors.rs`, both `IntoResponse` impls, `http_document`/`get_anki_card_face_html`, the
  Clippy bans and the AGENTS rule. Replace `axum::body::Bytes` with `Vec<u8>`/`bytes::Bytes`,
  move `axum` to `[dev-dependencies]` for the AnkiConnect mock, and mark
  `docs/reviews/http-openapi-decoupling.md` as completed.
- **Verification & Risk Guardrail:** `rg -n "axum" backend/src` returns test files only;
  `cargo tree -p neondojo -e normal | rg -c "axum|hyper"` is 0;
  `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --locked --workspace`.
  Facade scenarios must keep their `ErrorKind`, `code` and `issues` values
  (`backend/src/facade/mod.rs` tests, `configuration/sqlite_tests.rs:770`).
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed. `backend/src/learning` is identical on `main`.

#### [NDB-03] One card that uses text-to-speech, an unknown field or a malformed template still aborts a whole Anki package

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Correctness` · `[Confirmed-Code]`
- **Evidence:**
  - `backend/src/learning/anki/template.rs:221` (`tts` filter) and `:105-109` (`[anki:tts`)
    fail with "Anki text-to-speech is unsupported". `:181-184` fails with "Unknown Anki field".
    `:160`, `:163-169`, `:194` fail on unclosed or mismatched sections. `:64-68` fails on a card
    whose template ordinal is missing.
  - These errors propagate with `?` from `render_card` (`learning/anki/sqlite.rs:401-418`) in
    `publish_cards` (`:501`, `:542`), inside the single `write_with` closure (`:599-627`). The
    transaction rolls back, and the user sees "Cannot import this Anki package: …"
    (`learning/anki/flashcards.rs:114-124`).
  - Anki Desktop imports such packages; it shows the problem on the affected card.
  - No test asserts these aborts as intended, and `docs/reference/study.md` and
    `docs/user-guide/study.md` do not mention text-to-speech.
  - Baseline: PR #600 review item 3 asked to "at least fall back per card instead of failing
    the package". Commit `401bce6d` implemented the named filters and the unknown-filter
    pass-through, but not the per-card fallback. The related ease-0 item is resolved (see delta).
- **Impact:** A package with one text-to-speech field or one stale template reference cannot be
  imported at all, and none of its other cards are available. The defect is narrower than at
  review time but still contradicts the import goal of issue #448.
- **Recommendation:** Split render failures from limit and integrity failures. For a
  per-card template error, store the card with a visible placeholder face that names the
  problem and count it in `AnkiImportReport` as "imported with a rendering problem". Render
  `tts` as the field's text. Keep hard failures for size limits, duplicate identities and
  schema problems.
- **Verification & Risk Guardrail:** Unit cases in `backend/src/learning/anki/template.rs` for
  `{{tts en_US:Front}}`, an unknown field and an unclosed section; an import case in
  `backend/src/learning/anki/apkg/tests.rs` asserting the other cards of the package are stored.
  `cargo test --locked -p neondojo --lib learning::anki`. Size limits and rollback of oversized
  packages (`docs/reference/study.md:90`) must not change.
- **Cross-check and status on `main`:** Not assessed in Phase 2 (availability, not a trust boundary); stands as filed. Cited files are identical on `main`.

#### [NDB-04] A third-party Anki package is rendered and stored in one writer transaction, up to 1 GiB of media included

- **Severity / Effort / Pillar / Verification:** `P2` · `M` · `Performance` · `[Plausible-Needs-Run]`
- **Evidence:**
  - `backend/src/learning/anki/native_package.rs:164-203` reads every media file into memory
    (budget `MAX_PACKAGE_BYTES` = 1 GiB, `:183`).
  - `backend/src/learning/anki/sqlite.rs:599-637` then runs one
    `write_with(Priority::Background, …)` closure that saves notes and note types (`:602`),
    scheduling rows (`:604`), all media blobs (`:620-626`), renders every card from its
    template (`publish_cards`, `:627`, CPU-bound regex and template work at `:401-418`) and
    applies scheduling (`:629`).
  - One closure is one `BEGIN IMMEDIATE` transaction on the single writer thread
    (`backend/src/sqlite_store/mod.rs:732-757`), so every other write waits until it commits.
    `Priority::Background` only orders queued jobs; it cannot interrupt a running one.
  - `backend/AGENTS.md` ("Writes and reads") requires parsing and slow work between closures.
  - Realistic input: the local corpus `assets/anki decks/` (main checkout, git-ignored) holds a
    657,560,472-byte package; CHANGELOG line 27 advertises "decks with hundreds of megabytes of
    media … in one pass".
  - Not measured. I could not run the import.
- **Impact:** While a large package imports, card ratings, note saves, play-turn persistence and
  job checkpoints queue behind one transaction that writes hundreds of megabytes with
  `synchronous=FULL`. The duration is unknown; small backgammon decks are unaffected.
- **Recommendation:** Keep the card and note publication atomic, but move bulk work out of it:
  commit media in bounded batches before the card transaction (rows are keyed by
  `(package, name)` and already `ON CONFLICT DO NOTHING`; delete them if the import fails), and
  render faces on the blocking pool from a read snapshot, then publish in a short transaction
  that re-checks the conflict plan.
- **Verification & Risk Guardrail:** Measurement on a disposable library:
  import `assets/anki decks/Rainer's Personal Checker Play Deck.apkg` through
  `BackendFacade` in an `#[ignore]` test next to `learning/search/measurements.rs:300`, with a
  concurrent task timing a small `Store::write`; report the longest writer wait and the
  transaction time. After a fix, the same test must show bounded writer waits, and a failed
  import must leave no `anki_media`, `anki_notes` or `learning_cards` rows of that package.
- **Cross-check and status on `main`:** Not assessed in Phase 2; remains `[Plausible-Needs-Run]`. Cited files are identical on `main`.

**Verified healthy / do not churn**

1. **Rules crate.** Bar entry, hits, bear-off with higher-die and maximum-dice rules, forced
   pass and the final bear-off case are implemented compactly and tested
   (`crates/neondojo-rules/src/backgammon/rules.rs:4-30`, `:75-119`, `:171-192`, tests
   `:424-496`). GNUbg ID codecs are checked against GNUbg 1.08.003 reference IDs and reject
   non-canonical keys (`ids.rs:131-185`, `:240-246`). Cube outcome helpers cover both
   perspectives and ties (`cube.rs:16-52`).
2. **Match-file parsers are bounded and panic-free.** XG: 32 MiB file, 64 MiB inflate with exact
   size and trailing-byte checks, CRCs, overlap checks (`backend/src/import/xg/container.rs:66-86`,
   `:104-216`). SGF: 32 MiB, 100,000 nodes, 1 MiB property, nesting 64
   (`import/sgf/parser.rs:6-8`, `:94-104`). BGF: 16 MiB file, 64 MiB decoded, 200,000 records
   (`import/bgf.rs:12-14`, `:116-120`). OGXM: 16 MiB, 4,096 sections, canonical varints
   (`import/ogxm/wire.rs:43-125`). Path import: regular file, 32 MiB (`api/matches.rs:17`,
   `:115-130`). Non-test `unwrap()`/`expect()` in my scope are regex constants and guarded
   cases (for example `import/mat/gnubg.rs:102-106`).
3. **Foreign SQLite and package handling.** `untrusted_sqlite::open` uses `immutable=1`,
   read-only, `TRUSTED_SCHEMA` off, `DEFENSIVE` on (`backend/src/untrusted_sqlite.rs:17-37`,
   `:68-73`); every foreign table is checked with `is_regular_table`. Anki collections are
   copied to a temp file with a zstd window and size limit
   (`learning/anki/collection_file.rs:49-91`); archive sizes are counted by decompressing
   (`flashcards.rs:163-186`); media names reject separators and control characters
   (`learning/anki/mod.rs:44-51`). No backend code writes a ZIP member under its own name.
4. **`.ndeck` import.** Exact schema comparison against a clean in-memory definition, foreign
   key check, per-media SHA-256 and type check, decision validation and signature recomputation,
   snapshot-scoped package namespaces (`ndeck/tables.rs:328-390`, `ndeck/archive.rs:54-150`,
   `ndeck/merge.rs:101-141`, `:195-209`).
5. **Check versus Rate, and credentials.** Checking an answer writes only `review_sessions`
   (`learning/reviews/sqlite.rs:433-470`); only `rate` updates the FSRS schedule, idempotent by
   `request_id` (`:289-378`). The AI key is validated, never `Debug`-printed, passed to
   `/usr/bin/curl` on stdin with `--proto =https`, and logs carry only status codes
   (`match_assessment/openai.rs:56-95`, `:261-266`, `:311-372`). AnkiConnect is fixed to
   `127.0.0.1:8765`, bounded to 8 MiB and redacts the key from errors
   (`learning/anki/connect.rs:16,23,119-129,180-225`).

### 5.6 NeonDojo SQLite library and jobs (`backend/src/library/`, `sqlite_store/`, `jobs/`, backup and restore)

Reviewer scope name in the text below: `nd-sqlite-jobs`.

**Coverage limits.** Latency was not measured anywhere; only the claim query plan was. First-launch progress during a schema upgrade and the subscribers of benchmark, duel, assessment and Anki-sync broadcasts were not examined in Phase 2. Standalone storage, which this reviewer also read, was removed on `main` and is left out of the findings.

**Health scores**

- **Performance — 3.** Sound structure (one writer, snapshot readers, passive checkpoints off the writer, plan tests for the browse queries), but the worker's own statements are untested for plans (NDS-01), throwaway state is committed with a forced flush every 1–2 s (NDS-03), and cache sizes are 16 MiB / 8 MiB with no `mmap_size` on a 64 GB target (candidate 3). Nothing here is measured.
- **Modularity — 4.** `sqlite_store` (mechanism), `library` (schema, backup), per-area `*/sqlite.rs` (queries) are cleanly separated; `store/` is a 200-line remnant. Debt: about 60 comments in scope still explain the code by reference to the deleted PostgreSQL implementation, and Standalone carries restore-sanitizing code its schema cannot reach (candidate 6).
- **Clean Architecture — 4.** Callers reach storage only through `Store::read`/`write` closures; no transaction spans an `.await`. One point off for guidance and code disagreeing on lanes and notifications (NDS-03).
- **Extensibility — 4.** A main-library schema change is one SQL file, one function and one array entry, guarded by fingerprint and upgrade tests. A Standalone change needs four coordinated edits (`backend/AGENTS.md`), and unbounded snapshots tax every future bump (NDS-02).
- **Correctness & Local Security — 4.** I found no data-loss or corruption path in the write, upgrade, restore or lease code. Deductions are for the snapshot growth (NDS-02) and the low-probability restore edge (candidate 5).
- **UX/UI — not applicable to this scope.** The only user-visible storage effects are first-launch time after a schema bump and stale progress rows after a dropped notification.

**Prior review delta**

Baseline: `docs/reviews/2026-12-02-review.md` (written at 2.0.0, PostgreSQL backend).

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| **P1-2** Quitting the app uses up a job's retry attempts | **Resolved** (small residue) | On stop the worker aborts its tasks and releases its own leases to `queued` with `attempts = max(attempts - 1, 0)`: `backend/src/jobs.rs:215-240`, `backend/src/jobs/sqlite.rs:402-442`. A committed match game checkpoint sets `attempts = 1`: `backend/src/match_jobs/sqlite.rs:434`, mirrored in memory at `backend/src/match_jobs.rs:111-112`. A library that opens requeues every running job at once instead of waiting 120 s: `backend/src/runtime.rs:106`, `jobs/sqlite.rs:347-351`. The desktop waits for the shutdown (5 s budget) before quitting: `crates/neondojo-desktop/src/exit_guard.rs:145-158`, `app_context.rs:761-773`. Residue: an ungraceful end (crash, force quit, release write timing out behind a long write, `jobs.rs:221`) still costs one attempt, because `recover_expired_in` requeues without decrementing (`jobs/sqlite.rs:305-308`), and rollout / position / dice jobs never reset `attempts`. Three ungraceful ends of one rollout fail it. I consider that the intended poison-job limit, not a finding. Issue #437 (closed) covers the checkpoint reset. |
| **P2-6** A restore can report failure after it committed (cube-rule backfill after `tx.commit()`) | **Obsolete** | `database_backup/restore.rs` and the backfill are gone. A restore now stages a validated copy as a new generation, switches a selector file and swaps the open store: `backend/src/library/backup.rs:298-368`, `backend/src/library/mod.rs:332-414`, `backend/src/database_backup.rs:261-306, 402-441`. No post-commit step can fail the call except the edge listed under "Cross-check candidates" (item 5). |
| P2-6 as the mission words it: host-path preservation on restore | **Resolved** | Destination GNUbg path, thread counts, opening-book paths, benchmark machine id are kept; executable paths in `play_sessions` (GNUbg, PureTD home, BGBlitz home) and `engine_match_runs` are rebound to the destination host: `library/backup.rs:836-975`. Queued/running jobs, assessments, benchmarks, duels and Anki auto-sync are retired: `library/backup.rs:1020-1083`. Host settings are re-applied immediately before activation: `library/mod.rs:354`, `backup.rs:373-389`. Issues #592, #265, #434 (all closed) match the code. |
| **P3-1** Matches without `max_cube_value` from before migration 0104 | **Obsolete** | The migration chain is gone; `max_cube_value` is a v1 column (`library/schema_v1.sql:805`) written by every import (`store/matches/sqlite.rs:208-232`). |
| **P3-2** Deleting or clearing a database runs one retention query per match | **Resolved** | Only matches that are sources of saved positions are preserved, found in one set query, then one `DELETE FROM matches WHERE database_id = ?1`: `backend/src/databases/sqlite.rs:163-169`. (Still one transaction; see candidates, item 4.) |
| **P3-10** Starting a second backend fails a live benchmark in the other process | **Obsolete** | A library has one owning process (`backend/src/sqlite_store/lock.rs:1-70`, `library/mod.rs:488-505`); `benchmarks/sqlite.rs:339-352` documents that the lock makes the open-time failure safe. |
| **P3-11** Library batch actions stop at the first database error after earlier items committed | **Resolved (by design)** | The batch still commits per match, but now reports committed items and marks the rest `skipped`, with a comment stating the contract: `backend/src/databases/routes.rs:123-166`. |
| **P3-13** Startup cube-rule recovery re-parses sources on every start | **Obsolete** | `backend/src/schema_migrations.rs` no longer exists; `open_storage` runs only the three `recover_interrupted` writes (`runtime.rs:99-110`). |
| P2-8 (quit gives the backend 200 ms) — owned by `nd-desktop-arch`, relevant to lease recovery | **Resolved as far as my scope needs it** | `exit_guard::quit` hides the app and awaits `shutdown_core_runtime` before quitting; the 200 ms `on_app_quit` hook is only a fallback: `crates/neondojo-desktop/src/exit_guard.rs:145-165`, `lib.rs:92-116`. |

**PR #600 review points in this scope**

| Point | Status at `f1b9a996` | Evidence |
| --- | --- | --- |
| No backup (or other recovery path) before an in-place schema upgrade | **Resolved** by `227a279f` (2026-12-07). | `Library::open_with` passes a hook (`library/mod.rs:275-282`); `writer_for_open` calls it only when the file is at version 1..latest-1, after the identity and object checks and before any pragma or step (`sqlite_store/mod.rs:343-347`); the hook copies the library with SQLite's backup API including committed WAL frames, converts the copy to rollback-journal mode, validates schema, runs `integrity_check` and `foreign_key_check`, fsyncs and renames without clobbering to `NeonDojo-before-v{from}-to-v{to}-{uuid}.neondojo-sqlite` beside the library (`library/backup.rs:131-153, 580-609`). A failed snapshot aborts the open. The upgrade itself is one `IMMEDIATE` transaction that sets `user_version` last (`sqlite_store/mod.rs:357-379`). Tested for the v1 path including restoring the snapshot: `library/tests.rs:324-369`. The snapshots are never pruned — see NDS-02. Paths that skip the hook: `library::open` (`mod.rs:203-205`, tests and tools) and `Store::replace` (`sqlite_store/mod.rs:698-699`), where the staged copy was already upgraded at `library/backup.rs:356` and the user's backup file stays untouched. |
| `latest_unreleased` / schema-step handling safe for released versions | **Safe.** | For the main library the object fingerprint is checked regardless of the flag: before use at the file's own version (`sqlite_store/mod.rs:336-341`, the `application_id == library::APPLICATION_ID` arm) and again after the steps, before `user_version` is written (`mod.rs:371-376`). The same check gates backups (`mod.rs:424-430`). For the main library the flag therefore only selects the error text (`OtherDraft` vs `SchemaMismatch`, `mod.rs:484-490`). Steps 1–11 are byte-identical to the tagged releases (see Discovery). Upgrade tests cover every starting version 1–10 (`library/tests.rs:210-273`) and 11 → 12 (`library/tests.rs:80-135`). One thing to know: step 12 is on main but in no tag, and `false` already declares it frozen. Any edit to `schema_v12.sql` or `version_12` before the next release will refuse every library that a main build already upgraded ("The library schema is incomplete or invalid … Restore a compatible backup"), and the pre-upgrade snapshot is then the recovery path. |

**Findings**

#### [NDS-01] Job claims cannot use `jobs_active_claim`: every claim scans `jobs` twice inside a write transaction

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Performance` · `[Measured]` for the query plan, `[Plausible-Needs-Run]` for latency (raise to `P1` only if the plan below is confirmed *and* a timing on a library with 10k+ jobs shows tens of milliseconds per claim)
- **Evidence:** The index is `CREATE INDEX jobs_active_claim ON jobs (status, created_at) WHERE status IN ('queued', 'running')` (`backend/src/library/schema_v1.sql:584`). The claim selects with `WHERE status = 'queued' AND kind IN (…) ORDER BY created_at, id LIMIT 1` (`backend/src/jobs/sqlite.rs:371-375`, `CLAIMABLE` at `:48`), and lease recovery in the same write updates `WHERE status = 'running' AND (…)` (`jobs/sqlite.rs:305-322`). SQLite uses a partial index only when a term of the query's WHERE is the same expression as the index's predicate, or matches one arm of an `OR` predicate, or the predicate is `x IS NOT NULL`; `status = 'queued'` is neither the expression `status IN ('queued','running')` nor an `OR` arm, so the planner cannot prove the implication (SQLite partial-index rules, "Queries Using Partial Indexes"). No other index leads with `status` (`schema_v1.sql:584-599`), so I expect `SCAN jobs` plus a temp B-tree for the order, twice per claim. I am about 85 % sure of this from the documented rule; I did not run it. Consumers: `claim` runs on the single writer thread inside `BEGIN IMMEDIATE` (`sqlite_store/mod.rs:742-776`), in the Foreground lane (`jobs/sqlite.rs:364-365`), whenever a slot is free: every 5 s when idle (`jobs.rs:212`), on every wake, and after every finished job (`jobs.rs:204`, then `fill` → `claim_keeping`, `jobs.rs:305-316`). Finished jobs stay in `jobs`; rows are deleted only when the user deletes an analysis (`analysis_catalog/sqlite.rs:214, 534`), so the table grows with the library (one row per match analysis per engine and depth, plus every position analysis and rollout). The same shape exists for AI assessments: `match_assessments_queue … WHERE status IN ('queued', 'running')` (`schema_v1.sql:713`) against `status = 'queued'` / `status = 'running'` (`match_assessment/sqlite.rs:109-120`); that table is small. No existing test checks this plan (the `EXPLAIN QUERY PLAN` tests are in `library/browse_tests.rs:329`, `positions_tests.rs:36`, `notes_tests.rs:94`, `players_tests.rs:161`, `recurring_mistakes/sqlite.rs:1108`, `similar_positions/sqlite/tests.rs:72`). No matching issue in the issue-tracker snapshot (the 184 most recent issues).
- **Impact:** Cost per claim grows with the total number of jobs ever run, not with the queue. A batch of N queued match analyses pays N claims × 2 scans, so the batch is quadratic in N, and each scan holds the only writer, so a note save or a study rating waits for it. With a 16 MiB writer cache (`sqlite_store/mod.rs:354`) a `jobs` table of tens of MB is re-read from the OS cache on each claim. Size of the effect is unmeasured; with a few thousand jobs it is probably a few milliseconds.
- **Recommendation:** Keep schema v1 as is. Add the index predicate verbatim to both statements so the existing index qualifies: `WHERE status IN ('queued', 'running') AND status = 'queued' AND kind IN (…)` and `WHERE status IN ('queued', 'running') AND status = 'running' AND (…)`. Same for the two `match_assessments` statements. No new schema step, no new index.
- **Verification & Risk Guardrail:** Coordinator, on a throwaway database (the plan depends only on the predicate, so a reduced table is enough; the full `schema_v1.sql` needs the registered `nd_*` functions and will not load in the `sqlite3` shell):
  ```sql
  CREATE TABLE jobs (id BLOB PRIMARY KEY NOT NULL, kind TEXT NOT NULL, status TEXT NOT NULL,
    lease_token BLOB, lease_until INTEGER, created_at INTEGER NOT NULL, result TEXT) STRICT;
  CREATE INDEX jobs_active_claim ON jobs (status, created_at) WHERE status IN ('queued', 'running');
  EXPLAIN QUERY PLAN SELECT id FROM jobs WHERE status = 'queued'
    AND kind IN ('analysis','dice','match','rollout') ORDER BY created_at, id LIMIT 1;
  EXPLAIN QUERY PLAN UPDATE jobs SET lease_token = NULL WHERE status = 'running' AND lease_until < 1;
  EXPLAIN QUERY PLAN SELECT id FROM jobs WHERE status IN ('queued', 'running') AND status = 'queued'
    AND kind IN ('analysis','dice','match','rollout') ORDER BY created_at, id LIMIT 1;
  ```
  Expected: the first two say `SCAN jobs`, the third `SEARCH jobs USING INDEX jobs_active_claim (status=?)`. If the first already says `SEARCH … jobs_active_claim`, drop this finding. After the change, add the plan assertion beside `library/jobs_tests.rs` and run `cargo test -p neondojo --lib library::jobs_tests jobs::`; claim order (`created_at, id`) and the fencing on `(id, lease_token, status)` must not change.
- **Cross-check and status on `main`:** **Plan measured by the coordinator.** On an in-memory SQLite 3.53.1 with the `jobs` columns involved and the `jobs_active_claim` partial index, `EXPLAIN QUERY PLAN` gives `SCAN jobs` plus `USE TEMP B-TREE FOR ORDER BY` for the claim select and `SCAN jobs` for the lease update; with the index predicate repeated in the query it gives `SEARCH jobs USING INDEX jobs_active_claim (status=?)`. The app bundles SQLite 3.51.3, so repeat this on a disposable library. Latency on a large job history is still unmeasured; it stays P2 until a timing says otherwise. Cited files are identical on `main`.

#### [NDS-02] Pre-upgrade library snapshots are never pruned, and a failing upgrade writes a new full copy on every launch

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `Correctness` (user data / disk) · `[Confirmed-Code]`
- **Evidence:** `snapshot_before_upgrade` writes `NeonDojo-before-v{from}-to-v{to}-{Uuid::new_v4()}.neondojo-sqlite` into the library's folder (`backend/src/library/backup.rs:131-153`). `rg -n 'before-v|snapshot_before_upgrade|NeonDojo-before'` over the repo finds only this writer, its caller (`library/mod.rs:280`) and docs; nothing lists, counts or removes these files. `prune_generations` looks only inside `<root>.generations/` (`backup.rs:508-548`). The hook runs before the upgrade transaction (`sqlite_store/mod.rs:343-347` vs `:357-379`), and the name contains a fresh UUID, so when a step later fails (`mod.rs:369`), the transaction rolls back, the file stays at the old version, and the next launch snapshots again. `MAX_BACKUP_BYTES` (16 GiB, `backup.rs:51`) is not applied on this path and there is no free-space check; each snapshot also pays a full copy, `integrity_check`, `foreign_key_check` and a `fullfsync` (`backup.rs:580-609, 679-689`) before the app can open. Release cadence makes this concrete: 2.0.1 shipped v10 on 2026-12-08, 2.1.0 shipped v11 on 2026-12-09, v12 is on main on 2026-12-10 — three full copies of a library in three days for a user who installs each build. The user-facing docs describe the snapshot but not its removal (`docs/reference/library.md:24`, `CHANGELOG.md:30`). Related closed issue #621 ("Restores leave stale full library copies…") is about restore generations, not these snapshots; no issue covers them.
- **Impact:** Disk use beside the library grows by one library size per schema bump, silently, in `~/Library/Application Support`. With a failing step it grows by one library size per launch attempt until the volume is full, at which point the snapshot fails and the error the user sees is about the backup, not the migration. First launch after each update is slower by a full copy plus integrity check.
- **Recommendation:** Name the snapshot deterministically per `(from, to)` (no UUID) and reuse an existing valid one for the same pair instead of writing another; keep the newest N (for example 2) `NeonDojo-before-v*` files when an upgrade commits and delete older ones in the same `spawn_blocking` step that already prunes generations (`library/mod.rs:263-268`). Say in `docs/reference/library.md` which files may be deleted by hand.
- **Verification & Risk Guardrail:** Extend `library::tests::previous_versions_upgrade_without_changing_reviewed_cards_or_anki_notes` (`library/tests.rs:324-340` already counts `.neondojo-sqlite` files): (1) open a v10 fixture twice with a schema whose last step returns `Err` and assert one snapshot, not two; (2) upgrade 10 → 11 → 12 and assert the retained count. `cargo test -p neondojo --lib library::tests`. Guardrail: never delete a snapshot before the upgrade it protects has committed, and keep "the upgrade stops if the snapshot cannot be written".
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed. `backend/src/library/backup.rs` is identical on `main`.

#### [NDS-03] The two store conventions `backend/AGENTS.md` prescribes — Background lane for import and worker commits, `after_commit` for notifications — are not what the code does

- **Severity / Effort / Pillar / Verification:** `P2` · `M` · `Architecture` (with a Performance side) · `[Confirmed-Code]` for the flow; the latency cost is unmeasured
- **Evidence:** `backend/AGENTS.md` ("Main-app SQLite store"): "Use `Priority::Background` for import and worker commits so edits overtake them" and "Publish notifications from `WriteTx::after_commit`".
  - *Lanes.* `rg 'Priority::Background'` finds five production callers: `learning/anki/ndeck/mod.rs:56`, `learning/anki/sqlite.rs:599`, `library/standalone_import.rs:210, 250, 261`. Match import commits in the Foreground lane (`store/matches/sqlite.rs:149-151`), as does every job-worker write: claim (`jobs/sqlite.rs:364-365`), lease renewal (`:489-491`), progress (`:501-503`), finish (`:455-456`), match checkpoint (`match_jobs/sqlite.rs:372-374`), duel and benchmark lease renewal (`worker_lease.rs:50-51`). The writer serves the Foreground queue first and FIFO within it (`sqlite_store/mod.rs:559-565`), so a user edit queues behind these.
  - *Durable commits for throwaway state.* Every commit is `synchronous=FULL` with `fullfsync=ON` (`sqlite_store/mod.rs:353-356`). A running match analysis writes its elapsed-time sample every 2 s per job (`match_jobs.rs:98-104` → `analysis_timing.rs:196-212` → `match_jobs/sqlite.rs:311-338`); a running duel renews a 30 s lease every 1 s and a benchmark at most every 1 s (`worker_lease.rs:7-8, 18-23, 82-106`); the analysis heartbeat is every 20 s for a 120 s lease (`jobs.rs:18-21`). None of this state needs to survive a crash: the process owns the library (`sqlite_store/lock.rs`), and `open_storage` resets all of it on the next open (`runtime.rs:106-108`, `jobs/sqlite.rs:171-178`).
  - *Notifications.* `WriteTx::after_commit` (`sqlite_store/mod.rs:83-85`) has no production caller; `rg after_commit backend crates` finds only the definition and tests (`sqlite_store/tests.rs:306-345`, `library/tests.rs:872-884`). All publishers call `state.notify_*` after `Store::write(...).await` returns, on the caller's task: for example `jobs.rs:145-153`, `:373-378`, `:396-410`, `:582-587`; the channels are plain broadcasts (`api.rs:160-208`, `job_events.rs:21-57`). That ordering never exposes an uncommitted change, but a caller dropped between the commit and the `notify` (an aborted job task at shutdown, a UI task dropped when a view closes) publishes nothing. Job streams recover within 10 s (`job_events.rs:7, 59-65`); the benchmark, duel, assessment and Anki-sync channels have no recheck in the files I read.
- **Impact:** The documented rule tells an author where to put a new write and where to publish; following the surrounding code gives the opposite. Concretely: with four parallel analyses the writer performs about two forced-flush commits per second for time samples alone, all ahead of nothing in particular but in the same lane as edits, so the "edits overtake imports and workers" guarantee holds only against Anki and Standalone imports. A folder import of thousands of matches shares the edit lane. Lost notifications show up as a stale progress or status row for up to 10 s (jobs) or until the next event (other channels).
- **Recommendation:** Pick one and make code and guidance agree. Preferred: (1) pass `Priority::Background` in `insert_match_import`, the job-worker writes and `worker_lease::renew_library`; keep `cancel`, `create_position_job` and user-triggered transitions Foreground. (2) Stop persisting the 2 s time sample: `match_analysis_timing.active_started_at` is already stored (`match_jobs/sqlite.rs:292-308`), so readers can compute elapsed time from it, or the worker can hold the sample in memory, since no other process can read the library. Lengthen duel/benchmark renewal to the analysis ratio (for example every 5 s for 30 s). (3) Either move the job/benchmark/duel notifications into `tx.after_commit(...)` so the writer thread publishes them regardless of the caller, or delete `after_commit` and its tests and correct `backend/AGENTS.md`. Do not relax `synchronous=FULL`/`fullfsync=ON`.
- **Verification & Risk Guardrail:** `cargo test -p neondojo --lib sqlite_store:: jobs:: match_jobs:: library::jobs_tests` and `cargo test --locked -p neondojo --test library_facade`. Add one test that queues ten Background writes and one Foreground write and asserts the Foreground one commits second (the pattern exists in `sqlite_store/tests.rs`). For (2) keep the remaining-time estimate's behavior in `analysis_timing` tests. Guardrail: lease fencing must still be by `(id, lease_token, status = 'running')` in the same transaction as each write (`match_jobs/sqlite.rs:226-234`); a Background renewal that waits is safe because a claim never recovers a lease whose token a live task owns (`jobs/sqlite.rs:320-321`, `jobs.rs:313`).
- **Cross-check and status on `main`:** Not separately falsified. The desktop-to-store trace touched it (imports and worker commits share the Foreground lane) and found nothing that contradicts it. Cited files are identical on `main`.

**Verified healthy / do not churn**

1. **`Store::write` transaction discipline.** Each write is a closure on the one writer thread inside `transaction_with_behavior(Immediate)`; it commits on `Ok`, rolls back on `Err`, on a panic (`catch_unwind`, then `ROLLBACK` if the connection is not in autocommit) and when the caller has gone (`reply.is_closed()` checked before the transaction and again before commit): `backend/src/sqlite_store/mod.rs:742-776`, `:576-582`. Reads are one snapshot each on a pool of four read-only connections, off the async threads, and a dropped caller interrupts the query: `mod.rs:797-854`, `:606-614`.
2. **Schema identity and upgrade.** Foreign or newer files are refused before any pragma writes to them (`mod.rs:314-333`); the object fingerprint is compared against what the steps build, for released versions too (`:336-341`, `:436-492`); the upgrade is one transaction that re-reads the identity and writes `user_version` last (`:357-379`); a snapshot precedes it (`library/mod.rs:275-282`). Tests: `sqlite_store/tests.rs:87, 170`, `library/tests.rs:80, 210`. Steps 1–11 match the release tags byte for byte.
3. **Job lease fencing and recovery.** Every transition is conditional on `(id, lease_token, status = 'running')` in the same write (`jobs/sqlite.rs:426, 462, 494, 507`; `match_jobs/sqlite.rs:226-234`); a claim never recovers a lease whose token a live task of this worker holds (`jobs/sqlite.rs:320-321`, `jobs.rs:311-314`); shutdown releases leases with the attempt refunded (`jobs.rs:215-240`); a game checkpoint writes decisions, summary, timing, progress and event in one transaction and resets attempts (`match_jobs/sqlite.rs:372-448`); open-time recovery is immediate because the file lock proves the previous owner is gone (`runtime.rs:105-108`). Tests: `runtime.rs:447-575`, `jobs_tests.rs`, `library/jobs_tests.rs`.
4. **Restore as a staged generation.** Size and header checks, immutable hardened open, schema validation, copy through the backup API, `integrity_check` + `foreign_key_check`, sanitizing (host paths, engine executable paths, running work, derived tables), `wal_checkpoint(TRUNCATE)`, fsync of file and directories, atomic selector rename, rollback of the selector if the store swap fails, and admission control that refuses while benchmarks, duels, assessments or Anki syncs run: `library/backup.rs:298-368, 432-449, 820-1083`, `library/mod.rs:332-414`, `database_backup.rs:261-306`. Tests: `library/backup_tests.rs` (950 lines).
5. **Single-owner library.** POSIX record lock on `<library>.lock` plus an in-process registry, with the reason for `fcntl` over `flock` written down; network volumes refused via `statfs`/`MNT_LOCAL`: `sqlite_store/lock.rs:1-70`, `library/mod.rs:488-530`. Every connection sets `trusted_schema=OFF` (`sqlite_store/mod.rs:310, 501`; `untrusted_sqlite.rs:68-73`).

### 5.7 NeonDojo desktop architecture (`crates/neondojo-desktop/`: shell, bridge, exit guard, WebKit surface, packaging)

Reviewer scope name in the text below: `nd-desktop-arch`.

**Coverage limits.** Nothing was launched, so no frame timing, no WKWebView network capture and no packaged-app check. `shell.rs` changed on `main` (footer engine switch, new palettes); the routing this section cites is still there, at shifted lines.

**Health scores**

| Pillar | Score | Justification |
| --- | --- | --- |
| Performance (UI-thread responsiveness) | 4 | No blocking disk/SQLite on the main thread found; decoding, folder walks and state writes are off-thread. Not measured. |
| Modularity | 3 | State is split into sub-entities, but `study/mod.rs` (4.3k production lines), `shell.rs` (3.8k) and `analysis/mod.rs` remain controllers that own every facade call; the exit flow is duplicated (NDD-04). |
| Clean Architecture | 4 | Typed facade through one bridge; WebKit confined to Anki cards. Cross-workspace invalidation is the weak point (NDD-02). |
| Extensibility | 3 | A new mutation or setting needs a hand-written shell route per receiver; a new bundled engine asset needs packager, archive gate and docs kept in step by hand (NDD-01). |
| Correctness & Security | 3 | Exit and WebKit boundaries are careful and tested; the release artifact has lacked an engine for three versions and nothing checks it (NDD-01). |
| UX/UI | n/a | Owned by `nd-ux-ui`; not scored here. |

**Prior review delta**

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| P1-1 NeonGammon workers restart on runtime switch | Resolved (desktop side); backend residue | `crates/neondojo-desktop/src/tokio_bridge.rs:89-93` builds one multi-thread runtime; `:156,:169` spawn on that handle; no `LocalPoolHandle`/`spawn_pinned` anywhere. NeonGammon is now in-process (`backend/src/engines/native.rs:46-66`). `backend/src/engines/process.rs:143-200` still keys cached workers by `runtime_id` and keeps `reap_other_runtime`; with one runtime that branch cannot fire. Not in my scope to judge further. |
| P1-4 Unsaved notes lost on quit / close | Resolved | `lib.rs:61-67` routes `Quit` through the guard; `shell.rs:688-723` and `:745-750` consult `unsaved_note_count`; Save / Don't Save / Cancel at `shell.rs:840-925`; Standalone editor at `decision_review.rs:520-577`; external restore keeps drafts as `recovered_notes` (`shell.rs:1359-1375`, prompt at `:929-959`). Tests: `shell.rs:3936`, `:4017`, `decision_review.rs:1140`, `:1206`. |
| P2-2 Settings Apply loses saved steps; busy flag stuck | Resolved (code structure; not run) | `settings/mod.rs:159-165` partial-progress outcome; `:972-990` join error clears the busy flag; `:997-1022` rebases profile and host drafts per successful step. |
| P2-3 Failed match load shows nothing, no retry | Resolved | `workspaces/analysis/mod.rs:597-599` (a match without a summary is reopened), `:614` `match_load_failure`, NotFound handling at `:830`, `:1259`. |
| P2-4 Library changes don't reach Analysis | Resolved for Analysis; other workspaces still unreached | `events.rs:66` `LibraryMutated { changed }`; `workspaces/library/mod.rs:823`; `shell.rs:1691-1698` → `analysis/mod.rs:778-793`. Positions/Players/Study get no event (NDD-02). |
| P2-5 Import Folder walks on the UI thread | Resolved | `workspaces/library/mod.rs:522-530` uses `collect_match_files_in_background` (`ui/drop_zone.rs:198-203`); Standalone uses `spawn_blocking` (`decision_review/library.rs:386-391`). Residual synchronous call at `analysis/mod.rs:3721` is a files-only picker (`directories: false`, `:3713`). |
| P2-8 200 ms shutdown truncation | Resolved; one unguarded path | `exit_guard.rs:150-166`, `:213-231` await the backend before `cx.quit()`; `app_context.rs:761-775` 5 s budget. Quit while the backend is still `Connecting` skips this (NDD-04). |
| P2-9 "Analyze unrated matches" scans 2,000 newest | Resolved | `workspaces/players/mod.rs:565-600` calls `facade.unrated_match_ids(player_id, virtual_profile)` (`:578`). |
| P3-5 (Study "More" flag stuck) | Resolved for reports | `workspaces/study/mod.rs:3222-3226` clears `loading`/`loading_more` on every completion. Other P3-5/P3-6 sub-items not re-verified. |

**Findings**

#### [NDD-01] Published releases 2.3.0, 2.4.0 and 2.4.1 ship without PureTD's networks and bearoff table; no script in the repository bundles them

- **Severity / Effort / Pillar / Verification:** `P1` · `S` · `Correctness (packaging)` · `[Measured]` for 2.3.0 (archive listed), size-based for 2.4.0 and 2.4.1
- **Evidence:**
  - `tools/package_macos_app.sh:261-268` copies the logo and the NeonGammon models and bearoff database only. `rg -i puretd` over `tools/*.sh` and `tools/test_package_macos_app.py` finds only a formatting comment (`tools/verify_local.sh:236`). `archive_release` (`tools/verify_local.sh:209-232`) zips whatever the packager produced and checks signature, architecture and SQLite version, not engine assets. `git log --all -S'puretd' -- tools/package_macos_app.sh tools/build_local_desktop.sh tools/verify_local.sh` returns nothing, so no committed revision ever had the step.
  - Published assets (`gh release view`, nothing downloaded): the app ZIPs of `v2.0.1`, `v2.1.0` and `v2.2.0` are about 141.4–141.5 MB (`v2.0.1`: 141,448,687 bytes) and come with `ENGINE-SOURCES` and `THIRD-PARTY-NOTICES.txt`. `v2.3.0` is 37,875,490 bytes, `v2.4.0` is 39,065,744 bytes and `v2.4.1` is 39,085,963 bytes (the last two published 2026-12-10); none of the three has the notices files attached.
  - Archive contents (`unzip -l`, nothing extracted): the local `target/local-release/2.0.1-f30295c5c411/NeonDojo-2.0.1-…-arm64.zip` has `Resources/puretd/{LICENSE,cubeful_money_512_512_256_256.bin,cubeless_prob5_512_512_256_256.bin,bg_bearoff_c.bin}` (89 files, 273 MB unpacked). The local 2.3.0 ZIP, identical in size to the published one, has no `Resources/puretd` entry and 52 `neongammon` entries. The local 2.1.0 and 2.2.0 ZIPs under `target/worktrees/verify-local/` also lack PureTD but are 37.85 and 37.86 MB, so they are not the archives that were published. The Phase 1 title, "Releases 2.1.0–2.3.0", was wrong on that point.
  - The 2.0.1–2.2.0 bundles were therefore produced with a step that is not in the repository.
  - Runtime lookup: `backend/src/engines/puretd.rs:78-105` tries `NEONDOJO_PURETD_HOME`, then `Contents/Resources/puretd`, then walks the ancestors of `env!("CARGO_MANIFEST_DIR")` for `local-data/puretd` and `puretd/local-exports`. The last two are compile-time absolute paths of the build checkout.
  - The documentation says the opposite: `CHANGELOG.md:26`, `README.md:36` ("Release bundles include its two production networks and `bg_bearoff_c.bin`"), `docs/reference/settings.md:78`.
  - No issue in the tracker covers this (#317, "remove embedded build-host path", is closed and concerned `.env` resolution).
- **Impact:** On any Mac other than the build host, PureTD is unavailable in 2.3.0, 2.4.0 and 2.4.1 although the README and handbook promise it. The app handles this correctly (PureTD is listed as unavailable, nothing is substituted), but gives no reason. On the build host PureTD works only because the binary reads the sibling PureTD checkout's `local-exports`, so the installed app evaluates with whatever the training repository last exported there: results before and after an export differ under the same "PureTD 0.1.2" label (jobs record a fingerprint and fail if files change mid-job, but not between jobs). The earlier releases are not reproducible from `main`, and the PureTD licence and third-party notices dropped out of the later ones.
- **Recommendation:** Add a PureTD step to `package_macos_app.sh` that mirrors the NeonGammon one: `--puretd-assets DIR` or `NEONDOJO_PURETD_HOME`, copy the three files named in `puretd.rs:51-53` plus the licence into `Contents/Resources/puretd`, and fail on an incomplete set. Make `archive_release` refuse a bundle that lacks `Resources/neongammon` or `Resources/puretd`, and generate `ENGINE-SOURCES` and `THIRD-PARTY-NOTICES.txt` there. Remove the `CARGO_MANIFEST_DIR` fallbacks from release builds (`puretd.rs:93-105`, `native.rs:60-65`; keep them under `cfg(debug_assertions)` or in tests) so a packaged app can use only its bundle or the explicit override. Show the probe error in the engine list. Decide whether to republish 2.4.1 or correct the README for the three affected releases.
- **Verification & Risk Guardrail:** Extend `tools/test_package_macos_app.py` (pattern at `:123-161`) with a PureTD bundling case and an incomplete-assets case; run `python3 -m unittest discover -s tools -p 'test_package_macos_app.py'`. After `tools/verify_local.sh --release`, `unzip -l target/local-release/*/NeonDojo-*-arm64.zip | rg 'Resources/puretd/'` must list four files, and the same listing must show no hit for `blitz|tachi|bebop` (BGBlitz weights must never ship). Launch the packaged app with a disposable library and `NEONDOJO_PURETD_HOME` unset on a path without the sibling checkout; About must list PureTD. Engine results are untouched, so no parity run is needed beyond the existing PureTD facade tests.
- **Cross-check and status on `main`:** Runtime side upheld, narrowed: with no assets the backend reports PureTD as `available: false`, refuses to select it and fails job creation at the probe; nothing falls back to another engine (`backend/src/settings.rs:701-708`, `:749-756`, `:624-636`, `:365-369`). Two small runtime gaps remain: the engine listing gives no reason (the probe error is logged at `debug` only) and the error text is developer wording. The coordinator corrected the release range (see Evidence) and extended it to 2.4.0 and 2.4.1; those two were judged by asset size and missing notices files, not by listing their contents. On `main` (`8747252e`) `git grep -i puretd` over `tools/package_macos_app.sh`, `tools/build_local_desktop.sh` and `tools/verify_local.sh` still finds only a formatting comment.

#### [NDD-02] Mounted workspaces keep session-long snapshots; library and settings changes reach only Library and Analysis

- **Severity / Effort / Pillar / Verification:** P2 · M · Architecture · [Confirmed-Code]
- **Evidence:**
  - Workspaces stay mounted while hidden (`shell.rs:1757` "preserving all mounted workspaces"). The only cross-workspace channel is `handle_workspace_event` (`shell.rs:1586-1716`): `LibraryMutated` goes to Library and Analysis (`:1691-1698`), `AnalysisJobChanged` and `AnnotationSaved` to Library (`:1682-1690`, `:1699-1703`), `PlaySwitchedToCompetition` to Analysis (`:1704-1708`). Nothing is sent to Positions, Players or Study.
  - Settings Apply propagates only play defaults, profile name and the board theme to Play/Analysis/Study (`shell.rs:1969-1996`); `AppliedSettingsEvent` (`settings/mod.rs:138-147`) carries no analysis settings.
  - Concrete stale state: `DecisionSearchView` loads players, databases and `error_thresholds` once (`positions/decision_search.rs:633-667`, guarded by `!self.initialized` at `:462`); the only assignments are the constructor (`:418`) and `:665-666`. The cached threshold is the default minimum equity loss of every query (`:700-703`, `:788-791`, `:1057`) and drives severity colours (`:1586`). So after changing **Error thresholds** in Settings, or creating a database in the Library, Decision search keeps the old values until the app restarts, and result rows for deleted matches stay listed.
  - The refresh policy differs per workspace: reload on becoming visible (`players/mod.rs:197-206`, `positions/saved_positions.rs:813-831`, Study Overview/Flashcards at `study/mod.rs:496-502`), load once (`decision_search.rs:462`, `similar_positions.rs:337-341`, Study reports only when empty at `study/mod.rs:788-792`), ad-hoc dirty flags (`study/mod.rs:157-158`, `:504-515`), or backend push (`library/job_watch.rs`).
- **Impact:** Decision search can silently query with a threshold the user has already changed, and lists point at matches that no longer exist (opening one lands in Analysis's load-failure state). Each new mutation needs a hand-written route through the shell; P2-4 was one such miss and was fixed for one receiver only.
- **Recommendation:** Give the shell one change signal instead of per-case events: a small `LibraryChange { matches: ChangedMatches, databases: bool, cards: bool, configuration_revision: Option<i64> }` that every mounted workspace receives through a single `on_library_change(&change, cx)` method. Hidden workspaces store it as "stale since" and reload on `set_visible(true)`; visible ones reload at once. This replaces `refresh_on_library_mutated`, the `*_dirty_while_hidden` flags, `AnnotationSaved`, `PlaySwitchedToCompetition` and the separate `LibraryMutated` arms. Feed it from the Settings-applied callback as well (configuration revision), and re-run `bootstrap_and_autosearch` in Decision search when it fires.
- **Verification & Risk Guardrail:** Headless GPUI tests in the style of `shell.rs:4100-4125`: (1) apply a configuration with a new `error_thresholds.error`, then assert `DecisionSearchView::error_thresholds()` (`decision_search.rs:479`) changed; (2) emit a match deletion from Library with Positions mounted and hidden, show Positions, assert a reload was issued. `cargo test --locked -p neondojo-desktop`. Keep Analysis's draft protection: `on_library_changed` must still go through the notes guard (`analysis/mod.rs:778-793`).
- **Cross-check and status on `main`:** Not separately falsified; the trace found nothing that contradicts it. `shell.rs` changed on `main` (140 lines added, 103 removed) but still routes `LibraryMutated` to the Library only (`shell.rs:1701` on `main`); `positions/decision_search.rs` and `events.rs` are identical.

#### [NDD-03] Anki card sandbox: script egress outside CSP's reach is unverified, and the scheme handler serves any card or package to any card

- **Severity / Effort / Pillar / Verification:** P3 · S · Security · [Plausible-Needs-Run]
- **Evidence (what is closed):** card documents carry `sandbox allow-scripts; default-src 'none'; form-action 'none'; img-src/media-src neondojo-anki: data:; style-src/script-src 'unsafe-inline'` plus a per-card `base-uri` (`anki_webview.rs:36`, `:240-250`), sent as a response header and a meta tag (`:412-430`, `:250`). Top-level navigation is allowed only to `neondojo-anki://card/{uuid}/{front|back}` (`:184-190`, `:646-663`); popups, dialogs and file panels are denied (`:682-737`); the data store is non-persistent (`:797-803`); the page is loaded through the custom scheme, never `loadFileURL`, so no `file://` read access is granted. Card HTML is **not** sanitized by design (scripts run); only JSON embedded in scripts is escaped (`xg2anki.rs:62-64`, `:91-99`, `backend/src/learning/anki/flashcards.rs:258-263`) and CSS is escaped for the style tag (`flashcards.rs:238-240`). Media types come from magic bytes/extension at import (`flashcards.rs:338-366`) and are served with `default-src 'none'; sandbox` and `nosniff` (`anki_webview.rs:39`, `:404-405`).
- **Evidence (what is open):**
  1. CSP does not govern WebRTC ICE (`RTCPeerConnection` with an attacker `stun:` URL) and, depending on the WebKit build, `<link rel="preconnect|dns-prefetch">`. The configuration sets no content rule list, no user script and no preference that removes these (`anki_webview.rs:792-811`). Whether WKWebView exposes them to a sandboxed custom-scheme document on this macOS was not run.
  2. The handler resolves any card UUID and any media namespace in the library, independent of the card on screen (`:498-503`, `:532-586`, `parse_anki_scheme_url` `:116-178`). The opaque origin and `connect-src` leave a card no way to read those responses, and UUIDs/package hashes are not guessable, so this is defence in depth only.
  3. One native message handler, `xg2ankiReview`, is installed on every Anki web view, not only XG2Anki cards (`:793`, `xg2anki.rs:155-168`). It accepts the string `"ans"` from the main frame of a card-front URL (`xg2anki.rs:138-149`) and can only reveal the answer of the visible front card (`anki_webview.rs:1029-1041`). No rating or data access is reachable.
- **Impact:** A third-party deck could plausibly signal an outside host each time one of its cards is shown (IP address, timing, anything typed into that card). It cannot read other cards, the library or local files. No library data is at risk on the evidence above.
- **Recommendation:** Add a `WKUserScript` at document start for all frames that deletes `RTCPeerConnection`, `webkitRTCPeerConnection` and `RTCDataChannel`, and compile a `WKContentRuleList` that blocks every `http(s)`/`ws(s)` load, so nothing depends on CSP coverage. Bind the handler to the current request: reject `Card` routes whose id is not the host's requested card and `Media` routes outside that card's package and its layers (`FaceState.current` already holds both, `xg2anki.rs:19-25`). Install `xg2ankiReview` only when `parts.xg2anki` is true, or keep it and document it.
- **Verification & Risk Guardrail:** A Swift probe beside `tools/verify_xg2anki_display.swift` that builds the same configuration, loads a card whose script opens an `RTCPeerConnection` to `stun:127.0.0.1:<port>` and inserts `<link rel="preconnect" href="http://127.0.0.1:<port>">`, and asserts a local UDP/TCP listener receives nothing. Add unit tests next to `anki_webview.rs:1434` for the route binding. Re-run `tools/verify_anki_occlusion_pixels.py`, `tools/verify_anki_audio.swift` and `tools/verify_xg2anki_display.py` so image occlusion, audio and XG2Anki cards still render.
- **Cross-check and status on `main`:** Upheld (P3, `[Plausible-Needs-Run]`): no content rule list, user script or sanitizer exists (`anki_webview.rs:792-803`). WebRTC and DNS-prefetch egress in WKWebView need a run with a network capture. On `main` the file differs only in test colour strings.

#### [NDD-04] The exit state machine is hand-copied in the shell and the Standalone reviewer, and quitting while the backend is still connecting skips the graceful shutdown

- **Severity / Effort / Pillar / Verification:** P3 · S · Modularity / Correctness · [Confirmed-Code]
- **Evidence:**
  - Duplicate flow: `shell.rs:688-743` + `:926-964` and `decision_review.rs:520-630` each keep `exit_prompt_intent` and `exit_confirmed`, and each re-implements `confirm_exit`, `cancel_exit`, `finish_exit`, the "a Quit arriving while a Close prompt is open must cancel the pending termination" rule (`shell.rs:694-699`, `decision_review.rs:527-532`) and the "view dropped → `cancel_quit()`" tail (`shell.rs:738-740`, `:831-833`, `:954-956`; `decision_review.rs:570-572`, `:612-614`).
  - Invariant carried by hand: every guard path that returns `false` for `ExitIntent::Quit` must later call `exit_guard::finish` or `exit_guard::cancel_quit` exactly once, or AppKit's `NSTerminateLater` (`exit_guard.rs:359-372`) stays unanswered and logout/restart hangs on NeonDojo. There are 7 such call sites in `shell.rs` and 6 in `decision_review.rs`.
  - `exit_confirmed` is set at `shell.rs:962` / `decision_review.rs:628` and never cleared; `can_close_or_quit` returns `true` on it before looking at unsaved notes (`shell.rs:713-715`). Harmless today because both apps are single-window and a confirmed exit always completes; it becomes a dropped-draft path the day a second guarded window exists (`exit_guard::finish` already re-asks "other windows", `:426-441`).
  - Connecting gap: `exit_guard::quit` takes the runtime with `take_runtime_for_shutdown` (`exit_guard.rs:157-160`), which returns `None` for `BackendConnectionState::Connecting` and resets it to `Idle` (`app_context.rs:686-691`). `quit_after(None, …)` then quits immediately (`exit_guard.rs:221-224`). The boot future is a non-abortable write (`shell.rs:1049-1059`) running `CoreRuntime::start` (`shell.rs:167-178`, `backend/src/runtime.rs:63-73`: library open, possible schema upgrade, interrupted-job recovery, GNUbg version probe, worker spawn). `can_close_or_quit` has no check for the connecting state (`shell.rs:694-715`).
- **Impact:** Two copies of a subtle AppKit protocol to keep in step. A ⌘Q confirmed during start-up (first open of a large library, or a schema upgrade) ends the process while the library is being opened or upgraded, without the 5-second shutdown that returns job leases. Whether that is fully safe depends on the upgrade and snapshot being atomic (section 5.6 found the upgrade to be one transaction, taken after a snapshot; this was not re-verified in Phase 2).
- **Recommendation:** Move the state into `exit_guard` as one `ExitFlow` value owned by each view: `begin(intent) -> Option<ExitTicket>`, where the ticket's `Drop` calls `cancel_quit()` for `Quit` unless `finish()` consumed it, and where a cancelled or fresh attempt clears the confirmed flag. Both views keep only their own "what is dirty and how to save it" step; the duplicated `confirm_exit`/`cancel_exit`/`finish_exit` and the `updated.is_err()` tails go away. In `exit_guard::quit`, when the connection is `Connecting`, hide the app and await the pending boot (then shut the new runtime down) instead of quitting at once; keep the 5 s cap.
- **Verification & Risk Guardrail:** Existing tests must stay green: `exit_guard.rs` tests, `shell.rs:3868-4015`, `decision_review.rs:1140-1260`. Add (1) a test that drops a view with a pending Quit prompt and asserts exactly one `reply_to_termination(false)` through `TEST_PLATFORM` (`exit_guard.rs:462-466`); (2) a test that calls `exit_guard::quit` while `DesktopAppContext` is `Connecting` and asserts the platform quit happens only after the boot task resolves. `cargo test --locked -p neondojo-desktop`.
- **Cross-check and status on `main`:** Confirmed as written at the snapshot (P3). On `main` the Standalone reviewer (`decision_review.rs`) is gone, so the duplication half of this finding is **obsolete there**; the single remaining copy in `shell.rs` could still move into `exit_guard`. The connecting-state gap remains: `exit_guard.rs` and `app_context.rs` are identical on `main`. See NDD-05 for two further quit-path gaps.

#### [NDD-05] The quit prompt does not know about a running import, and the lease release shares one 5-second budget with the whole shutdown

- **Severity / Effort / Pillar / Verification:** `P3` · `S` · `Correctness` · `[Confirmed-Code]` for the flow, `[Plausible-Needs-Run]` for how often the budget is exceeded
- **Evidence:**
  - `can_close_or_quit` (`crates/neondojo-desktop/src/shell.rs:688-727`) checks an open exit prompt, a busy settings modal, a library-change prompt, dirty settings and unsaved notes, and shows the count of active analysis jobs. It never reads `LibraryWorkspace::import_run`; `rg import_run crates/neondojo-desktop/src/shell.rs` finds nothing.
  - A folder import runs one facade call per file and reads its cancel flag between files (`workspaces/library/mod.rs:1224-1237`); the write task is not awaited at quit (`tokio_bridge.rs:160-171`).
  - The jobs worker releases its leases under its own 5-second timeout (`backend/src/jobs.rs:219-222`). The desktop wraps the entire `CoreRuntime::shutdown` in another 5-second timeout (`crates/neondojo-desktop/src/app_context.rs:761-775`): task abort and benchmark release run before the lease release; the other workers, background tasks, engine shutdown and library close run after it. The release is a write on the single writer, so it queues behind any commit in progress.
  - If `Arc::try_unwrap` fails, the quit only cancels the token (`app_context.rs:771-773`): no drain and no lease release. The desktop reviewer in Phase 1 found the `Arc` unique at quit; this was not re-verified.
  - Next launch: a job still `running` is requeued, or failed once `attempts >= 3`, with no refund on this path (`backend/src/jobs/sqlite.rs:302-351`). A match job resets its attempts at each game checkpoint (`backend/src/match_jobs/sqlite.rs:434`).
- **Impact:** Quitting during a folder import stops it between files with no message; re-importing reports the finished files as duplicates, so nothing is corrupted, but the user is not told the import is incomplete. If the outer timer fires before the leases are released, each affected job loses one of its three attempts at the next start, which is the 2026-12-02 P1-2 behaviour returning under load. Whether that happens in practice is not known.
- **Recommendation:** Include a running import in the quit prompt, next to the job count. Give the lease release its own budget ahead of the rest of the shutdown, or make the outer timeout cover only what follows it. When the runtime `Arc` is still shared at quit, log it and release the leases anyway.
- **Verification & Risk Guardrail:** Add a shell test beside `shell.rs:3868-4015` that asserts the exit prompt appears while `import_run` is active. Add a backend test in which the writer is busy for longer than the shutdown budget and assert that the job's `attempts` is unchanged after reopening. `cargo test --locked -p neondojo-desktop` and `cargo test --locked -p neondojo --test library_facade`.
- **Cross-check and status on `main`:** New in Phase 2, from the desktop-to-store trace; the coordinator confirmed both timeouts and the missing import check. `exit_guard.rs`, `app_context.rs` and `backend/src/jobs.rs` are identical on `main`; `shell.rs` changed but was not re-read for this item.

**Verified healthy / do not churn**

1. **Tokio bridge.** One runtime, abort-on-drop reads, non-abortable writes, no `block_on` or `rusqlite` on the GPUI thread in production code (`tokio_bridge.rs:42-65`, `:89-93`, `:150-171`). Blocking theme discovery and credential reads are pushed off the UI thread (`shell.rs:1016-1047`).
2. **Quit and close protection for connected sessions.** All entry points (⌘Q, menu, ⌘W, close button, Dock Quit, logout) converge on the guard; backend shutdown is awaited with a bounded budget; the `Arc<CoreRuntime>` is uniquely owned at quit because the health check holds only a `Weak` (`exit_guard.rs:150-231`, `:325-372`; `shell.rs:1144-1153`; `app_context.rs:761-775`).
3. **WKWebView lifecycle and main-queue safety.** Scheme tasks are retained in a `MainThreadBound`, always released on the main queue even when the Tokio task is dropped, and guarded by per-task cancellation flags so a stopped task is never answered (`anki_webview.rs:366-391`, `:392-404`, `:504-526`, `:592-603`); delegates are cleared and loading stopped on teardown (`:917-929`). One web view is reused across cards with state reset (`:893-915`).
4. **`LocalUiState` persistence.** Debounced writer thread, temp file + `fsync` + rename, bounded flush at quit (`local_state.rs:472-497`, `:499-546`).
5. **Board atlas and audio.** Surface rasterization and BGBlitz ZIP decoding run off the UI thread with nearest-bucket fallback (`neondojo-board/src/themes.rs:2118-2150`, `view.rs:1138`, `:1202`, `:1226-1233`); audio decodes lazily on its own thread and exits when the last handle drops (`audio.rs:378-420`). Tables are paged at 50/75/100 rows (`ui/pagination.rs:21-22`). Job progress is pushed, and watchers are dropped while a workspace is hidden (`library/job_watch.rs:16-20`).

### 5.8 NeonDojo UX/UI (workspaces, `ui/`, `review/`, themes, key bindings, EN/DE)

Reviewer scope name in the text below: `nd-ux-ui`.

**Coverage limits.** Not audited: rendered layout at 1710×1112 and 3840×2160, VoiceOver, German label overflow in fixed-width panes, the sprite boards' contrast, and the position editor and tag clouds added on `main`. Contrast figures are computed from source tokens at the snapshot; `theme.rs` and all board themes changed on `main`.

**Health scores**

- **Performance: 4** — nothing in this scope showed UI-thread work in render paths; not measured, owned by `nd-desktop-arch`.
- **Modularity: 3** — shared `ui/` and `review/` kits are reused well, but keyboard behaviour is split between the binding table and raw root `on_key_down` listeners in three 4.8k–7.2k-line workspace files (NDU-02).
- **Clean Architecture: 4** — UI reaches the backend only through the facade and localizes at the edge; the error-formatting helper exists but is applied unevenly (NDU-04).
- **Extensibility: 3** — adding a shortcut means choosing between two mechanisms, and Study's exercise context covers the whole workspace, so new Study keys inherit NDU-01's scope problem.
- **Correctness & Security: 3** — one keyboard path writes FSRS state for an off-screen card (NDU-01); interlocks on destructive dialogs are sound.
- **UX/UI Quality: 4** — dense, consistent, well-tokenised and well-localized; the defects are a small number of precise keyboard-scope and board-contrast gaps plus handbook drift.

**Prior review delta**

| Item | Status | Evidence (path:line) |
| --- | --- | --- |
| P1-5 Return on a focused button triggers the workspace shortcut | Resolved | `NoAction` bindings for `Dialog > NeonActionButton`, `NeonPlay > NeonActionButton`, `NeonStudyExercise > NeonActionButton` at `crates/neondojo-desktop/src/keybindings.rs:190-204`; regression test `return_on_a_focused_button_clicks_it_instead_of_the_workspace_step` at `keybindings.rs:736` (commit `05262403`). Residual: only buttons are exempt; see NDU-01 and NDU-02 for the same class on rows and on Space. |
| P2-7 Clickable table rows not reachable by keyboard | Resolved | `table::activatable` (`ui/table.rs:102-105`, `tab_index(0)` + accent focus border) applied at `study/reports.rs:844`, `:1617`, `study/history.rs:354`, `:473`, `:586`, `positions/similar_positions.rs:1104`, `players/mod.rs:1599`, `play/dialogs.rs:574`; test at `ui/table.rs:593-617`; documented in `docs/ui-navigation.md:129-134`. |
| P2-10 Library date filter ignores non-ISO dates but shows the chip | Resolved | `parse_filter_date` accepts ISO, `D.M.YYYY`, `M/D/YYYY` (`workspaces/library/state.rs:123-161`); unreadable dates get no chip (`state.rs:1124-1129`) and an inline note (`library/search_panels.rs:433-439`, key `library.invalidDate` in both locales); tests `library/tests.rs:255-296`. |
| P3-3 About 14 strings bypass the catalog; code-less backend errors appear in English | Partial | The listed literals are gone (literal scan of `.child/.label/.tooltip/.placeholder("…")` finds only brand names and test harness text). Code-less backend errors now lead with a localized sentence (`i18n.rs:220-239`). Still open: raw `JoinError`/`DomainError` `to_string()` reaches the UI at about 20 sites and the match editor has hardcoded format text; see NDU-04. Issue #611 (closed) fixed only the duel SGF path. |
| P3-4 German terms vary for the same concept | Resolved | `de.json` term counts: `Cube-Entscheidung` 0 vs `Dopplerentscheidung` 8; `Steinzug` 0 vs `Checkerzug` 11; `-ply`/` Ply` 0 vs `-Ply` 9; `Take`/`Pass` only inside `Take-Point` and `Annehmen`/`Passen` (`app.decision.take`, `app.decision.drop`). Issues #610 and #614 are closed and the code agrees. Minor residue: `Partie` (12 strings, mostly `library.importWarning*`) beside `Spiel {game}` (`app.games.option`) for a single game; not filed. |

**Findings**

#### [NDU-01] Flashcard rating and check shortcuts act on a card the user cannot see, from any Study tab

- **Severity / Effort / Pillar / Verification:** `P1` · `S` · `UX/Usability` · `[Confirmed-Code]`
- **Evidence:**
  - The whole Study workspace root carries the exercise key context, whatever tab is shown: `crates/neondojo-desktop/src/workspaces/study/mod.rs:4138-4142` (`.key_context(CTX_STUDY_EXERCISE)` + `.track_focus`).
  - The bindings need only that context and no text input: `keybindings.rs:129` (`study_ctx = "NeonStudyExercise && !Input"`, no `!NeonModal`, no tab condition), `:179-184` (`a`, `enter`, `1`–`4`).
  - The handlers check review state, never the visible tab: `study/mod.rs:4238-4249` call `submit_fsrs_rating` directly; `study/review_session.rs:244-246` gates only on `can_submit_rating()`, which is `active && !busy && !loading && effective_revealed().is_some()` (`study/fsrs_review.rs:180-182`). `effective_revealed()` is also true for a freshly loaded card that already has a checked attempt (`fsrs_review.rs:159-167`).
  - A review stays active when the user leaves the Flashcards tab: `select_tab` only changes `active_tab` and loads data (`study/mod.rs:778-797`); the review ends only through `state.stop` (Back) (`study/tab_view.rs:238-246`). The code already knows this state exists: `sync_anki_webview_visibility` hides the card face when `active_tab != Flashcards` while `fsrs.active` (`study/mod.rs:669-685`), and `is_review_board_active` checks the tab for splitter keys (`study/mod.rs:3874-3877`). The rating handlers have no such check.
  - Trace: start a review, reveal or check a card, click **History** or **Reports** (the tab bar stays rendered, `study/mod.rs:4089-4115`), press `3`. Focus is inside the Study root, so `3` resolves to `RateGood`, and `facade.submit_fsrs_grade` writes the grade (`review_session.rs:274-285`). The same holds for `Enter` (`CheckOrContinue`, `study/mod.rs:4152-4181`), which checks or reveals the hidden card, or submits a hidden practice-round answer, and for `A`. Enter on a focused History or Reports row runs both the row and `CheckOrContinue`, because only `NeonActionButton` is exempted (`keybindings.rs:201-204`), although `docs/ui-navigation.md:125-126` says Enter is left to a focused row.
  - No undo exists for a grade: `last_review` is display-only (`fsrs_review.rs:116`, `:572`); no undo key in the `study` or `card-practice` catalogs.
  - No existing test presses a rating key on another tab; the tests set `fsrs.active` only on Flashcards (`study/mod.rs:5841-5845`).
- **Impact:** One stray digit on Overview, Reports, Mistakes or History silently reschedules a card on the shared FSRS schedule (the repo rule is that a rating updates the card's one schedule), with no visible feedback and no way back. This is the opposite of the project's own interlock: cube keys only select and need Enter, but 1–4 commit at once, and here they commit off-screen.
- **Recommendation:** Give the shortcuts the same scope as the thing they act on. Either move `key_context(CTX_STUDY_EXERCISE)` from the workspace root to the review and practice-round containers (`fsrs_review.rs:549`, `:1400` already set it), or add one guard `fn exercise_visible(&self, cx)` (`active_tab == Flashcards && (fsrs.active || round.is_some())`, the existing `is_review_board_active`) at the top of the `ShowAnswer`, `CheckOrContinue`, `UndoCheckerStep`, `Cube*` and `Rate*` handlers. Add `NoAction` for `enter` on activatable rows (give `table::activatable` a `NeonRow` context) so the docs' statement becomes true. Delete nothing else.
- **Verification & Risk Guardrail:** New `gpui_kit::test` beside `study/mod.rs:5841`: set `fsrs.active`, apply a revealed card, `select_tab(StudyTab::History)`, `window.press("3")`, assert the test backend recorded no grade; then `select_tab(Flashcards)`, press `3`, assert one grade. Run `cargo test --locked -p neondojo-desktop study` and the existing `return_on_a_focused_button…` test. Check-versus-Rate separation and the in-dialog practice shortcuts (`mistakes.rs:867`) must keep working.
- **Cross-check and status on `main`:** Upheld (P1). The coordinator read the handlers, `can_submit_rating` and `select_tab`. The desktop reviewer settled the focus premise: after a click on a tab or a row, focus stays inside the Study root (GPUI focuses the innermost tracked element under the pointer, `gpui-fast-0.1.19/src/elements/div.rs:2907-2918`; rows are tab stops), the binding predicate matches at the root's depth, no child context or modal takes `1`–`4`, `A` or Enter first, `select_tab` has no review check, the backend checks only session, card version and request id, there is no undo, and no test presses these keys on another tab. `workspaces/study` is identical on `main`; `keybindings.rs` gained only two palette actions.

#### [NDU-02] Workspace-root raw key handlers bypass the focus-aware binding table: Up/Down contradicts the handbook, Space swaps dice while it activates a control

- **Severity / Effort / Pillar / Verification:** `P2` · `S` · `UX/Usability` · `[Confirmed-Code]`
- **Evidence:**
  - **Analysis Up/Down.** `workspaces/analysis/mod.rs:4761-4786` is an `on_key_down` on the workspace root: plain `Up`/`Down` call `step_move(±1)` (previous/next entry in the move list, `mod.rs:3053-3078`); the candidate preview moves only with **Alt** held (`ev.keystroke.modifiers.alt`, `mod.rs:4766`, `:4777`). Three documents say the opposite: `docs/user-guide/reference-and-help.md:71` ("Candidate table & preview · Up / Down · Previous or next candidate"), `docs/user-guide/analysis.md:59`, `docs/reference/analysis.md:93`, and `docs/ui-navigation.md:193`. No document mentions Alt/Option, and none lists Up/Down as move navigation (only Left/Right, `reference-and-help.md:69`). `candidates.rs` has no key handler or tab stop of its own. The handler also has no modifier filter, so ⌘Up/⌃Down step moves too.
  - **Play Space.** `workspaces/play/mod.rs:1798-1842` (`handle_play_key_down`, attached at `mod.rs:2469`) swaps the dice order on `space` during the human Move phase without asking whether a child control has focus. gpui-fast turns Space on a focused element into a click on key-**up** and does not consume the key-down (`gpui-fast-0.1.19/src/elements/div.rs:3178-3189`, click at `:3193-3222`), so the key-down still bubbles to the root. Result: Space on a focused **Hint**, **Undo step**, **Game sounds** switch or mode radio both swaps the dice (when `can_swap`: two different dice, no step played, `review/checker_turn.rs:161-168`) and activates the control. `docs/reference/playing.md:56` describes a Tab-driven keyboard-only flow that runs into this.
  - **Study Space.** Same pattern in `workspaces/study/mod.rs:3981-4010` for the review and practice boards.
  - The existing tests cover only the unfocused case (`play/layout_tests.rs:1390`, focus on the workspace) and the button in isolation (`ui/action_button.rs:669`).
- **Impact:** A keyboard user following the handbook presses Down to walk the candidates and instead leaves the position, losing the candidate context. Keyboard-only players get a dice-order flip as a side effect of pressing a button with Space. Both stem from three hand-written root listeners that sit outside the context-scoped table that P1-5 already had to patch for Return.
- **Recommendation:** Move these keys into `register_keybindings` as actions with contexts, like the rest: `up`/`down` → new `PrevCandidate`/`NextCandidate` scoped to a `NeonCandidates` context on the candidate table (make the table a tab stop, as the saved-positions and decision grids already are), and decide deliberately whether plain Up/Down elsewhere in Analysis steps moves; then make the three documents say what the code does. Bind `space` → `SwapDiceOrder` in `play_ctx`/`study_ctx` and add `NoAction` for `space` under `NeonActionButton` (and switches/radios), mirroring `keybindings.rs:190-204`. Delete the three raw `on_key_down` branches.
- **Verification & Risk Guardrail:** Extend `return_on_a_focused_button…` (`keybindings.rs:736`) with `window.press("space")` on a focused button inside `CTX_PLAY` and assert one click and an unchanged dice order; keep `play/layout_tests.rs:1390` green (Space with workspace focus still swaps). Add an Analysis test: candidates visible, `press("down")` → expected target per the decided contract. `cargo test --locked -p neondojo-desktop play analysis keybindings`. Do not touch `D`/`H`/`Z`/Enter semantics.
- **Cross-check and status on `main`:** Not challenged in Phase 2; stands as filed. `workspaces/analysis/mod.rs` changed on `main` (55 lines added), and the raw Up/Down handler is still there (`analysis/mod.rs:4805-4822` on `main`).

#### [NDU-03] On the three flat built-in boards, including the default, a dark checker on the bar or in the tray has the bar's own colour

- **Severity / Effort / Pillar / Verification:** `P3` · `S` · `Visual Design` · `[Confirmed-Code]` (ratios computed from source tokens; how bad it looks needs one screenshot per board)
- **Evidence:**
  - Tokens (`crates/neondojo-board/src/themes.rs:295-335`): Forest `bar 0x234b3d` / `black_checker 0x284e3e`; Walnut `0x573d2f` / `0x593d30`; Slate `0x354855` / `0x344c5c`. WCAG contrast of fill against bar: **1.05:1, 1.01:1, 1.06:1**.
  - Forest, Walnut and Slate have no sprite checkers (`themes.rs:260-262` returns `None`), so they take the flat vector path in `paint_checker_piece` (`crates/neondojo-board/src/view.rs:2416-2455`): fill = `black_checker`, a 1.5 px outline that is hardcoded `rgb(0x1c362b)` for every non-inlay board (`view.rs:2429-2433`), and a 0.8 px ring `0x97ab7e` at 35 % alpha (`view.rs:2446-2454`). Outline against bar: **1.33:1 (Forest), 1.31:1 (Walnut), 1.37:1 (Slate)**. WCAG 1.4.11 asks 3:1 for graphics needed to read state.
  - Bar checkers (points 0 and 25) and borne-off checkers (26, −1) use this same painter with no shadow (`view.rs:1731-1762`); the bar and the off tray are both filled with `pal.bar` (`view.rs:1661-1670`).
  - Forest is the default board (`themes.rs:603`). The outline, ring (`0x97ab7e`), light outline (`0xb4b4a0`) and stack-badge text (`rgb(0x172b22)`, `view.rs:2490`) are Forest greens applied unchanged to Walnut (brown) and Slate (blue-grey).
  - For comparison, the UI palettes are clean: every text token is ≥ 4.56:1 and control borders ≥ 3.14:1 across all six palettes (see Verified Healthy). The six sprite boards were not measured (image assets).
  - No issue in the issue-tracker snapshot (the 184 most recent issues) covers board or checker contrast (#315, #273, #204 concern UI palette tokens).
- **Impact:** The hit checker on the bar and the dark borne-off count are the two places where a dark checker sits on the frame colour, and on the default board they are distinguished only by a thin, low-contrast outline. Being on the bar changes what the player may do, so this is game-state legibility, not decoration.
- **Recommendation:** Add `checker_outline_light`/`checker_outline_dark` (and a ring colour) to `BuiltInBoardPalette` instead of the three hardcoded Forest hexes, chosen so the dark checker's outline reaches ≥ 3:1 against `bar` (a light rim derived from `point_number`, which already has 7.0–7.3:1 on these frames, would do). Add a unit test next to the existing palette tests that asserts, for every `BuiltInThemeId` without sprites, outline-vs-`bar` and outline-vs-`point_dark` ≥ 3:1, in the style of `equity_heatmap_meets_wcag_aa_contrast…` (`crates/neondojo-desktop/src/theme.rs:1383`).
- **Verification & Risk Guardrail:** `cargo test --locked -p neondojo-board`; then one packaged-app screenshot per flat board of a position with a dark checker on the bar and at least one borne off (disposable library, `tools/build_local_desktop.sh --locked`). Geometry, sprite boards and BGBlitz ZIP rendering must be untouched (`paint_checker_piece` early returns at `view.rs:2387-2414`).
- **Cross-check and status on `main`:** **Lowered from P2 to P3: overtaken by `main`.** Releases 2.4.0 and later rework every board theme. On `main` all built-in boards draw 3D WebP checker sprites (`themes.rs`, `builtin_checkers`), Forest's tokens are now `bar 0x452b1c` and `black_checker 0x3f2416`, and the flat painter described above is only a fallback. That fallback still hard-codes `0x1c362b` and `0x97ab7e` (`view.rs:2527`, `:2541` on `main`) and its fill-against-bar ratio is still about 1.1:1. The figures above therefore describe 2.3.0 and earlier. What to do on `main`: take one screenshot per board with a dark checker on the bar and in the tray and check it by eye, because sprite contrast cannot be computed from tokens.

#### [NDU-04] Residual locale leaks: raw task-error text at about 20 sites, and a match editor that ignores the locale handling its own workspace already has

- **Severity / Effort / Pillar / Verification:** `P3` · `S` · `UX/Usability` · `[Confirmed-Code]`
- **Evidence:**
  - A localized helper exists (`format_task_interruption`, `format_facade_task_result`, `crates/neondojo-desktop/src/i18n.rs:203-217`) but only Study and Similar Positions use it (issue #612 scope). Elsewhere a `JoinError` is shown verbatim (English tokio text such as "task 42 panicked"): `ui/tags.rs:169`, `:223`, `:441`, `:502` (added in the newest commit), `workspaces/library/match_edit.rs:375`, `:644`, `workspaces/extras/engine_matches.rs:517`, `:1138`, `:1226`, `:1274`, `workspaces/analysis/mod.rs:2054`, `:2405`, `:2460`, `settings/mod.rs:990`, `:1477`, `ui/match_export.rs:144`.
  - Two `DomainError`s skip `format_domain_error` (so no localized lead and no diagnostics record): the Analysis match-load failure banner `workspaces/analysis/mod.rs:1272` and observed-rolls `mod.rs:2457`.
  - Match editor (`workspaces/library/match_edit.rs`, new in 2.1–2.3): date placeholder is the literal `"YYYY-MM-DD"` (`:208`) while the German error says `JJJJ-MM-TT` (`library.playedOnInvalid`); the date parses ISO only (`:270`) although the filter panel of the same workspace accepts `D.M.YYYY` via `parse_filter_date` (`library/state.rs:123`); the PR placeholder uses `format!("{label} ({pr:.2})")` (`:219`) and the prefilled override `pr.to_string()` (`:132-134`), so German shows `5.23` where the grid shows `5,23` (`format_pr`, `state.rs:324-335`), although input accepts a comma (`:292`). ISO-only entry is documented (`docs/reference/library.md:44`), so the parse rule is a consistency point, the placeholder and decimal are plain leaks.
  - The Library **Imported** column and note-search hits print the UTC calendar day (`format_utc_date`, `state.rs:347-349`; callers `library/match_grid.rs:151`, `library/search_panels.rs:519`), the same class as closed issue #625, which fixed practice history only.
- **Impact:** German users see English runtime text in error banners of the newest dialogs and mixed decimal/date conventions inside one workspace; a match imported just after local midnight is listed under the previous day.
- **Recommendation:** Replace every `Err(join) => …to_string()` arm with `format_facade_task_result` (one call instead of the two-arm match, which also removes about 40 lines); route the two `DomainError` sites through `format_domain_error`. In the match editor reuse `parse_filter_date`, a localized placeholder key and `format_pr`. Convert `created_at` to local time before taking the date.
- **Verification & Risk Guardrail:** `rg -n 'Err\((err|join_err)\) => .*to_string\(\)' crates/neondojo-desktop/src` returns nothing outside tests; add a German-locale test for the match editor placeholder and `5,23` round-trip next to `library/tests.rs:255-296`; `cargo test --locked -p neondojo-desktop library`. Stored values stay ISO dates and `f64`; only display and parsing change.
- **Cross-check and status on `main`:** Not challenged in Phase 2. `workspaces/library/match_edit.rs` and `ui/tags.rs` changed substantially on `main` (353 lines added, 137 removed), so re-check the match editor's date handling there before acting; the task-error sites were not re-counted on `main`.

**Verified healthy / do not churn**

- **UI palette contrast.** Computed from the hex tokens in `crates/neondojo-desktop/src/theme.rs:297-398` for all six palettes: body text on surface 12.1–14.9:1; `muted` on `surface`/`surface_alt`/`bg`/`selected` 4.56–8.55:1 (lowest: Paper Light muted on selected 4.56); accent on surface 6.0–8.6:1; accent text on accent 6.1–10.1:1; success/warning/bad/danger text on their tinted backgrounds 5.3–7.9:1 and on `selected` ≥ 4.91:1; `control_border` on surface/bg 3.14–5.41:1. Severity styles use only these tokens (`review/severity.rs:23-60`). A heatmap contrast test already exists (`theme.rs:1383`). Hardcoded colours outside `theme.rs` are limited to keycap overlays and two checker swatches.
- **Locale catalogs.** 2244/2244 keys, no ICU variable drift, loanword-only identical values; code-less backend errors get a localized lead (`i18n.rs:220-239`); number and date formatting goes through `neondojo-i18n` (`format.rs:624` `parse_localized_decimal`). Do not reorganise the catalogs.
- **Destructive confirmations are not Enter-bound.** `ModalConfig::on_confirm` is wired only for two text-entry dialogs (`settings/profiles.rs:145`, `settings/board.rs:229`); delete flows are two-step with a separate danger button (`ui/tags.rs:337-375`, `decision_review/library.rs:343-351`); Escape inside modal Play dialogs is always swallowed and dismisses only when allowed (`play/board_dialog.rs:323-329`). Study cube keys only select; Enter checks (`study/mod.rs:4198-4237`).
- **P1-5 and P2-7 fixes.** `keybindings.rs:190-204` with its test at `:736`, and `ui/table.rs:102-105` with its eight call sites. Keep the `NoAction` pattern; NDU-01/02 extend it rather than replace it.
- **Menu and palette scoping.** Find and Reset Pane Widths are enabled only where they act (`keybindings.rs:308-309`, test `:701`; `command_palette.rs:439`, `:467`); issues #613 and #581 are closed and the code agrees. Library date filter (`library/state.rs:123-161`, `:990`) is the model the match editor should copy.

## 6. Phased Roadmap

### Phase A: quick wins (1–3 days each, independent)

| Step | Findings | Done when |
| --- | --- | --- |
| Gate the Control Room: reject requests whose `Host` is not the bound loopback name, whose `Origin` is foreign, or whose `Content-Type` is not JSON; confine output paths to an allowlist of folders | PTO-01, PTO-05 | A cross-origin `POST` gets 403 in a unit test; no export can write under `.git/` or `.venv/` |
| Refuse to copy a running Competition match, or carry the gate to the copy | NDB-01 | A facade scenario copies a running Competition match and the copy is absent from `player_match_sides` |
| Scope the Study exercise keys to the Flashcards tab | NDU-01 | A test presses `1`–`4`, `A` and Enter on another Study tab and no grade is written |
| Bundle PureTD assets in the packager and make `archive_release` refuse a bundle without them; remove the compile-time path fallback from release builds | NDD-01, part of EPS-06 | `unzip -l` of the release ZIP lists the PureTD files; the app on a Mac without the sibling checkout lists PureTD |
| Report each PureTD candidate's real depth and sort by equity | EPS-01 | Adapter test on a position with more than 8 legal moves shows mixed depths labelled as such |
| Check base weights, schedule and mode before adopting a resume sidecar | PTO-03 | Starting with different settings on an old save path fails with a clear message |
| Make the NeonGammon oracle tests fail when their models are missing under `--neongammon`; check the wheel digest in the fixture generators | EPS-07 | `tools/verify_local.sh --neongammon` fails without assets instead of printing "skipped" |
| Repeat the partial-index predicate in the claim queries | NDS-01 | `EXPLAIN QUERY PLAN` shows `SEARCH … USING INDEX jobs_active_claim` |
| Raise an error for a missing or damaged bearoff database | NG-03 | A test with a truncated database fails loudly |
| Prune pre-upgrade snapshots; hash PureTD assets once per process | NDS-02, EPS-04 | Snapshot count is bounded; engine listing does no file hashing after the first call |

### Phase B: structural (1–2 weeks each)

- **One in-process engine runner** for PureTD and TachiAI that takes seats and the engine gate, owns a cancel token tied to the caller, and replaces the duplicated `run`/`game` scaffolding (EPS-02). Measure a NeonGammon bot move with and without a PureTD rollout before and after.
- **PureTD match-play bearoffs:** decide between exact-only short-circuits and a documented approximation that carries its own depth label; until then give NeonDojo an adapter switch and record it in result provenance (PTR-01).
- **Managed training jobs that outlive the dashboard:** log to a file, start detached, reconcile `job_meta.json` on start (PTO-02). Then fold the two lifecycle copies into one (PTO-04).
- **Finish the facade conversion in Study:** remove the Axum extractor handlers and the status-code error core (NDB-02); skip a bad Anki card and report it instead of aborting the package (NDB-03); store large packages in bounded transactions (NDB-04).
- **Workspace refresh:** route library and settings changes to every mounted workspace (NDD-02); move raw root key handlers into the binding table (NDU-02); wait for a pending connection at quit and include imports in the quit prompt (NDD-04, NDD-05).
- **Store conventions:** either use the Background lane and `after_commit` as `backend/AGENTS.md` prescribes, or correct the guidance (NDS-03).
- **PureTD contract:** pin the crates by revision, derive the engine version from the crate, mirror and size-check all 13 ABI structs, validate inputs in the safe wrapper (EPS-06, PTR-03, PTR-04).

### Phase C: strategic

1. **Unified M4 Pro CPU scheduler.** Build on the Phase B runner: one admission point for all four engines and all job kinds, with seats sized from the performance-core count, a foreground reserve that every engine honours, QoS set per workload, and cancellation that reaches blocking tasks. Correct the handbook only after the code matches it.
2. **Native play without GNUbg's Python rules.** Add a Rust game loop to `neondojo-rules` (dice, turn flow, cube offer/take/drop, resignation, scoring with Crawford and Jacoby, SGF emission) behind the existing `NativeRequest`/`NativeSnapshot` contract. Use it when no side is GNUbg; keep `RulesProcess` for GNUbg bots and as the differential oracle (EPS-03). Start by measuring per-action latency so the gain is known.
3. **NeonGammon single source or parity harness.** Keep the wheel as the oracle, but define it: pin the compiler and flags of the release build or record the binary digest in bgsage, add a bit gate to `scripts/release_local.sh`, and make the port's oracle suite a required step (NG-01, EPS-07). Make a new encoder or Stage 12 model a one-place change (NG-04).
4. **PureTD training and dashboard cleanup.** After Phase A and B: one lifecycle state machine, request validation at the edge, checkpoint metadata reading that tolerates every pickled type (PTO-04, PTO-05, PTO-06).

### What NOT to rewrite

- The SQLite store: single writer, lease fencing, staged restore, schema identity. Released schema versions stay immutable.
- The NeonGammon and TachiAI ports. Both are bit-exact against their references; changes there need the oracle suites, not redesign.
- Ply conventions and their two conversion points.
- The no-silent-fallback rule. NDD-01 is a packaging fix; the runtime behaviour (PureTD unavailable, nothing substituted) is correct.
- The GNUbg subprocess boundary for GNUbg itself and for `.mat` import.
- Check-versus-Rate separation in Study, `player_match_sides` as the single rating scope, 21/36 dice weighting.
- The GPUI kit, palette tokens and EN/DE catalogues. The UI defects are scope and routing gaps, not design problems.
- PureTD's transposition cache, loaders and deterministic rollout commit; NeonGammon's thread pool and cache keys.
- `strip = "none"`, `-ffast-math` staying off, `autotests = false`.

## 7. Verification and Non-Regression Gates

None of these was run during the audit; all are required before and after any fix above. Run them in a worktree of your own, never in the shared checkout.

### NeonDojo

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p neondojo --test library_facade
python3 -m unittest discover -s tools -p 'test_*.py'
tools/verify_local.sh --neongammon
tools/verify_local.sh --tachiai
```

- `tools/verify_local.sh --standalone`, named in the audit plan, exists at the audited snapshot but was removed from `main` together with the Standalone app. On `main` the options are `--in-place`, `--commit`, `--docs`, `--neongammon`, `--tachiai` and `--release`.
- Until EPS-07 is fixed, also run the port's oracle suite with its models: `NEONGAMMON_MODELS_DIR="$PWD/local-data/neongammon-5.0.0/assets/models" cargo test --locked -p neongammon-engine --release`, and check that no line says "skipped". Adjust the path to where the wheel's `_assets/models` were extracted.
- `tools/verify_local.sh --tachiai` reads BGBlitz results from the main checkout's `local-data/tachiai-oracle`; set `TACHIAI_ORACLE_DIR` in a worktree.
- For packaging (NDD-01): `tools/verify_local.sh --release`, then `unzip -l target/local-release/*/NeonDojo-*-arm64.zip | rg 'Resources/(puretd|neongammon)/'`.
- For query plans (NDS-01): `EXPLAIN QUERY PLAN` on a disposable library, never on the user's file.
- UI fixes: build with `tools/build_local_desktop.sh --locked` and check the affected workspace in the packaged app with a disposable library.

### NeonGammon

```sh
PYTHONPATH="$PWD/build:$PWD/python" python -m pytest -q tests
scripts/verify_local.sh
zensical build --clean --strict
```

### PureTD

```sh
cargo test --release --manifest-path rust/Cargo.toml
.venv/bin/pytest
zensical build --clean --strict
```

- Do not run dashboard tests or start a second Control Room while a training run is active on the same checkout; check `working_models/`, `runs/` and `logs/` first.

### Cross-repo guardrails for every fix

- Engine results must not change unless the finding says so (EPS-01 and PTR-01 change labels or values on purpose; raise the engine version when they do).
- Stored formats stay readable: library schema versions, session formats, job snapshots.
- No fix may add an engine fallback or weaken a confirmation on a destructive action.
