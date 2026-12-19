#!/usr/bin/env bash
# Verify NeonDojo on the target Mac. See docs/development/testing.md#local-verification.
#
#   tools/verify_local.sh                 verify the committed HEAD in a clean worktree
#   tools/verify_local.sh --in-place      verify this checkout, uncommitted changes included
#   tools/verify_local.sh --commit <rev>  verify another commit in the clean worktree
#   tools/verify_local.sh --docs          build and check the handbook
#   tools/verify_local.sh --neongammon    run NeonGammon on the pinned 6.0.0 assets
#   tools/verify_local.sh --tachiai       check TachiAI against BGBlitz's results; none may be skipped
#   tools/verify_local.sh --release       verify, build and archive the desktop app and the handbook
#
# TACHIAI_ORACLE_DIR overrides where --tachiai reads BGBlitz's results
# (default: local-data/tachiai-oracle in the main checkout).
set -euo pipefail

usage() { sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; }

in_place=0
documentation=0
neongammon=0
tachiai=0
release=0
rev=HEAD
while [ $# -gt 0 ]; do
  case "$1" in
    --in-place) in_place=1 ;;
    --docs) documentation=1 ;;
    --neongammon) neongammon=1 ;;
    --tachiai) tachiai=1 ;;
    --release)
      release=1
      documentation=1
      neongammon=1
      tachiai=1
      ;;
    --commit) rev="${2:?--commit needs a revision}"; shift ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'Unknown option: %s\n\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done
if [ "$in_place" = 1 ] && [ "$rev" != HEAD ]; then
  echo "--commit verifies a clean worktree and cannot be combined with --in-place" >&2
  exit 2
fi

if [ "$in_place" = 1 ] && [ "$release" = 1 ]; then
  echo "Release assets require a committed revision. Use --release without --in-place." >&2
  exit 2
fi

checkout="$(git rev-parse --show-toplevel)"
# The main checkout holds local-data/, also when this runs from a worktree.
main_checkout="$(dirname "$(git -C "$checkout" rev-parse --path-format=absolute --git-common-dir)")"

if [ "$in_place" = 1 ]; then
  root="$checkout"
  label="$(git -C "$root" rev-parse --short HEAD) with uncommitted changes"
