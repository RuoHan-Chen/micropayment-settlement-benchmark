#!/usr/bin/env python3
"""E12: plot sender-owned lanes against the centralized sharded two-lock baseline.

usage: plot_central.py <results/linux-smoke/e12>
Reads lanes-{uniform,hot-recipient}/records.jsonl (engine bench) and
central-{uniform,hot-recipient}/records.jsonl (central bench); writes summary.csv,
summary.md and scaling.png into the same directory.
"""
import json, statistics, sys
from collections import defaultdict
from pathlib import Path

import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

root = Path(sys.argv[1])
WORKLOADS = [("uniform", "Uniform traffic"), ("hot-recipient", "Hot recipient (80% to 10 receivers)")]
rates = defaultdict(list)  # (workload, series, workers) -> [accepted/s]
for workload, _ in WORKLOADS:
    for line in (root / f"lanes-{workload}" / "records.jsonl").read_text().splitlines():
        r = json.loads(line)
        if not r.get("valid", True):
            sys.exit(f"invalid lane record: {r}")
        rates[(workload, "Sender-owned lanes (Paygent)", r["lanes"])].append(r["accepted_per_second"])
    for line in (root / f"central-{workload}" / "records.jsonl").read_text().splitlines():
        r = json.loads(line)
        d = r["cross_shard_delay_us"]
        name = "Centralized, in-process locks" if d == 0 else f"Centralized, {d} µs cross-shard coordination (modeled)"
        rates[(workload, name, r["shards"])].append(r["accepted_per_second"])

series = sorted({s for _, s, _ in rates}, key=lambda s: (not s.startswith("Sender"), s))
rows = []
for workload, _ in WORKLOADS:
    for s in series:
        base = statistics.median(rates.get((workload, s, 1), [float("nan")]))
        for w in sorted({w for k, ss, w in rates if k == workload and ss == s}):
            v = rates[(workload, s, w)]
            m = statistics.median(v)
            rows.append((workload, s, w, len(v), m, min(v), max(v), m / base))

with open(root / "summary.csv", "w") as f:
    f.write("workload,series,workers,runs,median_per_s,min_per_s,max_per_s,speedup_vs_1\n")
    for r in rows:
        f.write(f"{r[0]},\"{r[1]}\",{r[2]},{r[3]},{r[4]:.0f},{r[5]:.0f},{r[6]:.0f},{r[7]:.2f}\n")
with open(root / "summary.md", "w") as f:
    f.write("| Workload | Engine | 1 | 2 | 4 | 6 | 6 ÷ 1 |\n|---|---|---:|---:|---:|---:|---:|\n")
    for workload, _ in WORKLOADS:
        for s in series:
            sel = {r[2]: r for r in rows if r[0] == workload and r[1] == s}
            if not sel:
                continue
            cells = " | ".join(f"{sel[w][4]:,.0f}" if w in sel else "–" for w in (1, 2, 4, 6))
            f.write(f"| {workload} | {s} | {cells} | {sel[max(sel)][7]:.2f}× |\n")

fig, axes = plt.subplots(1, 2, figsize=(12, 4.6), sharey=True)
for ax, (workload, title) in zip(axes, WORKLOADS):
    for s in series:
        pts = [(r[2], r[4], r[5], r[6]) for r in rows if r[0] == workload and r[1] == s]
        if pts:
            x, m, lo, hi = zip(*pts)
            ax.errorbar(x, m, yerr=[[a - b for a, b in zip(m, lo)], [b - a for a, b in zip(m, hi)]],
                        marker="o", capsize=3, label=s)
    ax.set_title(title)
    ax.set_xlabel("Worker threads (lanes or shards)")
    ax.set_xticks([1, 2, 4, 6])
    ax.grid(alpha=0.3)
axes[0].set_ylabel("Accepted payments / s (median of 5)")
axes[0].legend(fontsize=8, loc="upper left")
fig.suptitle("Approval throughput, 400,000 signed payments, closed loop. "
             "Shared Linux VM, 8 logical CPUs; finite-trace completion rate, not sustained TPS.", fontsize=9)
fig.tight_layout()
fig.savefig(root / "scaling.png", dpi=150)
print((root / "summary.md").read_text())
