# Shared contact games

> **Retired in NeonDojo 3.0.0.** Stage 12 and its `tools/neongammon` scripts were removed. Run the commands on this page from a checkout of [`v2.12.0`](https://github.com/HendrikReh/neondojo/tree/v2.12.0).

The [NeonGammonSuite register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md) coordinates this dataset. PureTD owns the contact bank. NeonDojo generates positions and checks move legality and exclusions. Standalone NeonGammon contributes the original 1-ply policy and historical benchmarks. Use the same frozen training and validation rows for broad and targeted weighting. Keep the parent checkpoint as a separate control.

## Audit result

The December 16, 2026 audit retained **79,505 training, 12,888 validation and 59,105 sealed test decisions**. It regenerated the routes and legal moves on all 435,672 turns. None of the retained roots or their 3,231,684 alternatives intersected the protected history or any higher-priority raw split. These are counts of the frozen files. No playing strength has been measured on them.

The broad and targeted arms will share 22,920 training and 3,808 validation examples across the three target categories. Anchoring vs anchoring is rare, with only 17 training and three validation examples. Avoid using that stratum alone to choose a model.

## What is frozen

`suite-contact-splits-01` uses complete Stage 11R self-play games with raw 1-ply checker selection, no cube, no bearoff lookup and no resignations. The per-game Python random seed is 13,100,000,000 plus the zero-based game index. Turn zero has a non-double roll. The opening player is player zero. Each row gives the board and all legal plays in the mover's orientation. It contains no evaluation or preferred move.

| Partition | Game indices, inclusive | Minimum retained decisions | Permitted use |
| --- | --- | ---: | --- |
| Test | 0–3,071 | 25,000 | Sealed until exports and policy are frozen |
| Validation | 3,072–3,711 | 5,000 | Select checkpoints and settings |
| Training | 3,712–7,807 | 50,000 | Fit both arms on the same population |

Only ordinary contact slots 1–16 with at least two legal plays qualify. The targets are attacking vs anchoring (8), anchoring vs racing (13) and racing vs racing with contact (1), mover first. Validation and training must each contain all three. Stop on a shortfall or a failed check. A successful integrity check gives no estimate of strength.

## How exclusions work

A board identity includes the bars and ignores dice. Compare the signed 26 counts in both orientations and keep the smaller tuple. Generate moves in the actual roller's orientation first. Check each proposed root and **every legal alternative** against history. Also reserve every turn of the raw test games before filtering validation, then both raw sets before filtering training. A discarded forced pass or specialist position still blocks reuse. Within a partition keep the first eligible occurrence of a root.

- Verify the Stage 12.5 and 12.6 archive chain, earlier PureTD and NeonGammon files, independent Snake roots, later one-ply and pilot banks, and local regression records. Legacy board-only records of uncertain orientation get both movers.
- Replay the 500,000-game frequency screen on its original dice. Compare game lengths and every recorded Snake decision. The screen retained no other move traces.
- Reproduce both seats and policies from centered-cube runs 05–08. Check archived move and cube trace digests and outcomes. Include a final double/pass, even though no checker move followed it. Check all 21 unordered rolls for pre-roll histories, including the 512 live games. See the [cube investigation](../neongammon-native.md#experimental-stage-12).
- The local `blocked.bin` contains only historical identities that intersect this proposal. Its receipt binds the proposed games and the complete query set. Rebuild the intersection for any new games. Previously unlogged self-play cannot be certified.

The 14,473,134 inherited keys and the extra sources were checked before selection. The two legacy collections each contained an impossible board with zero checkers on both sides. The audit counted these separately and generated no moves for them. The 302 key-only cube records resolved to 218 positions in the five-point benchmark. No proposal changed during those checks.

## Rechecking a run

Use the current PureTD checkout in `SUITE_PURETD` and the [pinned build dependency](../neongammon-native.md#reproduce-the-stage-12-comparison) for NeonDojo. Use Python 3.13 or newer with NumPy. Keep the run in ignored storage and use the register's reservation procedure for any replay. No private positions, raw games, XG grades or per-game hashes belong in Git.

The local NeonDojo archive contains the replay executable, source digests, frozen inputs and receipts. PureTD stores the three banks and the split manifest separately. Set `run` and `bank` to those directories and `expected` to the reviewed SHA-256 from the register. From the NeonDojo checkout, set `archives` to the root containing the original Stage 12 studies.

```sh
expected=afeef3a81125dd7c5e8aadf9440bd2f2b6529d15e077019a927638be4037bb80
run="$archives/suite-contact-splits-01"
bank="$SUITE_PURETD/logs/suite-contact-splits-01/bank"
python3 "$SUITE_PURETD/tools/suite_splits.py" verify "$bank" "$expected"
python3 tools/neongammon/suite_audit.py "$archives" "$run" "$bank" "$expected"
```

The first command verifies the manifest and all file digests. The second uses the archived `stage12_lab legal` executable to enumerate the full raw move sets and reconstruct the filtering decisions. It checks every partition against the complete historical intersection and all preceding raw games. It does not evaluate moves.

For a new study, freeze a new plan and inventory first. Use `suite_sources.py` for the extra banks, `suite_replay.py` for archived game traces and the Rust example `suite_contacts propose` for new games. PureTD's `suite_splits.py queries` creates the identities. NeonDojo's `suite_history.py prepare` requires the additional bank and local private exclusion receipts, then `intersect` checks the screen and pre-roll roots. Run `suite_splits.py freeze` against the verified history digest, then audit the resulting manifest before requesting labels. The original source games and private receipt stay with the audit. Give a future teacher only the approved development files.
