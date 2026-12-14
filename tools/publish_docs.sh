#!/usr/bin/env bash
# Builds, verifies, and publishes NeonDojo's Zensical handbook. See docs/development/testing.md.
#
#   tools/publish_docs.sh                       verify and publish origin/main to GitHub Pages (gh-pages)
#   tools/publish_docs.sh --ref <ref>           verify and publish another git ref (default: origin/main)
#   tools/publish_docs.sh --dry-run             build and run tools/check_docs_site.py from git archive only
#   tools/publish_docs.sh --zip <tag>           build target/local-release/NeonDojo-Handbook-<ver>-<sha>.zip
#   tools/publish_docs.sh --zip <tag> --upload  attach the ZIP to a release without SHA256SUMS
#
# Uses Zensical 0.1.4 from NEONDOJO_DOCS_PYTHON or local-data/docs-venv/bin/python
# (creating it automatically if absent) and, for publishing or --upload, the
# authenticated GitHub CLI (gh).
set -euo pipefail

usage() { sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; }

repo="HendrikReh/neondojo"
pages_url="https://hendrikreh.github.io/neondojo/"
ref=""
dry_run=0
zip_tag=""
upload=0

while [ $# -gt 0 ]; do
  case "$1" in
    --ref) ref="${2:?--ref needs a git ref}"; shift ;;
    --dry-run) dry_run=1 ;;
    --zip) zip_tag="${2:?--zip needs a release tag}"; shift ;;
    --upload) upload=1 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'Unknown option: %s\n\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ "$upload" = 1 ] && [ -z "$zip_tag" ]; then
  echo "--upload requires --zip <tag>" >&2
  exit 2
fi
if [ "$dry_run" = 1 ] && [ -n "$zip_tag" ]; then
  echo "--dry-run cannot be combined with --zip" >&2
  exit 2
fi

checkout="$(git rev-parse --show-toplevel)"
main="$(dirname "$(git -C "$checkout" rev-parse --path-format=absolute --git-common-dir)")"

if [ -n "${NEONDOJO_DOCS_PYTHON:-}" ]; then
  docs_python="$NEONDOJO_DOCS_PYTHON"
else
  docs_venv="$main/local-data/docs-venv"
  docs_python="$docs_venv/bin/python"
  if [ ! -x "$docs_python" ]; then
    python3.12 -m venv "$docs_venv"
  fi
fi
if ! "$docs_python" -c 'from importlib.metadata import version; assert version("zensical") == "0.1.4"' 2>/dev/null; then
  if [ -n "${NEONDOJO_DOCS_PYTHON:-}" ]; then
    echo "NEONDOJO_DOCS_PYTHON must point to an environment with Zensical 0.1.4." >&2
    exit 1
  fi
  "$docs_python" -m pip install -q zensical==0.1.4
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

build_and_check() {
  local target_ref="$1"
  local dest="$2"
  mkdir -p "$dest"
  git -C "$checkout" archive "$target_ref" | tar -x -C "$dest"
  (
    cd "$dest"
    "$docs_python" -m zensical build --clean --strict
    test -s target/docs-site/index.html
    "$docs_python" tools/check_docs_site.py
  )
}