else
  commit="$(git -C "$checkout" rev-parse --verify "$rev^{commit}")"
  if [ "$rev" = HEAD ] && [ -n "$(git -C "$checkout" status --porcelain)" ]; then
    echo "Note: uncommitted changes in $checkout are not part of this run. Commit them, or use --in-place."
  fi
  # The verification worktree keeps its build cache between runs.
  main="$main_checkout"
  root="$main/target/worktrees/verify-local"
  lock="$main/target/worktrees/verify-local.lock"
  mkdir -p "$main/target/worktrees"
  if ! mkdir "$lock" 2>/dev/null; then
    echo "Another verification run holds $lock. Remove it if no run is active." >&2
    exit 1
  fi
  trap 'rmdir "$lock"' EXIT
  # Cargo resolves ../puretd from the verification checkout. Keep older
  # checkouts and their sibling links intact when the pinned source changes.
  if git -C "$main" cat-file -e "$commit:tools/puretd/revision" 2>/dev/null; then
    pin=$(git -C "$main" show "$commit:tools/puretd/revision")
    [[ "$pin" =~ ^[0-9a-f]{40}$ ]] || { echo "Invalid PureTD revision" >&2; exit 1; }
    parent="$main/target/worktrees/$pin"
    root="$parent/verify-local"
    mkdir -p "$parent"
    source_repo="$checkout/../puretd"
    if [ ! -e "$source_repo/.git" ]; then source_repo="$main/../puretd"; fi
    if ! git -C "$source_repo" cat-file -e "$pin^{commit}" 2>/dev/null; then
      echo "Fetch PureTD revision $pin in $source_repo before verifying." >&2
      exit 1
    fi
    # Export just the Rust crates and their native build inputs. Compare
    # cached sources on reuse so a local edit cannot enter a release.
    staged=$(mktemp -d "$parent/source.XXXXXX")
    trap 'rm -rf -- "$staged"; rmdir "$lock"' EXIT
    git -C "$source_repo" archive "$pin" rust c_api c_engine c_inference LICENSE | tar -xf - -C "$staged"
    if [ -e "$parent/puretd" ] || [ -L "$parent/puretd" ]; then
      diff -qr "$staged" "$parent/puretd"
    else
      mv "$staged" "$parent/puretd"
    fi
  fi
  if git -C "$main" cat-file -e "$commit:tools/neongammon/revision" 2>/dev/null; then
    ng_pin=$(git -C "$main" show "$commit:tools/neongammon/revision")
    [[ "$ng_pin" =~ ^[0-9a-f]{40}$ ]] || { echo "Invalid NeonGammon revision" >&2; exit 1; }
    ng_parent="$main/target/worktrees/neongammon-$ng_pin"
    mkdir -p "$ng_parent"
    ng_repo=""
    for cand in "$checkout/../neongammon" "$checkout/../bgsage" "$main/../neongammon" "$main/../bgsage"; do
      if [ -e "$cand/.git" ]; then
        ng_repo="$cand"
        break
      fi
    done
    if [ -z "$ng_repo" ] || ! git -C "$ng_repo" cat-file -e "$ng_pin^{commit}" 2>/dev/null; then
      echo "Fetch NeonGammon revision $ng_pin in ../neongammon or ../bgsage before verifying." >&2
      exit 1
    fi
    ng_staged=$(mktemp -d "$ng_parent/source.XXXXXX")
    git -C "$ng_repo" archive "$ng_pin" cpp LICENSE | tar -xf - -C "$ng_staged"
    if [ -e "$ng_parent/neongammon" ] || [ -L "$ng_parent/neongammon" ]; then
      diff -qr "$ng_staged" "$ng_parent/neongammon"
      rm -rf -- "$ng_staged"
    else
      mv "$ng_staged" "$ng_parent/neongammon"
    fi
    export NEONDOJO_NEONGAMMON_SRC="$ng_parent/neongammon"
  fi
  if [ ! -e "$root/.git" ]; then
    git -C "$main" worktree add --detach "$root" "$commit" >/dev/null
  fi
  changes="$(git -C "$root" status --porcelain --untracked-files=all --ignored=matching)"
  # Zensical's ignored .cache holds generated handbook data.
  if [ -n "$(printf '%s\n' "$changes" | sed -e '/^!! target\/$/d' -e '/^!! \.cache\//d')" ]; then
    echo "The verification worktree contains changes outside its build caches: $root" >&2
    exit 1
  fi
  git -C "$root" checkout --quiet --detach --no-overwrite-ignore "$commit"
  label="$(git -C "$root" rev-parse --short HEAD) in a clean worktree"
fi

cd "$root"
export CARGO_TARGET_DIR="$root/target/local-desktop"
export PYTHONDONTWRITEBYTECODE=1
if [ "$(uname -s)" = Darwin ] && [ -z "${DEVELOPER_DIR:-}" ] && ! xcrun -f metal >/dev/null 2>&1; then
  for candidate in "/Volumes/OWC Envoy Ultra/Applications/Xcode.app/Contents/Developer" "/Applications/Xcode.app/Contents/Developer"; do
    if DEVELOPER_DIR="$candidate" xcrun -f metal >/dev/null 2>&1; then
      export DEVELOPER_DIR="$candidate"
      break
    fi
  done
fi
started=$SECONDS
step() {
  local name="$1"; shift
  local t=$SECONDS
  printf '\n==> %s\n' "$name"
  "$@"
  printf '    %s: %ss\n' "$name" "$((SECONDS - t))"
}

# Verifies the hash-locked release wheel and extracts its assets directly
# into a reusable directory under target/ (no Python venv or NumPy required).
# The release wheel lives in the private NeonGammon repository and comes from
# local-data/neongammon-<version>/wheels or, failing that, from the
# authenticated GitHub CLI.
extract_neongammon_assets() {
  local manifest="$1" assets_dir="$2" pin="$3" wheel_name="$4" wheel_dir wheel
  wheel_dir="$main_checkout/local-data/neongammon-$pin/wheels"
  wheel="$wheel_dir/$wheel_name"
  if [ ! -f "$wheel" ]; then
    wheel_dir="$assets_dir.wheels"
    mkdir -p "$wheel_dir"
    wheel="$wheel_dir/$wheel_name"
    if ! gh release download "v$pin" --repo HendrikReh/neongammon \
        --pattern "$wheel_name" --dir "$wheel_dir" --skip-existing; then
      echo "No NeonGammon $pin wheel in $main_checkout/local-data/neongammon-$pin/wheels, and gh could not download it." >&2
      echo "Extract it as described in docs/neongammon-native.md, or set NEONDOJO_NEONGAMMON_ASSETS." >&2
      return 1
    fi
  fi
  python3 "$root/tools/neongammon/extract_assets.py" \
    --manifest "$manifest" --wheel "$wheel" --output "$assets_dir"
}

