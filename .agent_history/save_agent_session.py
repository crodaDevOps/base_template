#!/usr/bin/env python3
"""Persist raw terminal output plus a linked snapshot summary.

Files are named with a daily sequence number so the raw transcript and snapshot
stay paired:
    01RT_kiro_20260831.log
    01SS_kiro_20260831.md

This makes it easier to keep the raw evidence and the distilled memory linked by
number, timestamp, user, and source name.
"""

from __future__ import annotations

import argparse
import os
import re
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def current_user() -> str:
    for key in ("USER", "USERNAME"):
        value = os.environ.get(key)
        if value:
            return value
    return "unknown-user"


def format_utc_timestamp() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def next_sequence_for_day(tag: str) -> int:
    day_prefix = datetime.now(timezone.utc).strftime("%Y%m%d")
    pattern = re.compile(rf"^(?P<seq>\d{{2}})(?:RT|SS)_{re.escape(tag)}_{day_prefix}")
    highest = 0
    for candidate in ROOT.iterdir():
        if not candidate.is_file():
            continue
        match = pattern.match(candidate.name)
        if match:
            seq = int(match.group("seq"))
            highest = max(highest, seq)
    return highest + 1


def sanitize_text(raw: str) -> str:
    raw = raw.replace("\r\n", "\n").replace("\r", "\n")
    return raw.strip() + ("\n" if raw.strip() else "")


def extract_signal(lines: list[str]) -> list[str]:
    signal_terms = [
        "error", "exception", "failed", "fatal", "warning",
        "rate limit", "429", "404", "auth", "login", "provider",
        "model", "command", "timeout", "success", "completed",
        "installed", "path", "permission", "retry", "paused",
    ]
    captured: list[str] = []
    for line in lines:
        trimmed = line.strip()
        if not trimmed:
            continue
        lowered = trimmed.lower()
        if any(term in lowered for term in signal_terms):
            captured.append(trimmed)
    if not captured:
        captured = lines[-80:]
    return captured


def save_session(raw_input: str, tag: str, user_id: str | None = None) -> tuple[Path, Path]:
    source_path = Path(raw_input)
    if not source_path.exists():
        raise FileNotFoundError(f"Input file not found: {source_path}")

    timestamp = format_utc_timestamp()
    date_prefix = datetime.now(timezone.utc).strftime("%Y%m%d")
    seq = next_sequence_for_day(tag)
    raw_name = f"{seq:02d}RT_{tag}_{date_prefix}.log"
    snap_name = f"{seq:02d}SS_{tag}_{date_prefix}.md"

    raw_output = ROOT / raw_name
    snapshot_output = ROOT / snap_name

    raw_text = sanitize_text(source_path.read_text(encoding="utf-8", errors="ignore"))
    raw_output.write_text(raw_text, encoding="utf-8")

    signal_lines = extract_signal(raw_text.splitlines())
    summary_text = "\n".join(signal_lines[:200])

    metadata = {
        "session_id": f"{date_prefix}-{seq:02d}",
        "raw_file": raw_name,
        "snapshot_file": snap_name,
        "record_type": "session_snapshot",
        "user_id": user_id or current_user(),
        "source": tag,
        "created_at_utc": timestamp,
        "linked_pair": f"{seq:02d}RT/{seq:02d}SS",
    }

    markdown = f'''# Agent Session Snapshot

## Metadata
- session_id: {metadata['session_id']}
- raw_file: {metadata['raw_file']}
- snapshot_file: {metadata['snapshot_file']}
- user_id: {metadata['user_id']}
- source: {metadata['source']}
- created_at_utc: {metadata['created_at_utc']}
- linked_pair: {metadata['linked_pair']}

## High-signal terminal events

```text
{summary_text}
```

## Notes
- The raw transcript is the source of truth.
- This snapshot is a compact, linked memory artifact for the next agent run.
- Keep both files together so the evidence trail remains auditable.
'''

    snapshot_output.write_text(markdown, encoding="utf-8")
    print(f"Saved raw transcript: {raw_output}")
    print(f"Saved snapshot summary: {snapshot_output}")
    print(f"Session id: {metadata['session_id']}")
    return raw_output, snapshot_output


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Save a raw terminal transcript and a linked snapshot summary.")
    parser.add_argument("--input", default="raw_terminal.txt", help="Path to the raw terminal log to archive.")
    parser.add_argument("--tag", default="kiro", help="Short tag for the agent or source, e.g. kiro or opencode.")
    parser.add_argument("--user-id", default=None, help="Optional user id to attach to the session metadata.")
    return parser


if __name__ == "__main__":
    args = build_parser().parse_args()
    save_session(args.input, args.tag, args.user_id)
