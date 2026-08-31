#!/usr/bin/env bash
set -euo pipefail

if ! command -v npm >/dev/null 2>&1; then
  echo "npm is required but not found in PATH." >&2
  exit 1
fi

npm install -g opencode-ai

if ! command -v opencode >/dev/null 2>&1; then
  echo "opencode is still not found in PATH after installation." >&2
  exit 1
fi

opencode --version
