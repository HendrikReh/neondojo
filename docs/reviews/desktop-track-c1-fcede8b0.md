# Track C1 — Complete NeonGammon matches in GPUI and React

**Both clients passed on 30 November 2026.** Each played a separate three-point Competition match against NeonGammon 4.0.0. Both finished 3–0 to NeonGammon. After restart, Analysis recovered all 70 native entries and all 82 browser entries. The clients differ in how they handle a second legal source click during animation.

## Packaged GPUI

The Mac mini M4 Pro ran the signed NeonDojo 1.5.1 release bundle built at `fcede8b039e86431e7e59484eb7ac6148bbe619d` with `./tools/build_local_desktop.sh --locked --offline`. Both launches used private Application Support and a fresh PostgreSQL cluster with Unix-socket access only. The engine probe passed at 1-ply and 2-ply. The saved match identified the bot as NeonGammon 4.0.0, cubeful 2-ply, two threads, model fingerprint `ed317baac01ab5920e45fdb7b46e7d504a3219d05a2a7f0214500ff06ab7196a`. The driver sent native mouse and keyboard input to the foreground app. All rolls, checker moves, confirmations and cube responses went through Playing.

### Turn flow and scoring

| Game | Cube decision | Result shown in Analysis | Checker turns | Cube actions |
| --- | --- | --- | ---: | ---: |
| 1 | Human passed NeonGammon’s double | NeonGammon +1, double declined, 0–1 | 9 | 2 |
| 2 | Human took NeonGammon’s double | NeonGammon +2, single game, 0–3 | 57 | 2 |

Game two started at 0–1 and continued through hits, bar entries, a forced pass and bear-off. NeonGammon’s final roll was 5–4 and its last move was `2/off 1/off`.

### Input during animation and game audio

On the opening 5–2, the human played `24/22` and clicked the source for `13/8` 202 ms later while the first checker was animating. After the animation settled, Playing still showed **Undo step (1)**. Clicking the same source again produced two draft steps. Confirm recorded exactly one turn, `13/8 24/22`, and play passed to NeonGammon.

A 48 kHz mono ScreenCaptureKit recording isolated the Playing process. The three opening clicks produced two distinct checker cues. The first and retry had closely matching waveforms by 5 ms RMS envelope (correlation 0.977). The first bot reply produced a roll, hit and checker-move sequence. A subsequent human roll and both bot doubles also produced sound. This check covers digital app output from the first checker move onward. Opening-roll audio and physical speaker output were outside the capture.

### Persistence after relaunch

After closing the Playing process, a fresh launch opened the saved match from **Match database**. The library showed Human 0–3 NeonGammon and 66 positions. Analysis showed 11 entries in game one and 59 in game two. Keyboard navigation reached every row in order. Each of the 66 checker selections matched its saved position ID. The four highlighted cube rows showed the two offers and the human’s Pass and Take responses.

For an independent check, the Playing session and the library agreed on the actor, dice and move for every row after accounting for display notation such as hit markers and “Cannot move”. Applying all 66 checker turns to their recorded boards reproduced every successor board, including the final bear-off.

## React browser reference

A headed Chrome session ran the production build from the same revision, built with `./tools/build_local_restart.sh`. It used a fresh Chrome profile, a separate empty PostgreSQL database and the same installed NeonGammon 4.0.0 at cubeful 2-ply. The driver clicked the visible setup, board and game controls. The engine supplied the rolls and replies.

| Game | Outcome | Checker turns | Cube actions |
| --- | --- | ---: | ---: |
| 1 | Human passed the double, 0–1 | 6 | 2 |
| 2 | Human took the double. NeonGammon bore off with `2/off 1/off` on 5–2, final score 0–3 | 72 | 2 |

**Input during animation.** Two legal clicks 8.4 ms apart produced the draft `24/18 6/2`. The second click arrived during checker animation while Playing reported busy. React queued both steps in order, as described in the [Playing reference](../reference/playing.md). A separate check clicked the disabled **Confirm turn** during the completed draft `5/Bear off 5/2`. The draft stayed intact. Confirm became enabled after playback and submitted the turn once. In GPUI the player repeats a source click made during animation.

**Audio.** A Web Audio observer recorded 256 buffer starts in a running audio context. They matched the four packaged cue durations: 159 move or bear-off, 80 dice, 15 hit and two cube cues. An analyser attached to the app’s output gain measured nonzero signal. The measurement covers the browser audio graph. Physical speaker output was outside its scope.

**Restart and Analysis.** After both Chrome and its backend were restarted, Match database showed Human 0–3 NeonGammon with 78 positions. Analysis displayed the same score. Every checker row selected its expected position ID, and all four cube rows showed the expected player and action. The displayed checker notation, including compressed paths and hit markers, agreed with the library. Replaying all 78 checker moves from their stored boards reproduced every successor board.
