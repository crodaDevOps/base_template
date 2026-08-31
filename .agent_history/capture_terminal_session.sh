#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR/.."

TAG="${1:-kiro}"
shift || true
CMD="${*:-kiro-cli}"
DATE_STAMP="$(date -u +%Y%m%d)"
SEQ="$(python3 - "$TAG" "$DATE_STAMP" <<'PY'
import re, sys
from pathlib import Path

tag = sys.argv[1]
date_stamp = sys.argv[2]
root = Path('.agent_history')
pattern = re.compile(rf'^(?P<seq>\d{{2}})RT_{re.escape(tag)}_{date_stamp}$')
highest = 0
for child in root.iterdir():
    if child.is_file():
        match = pattern.match(child.name[:-4]) if child.name.endswith('.log') else None
        if match:
            highest = max(highest, int(match.group('seq')))
print(f"{highest + 1:02d}")
PY
)"

RAW_FILE="$ROOT_DIR/${SEQ}RT_${TAG}_${DATE_STAMP}.log"

mkdir -p "$ROOT_DIR"
script -q -c "$CMD" "$RAW_FILE" >/dev/null 2>&1 || script -q -c "$CMD" "$RAW_FILE"

python3 "$ROOT_DIR/save_agent_session.py" --input "$RAW_FILE" --tag "$TAG" --user-id "${USER:-unknown-user}"

echo "Saved terminal transcript for $TAG to $RAW_FILE"