if [ -n "$zip_tag" ]; then
  git -C "$checkout" rev-parse --verify --quiet "refs/tags/$zip_tag" >/dev/null \
    || { echo "Tag $zip_tag does not exist in this checkout." >&2; exit 1; }
  commit="$(git -C "$checkout" rev-parse --verify "$zip_tag^{commit}")"
  short="$(git -C "$checkout" rev-parse --short=12 "$commit")"
  version="$(git -C "$checkout" show "$commit:crates/neondojo-desktop/Cargo.toml" |
    "$docs_python" -c 'import sys, tomllib; print(tomllib.loads(sys.stdin.read())["package"]["version"])')"
  if [ "${zip_tag#v}" != "$version" ]; then
    printf 'Tag %s does not match the NeonDojo version %s at that commit.\n' "$zip_tag" "$version" >&2
    exit 1
  fi
  if [ "$upload" = 1 ]; then
    assets="$(gh release view "$zip_tag" --repo "$repo" --json assets --jq '.assets[].name')"
    if grep -Fxq SHA256SUMS <<< "$assets"; then
      printf 'Release %s has SHA256SUMS. Publish the handbook with the verified release assets.\n' "$zip_tag" >&2
      exit 1
    fi
  fi
  printf '==> Building handbook ZIP from %s (%s)\n' "$zip_tag" "$short"
  build_and_check "$commit" "$tmp/src"
  out_dir="$main/target/local-release"
  mkdir -p "$out_dir"
  zip_path="$out_dir/NeonDojo-Handbook-$version-$short.zip"
  rm -f "$zip_path"
  ditto -c -k "$tmp/src/target/docs-site" "$zip_path"
  shasum -a 256 "$zip_path"
  if [ "$upload" = 1 ]; then
    gh release upload "$zip_tag" "$zip_path" --repo "$repo"
    echo "Uploaded $(basename "$zip_path") to https://github.com/$repo/releases/tag/$zip_tag"
  fi
  exit 0
fi

if [ -z "$ref" ]; then
  git -C "$checkout" fetch --no-tags origin '+refs/heads/main:refs/remotes/origin/main'
  ref="origin/main"
fi
commit="$(git -C "$checkout" rev-parse --verify "$ref^{commit}")"
short="$(git -C "$checkout" rev-parse --short "$commit")"
printf '==> Building and checking handbook from %s (%s)\n' "$ref" "$short"
build_and_check "$commit" "$tmp/src"

if [ "$dry_run" = 1 ]; then
  echo "Dry run passed ($ref at $short)."
  exit 0
fi

# A push to the configured Pages source is the only deployment trigger.
# Changing the source or requesting another build can publish the same revision twice.
pages_state="$(gh api "repos/$repo/pages" --jq '[.build_type, .source.branch, .source.path] | join(":")')"
if [ "$pages_state" != "legacy:gh-pages:/" ]; then
  echo "Expected GitHub Pages to publish from gh-pages / (root). Check Settings > Pages before publishing." >&2
  exit 1
fi

site_dir="$tmp/src/target/docs-site"
touch "$site_dir/.nojekyll"
git clone -q --depth=1 --no-checkout --branch gh-pages "https://github.com/$repo.git" "$tmp/pages"
(
  cd "$tmp/pages"
  export GIT_WORK_TREE="$site_dir"
  git add -A
  if git diff --cached --quiet; then
    echo "Handbook is unchanged on gh-pages. Skipping push."
  else
    git commit -q -m "Publish NeonDojo handbook from $ref ($short)"
    git push origin HEAD:refs/heads/gh-pages
  fi
)

# Deployments exist even with Actions disabled. Old snapshots can have two
# deployments, so a failed manual rebuild must not mask a successful push.
wait_for_pages() {
  local snapshot="$1" ids="" id state waiting
  printf '==> Waiting for GitHub Pages deployment of %s\n' "$snapshot"
  for _ in {1..60}; do
    if [ -z "$ids" ]; then
      ids="$(gh api "repos/$repo/deployments?environment=github-pages&sha=$snapshot" --jq '.[].id')"
    fi
    waiting=0
    for id in $ids; do
      state="$(gh api "repos/$repo/deployments/$id/statuses?per_page=1" --jq '.[0].state // empty')"
      case "$state" in
        success) return 0 ;;
        ""|queued|pending|in_progress) waiting=1 ;;
      esac
    done
    if [ -n "$ids" ] && [ "$waiting" = 0 ]; then
      echo "No successful GitHub Pages deployment for $snapshot. Deployment $id ended with status $state." >&2
      return 1
    fi
    sleep 5
  done
  echo "Timed out waiting for GitHub Pages to deploy $snapshot." >&2
  return 1
}

wait_for_pages "$(git -C "$tmp/pages" rev-parse HEAD)"

printf '==> Verifying %s\n' "$pages_url"
curl -fsSLI "$pages_url" | grep -iE '^(HTTP/|last-modified:)'
echo "Verified NeonDojo handbook ($short) at $pages_url"
