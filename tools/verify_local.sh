#!/usr/bin/env bash
# Runs the default verification tier on this Mac: the checks the retired
# GitHub Actions workflows ran. See docs/development/testing.md#local-verification.
#
#   tools/verify_local.sh                 verify the committed HEAD in a clean worktree
#   tools/verify_local.sh --in-place      verify this checkout, uncommitted changes included
#   tools/verify_local.sh --standalone    also run the standalone SQLite checks
#   tools/verify_local.sh --commit <rev>  verify another commit in the clean worktree
#
# NEONDOJO_TEST_DATABASE_URL overrides the PostgreSQL maintenance database
# (default: the Compose server on port 54329). It applies only to the test
# commands, so later app launches keep their library connection.
set -euo pipefail

usage() { sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; }

in_place=0
standalone=0
rev=HEAD
while [ $# -gt 0 ]; do
  case "$1" in
    --in-place) in_place=1 ;;
    --standalone) standalone=1 ;;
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

database_url="${NEONDOJO_TEST_DATABASE_URL:-postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres}"
checkout="$(git rev-parse --show-toplevel)"

if [ "$in_place" = 1 ]; then
  root="$checkout"
  label="$(git -C "$root" rev-parse --short HEAD) with uncommitted changes"
else
  commit="$(git -C "$checkout" rev-parse --verify "$rev^{commit}")"
  if [ "$rev" = HEAD ] && [ -n "$(git -C "$checkout" status --porcelain)" ]; then
    echo "Note: uncommitted changes in $checkout are not part of this run. Commit them, or use --in-place."
  fi
  # One reusable worktree under the main checkout. Its target/ stays between
  # runs for incremental builds; everything else is reset to the commit.
  main="$(dirname "$(git -C "$checkout" rev-parse --path-format=absolute --git-common-dir)")"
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
  git -C "$root" checkout --quiet --detach --force "$commit"
  git -C "$root" clean --quiet -ffdx -e /target/
  label="$(git -C "$root" rev-parse --short HEAD) in a clean worktree"
fi

cd "$root"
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
  generated="$(mktemp)"
  cargo run --locked --quiet -p neondojo --example openapi > "$generated"
  diff -u docs/openapi.json "$generated"
  rm -f "$generated"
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
    --target-dir target/local-desktop -p neondojo --lib \
    decision_library::sqlite::tests::deleted_match_reopens_its_bookmarked_checker_and_cube_after_restart \
    -- --exact
}

echo "Verifying $label ($(rustc --version))"
step "PostgreSQL test server" check_database
step "cargo fmt" cargo fmt --all --check
step "Clippy" cargo clippy --locked --workspace --all-targets -- -D warnings
# Debug match-analysis futures need additional test-thread stack space.
step "cargo test" env DATABASE_URL="$database_url" RUST_MIN_STACK=16777216 \
  cargo test --locked --workspace
step "OpenAPI document" check_openapi
step "Python tools" python3 -m unittest discover -s tools -p 'test_*.py'
if [ "$standalone" = 1 ]; then
  step "Standalone bundle" ./tools/build_local_desktop.sh --standalone-sqlite --locked
  step "Standalone WC2014 parity" standalone_parity
  step "Standalone delete, backup and restore" standalone_restore
fi
printf '\nAll checks passed for %s in %ss.\n' "$label" "$((SECONDS - started))"
