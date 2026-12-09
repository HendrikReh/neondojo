"""Exercise the published screenshot check against a local HTTP server."""

import subprocess
import sys
import tempfile
import unittest
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_docs_site


ROOT = Path(__file__).resolve().parents[1]
GUIDE_PATH = "/manual/user-guide/"


class _DocsTestHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = True
    request_queue_size = 64


class PublishedGuideTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        image_dir = ROOT / "docs/user-guide/images"
        cls.images = {
            path.name: path.read_bytes() for path in sorted(image_dir.glob("*.webp"))
        }
        cls.screenshot, cls.other_screenshot = list(cls.images)[:2]
        cls.page_paths = check_docs_site.user_guide_page_paths(ROOT)

    def run_checker(self, *, references=None, page_references=None, responses=None):
        if page_references is None:
            if references is None:
                references = list(self.images)
            else:
                references = list(references)
            page_references = {path: [] for path in self.page_paths}
            for idx, name in enumerate(references):
                page_references[self.page_paths[idx % len(self.page_paths)]].append(name)

        routes = {}
        for rel_path in self.page_paths:
            names = page_references.get(rel_path, [])
            prefix = "images/" if rel_path == "user-guide/" else "../images/"
            html = "".join(f'<img src="{prefix}{name}">' for name in names)
            routes[f"/manual/{rel_path}"] = (
                HTTPStatus.OK,
                "text/html",
                html.encode("utf-8"),
            )
        routes.update(
            {
                f"{GUIDE_PATH}images/{name}": (HTTPStatus.OK, "image/webp", content)
                for name, content in self.images.items()
            }
        )
        routes.update(responses or {})

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                status, content_type, body = routes.get(
                    self.path, (HTTPStatus.NOT_FOUND, "text/plain", b"")
                )
                try:
                    self.send_response(status)
                    self.send_header("Content-Type", content_type)
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                except (BrokenPipeError, ConnectionResetError):
                    # The checker can reject the response before reading its body.
                    pass

            def log_message(self, fmt, *args):
                pass

        with _DocsTestHTTPServer(("127.0.0.1", 0), Handler) as server:
            thread = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05})
            thread.start()
            try:
                return subprocess.run(
                    [
                        sys.executable,
                        str(ROOT / "tools/check_docs_site.py"),
                        "--published-url",
                        f"http://127.0.0.1:{server.server_port}/manual/",
                    ],
                    capture_output=True,
                    text=True,
                    timeout=20,
                )
            finally:
                server.shutdown()
                thread.join()

    def assert_rejected(self, result, *diagnostics):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        for diagnostic in diagnostics:
            self.assertIn(diagnostic, result.stderr)

    def test_accepts_all_matching_webp_images(self):
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(
            f"Verified all {len(self.images)} published user guide screenshots", result.stdout
        )

    def test_rejects_missing_image_reference(self):
        references = [name for name in self.images if name != self.screenshot]
        result = self.run_checker(references=references)
        self.assert_rejected(result, f"{self.screenshot}: missing screenshot reference")

    def test_rejects_duplicate_reference_even_with_expected_image_count(self):
        references = [name for name in self.images if name != self.screenshot]
        references.append(self.other_screenshot)
        result = self.run_checker(references=references)
        self.assert_rejected(
            result, f"{self.other_screenshot}: duplicate screenshot reference (2)"
        )

    def test_rejects_http_errors_for_a_screenshot(self):
        path = f"{GUIDE_PATH}images/{self.screenshot}"
        for status in (HTTPStatus.NOT_FOUND, HTTPStatus.SERVICE_UNAVAILABLE):
            with self.subTest(status=status):
                result = self.run_checker(responses={path: (status, "text/plain", b"")})
                self.assert_rejected(result, f"{path}: HTTP Error {status.value}")

    def test_rejects_http_error_for_the_guide(self):
        result = self.run_checker(
            responses={GUIDE_PATH: (HTTPStatus.SERVICE_UNAVAILABLE, "text/html", b"")}
        )
        self.assert_rejected(result, f"{GUIDE_PATH}: HTTP Error 503")

    def test_rejects_http_error_for_a_chapter_page(self):
        chapter_path = f"/manual/{self.page_paths[1]}"
        result = self.run_checker(
            responses={chapter_path: (HTTPStatus.NOT_FOUND, "text/html", b"")}
        )
        self.assert_rejected(result, f"{chapter_path}: HTTP Error 404")

    def test_rejects_duplicate_reference_across_chapters(self):
        page_references = {path: [] for path in self.page_paths}
        for idx, name in enumerate(self.images):
            page_references[self.page_paths[idx % len(self.page_paths)]].append(name)
        page_references[self.page_paths[1]].append(self.screenshot)
        result = self.run_checker(page_references=page_references)
        self.assert_rejected(
            result, f"{self.screenshot}: duplicate screenshot reference (2)"
        )

    def test_rejects_html_at_a_screenshot_url(self):
        path = f"{GUIDE_PATH}images/{self.screenshot}"
        result = self.run_checker(
            responses={path: (HTTPStatus.OK, "text/html", b"<p>Unavailable</p>")}
        )
        self.assert_rejected(result, f"{path}: expected image/webp, got text/html")

    def test_rejects_stale_webp_with_http_200(self):
        path = f"{GUIDE_PATH}images/{self.screenshot}"
        stale = self.images[self.other_screenshot]
        result = self.run_checker(responses={path: (HTTPStatus.OK, "image/webp", stale)})
        self.assert_rejected(result, f"{path}: image differs from")


