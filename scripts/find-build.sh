#!/usr/bin/env bash
# Prints the id of the CI run on main that already built this commit, or one that differs only in
# documentation. Waits for it if it is still going. Prints nothing if there is none.
# Fails if the checks failed. Needs GH_TOKEN, GITHUB_REPOSITORY and the full git history.
set -euo pipefail
cd "$(dirname "$0")/.."

api=repos/$GITHUB_REPOSITORY/actions
runs=$(gh api "$api/workflows/ci.yml/runs?branch=main&event=push&per_page=50&created=%3E%3D$(date -u -d '60 days ago' +%F)" \
  -q '.workflow_runs[] | "\(.id) \(.head_sha)"')

while read -r id sha; do
  git diff --quiet "$sha" HEAD -- . ':!docs' ':!*.md' 2>/dev/null || continue
  while state=$(gh api "$api/runs/$id" -q '"\(.status) \(.conclusion)"') && [[ $state != completed* ]]; do
    echo "Waiting for CI run $id" >&2
    sleep 15
  done
  case $state in
    *success) echo "$id"; exit ;;
    *cancelled) ;;
    *) echo "::error::The checks failed in CI run $id. Fix them, or run that again, first." >&2; exit 1 ;;
  esac
done <<<"$runs"
