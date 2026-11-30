# Track C6 — Local and imported position rollouts

**C6 passed in both clients after adding the checker simulation depth selector.** The original run at `e367abc8` verified cube rollouts, saved XG details and a fixed 2-ply checker rollout. The follow-up verified that both clients can select 1-ply, show live progress and recover the same result after a full relaunch. New checker comparisons still default to 2-ply. [Position rollout reference](../reference/analysis.md#position-rollouts)

## Selectable checker depth follow-up

On 30 November 2026 the Mac mini M4 Pro ran the rebuilt GPUI release package and production Chrome client from `66fb3ffb` with the depth change applied. The same isolated C6 database contained the five original jobs. Each client opened game 1, move 1.15 in Analysis, selected **1-ply** under **Simulation depth**, and started a full-game NeonGammon 4.0.0 comparison with 2,592 trials per move. Different seeds identify the two submissions.

| Client | Seed | Observed progress | Equities at completion and after relaunch |
| --- | ---: | --- | --- |
| Packaged GPUI | 73 | Running at 0%, 4%, 22%, 87% and 96%, then Completed at 100% | +1.0176 and +1.0404 |
| Chrome | 71 | 0%, 3%, 30% and intermediate updates through 96%, then Completed | +1.01448 and +1.05201 |

The first equity is for **21/17*/13 7/3(2)** and the second for **13/9(2) 21/17*/13**. After terminating and relaunching the packaged app, **Resume analysis** reopened the same decision. Selecting the seed-73 run in **Saved rollouts** showed both equities, both trial counts and both 1-ply policies. After a full Chrome restart, reopening the match from **Match database** restored the original seed-71 job ID. Its result table, including standard errors, matched the completion table exactly.

The GPUI default control completed 36 trials per move at seed 72 with the depth selector untouched. Its engine snapshot and both saved policies were 2-ply. Chrome also opened the new-run form at 2-ply and displayed the original 2-ply Chrome job in history after relaunch. PostgreSQL confirmed that the two new 1-ply jobs had job depth, engine depth, checker policy and cube policy all set to 1, with 2,592 completed trials for each line. All five original jobs remained in history.

## Original test setup

On 30 November 2026, a Mac mini M4 Pro ran the release-packaged NeonDojo 1.5.1 GPUI app and the production browser build at commit `e367abc8`. Playwright drove Google Chrome 158.0.8127.37 headless using a persistent private profile. The native app used private Application Support. Both clients shared a newly created PostgreSQL database on a private Unix socket and the verified NeonGammon 4.0.0 installation. Each job used four engine threads.

The browser imported the retained XG fixture. Both clients used game 1, checker move 1.15 (Black’s 4–4), and game 2, the final double (decision 29). All five original local jobs were started with the visible Analysis controls. The observations below are percentages shown in the clients. The equity columns give normalized cubeful equities rounded to the respective client’s display precision.

## Live progress and saved history

| Client and subject | Trials per simulated line, length, seed | Observed live progress | Equities recovered after relaunch |
| --- | --- | --- | --- |
| GPUI checker, 2-ply | 1,296, full game, seed 1 | Running at 0%, 3% and 72%, then Completed at 100% | +1.0142 and +1.0518 |
| Chrome checker, 2-ply | 360, full game, seed 1 | 0%, 1%, 10% and intermediate updates through 92%, then Completed | +1.02173 and +1.05184 |
| GPUI cube, 1-ply | 1,296, full game, seed 1 | Running at 0%, then Completed at 100% | +0.9558, +1.4927, +1.0000 |
| GPUI cube, 1-ply repeat | 1,296, full game, seed 2 | Window capture showed Running at 0% and 55%, then Completed at 100% | +0.9605, +1.4924, +1.0000 |
| Chrome cube, 1-ply | 1,296, five half-moves, seed 1 | 0%, 1% and 99%, then Completed | +0.95927, +1.47382, +1.00000 |

The checker lines were **21/17*/13 7/3(2)** and **13/9(2) 21/17*/13**. Cube lines are **No double**, **Double / take** and **Double / pass**, in that order. The pass ends the game at a known equity and requires zero simulated trials. The trial counts, truncation and seeds in the table distinguish the runs.

- **GPUI** — After terminating and relaunching the app, **Resume analysis** returned to game 2, decision 29. Opening **Roll out cube decision** showed both native runs and the earlier Chrome run. Selecting each native entry restored its seed, trial count and result. Returning to game 1, move 1.15, and opening **Roll out selected moves** restored the completed native run with 1,296 trials on each line.
- **Chrome** — After closing the browser process and starting it again with the same profile, the driver reopened the existing match from **Match database**. At both decisions it selected the original job ID under **Saved rollouts**. The rendered result tables, including trial counts, equities and standard errors, matched the completion tables exactly.
- **Database cross-check** — PostgreSQL contained five completed jobs after relaunch. Their saved subjects, checker and cube depths, seeds, simulation lengths, trial counts and line equities agreed with the reported results.

## Saved XG rollout details

Both clients opened **Rollout details** for each of the two recorded checker candidates and for the final cube offer. Each simulated line showed **1,296 completed trials**. The displayed equities agree with the original XG records at each client’s precision. These records are independent of the local NeonGammon jobs. [Fixture provenance and reference values](../../backend/tests/fixtures/README.md#xg-decision-rollouts) · [XG checker export](../../backend/tests/fixtures/xg-rollout-checker.txt) · [XG cube export](../../backend/tests/fixtures/xg-rollout-cube.txt)

| Recorded XG line | Source equity | GPUI | Chrome |
| --- | ---: | ---: | ---: |
| Checker, 21/17*/9 13/9 | +1.0614370 | +1.0614 | +1.06144 |
| Checker, 21/17*/13 7/3(2) | +1.0305667 | +1.0306 | +1.03057 |
| Cube, no double | +0.9978603 | +0.9979 | +0.99786 |
| Cube, double / take | +1.4886267 | +1.4886 | +1.48863 |
