# NeonGammon

Use the standalone API and trace board conversion, routing, search, rollouts and simulation.

* [Standalone analyzer and CLI](analyzer.md) - Match the extension ABI to the installed package or source build and choose a model for analysis.
* [Mover-relative boards and batch calls](boards.md) - Choose the board orientation and check cube owners, batch rows and Stage 13 results.
* [Stage 11R network selection](routing.md) - Trace the 24 model slots and check how Snake counts opposing checkers on the board and on the bar.
* [Checker search and cube choices](search.md) - Explain how filtering changes the depth of a candidate and how pre-roll cube branches are valued.
* [One-sided bearoff lookup](bearoff.md) - Identify which evaluations use the one-sided table and interpret the stored distributions.
* [Stratified rollouts and trial perspective](rollouts.md) - Trace checker and cube trials, their standard errors and the stopping rules for each model.
* [Recorded games and difficulty policies](simulation.md) - Replay a game, separate policy choices from analysis and compare luck-adjusted points per game.
* [PureTDPolicy in Python simulation](puretd-policy.md) - Determine which engine chooses a checker play and which one handles the cube in the optional hybrid.
* [Specialist training and encoding regression](training.md) - Locate the surviving training primitives and the regression tests for feature changes.

[All topics](../index.md)
