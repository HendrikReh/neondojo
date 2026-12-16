# NeonGammon

Use the standalone API and trace board conversion, routing, search, rollouts and simulation.

* [Standalone analyzer and CLI](analyzer.md) - Select the standalone entry point for inspecting an installation, ranking checker plays or evaluating a cube.
* [Mover-relative boards and batch calls](boards.md) - Choose the correct orientation for a move, a reply, a blocked roll or a batch evaluation.
* [Stage 11R network selection](routing.md) - Trace the 24 model slots and check whether either player holds a Snake prime, even with both bars empty.
* [Checker search and cube choices](search.md) - Explain how filtering changes the depth of a candidate and how pre-roll cube branches are valued.
* [One-sided bearoff lookup](bearoff.md) - Recognize eligible endgames and interpret the distributions stored for each home board.
* [Stratified rollouts and trial perspective](rollouts.md) - Follow a checker or cube trial from its starting board through variance reduction and stopping.
* [Recorded games and difficulty policies](simulation.md) - Separate the analyzer’s recommendation from the action a simulated player actually chooses.
* [PureTDPolicy in Python simulation](puretd-policy.md) - Determine which engine chooses a checker play and which one handles the cube in the optional hybrid.
* [Specialist training and encoding regression](training.md) - Locate the surviving training primitives and the regression tests for feature changes.

[All topics](../index.md)
