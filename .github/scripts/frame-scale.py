#!/usr/bin/env python3
"""Fail when a mounted frame's instruction count grows with the dataset (see frame-scale.sh)."""

import json
import os
from pathlib import Path

root = Path(os.environ["IAI_CALLGRIND_HOME"]) / "guiraffe-bench/production_frames/frames"


def instructions(case):
    report = json.loads((root / case / "summary.json").read_text())
    summary = report["profiles"][0]["summaries"]["total"]["summary"]
    metrics = summary["Callgrind"]["Ir"]["metrics"]
    current = metrics["Left"] if "Left" in metrics else metrics["Both"][0]
    return current["Int"]


for component in ("datagrid", "code"):
    small = instructions(f"{component}_frame_100k")
    large = instructions(f"{component}_frame_10m")
    counts = f"{component} instructions: 100k={small}, 10M={large}"
    print(f"::notice title=Frame scaling::{counts}")
    if small <= 0 or large <= 0 or large * 100 > small * 102:
        print(f"::error title=Frame scaling::{counts}. Growth exceeds 2% or counts are invalid")
        raise SystemExit(1)
