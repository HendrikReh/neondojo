# Recorded game sounds

The original pair and the two shared effects come from the project recordings in `/sounds` and follow the mapping in `sounds.xml`.

- `rolling-dice.wav` ← `sounds/Roll 2d12.wav` (`rollDice`, 24-bit stereo at 44.1 kHz)
- `checker-move.wav` ← `sounds/checkerMove.wav` (`move` and bear-off, 24-bit stereo at 44.1 kHz)
- `cube-double.wav` ← `sounds/double.au` (`double`), used for a new bot cube offer
- `checker-hit.wav` ← `sounds/hit22.wav` (`hitChecker`)

The 100 ms checker sound layers pitch-shifted impacts from `Roll 2d12.wav` with a soft scrape and a short board resonance. It fits one step at the fast local checker speed.

Regenerate these four files with `python3 tools/prepare_play_sounds.py`. The script copies WAV recordings unchanged and uses FFmpeg to decode AU recordings to 16-bit PCM. It preserves sample rates, channels and duration.

## Extras → Game sounds

The ten numbered alternatives in `pairs/<id>/` are finished 24-bit stereo recordings at 44.1 kHz. Each `roll.wav` and `move.wav` uses impacts from `Roll 2d12.wav` with related pitch, timing and board resonance. The preparation script leaves them untouched.

`src/audio.rs` embeds the WAVs and defines the display order in `SoundPair::ALL`. The folder names are stable IDs saved in `ui-state.json`. The preview uses the same clips as live play and spaces the two checker moves 200 ms apart.