# Resolve once so the port's fixture tests, backend and packager all use
# the same verified files, including when extracted under target/.
prepare_neongammon() {
  local manifest=tools/neongammon/wheel-macos-arm64.sha256
  local assets="${NEONDOJO_NEONGAMMON_ASSETS:-}"
  local key pin wheel_name
  wheel_name=$(awk '!/^#/ && NF == 2 { print $2; exit }' "$manifest")
  pin=$(printf '%s\n' "$wheel_name" | sed -n 's/^neongammon-\([^-]*\)-.*/\1/p')
  if [ -z "$assets" ]; then
    if [ -d "$main_checkout/local-data/neongammon-$pin/assets" ] \
        && cmp -s "$manifest" "$main_checkout/local-data/neongammon-$pin/assets/verified-manifest"; then
      assets="$main_checkout/local-data/neongammon-$pin/assets"
    else
      key=$(shasum -a 256 "$manifest" | cut -c 1-12)
      assets="$root/target/neongammon-$key/assets"
      if ! cmp -s "$manifest" "$assets/verified-manifest"; then
        extract_neongammon_assets "$manifest" "$assets" "$pin" "$wheel_name"
      fi
    fi
  fi
  export NEONDOJO_NEONGAMMON_ASSETS="$assets"
}

check_neongammon() {
  cargo test --locked --release -p neongammon-engine --test stage13
  cargo test --locked --release -p neondojo --test library_facade -- \
    neongammon::native_checker_cube_and_match_analysis --exact --ignored --test-threads=1
  cargo test --locked --release -p neondojo --lib -- \
    engines::process::native_tests::native_stage13_exercises_checker_cube_presets_and_rollouts --exact --ignored
  env RUST_MIN_STACK=16777216 \
    cargo test --locked --release -p neondojo --lib \
    runtime::tests::a_library_worker_runs_ -- --ignored --test-threads=1
}

# The workspace tests run TachiAI's oracle tests too, but those skip without
# BGBlitz or its results, which a clean worktree never holds. Here they must
# all run: the results come from the main checkout's ignored local-data/.
check_tachiai() {
  local oracle="${TACHIAI_ORACLE_DIR:-$main_checkout/local-data/tachiai-oracle}"
  if [ ! -d "$oracle" ]; then
    echo "No BGBlitz results in $oracle." >&2
    echo "Make them as described in docs/development/testing.md#engine-parity-checks, or set TACHIAI_ORACLE_DIR." >&2
    return 1
  fi
  env TACHIAI_ORACLE_DIR="$oracle" TACHIAI_ORACLE_REQUIRED=1 \
    cargo test --locked --release -p neondojo-tachiai
}

check_documentation() {
  local docs_python="${NEONDOJO_DOCS_PYTHON:-$root/target/docs-venv/bin/python}"
  if [ ! -x "$docs_python" ] && [ -z "${NEONDOJO_DOCS_PYTHON:-}" ]; then
    python3.12 -m venv "$root/target/docs-venv"
  fi
  if ! "$docs_python" -c 'from importlib.metadata import version; assert version("zensical") == "0.1.4"' 2>/dev/null; then
    if [ -n "${NEONDOJO_DOCS_PYTHON:-}" ]; then
      echo "NEONDOJO_DOCS_PYTHON must point to an environment with Zensical 0.1.4." >&2
      return 1
    fi
    "$docs_python" -m pip install zensical==0.1.4
  fi
  "$docs_python" -m zensical build --clean --strict
  "$docs_python" tools/check_docs_site.py
}

# Cargo exits successfully even when an exact filter selects no tests.
require_one_probe() {
  awk '
    { print }
    /^test result: ok[.] 1 passed; 0 failed; 0 ignored;/ { passed++ }
    END {
      if (passed != 1) {
        print "Expected one passing release engine probe" > "/dev/stderr"
        exit 1
      }
    }'
}

