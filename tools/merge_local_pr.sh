#!/usr/bin/env bash
# Verify a NeonDojo pull request on this Mac and advance main to its exact head.
set -euo pipefail

if [[ ! "${1:-}" =~ ^[1-9][0-9]*$ ]] || [ "$#" -gt 2 ] || { [ "$#" -eq 2 ] && [ "$2" != --release ]; }; then
  echo "Usage: tools/merge_local_pr.sh NUMBER [--release]" >&2
  exit 2
fi
pr="$1"
shift

cd "$(git rev-parse --show-toplevel)"
repo=HendrikReh/neondojo
origin=$(git remote get-url origin)
case "${origin%.git}" in
  "https://github.com/$repo"|"git@github.com:$repo"|"ssh://git@github.com/$repo") ;;
  *) echo "Set origin to the NeonDojo GitHub repository." >&2; exit 1 ;;
esac
pr_state() {
  gh pr view "$pr" --repo "$repo" --json state,baseRefName,headRefOid \
    --jq '[.state,.baseRefName,.headRefOid] | join(" ")'
}

row=$(pr_state)
read -r state branch head <<< "$row"
if [ "$state" != OPEN ] || [ "$branch" != main ]; then
  echo "Expected an open PR targeting main." >&2
  exit 1
fi

git fetch --no-tags "$origin" refs/heads/main
base=$(git rev-parse FETCH_HEAD)
if ! git merge-base --is-ancestor "$base" "$head"; then
  echo "Fetch the PR branch and bring it up to origin/main, then rerun this check." >&2
  exit 1
fi

if ! git diff --quiet "$head" -- tools/verify_local.sh tools/merge_local_pr.sh tools/check_knowledge.sh; then
  echo "Use the verification and merge scripts from the PR head." >&2
  exit 1
fi

check_knowledge() {
  if ! git diff --quiet "$base" "$head" -- knowledge; then
    ./tools/check_knowledge.sh "$head"
  fi
}

printf 'Verifying PR #%s at %s against main at %s.\n' "$pr" "$head" "$base"
check_knowledge
./tools/verify_local.sh --commit "$head" --docs --neongammon --tachiai "$@"
# Reviews can expire during the build. Recheck before the final branch checks.
check_knowledge
if [ "$(pr_state)" != "$row" ]; then
  echo "The PR changed during verification. Verify its current head before merging." >&2
  exit 1
fi
current_base=$(git ls-remote "$origin" refs/heads/main | cut -f 1)
if [ "$current_base" != "$base" ]; then
  echo "main advanced during verification. Update the PR before merging." >&2
  exit 1
fi

# A non-fast-forward push fails if main has advanced outside the verified head.
git push "$origin" "$head:refs/heads/main"
for attempt in {1..10}; do
  if [[ "$(pr_state)" == MERGED* ]]; then
    gh pr view "$pr" --repo "$repo" --json state,mergeCommit,url
    exit 0
  fi
  sleep 1
done
printf 'main contains %s. GitHub is still updating the PR state.\n' "$head" >&2
exit 1
