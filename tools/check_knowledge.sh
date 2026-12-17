#!/usr/bin/env bash
# Audit a committed knowledge tree without changing the live BundleWalker preview.
set -euo pipefail

if [ "$#" -gt 1 ]; then
  echo "Usage: tools/check_knowledge.sh [revision]" >&2
  exit 2
fi
commit=$(git rev-parse --verify --end-of-options "${1:-HEAD}^{commit}")
if ! tree=$(git rev-parse --verify "$commit:knowledge" 2>/dev/null) || [ "$(git cat-file -t "$tree")" != tree ]; then
  echo "Expected a knowledge/ directory at $commit." >&2
  exit 1
fi

# In a linked worktree the BundleWalker checkout is a sibling of the main checkout.
main_checkout=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
python="$main_checkout/../BundleWalker/.venv/bin/python"
sync="$HOME/Library/Application Support/NeonGammonSuite/okf-sync/sync.py"
if [ ! -x "$python" ] || [ ! -f "$sync" ]; then
  printf 'Knowledge verification requires %s and %s.\n' "$python" "$sync" >&2
  exit 1
fi

printf 'Checking knowledge/ at %s (tree %s)\n' "$commit" "$tree"
if ! "$python" -I "$sync" --check "$tree"; then
  echo "Knowledge verification failed. See docs/development/testing.md#knowledge-changes." >&2
  exit 1
fi
