"""Measure the macOS OCR worker on deterministic, synthetic, image-only pages."""
import argparse
import io
import json
import math
import re
import resource
import subprocess
import sys
import time
from pathlib import Path

from scan_sample import PAGES, scan


def score(page, lines):
    # Require the right identifier on the right page and row. Each slot can
    # match only once. A misplaced or duplicate detection is a false positive.
    expected = {("Sheet", f"{page:02d}"): 235, ("Record", f"{page:04d}"): 1895}
    expected.update({("Item", f"{n + 1:02d}"): 502 + 74 * n for n in range(18)})
    hits = extra = 0
    for line in lines:
        _, y, _, height = line["rect"]
        center = (y + height / 2) * 2000
        for key in re.findall(r"\b(Sheet|Record|Item)\s*([0-9]+)\b", line["text"]):
            if key in expected and abs(center - expected[key]) < 32:
                hits += 1
                del expected[key]
            else:
                extra += 1
    return hits, len(expected), extra


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS Vision")
    durations = []
    hits = missed = extra = 0
    for page in range(1, PAGES + 1):
        png = io.BytesIO()
        scan(page).save(png, format="PNG")
        start = time.monotonic()
        result = subprocess.run([args.binary.resolve(), "--ocr-page-v1"], input=png.getvalue(),
                                stdout=subprocess.PIPE, timeout=15, check=True)
        durations.append((time.monotonic() - start) * 1000)
        h, m, e = score(page, json.loads(result.stdout))
        hits += h
        missed += m
        extra += e
    times = sorted(durations[1:])
    print(json.dumps(dict(
        pages=PAGES, matched=hits, missed=missed, false_positives=extra,
        recall=hits / (hits + missed), precision=hits / (hits + extra) if hits + extra else None,
        first_ms=round(durations[0]), subsequent_p95_ms=round(times[math.ceil(.95 * len(times)) - 1]),
        max_child_rss_mib=round(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 2**20, 1),
    ), indent=2))


if __name__ == "__main__":
    main()
