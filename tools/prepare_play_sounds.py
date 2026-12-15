#!/usr/bin/env python3
"""Prepare the board crate's WAVs from the supplied sounds/ recordings; requires FFmpeg."""
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "crates/neondojo-board/assets/play-sounds"
RECORDINGS = {
    "checkerMove.wav": "checker-move.wav",
    "Roll 2d12.wav": "rolling-dice.wav",
    "hit22.wav": "checker-hit.wav",
    "double.au": "cube-double.wav",
}


def main():
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        raise SystemExit("Install FFmpeg to regenerate the recorded sound assets.")
    OUTPUT.mkdir(parents=True, exist_ok=True)
    for source, destination in RECORDINGS.items():
        recording = ROOT / "sounds" / source
        if recording.suffix == ".wav":
            shutil.copyfile(recording, OUTPUT / destination)
        else:
            subprocess.run([
                ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-i",
                str(recording), "-map_metadata", "-1",
                "-fflags", "+bitexact", "-flags:a", "+bitexact", "-c:a", "pcm_s16le",
                str(OUTPUT / destination),
            ], check=True)
        print(f"{source} -> {destination}")


if __name__ == "__main__":
    main()