archive_release() (
  local standard="$CARGO_TARGET_DIR/NeonDojo.app"
  local version short output scratch
  version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$standard/Contents/Info.plist")
  short=$(git rev-parse --short=12 "$commit")
  mkdir -p "$root/target/local-release"
  scratch=$(mktemp -d "$root/target/local-release/staging.XXXXXX")
  output="$root/target/local-release/$commit-${scratch##*.}"
  trap 'rm -rf -- "$scratch"' EXIT
  codesign --verify --strict "$standard"
  # The packager only notes engine files it could not find; a release needs them.
  "$root/tools/check_release_bundle.sh" "$standard"
  local resources="$standard/Contents/Resources"
  (cd "$resources/puretd" && shasum -a 256 -c "$root/tools/puretd/assets.sha256")
  # The release backend must not discover the build checkout without a bundle.
  env -u NEONDOJO_PURETD_HOME -u NEONDOJO_NEONGAMMON_ASSETS -u NEONGAMMON_MODELS_DIR \
    cargo test --locked --release -p neondojo --test library_facade -- \
    engine_installation::release_without_bundled_assets_reports_both_engines_unavailable --exact --ignored --test-threads=1 | require_one_probe
  # Open the packaged files in a fresh process. The NeonGammon loader
  # verifies every expected network and the bearoff database by digest.
  env NEONDOJO_PURETD_HOME="$resources/puretd" NEONDOJO_NEONGAMMON_ASSETS="$resources/neongammon" \
    cargo test --locked --release -p neondojo --test library_facade -- \
    engine_installation::bundled_engines_report_release_versions --exact --ignored --test-threads=1 | require_one_probe
  lipo -verify_arch arm64 "$standard/Contents/MacOS/neondojo-desktop"
  test "$("$standard/Contents/MacOS/neondojo-desktop" --sqlite-version)" = 3.51.3
  python3 "$root/tools/macos_release.py" "$standard" "$scratch/NeonDojo-$version-$short-arm64.zip"
  ditto -c -k "$root/target/docs-site" "$scratch/NeonDojo-Handbook-$version-$short.zip"
  printf '%s\n' "$commit" > "$scratch/COMMIT"
  (cd "$scratch" && shasum -a 256 ./*.zip > SHA256SUMS)
  mv "$scratch" "$output"
  printf 'Release assets: %s\n' "$output"
)

echo "Verifying $label ($(rustc --version))"
# Format every workspace member. --all also traverses external PureTD path dependencies.
format_workspace() {
  local packages=() name
  while IFS= read -r name; do packages+=(-p "$name"); done < <(
    cargo metadata --format-version 1 --no-deps --locked |
      python3 -c 'import json, sys; data = json.load(sys.stdin); print(*(p["name"] for p in data["packages"] if p["id"] in data["workspace_members"]), sep="\n")'
  )
  test "${#packages[@]}" -gt 0 && cargo fmt --check "${packages[@]}"
}
step "cargo fmt" format_workspace
if [ "$neongammon" = 1 ]; then
  step "Prepare NeonGammon assets" prepare_neongammon
fi
step "Clippy" cargo clippy --locked --release --workspace --all-targets -- -D warnings
step "Rust unit and integration tests" env RUST_MIN_STACK=16777216 \
  cargo test --locked --release --workspace --tests -- --test-threads=1
step "Rust documentation tests" env RUST_MIN_STACK=16777216 \
  cargo test --locked --release --workspace --doc
step "Python tools" python3 -m unittest discover -s tools -p 'test_*.py'
if [ "$neongammon" = 1 ]; then
  step "NeonGammon on the pinned assets" check_neongammon
fi
if [ "$tachiai" = 1 ]; then
  step "TachiAI against BGBlitz" check_tachiai
fi
if [ "$documentation" = 1 ]; then
  step "Handbook" check_documentation
fi
if [ "$release" = 1 ]; then
  step "SQLite desktop bundle" ./tools/build_local_desktop.sh --locked
  step "Release ZIPs and checksums" archive_release
fi
printf '\nAll checks passed for %s in %ss.\n' "$label" "$((SECONDS - started))"
