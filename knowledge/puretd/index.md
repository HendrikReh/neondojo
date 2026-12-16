# PureTD

Connect self-play training and model exports to the C, Rust and Python interfaces.

* [PureTD board state and legal turns](boards.md) - Map a signed board to an on-roll feature vector without switching turns twice.
* [Model families and Prob5 perspective](models.md) - Identify which model predicts a win probability, nested outcomes or a money equity and whose value it returns.
* [Native libraries and language bindings](interfaces.md) - Choose among libpuretd, the Rust crates, ctypes and the optional Python benchmarking extension.
* [Expectimax, cube phases and match equity](search.md) - Follow a PureTD search from pre-cube and post-cube values to a money or match result.
* [PureTD rollout presets](rollouts.md) - Compare trial count, truncation and the variance-reduction horizon in the Rust rollout presets.
* [Checkpoints, BGNV weights and bearoff data](exports.md) - Track a training checkpoint into the binary model and separate endgame table used by native consumers.
* [Self-play targets and collection](training.md) - Distinguish sampled training, exact dice expectations and cube-phase targets in the PureTD trainers.
* [Training dashboard and resumable state](control-room.md) - Distinguish the model file from the optimizer state needed to resume a PureTD run.

[All topics](../index.md)
