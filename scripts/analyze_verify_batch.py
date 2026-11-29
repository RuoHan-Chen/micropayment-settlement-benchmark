#!/usr/bin/env python3
"""Paired before/after summary for grouped signature verification.

Usage: analyze_verify_batch.py <records.csv> <before> <after>
Pairs runs by (scenario, strategy, repetition) and prints a Markdown table of medians and the
mean paired difference with its 95% t-interval half-width.
"""
import csv
import math
import statistics
import sys
from collections import defaultdict

# Two-sided 95% Student t critical values by degrees of freedom.
T95 = {1: 12.706, 2: 4.303, 3: 3.182, 4: 2.776, 5: 2.571, 6: 2.447, 7: 2.365, 8: 2.306,
       9: 2.262, 10: 2.228, 14: 2.145, 19: 2.093, 29: 2.045}
METRICS = [
    ("completion_payments_per_second", "completion payments/s"),
    ("cpu_seconds_per_million_accepted", "CPU s per 1M accepted"),
    ("submit_p50_us", "submit p50 us"),
    ("submit_p99_us", "submit p99 us"),
    ("settlement_bytes_per_accepted", "settlement bytes/accepted"),
]


def main():
    path, before, after = sys.argv[1:4]
    rows = list(csv.DictReader(open(path)))
    invalid = [row for row in rows if row["valid"] != "true"]
    pairs = defaultdict(dict)
    for row in rows:
        pairs[(row["scenario"], row["strategy"], row["repetition"])][row["verify_batch"]] = row
    print(f"records: {len(rows)}, invalid: {len(invalid)}, "
          f"peak RSS GiB: {max(float(row['peak_rss_bytes']) for row in rows) / 2**30:.2f}\n")
    print(f"| scenario | strategy | metric | pairs | median at {before} | median at {after} "
          "| mean paired difference | 95% half-width | excludes zero |")
    print("|---|---|---|---:|---:|---:|---:|---:|---|")
    groups = defaultdict(list)
    for (scenario, strategy, _), by_size in pairs.items():
        if before in by_size and after in by_size:
            groups[(scenario, strategy)].append((by_size[before], by_size[after]))
    for (scenario, strategy), runs in sorted(groups.items()):
        for field, label in METRICS:
            a = [float(x[field]) for x, _ in runs]
            b = [float(y[field]) for _, y in runs]
            diffs = [y - x for x, y in zip(a, b)]
            half = T95[len(diffs) - 1] * statistics.stdev(diffs) / math.sqrt(len(diffs))
            mean = statistics.mean(diffs)
            print(f"| {scenario} | {strategy} | {label} | {len(diffs)} | {statistics.median(a):,.2f} "
                  f"| {statistics.median(b):,.2f} | {mean:+,.2f} | {half:,.2f} "
                  f"| {'yes' if abs(mean) > half else 'no'} |")
    return 1 if invalid else 0


if __name__ == "__main__":
    sys.exit(main())
