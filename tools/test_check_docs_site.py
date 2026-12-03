"""Exercise the published screenshot check against a local HTTP server."""

import subprocess
import sys
import unittest
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread


ROOT = Path(__file__).resolve().parents[1]
GUIDE_PATH = "/manual/user-guide/"


class PublishedGuideTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        image_dir = ROOT / "docs/user-guide/images"
        cls.images = {
            path.name: path.read_bytes() for path in sorted(image_dir.glob("*.webp"))
        }
        cls.screenshot, cls.other_screenshot = list(cls.images)[:2]

    def run_checker(self, *, references=None, responses=None):
        if references is None:
            references = self.images
        html = "".join(f'<img src="images/{name}">' for name in references)
        routes = {GUIDE_PATH: (HTTPStatus.OK, "text/html", html.encode("utf-8"))}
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

        class ScreenshotServer(ThreadingHTTPServer):
            # The checker opens eight connections in parallel.
            request_queue_size = 16

        with ScreenshotServer(("127.0.0.1", 0), Handler) as server:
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

    def test_accepts_all_35_matching_webp_images(self):
        result = self.run_checker()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Verified all 35 published user guide screenshots", result.stdout)

    def test_rejects_missing_image_reference(self):
        references = [name for name in self.images if name != self.screenshot]
        result = self.run_checker(references=references)
        self.assert_rejected(result, f"{self.screenshot}: missing screenshot reference")

    def test_rejects_duplicate_reference_even_with_35_images_in_html(self):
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


if __name__ == "__main__":
    unittest.main()
