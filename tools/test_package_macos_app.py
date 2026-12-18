import os
import signal
import stat
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACKAGE_SCRIPT = ROOT / "tools" / "package_macos_app.sh"
BUILD_SCRIPT = ROOT / "tools" / "build_local_desktop.sh"
BUNDLE_CHECK_SCRIPT = ROOT / "tools" / "check_release_bundle.sh"
VERIFY_SCRIPT = ROOT / "tools" / "verify_local.sh"
PURETD_FILES = (
    "cubeful_money_768_768_512_256_256.bin",
    "cubeless_prob5_768_768_512_256_256.bin",
    "bg_bearoff_c.bin",
)


def _write_puretd_assets(directory: Path, *, license_text: str | None = "MIT") -> None:
    directory.mkdir(parents=True)
    for name in PURETD_FILES:
        (directory / name).write_bytes(name.encode())
    if license_text is not None:
        (directory / "LICENSE").write_text(license_text, encoding="utf-8")


def _write_neongammon_assets(directory: Path) -> None:
    (directory / "models").mkdir(parents=True)
    (directory / "data").mkdir()
    for index in range(21):
        (directory / "models" / f"model-{index}.weights.best").write_bytes(b"w")
    (directory / "data" / "bearoff_1sided.db").write_bytes(b"b")


