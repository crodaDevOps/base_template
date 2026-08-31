#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.local/bin:$PATH"

if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required but not found in PATH." >&2
  exit 1
fi

curl -fsSL https://cli.kiro.dev/install | bash

if [ -x "$HOME/.local/bin/kiro-cli" ]; then
  ln -sf "$HOME/.local/bin/kiro-cli" "$HOME/.local/bin/kiro"
fi

export PATH="$HOME/.local/bin:$PATH"

if ! command -v kiro >/dev/null 2>&1 && ! command -v kiro-cli >/dev/null 2>&1; then
  echo "Kiro CLI is not available after installation." >&2
  exit 1
fi

if command -v kiro >/dev/null 2>&1; then
  kiro --version
else
  kiro-cli --version
fi
