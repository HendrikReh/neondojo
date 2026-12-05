#!/usr/bin/env bash
# Verify NeonDojo on the target Mac. See docs/development/testing.md#local-verification.
#
#   tools/verify_local.sh                 verify the committed HEAD in a clean worktree
#   tools/verify_local.sh --in-place      verify this checkout, uncommitted changes included
#   tools/verify_local.sh --standalone    also run the standalone SQLite checks
#   tools/verify_local.sh --commit <rev>  verify another commit in the clean worktree
#   tools/verify_local.sh --docs          build and check the handbook
#   tools/verify_local.sh --neongammon    run NeonGammon (native) on the pinned 4.1.0 assets
#   tools/verify_local.sh --tachiai       check TachiAI against BGBlitz's results; none may be skipped
#   tools/verify_local.sh --release       verify, build and archive both editions and the handbook
#
# NEONDOJO_TEST_DATABASE_URL overrides the PostgreSQL maintenance database
# (default: the Compose server on port 54329). It applies only to the test
# commands, so later app launches keep their library connection.
# TACHIAI_ORACLE_DIR overrides where --tachiai reads BGBlitz's results
# (default: local-data/tachiai-oracle in the main checkout).
set -euo pipefail

usage() { sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; }

in_place=0
standalone=0
documentation=0
neongammon=0
tachiai=0
release=0
rev=HEAD
while [ $# -gt 0 ]; do
  case "$1" in
    --in-place) in_place=1 ;;
    --standalone) standalone=1 ;;
    --docs) documentation=1 ;;
    --neongammon) neongammon=1 ;;
    --tachiai) tachiai=1 ;;
    --release)
      release=1
      standalone=1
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

database_url="${NEONDOJO_TEST_DATABASE_URL:-postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres}"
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

check_database() {
  local pg_isready
  pg_isready="$(command -v pg_isready || echo "$(brew --prefix postgresql@16 2>/dev/null)/bin/pg_isready")"
  if ! "$pg_isready" -q -d "$database_url"; then
    echo "PostgreSQL is not reachable at the test URL. Start it with: docker compose up -d --wait db" >&2
    echo "or set NEONDOJO_TEST_DATABASE_URL to a maintenance database whose role has CREATEDB." >&2
    return 1
  fi
}

check_openapi() {
  local generated
  generated="$root/target/local-desktop/verified-openapi.json"
  cargo run --release --locked --quiet -p neondojo --example openapi > "$generated"
  diff -u docs/openapi.json "$generated"
}

standalone_parity() {
  local pg_bin run_dir
  pg_bin="$(brew --prefix postgresql@16)/bin"
  ./tools/with_standalone_sqlite.sh cargo build --locked --release \
    --features standalone-sqlite --target-dir target/local-desktop \
    -p neondojo-desktop --example decision_review_smoke
  # Keep the PostgreSQL Unix socket address short.
  run_dir="$(mktemp -d /tmp/neondojo-verify.XXXXXX)"
  # Without a locale, PostgreSQL on macOS stops at startup ("postmaster became
  # multithreaded"). Agents and background shells often have none.
  if ! LC_ALL="${LC_ALL:-en_US.UTF-8}" python3 -B tools/perf/compare_decision_list.py --storage-only \
      --pg-bin "$pg_bin" --work-dir "$run_dir/parity"; then
    cat "$run_dir/parity/comparison.log" "$run_dir/parity/postgres.log" 2>/dev/null || true
    rm -rf "$run_dir"
    return 1
  fi
  rm -rf "$run_dir"
}

standalone_restore() {
  ./tools/with_standalone_sqlite.sh cargo test --locked --release \
    --target-dir target/local-desktop -p neondojo --lib decision_library::sqlite \
    -- --test-threads=1
}

standalone_gpui() {
  ./tools/with_standalone_sqlite.sh cargo test --locked --release \
    --features standalone-sqlite --target-dir target/local-desktop -p neondojo-desktop --lib \
    decision_review::tests:: -- --test-threads=1
}

# Installs the hash-locked wheels into a reusable environment under target/;
# NeonGammon (native) loads its networks and bearoff database from the
# wheel's assets. The release wheel lives in the private NeonGammon repository, which pip
# cannot read. The wheels come from the local installation in
# local-data/neongammon-<version>/wheels or, failing that, from the
# authenticated GitHub CLI. Pip installs offline and checks every hash.
install_neongammon() {
  local requirements="$1" venv="$2" pin="$3" wheels local_lock
  wheels="$main_checkout/local-data/neongammon-$pin/wheels"
  if ! ls "$wheels"/neongammon-"$pin"-cp312-*.whl >/dev/null 2>&1; then
    wheels="$venv.wheels"
    mkdir -p "$wheels"
    if ! gh release download "v$pin" --repo HendrikReh/neongammon \
        --pattern '*-cp312-cp312-*_arm64.whl' --dir "$wheels" --skip-existing; then
      echo "No NeonGammon $pin wheel in $main_checkout/local-data/neongammon-$pin/wheels, and gh could not download it." >&2
      echo "Install it as described in docs/open-sage-local.md, or set NEONDOJO_NEONGAMMON_ASSETS." >&2
      return 1
    fi
  fi
  local_lock="$(mktemp)"
  sed '/^--find-links /d' "$requirements" > "$local_lock"
  rm -rf "$venv"
  python3.12 -m venv "$venv"
  if ! "$venv/bin/python" -m pip install --quiet --only-binary=:all: --require-hashes \
      --find-links "$wheels" -r "$local_lock"; then
    rm -rf "$venv" "$local_lock"
    return 1
  fi
  rm -f "$local_lock"
  cp "$requirements" "$venv/verified-requirements"
}

