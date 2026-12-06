import hashlib
import importlib.util
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "tools" / "neongammon" / "extract_assets.py"
MANIFEST = ROOT / "tools" / "neongammon" / "wheel-macos-arm64.sha256"

spec = importlib.util.spec_from_file_location("extract_assets", SCRIPT)
assert spec is not None and spec.loader is not None
extract_assets = importlib.util.module_from_spec(spec)
spec.loader.exec_module(extract_assets)


class NeonGammonAssetExtractTest(unittest.TestCase):
    def test_pinned_manifest_is_well_formed(self) -> None:
        digest, wheel = extract_assets.parse_manifest(MANIFEST)
        self.assertEqual(len(digest), 64)
        self.assertTrue(wheel.startswith("neongammon-4.1.1-"))
        self.assertTrue(wheel.endswith(".whl"))

    def test_extracts_verified_assets_and_ignores_python_code(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            wheel = tmp / "neongammon-4.1.0-cp312-cp312-macosx_11_0_arm64.whl"
            with zipfile.ZipFile(wheel, "w") as zf:
                zf.writestr("neongammon/__init__.py", "print('ignored')")
                zf.writestr("neongammon/_assets/models/m.weights.best", b"weights")
                zf.writestr("neongammon/_assets/data/bearoff_1sided.db", b"bearoff")
            digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
            manifest = tmp / "wheel.sha256"
            manifest.write_text(f"# test\n{digest}  {wheel.name}\n", encoding="utf-8")

            out = tmp / "assets"
            count = extract_assets.extract_assets(manifest, wheel, out)
            self.assertEqual(count, 2)
            self.assertEqual((out / "models" / "m.weights.best").read_bytes(), b"weights")
            self.assertEqual((out / "data" / "bearoff_1sided.db").read_bytes(), b"bearoff")
            self.assertTrue((out / "verified-manifest").is_file())
            self.assertFalse((out / "__init__.py").exists())

    def test_rejects_sha256_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            wheel = tmp / "neongammon-4.1.0-cp312-cp312-macosx_11_0_arm64.whl"
            with zipfile.ZipFile(wheel, "w") as zf:
                zf.writestr("neongammon/_assets/data/bearoff_1sided.db", b"tampered")
            manifest = tmp / "wheel.sha256"
            manifest.write_text(f"{'0' * 64}  {wheel.name}\n", encoding="utf-8")

            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                extract_assets.extract_assets(manifest, wheel, tmp / "assets")

    def test_rejects_path_traversal_inside_assets(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td)
            wheel = tmp / "neongammon-4.1.0-cp312-cp312-macosx_11_0_arm64.whl"
            with zipfile.ZipFile(wheel, "w") as zf:
                zf.writestr("neongammon/_assets/../evil.txt", b"nope")
            digest = hashlib.sha256(wheel.read_bytes()).hexdigest()
            manifest = tmp / "wheel.sha256"
            manifest.write_text(f"{digest}  {wheel.name}\n", encoding="utf-8")

            with self.assertRaisesRegex(ValueError, "Unsafe archive path"):
                extract_assets.extract_assets(manifest, wheel, tmp / "assets")


if __name__ == "__main__":
    unittest.main()
