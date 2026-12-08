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
actions_were_disabled=0
cleanup() {
  if [ "$actions_were_disabled" = 1 ]; then
    gh api -X PUT "repos/$repo/actions/permissions" -F enabled=false >/dev/null 2>&1 \
      || echo "Warning: could not re-disable GitHub Actions on $repo" >&2
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT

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

# Commit the static site as a clean orphan snapshot and push to gh-pages.
site_dir="$tmp/src/target/docs-site"
touch "$site_dir/.nojekyll"
(
  cd "$site_dir"
  git init -q -b gh-pages
  git add -A
  git commit -q -m "Publish NeonDojo handbook from $ref ($short)"
  git push --force "https://github.com/$repo.git" gh-pages:refs/heads/gh-pages
)

# Temporarily enable GitHub Actions if disabled, ensure Pages uses gh-pages,
# trigger pages-build-deployment, and restore Actions on exit.
was_enabled="$(gh api "repos/$repo/actions/permissions" --jq '.enabled')"
if [ "$was_enabled" = "false" ]; then
  printf '==> Temporarily enabling GitHub Actions on %s\n' "$repo"
  gh api -X PUT "repos/$repo/actions/permissions" -F enabled=true >/dev/null
  actions_were_disabled=1
fi

pages_state="$(gh api "repos/$repo/pages" --jq '[.build_type, (.source.branch // ""), (.source.path // "")] | join(":")')"
if [ "$pages_state" != "legacy:gh-pages:/" ]; then
  gh api -X PUT "repos/$repo/pages" --input - >/dev/null <<'EOF'
{"build_type":"legacy","source":{"branch":"gh-pages","path":"/"}}
EOF
fi

before_id="$(gh run list --repo "$repo" --branch gh-pages --limit 1 --json databaseId --jq '.[0].databaseId // 0')"
printf '==> Triggering GitHub Pages deployment from gh-pages\n'
gh api -X POST "repos/$repo/pages/builds" >/dev/null

run_id=""
for _ in $(seq 1 30); do
  cand="$(gh run list --repo "$repo" --branch gh-pages --limit 1 --json databaseId --jq '.[0].databaseId // 0')"
  if [ -n "$cand" ] && [ "$cand" != "$before_id" ]; then
    run_id="$cand"
    break
  fi
  sleep 2
done
[ -n "$run_id" ] || { echo "Timed out waiting for pages-build-deployment run to appear." >&2; exit 1; }

printf '==> Watching pages-build-deployment run %s\n' "$run_id"
gh run watch "$run_id" --repo "$repo" --exit-status

# Restore Actions before the final HTTP check so any curl error cannot skip cleanup.
if [ "$actions_were_disabled" = 1 ]; then
  gh api -X PUT "repos/$repo/actions/permissions" -F enabled=false >/dev/null
  actions_were_disabled=0
fi

printf '==> Verifying %s\n' "$pages_url"
curl -fsSLI "$pages_url" | grep -iE '^(HTTP/|last-modified:)'
echo "Published NeonDojo handbook ($short) to $pages_url"
