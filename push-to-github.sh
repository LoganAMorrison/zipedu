#!/usr/bin/env bash
# push-to-github.sh — create a new GitHub repo for this project and push.
#
# Usage:
#   ./push-to-github.sh                       # repo name "zipedu", public
#   ./push-to-github.sh my-zip                # custom name, public
#   ./push-to-github.sh my-zip --private      # custom name, private
#
# Requires: gh CLI authenticated (`gh auth status`).

set -euo pipefail

REPO_NAME="${1:-zipedu}"
VISIBILITY="${2:---public}"

if ! command -v gh >/dev/null 2>&1; then
  echo "error: gh CLI not found. Install: https://cli.github.com/" >&2
  exit 1
fi

if ! gh auth status >/dev/null 2>&1; then
  echo "error: gh not authenticated. Run \`gh auth login\` first." >&2
  exit 1
fi

if [ ! -d .git ]; then
  echo "error: not a git repo. Run from the project root." >&2
  exit 1
fi

# Make sure the working tree is committed.
if ! git diff --quiet || ! git diff --cached --quiet; then
  echo "error: uncommitted changes. Commit or stash, then retry." >&2
  exit 1
fi

echo "Creating $REPO_NAME ($VISIBILITY) and pushing..."
gh repo create "$REPO_NAME" "$VISIBILITY" --source=. --remote=origin --push

url=$(gh repo view --json url -q .url)
echo "✓ Done: $url"