class SourceHeaderTests(unittest.TestCase):
    def test_accepts_static_repo_label_and_version(self):
        html = """
        <a href="https://github.com/HendrikReh/neondojo" class="md-source">
          <div class="md-source__repository">
            HendrikReh/neondojo
            <ul class="md-source__facts">
              <li class="md-source__fact md-source__fact--version">v2.0.0</li>
            </ul>
          </div>
        </a>
        """
        page = check_docs_site.Page(html)
        self.assertEqual(
            check_docs_site.check_source_header(
                Path("index.html"), page, "HendrikReh/neondojo", "v2.0.0"
            ),
            [],
        )

    def test_rejects_missing_version_and_dynamic_source_component(self):
        html = """
        <a href="https://github.com/HendrikReh/neondojo" class="md-source" data-md-component="source">
          <div class="md-source__repository">GitHub</div>
        </a>
        """
        page = check_docs_site.Page(html)
        errors = check_docs_site.check_source_header(
            Path("index.html"), page, "HendrikReh/neondojo", "v2.0.0"
        )
        self.assertEqual(len(errors), 3, errors)
        self.assertIn("expected repository label 'HendrikReh/neondojo'", errors[0])
        self.assertIn("expected header version 'v2.0.0'", errors[1])
        self.assertIn('unexpected data-md-component="source"', errors[2])

    def test_each_repository_widget_needs_its_own_version(self):
        widget = '<div class="md-source__repository">repo{}</div>'
        version = '<li class="md-source__fact--version">v2</li>'
        for versions in [(version, ""), ("", version), (version + version, "")]:
            page = check_docs_site.Page("".join(widget.format(v) for v in versions))
            self.assertTrue(check_docs_site.check_source_header(Path("index.html"), page, "repo", "v2"))

    def test_expected_release_version_checks_both_manifests(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "backend").mkdir()
            (root / "crates/neondojo-desktop").mkdir(parents=True)
            (root / "backend/Cargo.toml").write_text('[package]\nversion = "2.1.0"\n', encoding="utf-8")
            (root / "crates/neondojo-desktop/Cargo.toml").write_text(
                '[package]\nversion = "2.1.0"\n', encoding="utf-8"
            )
            self.assertEqual(check_docs_site.expected_release_version(root), "v2.1.0")

            (root / "crates/neondojo-desktop/Cargo.toml").write_text(
                '[package]\nversion = "2.0.0"\n', encoding="utf-8"
            )
            with self.assertRaisesRegex(ValueError, "Mismatched package versions"):
                check_docs_site.expected_release_version(root)


if __name__ == "__main__":
    unittest.main()
