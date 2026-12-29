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

# Fallback: if the downloaded artifact predates automatic release-notes bundling,
# include matching docs/RELEASE_<version>.md (or latest docs/RELEASE_*.md) from this repo.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
if [[ ! -f "$SRC/release-notes.md" ]]; then
  VER=""
  if [[ -f "$SRC/manifest.json" ]] && command -v python3 >/dev/null 2>&1; then
    VER="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("version",""))' "$SRC/manifest.json" 2>/dev/null || true)"
  fi
  NOTES=""
  if [[ -n "$VER" && -f "$REPO_ROOT/docs/RELEASE_${VER}.md" ]]; then
    NOTES="$REPO_ROOT/docs/RELEASE_${VER}.md"
  elif [[ -n "$VER" && -f "$REPO_ROOT/docs/RELEASE_v${VER}.md" ]]; then
    NOTES="$REPO_ROOT/docs/RELEASE_v${VER}.md"
  else
    NOTES="$(ls -1 "$REPO_ROOT"/docs/RELEASE_*.md 2>/dev/null | sort | tail -n 1 || true)"
  fi
  if [[ -n "$NOTES" && -f "$NOTES" ]]; then
    cp "$NOTES" "$SRC/release-notes.md"
    echo "Included release notes: $(basename "$NOTES")"
  fi
fi

echo "Deploying contents of $SRC to $DEST"
rsync -avz --delete --chmod=D755,F644 "${SRC%/}/" "$DEST"
echo "Done!"
