#!/usr/bin/env bash
set -euo pipefail

DEST="andre@192.168.1.20:/var/www/puzzle.kmn.info/html/downloads/"

if [[ $# -ge 1 ]]; then
  SRC="$1"
else
  if ! command -v gh >/dev/null 2>&1; then
    echo "Usage: $0 <path-to-unzipped-downloads-dir>" >&2
    echo "(Install GitHub CLI 'gh' to fetch the latest workflow artifact automatically.)" >&2
    exit 1
  fi
  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "$TMP_DIR"' EXIT
  echo "Downloading latest PuzzleSolver3D-downloads artifact via gh..."
  RUN_ID="$(gh run list --workflow=build-releases.yml --status=success --limit=1 --json databaseId --jq '.[0].databaseId')"
  if [[ -z "$RUN_ID" || "$RUN_ID" == "null" ]]; then
    echo "No successful build-releases.yml workflow run found." >&2
    exit 1
  fi
  gh run download "$RUN_ID" -n PuzzleSolver3D-downloads -D "$TMP_DIR"
  SRC="$TMP_DIR"
fi

if [[ ! -d "$SRC" ]]; then
  echo "Directory not found: $SRC" >&2
  exit 1
fi

echo "Deploying contents of $SRC to $DEST"
rsync -avz --delete --chmod=D755,F644 "${SRC%/}/" "$DEST"
echo "Done!"
