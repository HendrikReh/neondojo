#!/usr/bin/env bash
# Verify a GitHub pull request on this Mac and merge the verified head.
set -euo pipefail

if [[ ! "${1:-}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Usage: tools/merge_local_pr.sh NUMBER [--standalone] [--docs] [--release]" >&2
  exit 2
fi
pr="$1"
shift
for option in "$@"; do
  case "$option" in
    --standalone|--docs|--release) ;;
    *) printf 'Unknown verification option: %s\n' "$option" >&2; exit 2 ;;
  esac
done

cd "$(git rev-parse --show-toplevel)"
row=$(gh pr view "$pr" --json state,baseRefName,headRefOid \
  --jq '[.state,.baseRefName,.headRefOid] | join(" ")')
read -r state branch head <<< "$row"
if [ "$state" != OPEN ] || [ "$branch" != main ]; then
  echo "Expected an open PR targeting main." >&2
  exit 1
fi

git fetch --no-tags origin refs/heads/main
base=$(git rev-parse FETCH_HEAD)
if ! git merge-base --is-ancestor "$base" "$head"; then
  echo "Fetch the PR branch and bring it up to origin/main, then rerun this check." >&2
  exit 1
fi

if ! git diff --quiet "$head" -- tools/verify_local.sh tools/merge_local_pr.sh; then
  echo "Use the verification and merge scripts from the PR head." >&2
  exit 1
fi

printf 'Verifying PR #%s at %s against main at %s.\n' "$pr" "$head" "$base"
./tools/verify_local.sh --commit "$head" "$@"
current_base=$(git ls-remote origin refs/heads/main | cut -f 1)
if [ "$current_base" != "$base" ]; then
  echo "main advanced during verification. Update the PR before merging." >&2
  exit 1
fi
gh pr merge "$pr" --merge --match-head-commit "$head"
gh pr view "$pr" --json state,mergeCommit,url
