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

    def test_shell_syntax_is_valid(self) -> None:
        for script in (PACKAGE_SCRIPT, BUILD_SCRIPT):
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
            standalone_exec = (
                out_dir / "NeonDojo Standalone.app" / "Contents" / "MacOS" / "neondojo-desktop"
            )
            other_exec = tmp / "other" / "NeonDojo.app" / "Contents" / "MacOS" / "neondojo-desktop"

            ps_body = (
                "#!/bin/sh\n"
                f"printf ' 41001 %s\\n' '{target_exec}'\n"
                f"printf '41002 %s --main-library /tmp/lib.sqlite3\\n' '{target_exec}'\n"
                f"printf '41003 %s\\n' '{standalone_exec}'\n"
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

            other_exec = tmp / "NeonDojo Standalone.app" / "Contents" / "MacOS" / "neondojo-desktop"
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
            app_out = tmp / "NeonDojo Standalone.app"
            (app_out / "Contents" / "MacOS").mkdir(parents=True)
            binary = tmp / "neondojo-desktop"
            binary.write_text("#!/bin/sh\necho new-standalone\n", encoding="utf-8")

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
                    extra_args=["--standalone-sqlite", "--restart"],
                )
                self.assertEqual(res.returncode, 0, res.stderr)
                reaper.join(timeout=5)
                self.assertEqual(osascript_log.read_text(encoding="utf-8").strip(), str(proc.pid))
                self.assertIn("Stopping running NeonDojo Standalone instance(s)", res.stderr)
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
