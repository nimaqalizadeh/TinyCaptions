#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "Usage: $0 <branch> <worktree-dir> [base-ref]" >&2
  exit 1
fi

BRANCH="$1"
WORKTREE_DIR="$2"
BASE_REF="${3:-main}"
REPO_ROOT="$(git rev-parse --show-toplevel)"

mkdir -p "$(dirname "$WORKTREE_DIR")"
git worktree add -b "$BRANCH" "$WORKTREE_DIR" "$BASE_REF"

ABS_WORKTREE="$(cd "$WORKTREE_DIR" && pwd)"

if [ -d "$REPO_ROOT/node_modules" ] && [ ! -e "$ABS_WORKTREE/node_modules" ]; then
  ln -s "$REPO_ROOT/node_modules" "$ABS_WORKTREE/node_modules"
fi

if [ -d "$REPO_ROOT/src-tauri/resources/models" ] && [ ! -e "$ABS_WORKTREE/src-tauri/resources/models" ]; then
  mkdir -p "$ABS_WORKTREE/src-tauri/resources"
  ln -s "$REPO_ROOT/src-tauri/resources/models" "$ABS_WORKTREE/src-tauri/resources/models"
fi

echo "Created worktree at $ABS_WORKTREE on branch $BRANCH (base: $BASE_REF)"
