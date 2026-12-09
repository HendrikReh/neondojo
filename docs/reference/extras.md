# Extras

Detailed behavior for version information, engine benchmarks, engine duels, database backups, and Standalone imports. For a guided overview, see the [Extras, Profiles & Settings user guide](../user-guide/settings-and-extras.md).

---

## Version information

Open **NeonDojo → About NeonDojo** in the macOS menu bar to inspect:

- The running NeonDojo release version and build commit (for example, `2.0.1 (f30295c)`)
- Copyright and noncommercial license summary
- Availability and versions of **NeonGammon**, **PureTD**, **GNU Backgammon**, and **TachiAI** (naming the detected BGBlitz version and weight set, such as `BGBlitz 3.4.2, v6_192_nf`)
- **Technical details:** Full commit hash, engine version output, and (when bundled NeonGammon assets match the pinned 5.0.0 fingerprint) a **NeonGammon source** link to the upstream commit
- **Copy version information:** Copies the full diagnostic report for bug reports (**Try again** reloads any section that failed to load)

---

## Engine benchmark

In **Extras → Benchmark**, measure application execution speed on the bundled **WC2014 v1** reference match (Akiko Yazawa vs. Douglas Mayfield, 11 points, 10 games, 460 checker moves; immutable unanalyzed GNUbg SGF with SHA-256 verification — see [fixture provenance](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/README.md)).

### Supported engines and measurements

| Engine | Match analysis depths | Play-turn latency depths | Fixed benchmark threads (Analysis / Play) |
| --- | --- | --- | --- |
| **NeonGammon** | 1–4 ply | 1–2 ply | 4 / 2 |
| **GNUbg** | 1–5 ply | 1–3 ply | 1 / 1 |
| **PureTD** | 1–4 ply | 1–3 ply | 4 / 2 |
| **TachiAI** | 1–4 ply | 1–4 ply | 4 / 2 |

Reference benchmarks always use the fixed thread counts above regardless of thread overrides in Settings, so runs stay comparable across machines and releases.

### Match analysis benchmark

- Evaluates all 10 games (460 checker moves) deterministically (cubeful, noise 0, luck analysis off).
- **Total analysis time** sums the full timed pipeline per game; **Ø analysis time / move** divides by all 460 checker moves (including forced moves). Queue wait, installation checks, and database writes sit outside the timer.
- **Protocols:**
  - **GNUbg:** `gnubg-match-v4-2ply-top14` (3-ply), `gnubg-match-v4-4ply-top14` (5-ply), `gnubg-match-v4-unlimited` (other depths). GNUbg protocol IDs name GNUbg's native level ([ply convention](settings.md#ply-convention)). Earlier v1–v3 runs remain in history without pooling with v4 or calibrating time estimates.
  - **NeonGammon:** `neongammon-match-v1-{depth}ply-4threads` (starts one fresh worker per run and also reports initialization time separately).
  - **TachiAI:** `tachiai-match-v1-{depth}ply-4threads` (weights loaded and verified before timing starts).
  - **PureTD:** Runs through its in-process `puretd-search` engine at the selected depth (4-ply uses 3-ply checker / 4-ply cube).

### Play-turn latency benchmark

- Plays 11 fixed checker turns sampled from opening, contact, race, and bear-off positions in WC2014 (with dice already rolled) and reports the arithmetic mean in milliseconds.
- Each sample restores its SGF checkpoint through the Playing adapter, executes one bot turn (GNUbg drives rules for NeonGammon, TachiAI, and PureTD), and reads the resulting snapshot. Queue wait, installation checks, database writes, and UI animation are outside the timer.
- Play-turn measurements are independent of analysis time estimates and do not add matches to the library.

### Execution, comparison, and history

- **Exclusive access:** While a benchmark runs, other NeonDojo engine work waits and a global notice appears across workspaces. Selected analysis depths run in ascending order in the background; **Cancel run** terminates the active engine immediately.
- **Comparison:** Once three completed runs share the same machine, engine, full installation/model/rules snapshot, depth, and protocol, **Comparison** reports their median and min–max range. Analysis time estimates use only matching completed runs of the same engine and thread count.
- **History & cleanup:** Lists the latest 1,000 runs, sortable by date, engine, ply, total time, average time, or status (`running`, `queued`, `completed`, `failed`, `cancelled`). Expand **Details** for hardware, engine version, path, reference, and protocol. Finished runs can be permanently deleted (removing them from comparison and future estimate calibration).
- **Lease & restart safety:** Benchmarks hold a 30-second lease. Clean shutdown marks an active benchmark as interrupted; an unexpected crash expires the lease after ~30 seconds, after which a new benchmark may start.

---

## Engine duels

In **Extras → Engine duels**, run multi-match or cubeless money-game series between any two supported engine configurations (**NeonGammon** 1–4 ply, **GNUbg** 1–5 ply, **PureTD** 1–3 ply, **TachiAI** 1–4 ply; GNUbg executes rules, scoring, and Crawford state).

### Series formats and dice pairing

