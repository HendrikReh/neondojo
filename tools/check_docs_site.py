"""Check the generated manual or verify the deployed user guide screenshots."""

import argparse
import sys
import tomllib
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from html.parser import HTMLParser
from functools import partial
from http.client import HTTPException
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.parse import unquote, urljoin, urlsplit
from urllib.request import Request, urlopen


ROOT = Path(__file__).resolve().parents[1]
SCREENSHOT_COUNT = 56


class Page(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.ids = set()
        self.links = []
        self.images = []
        self.icons = []
        self.social_images = []
        self.source_components = 0
        self.source_repos = []
        self._repo_versions = []
        self._repo_depth = 0
        self._repo_text = []
        self._version_depth = 0
        self._version_text = []
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        classes = attrs.get("class", "").split()
        if "id" in attrs:
            self.ids.add(attrs["id"])
        if tag == "a" and "href" in attrs:
            self.links.append(attrs["href"])
        if attrs.get("data-md-component") == "source":
            self.source_components += 1
        if tag == "img" and "src" in attrs:
            self.images.append(attrs["src"])
        if tag == "link" and "icon" in attrs.get("rel", "").split():
            self.icons.append(attrs["href"])
        if tag == "meta" and attrs.get("property") == "og:image":
            self.social_images.append(attrs.get("content"))
        if self._repo_depth > 0:
            self._repo_depth += 1
        elif "md-source__repository" in classes:
            self._repo_versions = []
            self._repo_depth = 1
            self._repo_text = []
        if self._version_depth > 0:
            self._version_depth += 1
        elif self._repo_depth and "md-source__fact--version" in classes:
            self._version_depth = 1
            self._version_text = []

    def handle_endtag(self, tag):
        if self._version_depth > 0:
            self._version_depth -= 1
            if self._version_depth == 0:
                self._repo_versions.append("".join(self._version_text).strip())
        if self._repo_depth > 0:
            self._repo_depth -= 1
            if self._repo_depth == 0:
                self.source_repos.append(("".join(self._repo_text).strip(), self._repo_versions))

    def handle_data(self, data):
        if self._repo_depth == 1:
            self._repo_text.append(data)
        if self._version_depth > 0:
            self._version_text.append(data)


def expected_release_version(root=ROOT):
    versions = {}
    for rel in ("backend/Cargo.toml", "crates/neondojo-desktop/Cargo.toml"):
        with (root / rel).open("rb") as manifest:
            versions[rel] = tomllib.load(manifest)["package"]["version"]
    unique = set(versions.values())
    if len(unique) != 1:
        details = ", ".join(f"{rel}={ver}" for rel, ver in sorted(versions.items()))
        raise ValueError(f"Mismatched package versions: {details}")
    return f"v{unique.pop()}"


def check_source_header(path, page, repo_name, release_version):
    errors = []
    if not page.source_repos or any(name != repo_name for name, _ in page.source_repos):
        errors.append(
            f"{path}: expected repository label {repo_name!r}, found {page.source_repos!r}"
        )
    versions = [values for _, values in page.source_repos]
    if not versions or any(values != [release_version] for values in versions):
        errors.append(
            f"{path}: expected header version {release_version!r}, found {versions!r}"
        )
    if page.source_components:
        errors.append(f'{path}: unexpected data-md-component="source" on static version header')
    return errors


def check():
    with (ROOT / "zensical.toml").open("rb") as config:
        project = tomllib.load(config)["project"]
    site = ROOT / project["site_dir"]
    base = project["site_url"]
    repo = project["repo_url"] + "/"
    repo_name = project.get("repo_name")
    if not repo_name:
        raise ValueError("zensical.toml must set project.repo_name")
    expected_version = expected_release_version()
    release_version = project.get("extra", {}).get("release_version")
    if release_version != expected_version:
        raise ValueError(
            f"zensical.toml project.extra.release_version is {release_version!r}, "
            f"expected {expected_version!r} from Cargo.toml"
        )
    logo = project["theme"]["logo"]
    favicon = project["theme"]["favicon"]
    social_image = project["extra"]["social_image"]
    if (site / logo).read_bytes() != (ROOT / "crates/neondojo-desktop/assets/neondojo-logo.svg").read_bytes():
        raise ValueError("Published logo differs from the application's logo")
    for asset in (favicon, social_image):
        if not (site / asset).is_file() or (site / asset).read_bytes() != (ROOT / asset).read_bytes():
            raise ValueError(f"Missing or outdated handbook asset: {asset}")

    pages = {
        file.relative_to(site): Page(file.read_text(encoding="utf-8"))
        for file in site.rglob("*.html")
    }
    if Path("index.html") not in pages:
        raise ValueError("Missing handbook home page")
    errors = []
    for path, page in pages.items():
        page_url = urljoin(base, path.as_posix())
        if not any(urljoin(page_url, src) == urljoin(base, logo) for src in page.images):
            errors.append(f"{path}: missing logo")
        if not any(urljoin(page_url, src) == urljoin(base, favicon) for src in page.icons):
            errors.append(f"{path}: missing favicon")
        if page.social_images != [urljoin(base, social_image)]:
            errors.append(f"{path}: missing or incorrect social preview")
        errors.extend(check_source_header(path, page, repo_name, release_version))
        for href in page.links + page.images:
            url = urljoin(page_url, href)
            if url.startswith((repo + "blob/main/", repo + "tree/main/")):
                kind, rel = urlsplit(url[len(repo):]).path.split("/main/", 1)
                target = ROOT / unquote(rel)
                exists = target.is_file() if kind == "blob" else target.is_dir()
                if not exists:
                    errors.append(f"{path}: missing repository target {href}")
            elif url.startswith(base):
                parts = urlsplit(url[len(base):])
                rel = Path(unquote(parts.path))
                if (site / rel).is_dir():
                    rel /= "index.html"
                if not (site / rel).is_file():
                    errors.append(f"{path}: missing site target {href}")
                elif (
                    rel in pages
                    and parts.fragment
                    and unquote(parts.fragment) not in pages[rel].ids
                ):
                    errors.append(f"{path}: missing anchor {href}")
            elif not urlsplit(href).scheme and not href.startswith("//"):
                errors.append(f"{path}: relative link leaves the published site: {href}")

    if errors:
        sys.exit("\n".join(sorted(set(errors))))
    print(
        f"Checked links, logo, favicon, social preview, and header version ({release_version}) "
        f"on {len(pages)} HTML pages."
    )
    check_built_guide(site)


def fetch(url, content_type):
    request = Request(url, headers={"Cache-Control": "no-cache"})
    try:
        with urlopen(request, timeout=10) as response:
            if response.status != 200:
                raise ValueError(f"{url}: expected HTTP 200, got {response.status}")
            actual_type = response.headers.get_content_type()
            if actual_type != content_type:
                raise ValueError(f"{url}: expected {content_type}, got {actual_type}")
            return response.read()
    except (OSError, HTTPException) as error:
        raise ValueError(f"{url}: {error}") from error


def user_guide_page_paths(root=ROOT):
    guide_dir = root / "docs/user-guide"
    paths = []
    if (guide_dir / "README.md").is_file():
        paths.append("user-guide/")
    for file in sorted(guide_dir.glob("*.md")):
        if file.name == "README.md":
            continue
        paths.append(f"user-guide/{file.stem}/")
    if not paths:
        raise ValueError(f"No markdown pages found under {guide_dir}")
    return paths


def check_published_guide(base_url):
    base = urlsplit(base_url)
    if base.scheme not in ("http", "https") or not base.netloc:
        raise ValueError("--published-url requires an absolute HTTP or HTTPS URL")
    base_root = base_url.rstrip("/") + "/"
    guide_url = urljoin(base_root, "user-guide/")
    expected = {
        urljoin(guide_url, f"images/{file.name}"): file
        for file in (ROOT / "docs/user-guide/images").glob("*.webp")
    }
    if len(expected) != SCREENSHOT_COUNT:
        raise ValueError(f"Expected {SCREENSHOT_COUNT} source screenshots, found {len(expected)}")

    page_urls = [urljoin(base_root, rel_path) for rel_path in user_guide_page_paths()]
    references = Counter()
    for page_url in page_urls:
        page = Page(fetch(page_url, "text/html").decode("utf-8"))
        for src in page.images:
            if urlsplit(src).path.endswith(".webp"):
                references[urljoin(page_url, src)] += 1
    errors = []
    for url in sorted(expected.keys() - references.keys()):
        errors.append(f"{url}: missing screenshot reference")
    for url in sorted(references.keys() - expected.keys()):
        errors.append(f"{url}: unexpected screenshot reference")
    for url, count in references.items():
        if count > 1:
            errors.append(f"{url}: duplicate screenshot reference ({count})")
    if errors:
        raise ValueError("\n".join(errors))

    def check_image(item):
        url, file = item
        try:
            if fetch(url, "image/webp") != file.read_bytes():
                return f"{url}: image differs from {file.relative_to(ROOT)}"
        except ValueError as error:
            return str(error)

    with ThreadPoolExecutor(max_workers=8) as pool:
        errors = [error for error in pool.map(check_image, sorted(expected.items())) if error]
    if errors:
        raise ValueError("\n".join(errors))
    print(
        f"Verified all {SCREENSHOT_COUNT} published user guide screenshots "
        f"across {len(page_urls)} pages under {guide_url}"
    )


def check_built_guide(site):
    class Handler(SimpleHTTPRequestHandler):
        def log_message(self, fmt, *args):
            pass

    class HandbookServer(ThreadingHTTPServer):
        request_queue_size = 16

    handler = partial(Handler, directory=site)
    with HandbookServer(("127.0.0.1", 0), handler) as server:
        thread = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05})
        thread.start()
        try:
            check_published_guide(f"http://127.0.0.1:{server.server_port}/")
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--published-url", help="Base URL of the deployed documentation site")
    args = parser.parse_args()
    try:
        if args.published_url is not None:
            check_published_guide(args.published_url)
        else:
            check()
    except ValueError as error:
        sys.exit(str(error))
