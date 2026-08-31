#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.local/bin:$PATH"

if ! command -v npm >/dev/null 2>&1; then
  echo "npm is required but not found in PATH." >&2
  exit 1
fi

npm install -g kilocode

if ! command -v kilocode >/dev/null 2>&1; then
  echo "kilocode is still not found in PATH after installation." >&2
  exit 1
fi

kilocode --version
