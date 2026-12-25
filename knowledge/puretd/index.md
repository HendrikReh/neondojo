# PureTD

Connect self-play training and model exports to the C, Rust and Python interfaces.

* [PureTD board state and legal turns](boards.md) - Map a signed board to an on-roll feature vector without switching turns twice.
* [Model families and Prob5 perspective](models.md) - Identify which model predicts a win probability, nested outcomes or a money equity and whose value it returns.
* [Native libraries and language bindings](interfaces.md) - Check the embedded PureTD version, saved profile compatibility, C examples and optional Python interfaces.
* [Expectimax, cube phases and match equity](search.md) - Trace pre-cube and post-cube values and interpret the measured 5L-Wide money search latency.
* [PureTD rollout presets](rollouts.md) - Compare trial count, truncation and the variance-reduction horizon in the Rust rollout presets.
* [Checkpoints, BGNV weights and bearoff data](exports.md) - Track a training checkpoint into the binary model and separate endgame table used by native consumers.
* [Self-play targets and collection](training.md) - Identify targeted Prob5 samples and distinguish training targets across PureTD trainers.
* [Training dashboard and resumable state](control-room.md) - Identify the dashboard checkout, read evaluation intervals, check the Mac reservation and recover optimizer state.

[All topics](../index.md)