# Runs NeonGammon (native) on the pinned assets: the live analysis test and
# the comparison with the 4.1.0 wheel's recorded answers. The assets'
# digests are checked when the engine loads them.
check_neongammon() {
  local requirements=tools/open-sage/requirements-macos-arm64.lock
  local assets="${NEONDOJO_NEONGAMMON_ASSETS:-}"
  local key venv pin
  pin=$(sed -n 's/^neongammon==\([^ ]*\).*/\1/p' "$requirements")
  if [ -z "$assets" ]; then
    key=$(shasum -a 256 "$requirements" | cut -c 1-12)
    venv="$root/target/neongammon-$key"
    if ! cmp -s "$requirements" "$venv/verified-requirements"; then
      install_neongammon "$requirements" "$venv" "$pin"
    fi
    assets="$venv/lib/python3.12/site-packages/neongammon/_assets"
  fi
  env DATABASE_URL="$database_url" NEONDOJO_NEONGAMMON_ASSETS="$assets" \
    cargo test --locked --release -p neondojo --test integration -- \
    open_sage::native_checker_cube_and_match_analysis --exact --ignored --test-threads=1
  env NEONDOJO_NEONGAMMON_ASSETS="$assets" \
    cargo test --locked --release -p neondojo --lib -- \
    engines::process::native_tests::native_matches_the_recorded_wheel --exact --ignored
}

# The workspace tests run TachiAI's oracle tests too, but those skip without
# BGBlitz or its results, which a clean worktree never holds. Here they must
# all run: the results come from the main checkout's ignored local-data/.
check_tachiai() {
  local oracle="${TACHIAI_ORACLE_DIR:-$main_checkout/local-data/tachiai-oracle}"
  if [ ! -d "$oracle" ]; then
    echo "No BGBlitz results in $oracle." >&2
    echo "Make them as described in docs/development/testing.md#tachiai-checks-against-bgblitz, or set TACHIAI_ORACLE_DIR." >&2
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

archive_release() (
  local standard="$CARGO_TARGET_DIR/NeonDojo.app"
  local standalone_app="$CARGO_TARGET_DIR/NeonDojo Standalone.app"
  local version standalone_version short output scratch
  version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$standard/Contents/Info.plist")
  standalone_version=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$standalone_app/Contents/Info.plist")
  test "$version" = "$standalone_version"
  short=$(git rev-parse --short=12 "$commit")
  mkdir -p "$root/target/local-release"
  scratch=$(mktemp -d "$root/target/local-release/staging.XXXXXX")
  output="$root/target/local-release/$commit-${scratch##*.}"
  trap 'rm -rf -- "$scratch"' EXIT
  codesign --verify --strict "$standard"
  codesign --verify --strict "$standalone_app"
  lipo -verify_arch arm64 "$standard/Contents/MacOS/neondojo-desktop"
  lipo -verify_arch arm64 "$standalone_app/Contents/MacOS/neondojo-desktop"
  test "$("$standalone_app/Contents/MacOS/neondojo-desktop" --sqlite-version)" = 3.51.3
  ditto -c -k --sequesterRsrc --keepParent "$standard" "$scratch/NeonDojo-$version-$short-arm64.zip"
  ditto -c -k --sequesterRsrc --keepParent "$standalone_app" "$scratch/NeonDojo-Standalone-$version-$short-arm64.zip"
  ditto -c -k "$root/target/docs-site" "$scratch/NeonDojo-Handbook-$version-$short.zip"
  printf '%s\n' "$commit" > "$scratch/COMMIT"
  (cd "$scratch" && shasum -a 256 ./*.zip > SHA256SUMS)
  mv "$scratch" "$output"
  printf 'Release assets: %s\n' "$output"
)

echo "Verifying $label ($(rustc --version))"
step "PostgreSQL test server" check_database
step "cargo fmt" cargo fmt --all --check
step "Clippy" cargo clippy --locked --release --workspace --all-targets -- -D warnings
step "Rust unit tests" env DATABASE_URL="$database_url" RUST_MIN_STACK=16777216 \
  cargo test --locked --release --workspace --lib --bins -- --test-threads=1
step "Rust integration tests" env DATABASE_URL="$database_url" RUST_MIN_STACK=16777216 \
  cargo test --locked --release --workspace --test '*'
step "Rust documentation tests" env DATABASE_URL="$database_url" RUST_MIN_STACK=16777216 \
  cargo test --locked --release --workspace --doc
step "OpenAPI document" check_openapi
step "Python tools" python3 -m unittest discover -s tools -p 'test_*.py'
if [ "$standalone" = 1 ]; then
  step "Standalone bundle" ./tools/build_local_desktop.sh --standalone-sqlite --locked
  step "Standalone WC2014 parity" standalone_parity
  step "Standalone SQLite integration" standalone_restore
  step "Standalone GPUI reviewer" standalone_gpui
fi
if [ "$neongammon" = 1 ]; then
  step "NeonGammon (native) on the pinned assets" check_neongammon
fi
if [ "$tachiai" = 1 ]; then
  step "TachiAI against BGBlitz" check_tachiai
fi
if [ "$documentation" = 1 ]; then
  step "Handbook" check_documentation
fi
if [ "$release" = 1 ]; then
  step "PostgreSQL desktop bundle" ./tools/build_local_desktop.sh --locked
  step "Release ZIPs and checksums" archive_release
fi
printf '\nAll checks passed for %s in %ss.\n' "$label" "$((SECONDS - started))"