def _write_executable(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class PackageMacosAppGuardTest(unittest.TestCase):
    def _make_stub_env(
        self,
        tmp: Path,
        *,
        ps_body: str,
        open_log: Path | None = None,
        osascript_body: str = '#!/bin/sh\necho "missing"\n',
    ) -> dict[str, str]:
        stub_bin = tmp / "stub-bin"
        stub_bin.mkdir()

        _write_executable(stub_bin / "ps", ps_body)
        _write_executable(stub_bin / "codesign", "#!/bin/sh\nexit 0\n")
        _write_executable(stub_bin / "plutil", "#!/bin/sh\nexit 0\n")
        _write_executable(stub_bin / "sips", "#!/bin/sh\nexit 1\n")
        _write_executable(stub_bin / "osascript", osascript_body)

        if open_log is not None:
            _write_executable(
                stub_bin / "open",
                f'#!/bin/sh\nprintf "%s\\n" "$*" > "{open_log}"\n',
            )

        env = os.environ.copy()
        env["PATH"] = f"{stub_bin}:{env.get('PATH', '/usr/bin:/bin')}"
        return env

    def _run_packager(
        self,
        binary: Path,
        app_out: Path,
        env: dict[str, str],
        extra_args: list[str] | None = None,
    ) -> subprocess.CompletedProcess[str]:
        cmd = [
            "bash",
            str(PACKAGE_SCRIPT),
            "--binary",
            str(binary),
            "--output",
            str(app_out),
            *(extra_args or []),
        ]
        return subprocess.run(cmd, env=env, text=True, capture_output=True, check=False)

    def test_bundle_exposes_library_schema_without_launching_it(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            binary = tmp / "neondojo-desktop"
            binary.write_text("test binary", encoding="utf-8")
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")
            app = tmp / "NeonDojo.app"
            _write_puretd_assets(tmp / "puretd")
            env["NEONDOJO_PURETD_HOME"] = str(tmp / "puretd")
            res = self._run_packager(binary, app, env, ["--library-schema", "23"])
            self.assertEqual(res.returncode, 0, res.stderr)
            manifest = app / "Contents" / "Resources" / "library-schema"
            self.assertEqual(manifest.read_text().strip(), "23")
            res = self._run_packager(binary, app, env, ["--library-schema", "invalid"])
            self.assertNotEqual(res.returncode, 0)
            self.assertEqual(manifest.read_text().strip(), "23")

    def test_shell_syntax_is_valid(self) -> None:
        for script in (PACKAGE_SCRIPT, BUILD_SCRIPT, BUNDLE_CHECK_SCRIPT, VERIFY_SCRIPT):
            with self.subTest(script=script.name):
                res = subprocess.run(
                    ["bash", "-n", str(script)], text=True, capture_output=True, check=False
                )
                self.assertEqual(res.returncode, 0, res.stderr)

    def test_warns_only_for_exact_target_bundle_pids_including_spaces(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            out_dir = tmp / "path with spaces"
            out_dir.mkdir()
            app_out = out_dir / "NeonDojo.app"
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")

            target_exec = app_out / "Contents" / "MacOS" / "neondojo-desktop"
            sibling_exec = (
                out_dir / "NeonDojo Preview.app" / "Contents" / "MacOS" / "neondojo-desktop"
            )
            other_exec = tmp / "other" / "NeonDojo.app" / "Contents" / "MacOS" / "neondojo-desktop"

            ps_body = (
                "#!/bin/sh\n"
                f"printf ' 41001 %s\\n' '{target_exec}'\n"
                f"printf '41002 %s --main-library /tmp/lib.sqlite3\\n' '{target_exec}'\n"
                f"printf '41003 %s\\n' '{sibling_exec}'\n"
                f"printf '41004 %s\\n' '{other_exec}'\n"
            )
            env = self._make_stub_env(tmp, ps_body=ps_body)

            res = self._run_packager(binary, app_out, env)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertTrue((app_out / "Contents" / "MacOS" / "neondojo-desktop").is_file())
            self.assertIn("Warning: NeonDojo is still running from this bundle path (PID 41001, 41002).", res.stderr)
            self.assertIn("macOS Accessibility", res.stderr)
            self.assertIn("--restart", res.stderr)
            self.assertNotIn("41003", res.stderr)
            self.assertNotIn("41004", res.stderr)

    def test_no_warning_when_only_other_bundles_are_running(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")

            other_exec = tmp / "NeonDojo Preview.app" / "Contents" / "MacOS" / "neondojo-desktop"
            ps_body = f"#!/bin/sh\nprintf '42001 %s\\n' '{other_exec}'\n"
            env = self._make_stub_env(tmp, ps_body=ps_body)

            res = self._run_packager(binary, app_out, env)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertNotIn("Warning:", res.stderr)

    def test_bundles_neongammon_assets(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            assets = tmp / "_assets"
            (assets / "models").mkdir(parents=True)
            (assets / "data").mkdir()
            (assets / "models" / "sl_s9_purerace.weights.best").write_bytes(b"w")
            (assets / "models" / "README").write_text("not a model", encoding="utf-8")
            (assets / "data" / "bearoff_1sided.db").write_bytes(b"b")
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")

            res = self._run_packager(
                binary, app_out, env, ["--neongammon-assets", str(assets)]
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            bundled = app_out / "Contents" / "Resources" / "neongammon"
            self.assertEqual(
                sorted(p.name for p in (bundled / "models").iterdir()),
                ["sl_s9_purerace.weights.best"],
            )
            self.assertEqual((bundled / "data" / "bearoff_1sided.db").read_bytes(), b"b")

    def test_incomplete_neongammon_assets_fail_without_replacing_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            (app_out / "Contents").mkdir(parents=True)
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            assets = tmp / "_assets"
            (assets / "models").mkdir(parents=True)
            (assets / "models" / "sl_s9_purerace.weights.best").write_bytes(b"w")
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")

            res = self._run_packager(
                binary, app_out, env, ["--neongammon-assets", str(assets)]
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("bearoff_1sided.db", res.stderr)
            self.assertFalse((app_out / "Contents" / "MacOS").exists())

    def test_bundles_puretd_assets_with_their_license(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            assets = tmp / "puretd-assets"
            _write_puretd_assets(assets)
            # Other exports and BGBlitz data beside them stay out of the bundle.
            (assets / "dmp_512_512_256.bin").write_bytes(b"other")
            (assets / "experimental").mkdir()
            (assets / "bebop.dat").write_bytes(b"bgblitz")
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")

            res = self._run_packager(binary, app_out, env, ["--puretd-assets", str(assets)])
            self.assertEqual(res.returncode, 0, res.stderr)
            bundled = app_out / "Contents" / "Resources" / "puretd"
            self.assertEqual(
                sorted(p.name for p in bundled.iterdir()), sorted([*PURETD_FILES, "LICENSE"])
            )
            for name in PURETD_FILES:
                self.assertEqual((bundled / name).read_bytes(), name.encode())
            self.assertEqual((bundled / "LICENSE").read_text(encoding="utf-8"), "MIT")

    def test_puretd_assets_come_from_the_environment_and_a_checkout_license(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            # A PureTD checkout keeps its license beside local-exports.
            exports = tmp / "puretd" / "local-exports"
            _write_puretd_assets(exports, license_text=None)
            (tmp / "puretd" / "LICENSE").write_text("checkout license", encoding="utf-8")
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")
            env["NEONDOJO_PURETD_HOME"] = str(exports)

            res = self._run_packager(binary, app_out, env)
            self.assertEqual(res.returncode, 0, res.stderr)
            bundled = app_out / "Contents" / "Resources" / "puretd"
            self.assertEqual(
                (bundled / "LICENSE").read_text(encoding="utf-8"), "checkout license"
            )
            self.assertTrue((bundled / "bg_bearoff_c.bin").is_file())

    def test_incomplete_puretd_assets_fail_without_replacing_bundle(self) -> None:
        cases = {
            "bg_bearoff_c.bin": lambda d: (d / "bg_bearoff_c.bin").unlink(),
            "cubeless_prob5_768_768_512_256_256.bin": lambda d: (
                d / "cubeless_prob5_768_768_512_256_256.bin"
            ).write_bytes(b""),
            "LICENSE": lambda d: (d / "LICENSE").unlink(),
        }
        for missing, remove in cases.items():
            with self.subTest(missing=missing), tempfile.TemporaryDirectory() as td:
                tmp = Path(td).resolve()
                app_out = tmp / "NeonDojo.app"
                (app_out / "Contents").mkdir(parents=True)
                binary = tmp / "neondojo-desktop"
                binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
                # A license one level up counts only for a checkout's local-exports.
                assets = tmp / "some-directory"
                _write_puretd_assets(assets)
                (tmp / "LICENSE").write_text("unrelated", encoding="utf-8")
                remove(assets)
                env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")

                res = self._run_packager(
                    binary, app_out, env, ["--puretd-assets", str(assets)]
                )
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("incomplete PureTD set", res.stderr)
                self.assertIn(missing, res.stderr)
                self.assertFalse((app_out / "Contents" / "MacOS").exists())

    def test_release_check_requires_both_engines_and_no_bgblitz_data(self) -> None:
        def check(app: Path) -> subprocess.CompletedProcess[str]:
            return subprocess.run(
                ["bash", str(BUNDLE_CHECK_SCRIPT), str(app)],
                text=True,
                capture_output=True,
                check=False,
            )

        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            neongammon = tmp / "_assets"
            _write_neongammon_assets(neongammon)
            puretd = tmp / "puretd-assets"
            _write_puretd_assets(puretd)
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 0\n")
            app = tmp / "NeonDojo.app"
            res = self._run_packager(
                binary,
                app,
                env,
                ["--neongammon-assets", str(neongammon), "--puretd-assets", str(puretd)],
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            resources = app / "Contents" / "Resources"

            res = check(app)
            self.assertEqual(res.returncode, 0, res.stderr)

            for filename, source in (
                ("LICENSE", ROOT / "LICENSE"),
                ("MPL-2.0.txt", ROOT / "backend/licenses/MPL-2.0.txt"),
            ):
                with self.subTest(license=filename):
                    bundled = resources / filename
                    self.assertEqual(bundled.read_bytes(), source.read_bytes())
                    bundled.unlink()
                    res = check(app)
                    self.assertNotEqual(res.returncode, 0)
                    self.assertIn(f"Contents/Resources/{filename}", res.stderr)
                    bundled.write_bytes(source.read_bytes())

            model = resources / "neongammon" / "models" / "model-0.weights.best"
            model.unlink()
            res = check(app)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("expected 21 stage11r networks", res.stderr)
            model.write_bytes(b"w")

            # The bundles of 2.3.0 to 2.4.1: NeonGammon only.
            puretd_bundled = resources / "puretd"
            puretd_aside = tmp / "puretd-aside"
            puretd_bundled.rename(puretd_aside)
            res = check(app)
            self.assertNotEqual(res.returncode, 0)
            for name in (*PURETD_FILES, "LICENSE"):
                self.assertIn(f"Contents/Resources/puretd/{name}", res.stderr)
            self.assertNotIn("neongammon", res.stderr.split("Rebuild the bundle")[0])
            puretd_aside.rename(puretd_bundled)

            (puretd_bundled / "bg_bearoff_c.bin").write_bytes(b"")
            res = check(app)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("puretd/bg_bearoff_c.bin", res.stderr)
            (puretd_bundled / "bg_bearoff_c.bin").write_bytes(b"b")

            (resources / "neongammon" / "data" / "bearoff_1sided.db").unlink()
            res = check(app)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("neongammon/data/bearoff_1sided.db", res.stderr)
            (resources / "neongammon" / "data" / "bearoff_1sided.db").write_bytes(b"b")

            for name in ("bebop.dat", "BGBlitz.weights", "tachiai"):
                with self.subTest(foreign=name):
                    foreign = resources / name
                    foreign.write_bytes(b"x")
                    res = check(app)
                    self.assertNotEqual(res.returncode, 0)
                    self.assertIn(name, res.stderr)
                    foreign.unlink()
            self.assertEqual(check(app).returncode, 0)

            self.assertNotEqual(check(tmp / "missing.app").returncode, 0)

    def test_release_probe_requires_one_executed_test(self) -> None:
        script = VERIFY_SCRIPT.read_text(encoding="utf-8")
        start = script.index("require_one_probe() {")
        guard = script[start:script.index("\n}", start) + 2]
        for passed, ignored in [(1, 0), (0, 0), (0, 1), (2, 0)]:
            with self.subTest(passed=passed, ignored=ignored):
                result = subprocess.run(
                    ["bash", "-c", guard + "\nrequire_one_probe"],
                    input=f"test result: ok. {passed} passed; 0 failed; {ignored} ignored; 0 measured\n",
                    text=True, capture_output=True,
                )
                self.assertEqual(result.returncode == 0, (passed, ignored) == (1, 0))

    def test_release_archive_runs_the_bundle_check(self) -> None:
        archive = VERIFY_SCRIPT.read_text(encoding="utf-8")
        archive = archive[archive.index("archive_release() (") :]
        archive = archive[: archive.index("\n)\n")]
        self.assertLess(
            archive.index('"$root/tools/check_release_bundle.sh" "$standard"'),
            archive.index('tools/macos_release.py" "$standard"'),
        )
        self.assertLess(archive.index("tools/macos_release.py"), archive.index("> SHA256SUMS"))
        self.assertIn('shasum -a 256 -c "$root/tools/puretd/assets.sha256"', archive)
        self.assertIn("engine_installation::release_without_bundled_assets_reports_both_engines_unavailable", archive)
        self.assertEqual(archive.count("| require_one_probe"), 2)
        self.assertIn('NEONDOJO_PURETD_HOME="$resources/puretd"', archive)
        self.assertIn('NEONDOJO_NEONGAMMON_ASSETS="$resources/neongammon"', archive)
        self.assertLess(
            archive.index("engine_installation::bundled_engines_report_release_versions"),
            archive.index('tools/macos_release.py" "$standard"'),
        )

    def test_ps_failure_degrades_gracefully_without_restart_and_errors_with_restart(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")

            open_log = tmp / "open.log"
            env = self._make_stub_env(tmp, ps_body="#!/bin/sh\nexit 1\n", open_log=open_log)

            res = self._run_packager(binary, app_out, env)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertNotIn("Warning:", res.stderr)

            marker = app_out / "Contents" / "marker.txt"
            marker.write_text("existing-bundle", encoding="utf-8")

            res_restart = self._run_packager(binary, app_out, env, extra_args=["--restart"])
            self.assertNotEqual(res_restart.returncode, 0)
            self.assertIn("could not inspect running processes", res_restart.stderr)
            self.assertEqual(marker.read_text(encoding="utf-8"), "existing-bundle")
            self.assertFalse(open_log.exists())

    def test_restart_stops_running_process_replaces_bundle_and_opens_new_app(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            (app_out / "Contents" / "MacOS").mkdir(parents=True)
            marker = app_out / "Contents" / "marker.txt"
            marker.write_text("old-bundle", encoding="utf-8")

            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\necho new-binary\n", encoding="utf-8")

            proc = subprocess.Popen(
                [sys.executable, "-c", "import time; time.sleep(30)"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            reaper = threading.Thread(target=proc.wait, daemon=True)
            reaper.start()
            try:
                target_exec = app_out / "Contents" / "MacOS" / "neondojo-desktop"
                ps_body = f"#!/bin/sh\nprintf '{proc.pid} %s\\n' '{target_exec}'\n"
                open_log = tmp / "open.log"
                env = self._make_stub_env(tmp, ps_body=ps_body, open_log=open_log)

                res = self._run_packager(binary, app_out, env, extra_args=["--restart"])
                self.assertEqual(res.returncode, 0, res.stderr)
                reaper.join(timeout=5)
                self.assertIsNotNone(proc.poll())
                self.assertFalse(marker.exists())
                self.assertEqual(
                    (app_out / "Contents" / "MacOS" / "neondojo-desktop").read_text(encoding="utf-8"),
                    "#!/bin/sh\necho new-binary\n",
                )
                self.assertEqual(open_log.read_text(encoding="utf-8").strip(), str(app_out))
            finally:
                if proc.poll() is None:
                    proc.kill()
                reaper.join(timeout=5)

    def test_restart_uses_appkit_terminate_when_osascript_succeeds(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            (app_out / "Contents" / "MacOS").mkdir(parents=True)
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\necho new-binary\n", encoding="utf-8")

            proc = subprocess.Popen(
                [sys.executable, "-c", "import time; time.sleep(30)"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            reaper = threading.Thread(target=proc.wait, daemon=True)
            reaper.start()
            try:
                target_exec = app_out / "Contents" / "MacOS" / "neondojo-desktop"
                ps_body = f"#!/bin/sh\nprintf '{proc.pid} %s\\n' '{target_exec}'\n"
                open_log = tmp / "open.log"
                osascript_log = tmp / "osascript.log"
                osascript_body = (
                    "#!/bin/sh\n"
                    f'pid=""\nfor arg in "$@"; do pid="$arg"; done\n'
                    f'printf "%s\\n" "$pid" > "{osascript_log}"\n'
                    'kill -TERM "$pid" 2>/dev/null || true\n'
                    'echo "terminated"\n'
                )
                env = self._make_stub_env(
                    tmp,
                    ps_body=ps_body,
                    open_log=open_log,
                    osascript_body=osascript_body,
                )

                res = self._run_packager(
                    binary,
                    app_out,
                    env,
                    extra_args=["--restart"],
                )
                self.assertEqual(res.returncode, 0, res.stderr)
                reaper.join(timeout=5)
                self.assertEqual(osascript_log.read_text(encoding="utf-8").strip(), str(proc.pid))
                self.assertIn("Stopping running NeonDojo instance(s)", res.stderr)
                self.assertEqual(open_log.read_text(encoding="utf-8").strip(), str(app_out))
            finally:
                if proc.poll() is None:
                    proc.kill()
                reaper.join(timeout=5)

    def test_restart_aborts_without_replacing_bundle_when_process_refuses_exit(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            tmp = Path(td).resolve()
            app_out = tmp / "NeonDojo.app"
            (app_out / "Contents" / "MacOS").mkdir(parents=True)
            marker = app_out / "Contents" / "marker.txt"
            marker.write_text("keep-me", encoding="utf-8")

            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\necho new-binary\n", encoding="utf-8")

            proc = subprocess.Popen(
                [
                    sys.executable,
                    "-c",
                    "import signal, sys, time; "
                    "signal.signal(signal.SIGTERM, signal.SIG_IGN); "
                    "print('ready', flush=True); "
                    "time.sleep(30)",
                ],
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                text=True,
            )
            try:
                assert proc.stdout is not None
                self.assertEqual(proc.stdout.readline().strip(), "ready")
                proc.stdout.close()

                target_exec = app_out / "Contents" / "MacOS" / "neondojo-desktop"
                ps_body = f"#!/bin/sh\nprintf '{proc.pid} %s\\n' '{target_exec}'\n"
                open_log = tmp / "open.log"
                env = self._make_stub_env(tmp, ps_body=ps_body, open_log=open_log)
                env["NEONDOJO_RESTART_TIMEOUT_TENTHS"] = "3"

                res = self._run_packager(binary, app_out, env, extra_args=["--restart"])
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("did not exit within timeout", res.stderr)
                self.assertIn(str(proc.pid), res.stderr)
                self.assertEqual(marker.read_text(encoding="utf-8"), "keep-me")
                self.assertFalse(open_log.exists())
                self.assertIsNone(proc.poll())
            finally:
                if proc.poll() is None:
                    os.kill(proc.pid, signal.SIGKILL)
                    proc.wait(timeout=5)


if __name__ == "__main__":
    unittest.main()