- **Point matches:** 1–25 points, up to 1,000 matches or pairs.
- **Money games without cube (`money_cubeless`):** Blocks of 1–1,000 independent cubeless money games (default 100; gammons and backgammons count, Jacoby off), up to 1,000 blocks or block pairs. Each block archives as a single entry under **Match database → Engine Duels** with event suffix `(money, cubeless)`. Reports game win rate, **Points per game for A** (−3 to +3), gammon/backgammon rates, and (from 20 pairs or blocks on) a 95% Student-t confidence interval.
- **Paired with sides swapped** *(default)*: Plays two complete legs per seed with identical per-game dice sequences and swapped sides, strongly reducing luck variance. From 20 complete pairs on, a 95% Student-t confidence interval is computed over pair means (`0`, `0.5`, or `1`).
- **Independent random rolls:** Generates a fresh dice sequence for each match/block.
- **Seeds & replay:** Leave the seed blank under **Advanced** for a fresh random seed, or use **Repeat series …** to copy settings and seed (exact replay requires matching engine installations and dice protocol).

### Progress, checkpoints, cost, and archiving

- **Live progress & resumption:** Shows current match/block, game number, provisional A–B score, and remaining-time estimate (after the first completed match or money game). NeonDojo checkpoints after every verified game, so cancelled or interrupted series resume cleanly at the next game via **Resume series** (interrupted games restart with their original dice). **Delete series** removes a stopped series while keeping all archived and saved partial games in **Match database → Engine Duels**.
- **Archiving & retained evaluations:** Completed matches auto-archive under **Match database → Engine Duels** with an event label like `Duel GNUbg 3-ply vs. NeonGammon 3-ply`. Click **Analysis** on any result row to open that match directly (re-archiving it under Engine Duels if it was deleted from the library). NeonGammon duel games retain up to five playing candidates in the custom `BGTSC` SGF property alongside GNUbg's evaluations (these are each side's playing evaluations, not a full common-engine analysis).
- **CPU time per move:** Reports each side's cumulative multi-thread CPU time (primary comparability metric) and wall-clock elapsed time per checker move (including forced moves, passes, and cube decisions, excluding process startup, SGF replay, and integrity checks). GNUbg times its `nextturn` calls (which include ~12 ms idle/move-execution overhead); NeonGammon times worker evaluations; TachiAI does not yet report engine cost. [CPU budget concept](../engine-duel-cpu-budget.md)

---

## Database backup

Manage full portable SQLite backups of the active main library under **Extras → Database backup**.

- **Export backup:** Writes a verified `.neondojo-sqlite` snapshot of the entire library (including derived browse tables). Export validates the **16 GiB** restore size limit before overwriting an existing file and prevents overwriting the active library, its recovery generations, or their sidecars.
- **Restore backup:** Validates and activates a compatible main-library `.neondojo-sqlite` snapshot (retired PostgreSQL `.neondojo-backup` archives are incompatible). Requires free space on the library volume for a staged copy; disk-space, permission, and I/O errors are reported separately from snapshot validation errors.
- **What restore keeps vs resets:**
  - **Kept from this Mac:** Local GNUbg executable path, engine thread overrides, simultaneous analysis job limit, opening-book paths, and benchmark machine identity.
  - **Reset / retired on restore:** Derived browse caches are cleared and analysis revisions rebuilt; queued/running analyses, AI assessments, and benchmarks in the backup become `failed`; queued/running engine duels become `cancelled`; Anki automatic background sync is turned off and requires a fresh opt-in.
- **Active work & unsaved notes:** Wait for any running benchmark, engine duel, AI assessment, or Anki sync to finish before restoring (NeonDojo pauses running analysis jobs and returns them to the queue with checkpoints if restore fails). If Analysis holds unsaved notes, choose **Save**, **Don't Save**, or **Cancel**; if a restore completes externally while drafts exist, use **Copy Unsaved Notes** to recover them.

### Switch to the previous library

After a restore, choose **Extras → Database backup → Switch to Previous Library** to toggle back to the retained previous copy (prompting for any unsaved Analysis notes). The library you leave becomes the new previous copy, so you can toggle back again.

NeonDojo retains the active and previous copies, up to two older generations in `.generations`, and the original library file on disk. Export standalone backups to preserve copies independently of generation pruning.

### Import from NeonDojo Standalone

Choose **Extras → Database backup → Import NeonDojo Standalone library** and select a Standalone `.sqlite3` library or `.neondojo-sqlite` snapshot to merge its contents into the open main library:

- New full matches and their imported analyses import into the default collection (preserving dates and events cleared in Standalone). Bookmarked checker positions whose source match was deleted in Standalone go to the **Saved positions** system collection.
- Checker bookmarks carry over (cube bookmarks are skipped and counted). Checker and cube notes carry over where a matching decision exists, keeping any existing main-library note without overwriting it.
- Imported practice attempts appear under the **Standalone** game plan (cube attempts are unclassified) with their original local calendar dates preserved.
- Re-running the import is idempotent: already-imported matches (even if moved to another collection), bookmarks, and practice attempts are skipped.
