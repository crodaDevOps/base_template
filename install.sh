#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

for script in \
  "$ROOT_DIR/install-kilocode.sh" \
  "$ROOT_DIR/install-kiro.sh" \
  "$ROOT_DIR/install-opencode.sh"
do
  if [ ! -x "$script" ]; then
    chmod +x "$script"
  fi
  echo "==> Running $script"
  "$script"
done

echo "All AI CLI installation scripts completed successfully."
