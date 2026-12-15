import unittest
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "crates/neondojo-board/assets/play-sounds"


class RecordedSoundsTest(unittest.TestCase):
    def test_recorded_pcm_format_duration_and_non_silent_samples(self):
        for name, channels, width, rate, frames in [
            ("checker-move", 2, 3, 44100, 4410),
            ("rolling-dice", 2, 3, 44100, 73077),
            ("checker-hit", 1, 2, 22000, 1123),
            ("cube-double", 1, 2, 8012, 1238),
        ]:
            with self.subTest(recording=name), wave.open(str(ROOT / (name + ".wav")), "rb") as audio:
                self.assertEqual((audio.getnchannels(), audio.getsampwidth()), (channels, width))
                self.assertEqual((audio.getframerate(), audio.getnframes()), (rate, frames))
                data = audio.readframes(frames)
                samples = (
                    int.from_bytes(data[i:i + width], "little", signed=True)
                    for i in range(0, len(data), width)
                )
                scale = 1 << (8 * width - 1)
                energy = sum((n / scale) ** 2 for n in samples) / (frames * channels)
                self.assertGreater(energy, .000025)


if __name__ == "__main__":
    unittest.main()
