# Track C3 — Engine duels and SGF export

**Short-series checks passed on both clients, 30 November 2026.** The packaged GPUI app and the production browser client each exported the first leg of a three-point duel and a cubeless money duel. For each leg, both files matched the archived SGF byte for byte. All four files reopened in NeonDojo with the original moves and game results.

The Mac mini M4 Pro ran the C1 release builds at `fcede8b039e86431e7e59484eb7ac6148bbe619d`. Changes through the C1/C2 documentation merge at `938bc7b5` affected documentation only. Both clients shared a private PostgreSQL test database. In the browser’s **Extras → Engine duels** view, GNUbg 1.08.003 played as engine A against NeonGammon 4.0.0 as engine B, both at 1-ply. Each series used one complete pair with the sides swapped.

| Format | First leg, A–B | Return leg, A–B | Exported first leg |
| --- | --- | --- | --- |
| Three-point match | 3–0 in three games | 0–4 in one game | 112 checker turns and four cube actions |
| Cubeless money, two games per block | 0–2 in two games | 2–1 in two games | 126 checker turns and zero cube actions |

## Save and reopen

The browser’s **SGF** link downloaded each first leg. In GPUI, the **SGF** action in the same result row opened a macOS Save dialog. Its suggested filename identified the series and leg. Both native files were saved to a private test folder.

Each file was imported through the normal NeonDojo importer into a test collection for its client. Each created its own library entry. The restored records matched the original archive on game results, scores, cube rules, Crawford flags and the ordered move history, including player, dice, notation, board, Position ID and GNUbg Match ID. Opening all four entries in browser Analysis showed the expected checker and cube rows in each game and allowed selection of the last checker turn.

The three-point match included two declined doubles and a final single in the Crawford game. Both money games ended in singles with the cube disabled. The point-match SGFs were 154,020 bytes with SHA-256 `f5c30b663e70f5be30c95ff5f74b4239652507406a665e0a7f222ff3b74a623c`. The money SGFs were 139,792 bytes with SHA-256 `aa8fdc23e8268a2baeced583f303f0a29208626ec815b02eb4ae50309ef1c03c`.

## Confidence interval

Both result views showed one complete pair and omitted the 95% confidence interval. The persisted statistics supplied no interval for either series. [Engine-duel interval definitions](../reference/extras.md#engine-duels)

### Threshold verification on the M4 Pro

Two further series on the same builds used GNUbg as engine A and NeonGammon as engine B, both at 1-ply. The point series played three-point matches. Each cubeless money block played two games. Each series stopped after 38 archived legs so both clients could display the same 19-pair checkpoint, then resumed with the original seed and configuration for the final pair.

| Engine A metric | At 19 complete pairs | Mean at 20 pairs | Independent 95% interval | GPUI and browser display |
| --- | --- | ---: | --- | --- |
| Point-match win rate | Hidden in both clients, absent from API | 50.0% | 39.263013% to 60.736987% | 39.3% to 60.7% |
| Net points per cubeless game | Hidden in both clients, absent from API | +0.150 | −0.226561 to +0.526561 | −0.227 to +0.527 |

The independent calculation read the 40 archived legs per series from PostgreSQL, checked each pair’s shared seed and computed one observation per pair. For point play the observation was A’s share of the two match wins. For money play it was A’s net points divided by the four games in the block pair. The calculation used the sample standard deviation of the 20 observations and obtained the two-sided Student t critical value by numerical integration (19 degrees of freedom, 2.0930240544). The largest absolute difference from an API bound was below 0.00000006 in the metric’s native units. Both clients showed the independently calculated bounds at their displayed precision.
