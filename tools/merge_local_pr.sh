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

# GitHub requires this context on every update of main. Report success only
# for the exact PR head after local verification and the final branch checks.
publish_status() {
  gh api "repos/$repo/statuses/$head" --method POST --silent \
    -f context=neondojo/knowledge -f "state=$1" -f "description=$2"
}

# A failed or interrupted run must not leave a reusable success on the PR head.
report_failure() {
  publish_status failure "Verification or push failed for PR #$pr. Rerun the local merge check." ||
    echo "Could not report failure to GitHub. Check neondojo/knowledge on $head." >&2
}

trap report_failure EXIT
publish_status pending "Verifying PR #$pr against main at ${base:0:12} on the verification Mac"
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

# Keep the time between GitHub accepting the status and the fast-forward short.
# A non-fast-forward push fails if main has advanced outside the verified head.
publish_status success "Knowledge and local merge checks passed against main at ${base:0:12}"
git push "$origin" "$head:refs/heads/main"
trap - EXIT
for attempt in {1..10}; do
  if [[ "$(pr_state)" == MERGED* ]]; then
    gh pr view "$pr" --repo "$repo" --json state,mergeCommit,url
    exit 0
  fi
  sleep 1
done
printf 'main contains %s. GitHub is still updating the PR state.\n' "$head" >&2
exit 1
