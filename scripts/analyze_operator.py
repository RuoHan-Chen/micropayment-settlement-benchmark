#!/usr/bin/env python3
"""Analyze operator experiments (E1-E5, E8-E10, and the E4 rerun) from raw records.

usage: analyze_operator.py <operator-results-directory> <output-directory>

Definitions follow docs/evidence/operator/pr7-predictions.md, pr9-predictions.md and e4r-predictions.md,
committed before the runs.
Only valid records count. An undefined (censored) p99 counts as infinitely slow. Medians are over measured repetitions; ratio intervals are paired
bootstrap intervals (pairs by repetition index, 10,000 resamples, seed 7).
Machine: shared Linux cloud-agent VM, 8 logical CPUs. Closed-loop rates are finite-trace
completion rates, never sustainable throughput.
"""
import csv
import json
import random
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

MACHINE = "shared Linux VM, 8 logical CPUs"
VALIDATOR_ROWS_PER_SECOND = 32_000
SIGNATURE = re.compile(
    r"ed25519|curve25519|edwards|montgomery|scalar|field|sha2|sha256|sha512|Sha256|Sha512"
    r"|compress|decompress|verify|sign",
    re.IGNORECASE,
)
SHARED = re.compile(
    r"futex|mpsc|sync_channel|Mutex|Condvar|pthread_mutex|pthread_cond|__lll_lock|malloc|free"
    r"|realloc|_int_malloc|_int_free|cfree|sched_yield|parking|park|unpark",
    re.IGNORECASE,
)


def load(path):
    path = Path(path)
    if not path.exists():
        return None
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def by_rep(records, value):
    return {record["repetition"]: value(record) for record in records}


def p99_or_inf(record):
    """Censored p99: None means more than 1% of payments never finished, slower than any value."""
    value = record.get("latency_p99_ms")
    return float("inf") if value is None else value


def median(values):
    values = list(values)
    return statistics.median(values) if values else None


def paired_ratio(a, b, resamples=10_000, seed=7):
    """Median(a)/median(b) and its paired bootstrap 95% interval; a and b map rep -> value."""
    reps = sorted(set(a) & set(b))
    if not reps:
        return None
    point = statistics.median(a[r] for r in reps) / statistics.median(b[r] for r in reps)
    rng = random.Random(seed)
    ratios = []
    for _ in range(resamples):
        sample = [rng.choice(reps) for _ in reps]
        ratios.append(statistics.median(a[r] for r in sample) / statistics.median(b[r] for r in sample))
    ratios.sort()
    return {"ratio": point, "low": ratios[int(0.025 * resamples)],
            "high": ratios[int(0.975 * resamples) - 1], "pairs": len(reps)}


def amdahl_fit(speedups):
    """Parallel fraction p minimizing squared error of 1/((1-p)+p/L), grid step 1e-4."""
    best = None
    for step in range(10_001):
        p = step / 10_000
        error = sum((s - 1 / ((1 - p) + p / lanes)) ** 2 for lanes, s in speedups.items())
        if best is None or error < best[1]:
            best = (p, error)
    return best[0]


def valid(records):
    return [record for record in records or [] if record.get("valid")]


def e1(root, summary):
    records = valid(load(root / "e1-baseline" / "records.jsonl"))
    out = {}
    for scenario in sorted({r["scenario"] for r in records}):
        rows = [r for r in records if r["scenario"] == scenario and r["strategy"] == "bajillion-partial"]
        operator = by_rep(rows, lambda r: r["accepted"] / (r["submit_seconds"] + r["close_seconds"]))
        with_validator = by_rep(rows, lambda r: r["completion_payments_per_second"])
        out[scenario] = {"runs": len(rows), "operator_only": operator, "with_validator": with_validator,
                         "operator_only_median": median(operator.values()),
                         "with_validator_median": median(with_validator.values())}
    summary["E1"] = {k: {kk: vv for kk, vv in v.items() if kk.endswith("median") or kk == "runs"}
                     for k, v in out.items()}
    return out


WORKLOAD_BASELINE = {"e-uniform-400k-deferred": "e-uniform-400k",
                     "e-repeated-pairs-400k-deferred": "e-repeated-pairs-400k"}


def e2(root, output, summary, baseline):
    result = {}
    figure, axes = plt.subplots(1, 2, figsize=(11, 4))
    for axis, workload in zip(axes, ["uniform", "repeated-pairs"]):
        records = valid(load(root / f"e2-scaling-{workload}" / "records.jsonl"))
        if not records:
            continue
        scenario = records[0]["scenario"]
        lanes = sorted({r["lanes"] for r in records})
        rate = {l: by_rep([r for r in records if r["lanes"] == l], lambda r: r["accepted_per_second"]) for l in lanes}
        p99 = {l: by_rep([r for r in records if r["lanes"] == l], lambda r: r["latency_p99_ms"]) for l in lanes}
        medians = {l: median(rate[l].values()) for l in lanes}
        speedups = {l: medians[l] / medians[1] for l in lanes}
        fraction = amdahl_fit(speedups)
        entry = {"scenario": scenario, "runs": {l: len(rate[l]) for l in lanes},
                 "median_rate": medians, "speedup": speedups, "amdahl_parallel_fraction": fraction,
                 "median_p99_ms": {l: median(p99[l].values()) for l in lanes},
                 "backpressure_median": {l: median(r["backpressure_events"] for r in records if r["lanes"] == l) for l in lanes}}
        base = baseline.get(WORKLOAD_BASELINE.get(scenario))
        if base:
            entry["a_L1_over_E1_operator_only"] = paired_ratio(rate[1], base["operator_only"])
            ratio = entry["a_L1_over_E1_operator_only"]["ratio"]
            entry["a_confirmed"] = 0.9 <= ratio <= 1.1
        if 4 in rate:
            entry["b_L4_over_L1"] = paired_ratio(rate[4], rate[1])
            entry["b_confirmed"] = entry["b_L4_over_L1"]["ratio"] >= 3.0
            entry["c_p99_L4_over_L1"] = paired_ratio(p99[4], p99[1])
            entry["c_confirmed"] = entry["c_p99_L4_over_L1"]["ratio"] <= 2.0
        result[workload] = entry
        axis.plot(lanes, [medians[l] for l in lanes], "o-", label="engine (median)")
        axis.plot(lanes, [medians[1] * l for l in lanes], "--", color="grey", label="ideal (L x one lane)")
        axis.plot(lanes, [medians[1] / ((1 - fraction) + fraction / l) for l in lanes], ":",
                  label=f"Amdahl fit, p={fraction:.3f}")
        if base:
            axis.axhline(base["operator_only_median"], color="red", linewidth=0.8,
                         label="old adapter, operator-only (E1)")
        axis.set_title(f"E2 {workload}, closed loop, operator mode")
        axis.set_xlabel("lanes")
        axis.set_ylabel("accepted payments/s (finite completion)")
        axis.set_xticks(lanes)
        axis.legend(fontsize=7)
    figure.suptitle(f"E2 lane scaling ({MACHINE}); not sustainable throughput", fontsize=9)
    figure.tight_layout()
    figure.savefig(output / "e2-scaling.png", dpi=150)
    plt.close(figure)
    summary["E2"] = result
    return result


def e3(root, output, summary):
    inline = [p for p in load(root / "e3-inline-close" / "points.jsonl") or []
              if p["phase"] == "confirmed" and p["strategy"] == "bajillion-partial"]
    engine = valid(load(root / "e3-engine" / "records.jsonl"))
    rates = sorted({p["offered_rate"] for p in inline} | {r["offered_rate"] for r in engine})
    series = {"old adapter, inline close + check": {
        rate: median(p99_or_inf(p) for p in inline if p["offered_rate"] == rate)
        for rate in rates}}
    for mode in sorted({r["validator_mode"] for r in engine}):
        series[f"engine L=1, validator {mode}"] = {
            rate: median(p99_or_inf(r) for r in engine
                         if r["validator_mode"] == mode and r["offered_rate"] == rate)
            for rate in rates}
    old = series["old adapter, inline close + check"]
    verdict = {}
    for name, values in series.items():
        if name.startswith("engine"):
            checked = [rate for rate in rates if old.get(rate) is not None and old[rate] > 10.0]
            per_rate = {r: values.get(r) is not None and values[r] <= 10.0 for r in checked}
            verdict[name] = {"rates_where_inline_exceeds_10ms": checked, "engine_at_or_under_10ms": per_rate,
                             "confirmed": bool(checked) and all(per_rate.values())}
    summary["E3"] = {"median_p99_ms": series, "verdict": verdict,
                     "inline_runs": len(inline), "engine_runs": len(engine)}
    figure, axis = plt.subplots(figsize=(6, 4))
    plot_p99_series(axis, {name: {r: v for r, v in values.items() if v is not None} for name, values in series.items()})
    axis.axhline(10.0, color="red", linewidth=0.8, label="10 ms limit")
    axis.set_yscale("log")
    axis.set_xlabel("offered payments/s")
    axis.set_ylabel("approval p99 from scheduled arrival (ms, median of 5)")
    axis.set_title(f"E3 settlement interference, 1,000 per close ({MACHINE})", fontsize=9)
    axis.legend(fontsize=7)
    figure.tight_layout()
    figure.savefig(output / "e3-p99.png", dpi=150)
    plt.close(figure)


def plot_p99_series(axis, series):
    """Plot median p99 per rate; censored rates break the line and show as markers at the top."""
    finite_values = [v for values in series.values() for v in values.values()
                     if v is not None and v != float("inf")]
    top = max(finite_values, default=10.0) * 3
    labelled = False
    for name, values in series.items():
        rates = sorted(values)
        ys = [float("nan") if values[r] in (None, float("inf")) else values[r] for r in rates]
        (line,) = axis.plot(rates, ys, "o-", label=name)
        censored = [r for r in rates if values[r] == float("inf")]
        if censored:
            axis.scatter(censored, [top] * len(censored), marker="^", s=60, color=line.get_color(), zorder=3,
                         label=None if labelled else "median p99 undefined (censored)")
            labelled = True


def amendment_pass(record):
    return bool(record.get("valid") and record.get("pass_correctness") and record.get("pass_p99")
                and record.get("pass_final_queue") and record.get("pass_queue_slope"))


def e4(root, output, summary):
    result = {}
    plotted = {}
    figure, axis = plt.subplots(figsize=(6, 4))
    for lanes in (4, 6):
        records = load(root / f"e4-latency-L{lanes}" / "records.jsonl") or []
        if not records:
            continue
        rates = sorted({r["offered_rate"] for r in records})
        points = {}
        for rate in rates:
            rows = [r for r in records if r["offered_rate"] == rate]
            passes = sum(amendment_pass(r) for r in rows)
            points[rate] = {"runs": len(rows), "passes": passes, "sustainable": passes >= 4,
                            "median_p99_ms": median(p99_or_inf(r) for r in rows)}
        sustainable = [rate for rate in rates if points[rate]["sustainable"]]
        result[f"L{lanes}"] = {"points": points, "highest_sustainable_rate": max(sustainable) if sustainable else None,
                               "confirmed": bool(sustainable)}
        plotted[f"L={lanes}"] = {r: points[r]["median_p99_ms"] for r in rates}
    plot_p99_series(axis, plotted)
    axis.axhline(10.0, color="red", linewidth=0.8, label="10 ms limit")
    axis.set_yscale("log")
    axis.set_xlabel("offered payments/s")
    axis.set_ylabel("approval p99 from scheduled arrival (ms, median of 5)")
    axis.set_title(f"E4 open-loop latency vs offered rate ({MACHINE})", fontsize=9)
    axis.legend(fontsize=7)
    figure.tight_layout()
    figure.savefig(output / "e4-p99.png", dpi=150)
    plt.close(figure)
    summary["E4"] = result

def percentile(values, q):
    """Nearest-rank percentile."""
    values = sorted(values)
    if not values:
        return None
    return values[max(0, min(len(values) - 1, int(-(-q * len(values) // 1)) - 1))]


def e4r_run_metrics(record):
    """Derived per-run metrics, defined in docs/evidence/operator/e4r-predictions.md."""
    waits = record.get("lane_backpressure_wait_seconds") or [0.0]
    handoffs = record.get("epoch_handoff_ms") or []
    credits = record.get("epoch_credits_ms") or []
    epochs = min((len(lane) for lane in handoffs), default=0)
    skews, lags = [], []
    for epoch in range(epochs):
        times = [lane[epoch] for lane in handoffs]
        latest = max(times)
        skews.append(latest - statistics.median(times))
        if epoch < len(credits):
            lags.append(credits[epoch] - latest)
    return {"wait_fraction": max(waits) / record["wall_seconds"],
            "lane_skew_p99_ms": percentile(skews, 0.99),
            "settlement_lag_p99_ms": percentile(lags, 0.99)}


def e4r_class(metrics):
    if metrics["wait_fraction"] >= 0.01:
        return "W"
    if metrics["lane_skew_p99_ms"] is not None and metrics["lane_skew_p99_ms"] > 10.0:
        return "S"
    return "N"


def e4r(root, output, summary):
    result, plotted, failing = {}, {}, []
    for lanes in (4, 6):
        records = [r for r in (load(root / f"e4r-latency-L{lanes}" / "records.jsonl") or [])
                   if r.get("repetition") is not None and not r.get("warmup")]
        if not records:
            continue
        points = {}
        for rate in sorted({r["offered_rate"] for r in records}):
            rows = sorted((r for r in records if r["offered_rate"] == rate), key=lambda r: r["repetition"])
            runs = []
            for r in rows:
                m = e4r_run_metrics(r)
                passed = amendment_pass(r)
                cls = None if r.get("pass_p99") or not r.get("valid") else e4r_class(m)
                if cls is not None:
                    failing.append((lanes, rate, cls))
                runs.append({"repetition": r["repetition"], "order_index": r["order_index"], "pass": passed,
                             "p99_ms": r.get("latency_p99_ms"), "backpressure_events": r["backpressure_events"],
                             "p99_class": cls, **m})
            passes = sum(run["pass"] for run in runs)
            points[rate] = {"runs": len(runs), "passes": passes, "sustainable": passes >= 4,
                            "median_p99_ms": median(p99_or_inf(r) for r in rows if r.get("valid")), "detail": runs}
        sustainable = [rate for rate, point in points.items() if point["sustainable"]]
        result[f"L{lanes}"] = {"points": points, "highest_sustainable_rate": max(sustainable, default=None)}
        plotted[f"L={lanes}"] = {rate: point["median_p99_ms"] for rate, point in points.items()}
    if not result:
        return
    predictions = {}
    if "L4" in result:
        pts = result["L4"]["points"]
        rates = sorted(pts)
        predictions["R1"] = not any(pts[hi]["passes"] >= 4 and pts[lo]["passes"] <= 1
                                    for i, hi in enumerate(rates) for lo in rates[:i])
    passing = [run for entry in result.values() for p in entry["points"].values() for run in p["detail"] if run["pass"]]
    predictions["R2"] = all(run["wait_fraction"] < 0.01 for run in passing)
    high = [cls for _, rate, cls in failing if rate >= 49_000]
    predictions["R3"] = (sum(c == "W" for c in high) >= 0.6 * len(high)) if high else None
    low = [cls for _, rate, cls in failing if rate <= 35_000]
    predictions["R4"] = (sum(c == "N" for c in low) > len(low) / 2) if low else True
    if "L4" in result and "L6" in result and 42_000.0 in result["L4"]["points"] and 42_000.0 in result["L6"]["points"]:
        predictions["R5"] = result["L6"]["points"][42_000.0]["passes"] >= result["L4"]["points"][42_000.0]["passes"]
    counts = defaultdict(lambda: {"W": 0, "S": 0, "N": 0})
    for lanes, rate, cls in failing:
        counts[f"L{lanes} {int(rate)}"][cls] += 1
    summary["E4r"] = {"lanes": result, "predictions": predictions, "p99_failure_classes": dict(counts)}

    figure, axes = plt.subplots(1, 2, figsize=(11, 4))
    plot_p99_series(axes[0], plotted)
    axes[0].axhline(10.0, color="red", linewidth=0.8, label="10 ms limit")
    axes[0].set_yscale("log")
    axes[0].set_xlabel("offered payments/s")
    axes[0].set_ylabel("approval p99 (ms, median of 5)")
    axes[0].set_title(f"E4 rerun, shuffled order ({MACHINE})", fontsize=9)
    axes[0].legend(fontsize=7)
    for name, entry in result.items():
        runs = [(rate, run) for rate, p in entry["points"].items() for run in p["detail"]]
        axes[1].scatter([r for r, run in runs if run["pass"]], [max(run["wait_fraction"], 1e-5) for _, run in runs if run["pass"]],
                        marker="o", label=f"{name} pass")
        axes[1].scatter([r for r, run in runs if not run["pass"]], [max(run["wait_fraction"], 1e-5) for _, run in runs if not run["pass"]],
                        marker="x", label=f"{name} fail")
    axes[1].axhline(0.01, color="red", linewidth=0.8, label="W threshold (1%)")
    axes[1].set_yscale("log")
    axes[1].set_xlabel("offered payments/s")
    axes[1].set_ylabel("busiest lane wait / wall time (floored at 1e-5)")
    axes[1].set_title("Time lanes spent waiting for credits", fontsize=9)
    axes[1].legend(fontsize=7)
    figure.tight_layout()
    figure.savefig(output / "e4r-shuffled.png", dpi=150)
    plt.close(figure)


def parse_perf(path):
    rows = []
    for line in Path(path).read_text().splitlines():
        match = re.match(r"\s*([0-9.]+)%\s+\[[^\]]+\]\s+(.*\S)", line)
        if match:
            symbol = re.sub(r"(\s+-)+\s*$", "", match.group(2))
            rows.append((float(match.group(1)), symbol))
    return rows


def e9(root, output, summary):
    result = {}
    for lanes in (1, 4):
        path = root / f"e9-profile-L{lanes}" / "perf-symbols.txt"
        if not path.exists():
            continue
        rows = parse_perf(path)
        signature = sum(share for share, symbol in rows if SIGNATURE.search(symbol))
        shared_rows = [(share, symbol) for share, symbol in rows if not SIGNATURE.search(symbol) and SHARED.search(symbol)]
        shared = sum(share for share, _ in shared_rows)
        other = sum(share for share, _ in rows) - signature - shared
        result[f"L{lanes}"] = {"signature_percent": signature, "shared_percent": shared, "other_percent": other,
                               "largest_shared_symbol": max(shared_rows, default=(0.0, None)),
                               "top_symbols": rows[:15]}
    if "L4" in result:
        entry = result["L4"]
        entry["confirmed"] = (entry["signature_percent"] >= max(entry["shared_percent"], entry["other_percent"])
                              and entry["largest_shared_symbol"][0] <= 5.0)
    summary["E9"] = result
    if result:
        figure, axis = plt.subplots(figsize=(5, 4))
        labels = list(result)
        bottom = [0.0] * len(labels)
        for key, name in [("signature_percent", "signature work"), ("shared_percent", "shared (sync/alloc)"),
                          ("other_percent", "other")]:
            values = [result[l][key] for l in labels]
            axis.bar(labels, values, bottom=bottom, label=name)
            bottom = [b + v for b, v in zip(bottom, values)]
        axis.set_ylabel("% of self-time samples")
        axis.set_title(f"E9 perf profile, timed run ({MACHINE})", fontsize=9)
        axis.legend(fontsize=7)
        figure.tight_layout()
        figure.savefig(output / "e9-profile.png", dpi=150)
        plt.close(figure)


def e10(root, output, summary):
    records = valid(load(root / "e10-validators" / "records.jsonl"))
    result = {}
    for lanes, validators in sorted({(r["lanes"], r["validators"]) for r in records}):
        rows = [r for r in records if r["lanes"] == lanes and r["validators"] == validators]
        settled = median(r["settled_throughput"] for r in rows)
        cap = validators * VALIDATOR_ROWS_PER_SECOND
        backlog = median(r["max_validator_backlog"] for r in rows)
        result[f"L{lanes}-V{validators}"] = {
            "runs": len(rows), "median_settled_throughput": settled,
            "median_accepted_per_second": median(r["accepted_per_second"] for r in rows),
            "median_max_validator_backlog": backlog, "predicted_cap": cap,
            "confirmed": settled <= 1.1 * cap and backlog > 1}
    summary["E10"] = result
    if result:
        figure, axis = plt.subplots(figsize=(6, 4))
        labels = list(result)
        axis.bar(labels, [result[l]["median_settled_throughput"] for l in labels], label="through final close")
        axis.scatter(labels, [result[l]["predicted_cap"] for l in labels], color="red", zorder=3,
                     label="predicted cap V x 32,000")
        axis.scatter(labels, [result[l]["median_accepted_per_second"] for l in labels], color="black",
                     marker="_", s=600, zorder=3, label="approval rate (lanes)")
        axis.set_ylabel("payments/s (median, finite completion)")
        axis.set_title(f"E10 concurrent validators ({MACHINE})", fontsize=9)
        axis.legend(fontsize=7)
        figure.tight_layout()
        figure.savefig(output / "e10-validators.png", dpi=150)
        plt.close(figure)


def e5(root, output, summary):
    """Hot payer: measured rate vs rate(L=1) / busiest lane share, and per-lane busy fractions."""
    result = {}
    for share in (10, 25, 50):
        records = valid(load(root / f"e5-hot-payer-{share}" / "records.jsonl"))
        if not records:
            continue
        rate = {l: median(r["accepted_per_second"] for r in records if r["lanes"] == l)
                for l in sorted({r["lanes"] for r in records})}
        entry = {"median_rate": rate}
        for lanes in (4, 6):
            rows = [r for r in records if r["lanes"] == lanes]
            if not rows or 1 not in rate:
                continue
            busiest_share = median(max(r["lane_payments"]) / sum(r["lane_payments"]) for r in rows)
            busiest_busy, others_busy = [], []
            for r in rows:
                hot = r["lane_payments"].index(max(r["lane_payments"]))
                busiest_busy.append(r["lane_busy_fraction"][hot])
                others_busy.append(median(f for i, f in enumerate(r["lane_busy_fraction"]) if i != hot))
            predicted = rate[1] / busiest_share
            one_lane = by_rep([r for r in records if r["lanes"] == 1], lambda r: r["accepted_per_second"])
            speedup = paired_ratio(by_rep(rows, lambda r: r["accepted_per_second"]), one_lane)
            entry[f"L{lanes}"] = {
                "runs": len(rows), "busiest_lane_share": busiest_share, "predicted_rate": predicted,
                "measured_over_predicted": rate[lanes] / predicted,
                "measured_over_predicted_95": [speedup["low"] * busiest_share, speedup["high"] * busiest_share],
                "busiest_lane_busy_fraction": median(busiest_busy),
                "other_lanes_busy_fraction": median(others_busy)}
        result[f"{share}%"] = entry
    checks = [v for entry in result.values() for k, v in entry.items() if k.startswith("L")]
    # The prediction covers L=4 and L=6 at all three shares; missing comparisons do not confirm it.
    summary["E5"] = {"shares": result, "confirmed": len(checks) == 6 and all(
        0.85 <= c["measured_over_predicted"] <= 1.15 and c["busiest_lane_busy_fraction"] >= 0.8
        and c["other_lanes_busy_fraction"] < c["busiest_lane_busy_fraction"] for c in checks)}
    if result:
        figure, axis = plt.subplots(figsize=(7, 4))
        labels, measured, predicted = [], [], []
        for share, entry in result.items():
            if 1 not in entry["median_rate"]:
                continue
            for lanes in (1, 4, 6):
                if lanes in entry["median_rate"]:
                    labels.append(f"{share}\nL={lanes}")
                    measured.append(entry["median_rate"][lanes])
                    predicted.append(entry[f"L{lanes}"]["predicted_rate"] if f"L{lanes}" in entry else entry["median_rate"][1])
        xs = range(len(labels))
        axis.bar([x - 0.2 for x in xs], measured, width=0.4, label="measured (median)")
        axis.bar([x + 0.2 for x in xs], predicted, width=0.4, label="predicted: rate(L=1) / busiest share")
        axis.set_xticks(list(xs))
        axis.set_xticklabels(labels, fontsize=7)
        axis.set_ylabel("accepted payments/s (finite completion)")
        axis.set_title(f"E5 hot payer, closed loop ({MACHINE})", fontsize=9)
        axis.legend(fontsize=7)
        figure.tight_layout()
        figure.savefig(output / "e5-hot-payer.png", dpi=150)
        plt.close(figure)


def e6(root, summary):
    """E6: engine vs the recorded PR #16 / PR #18 runs (separate runs, never paired)."""
    prior = {}
    for label, folder in (("PR #16", "pr16-m4-workers"), ("PR #18", "pr18-m4-spin-pool")):
        records = [r for r in valid(load(root / "e6-prior" / folder / "records.jsonl"))
                   if r["strategy"] == "bajillion-partial"]
        for scenario in ("m1-uniform-100k", "m1-repeated-pairs-100k"):
            for workers in (1, 4):
                rows = [r for r in records if r["scenario"] == scenario and r["workers"] == workers]
                if rows:
                    prior[f"{label} {scenario} w{workers}"] = {
                        "runs": len(rows), "commits": sorted({r["commit"][:7] for r in rows}),
                        "median_completion_per_second": median(r["completion_payments_per_second"] for r in rows),
                        "median_cpu_seconds_per_million_accepted": median(r["cpu_seconds_per_million_accepted"] for r in rows),
                        "median_submit_p99_us": median(r["submit_p99_us"] for r in rows)}
    engine = {}
    for folder in ("e2-scaling-uniform", "e2-scaling-repeated-pairs", "e10-validators"):
        records = valid(load(root / folder / "records.jsonl"))
        for lanes, validators, mode in sorted({(r["lanes"], r["validators"], r["validator_mode"]) for r in records}):
            if folder.startswith("e2") and lanes not in (1, 4):
                continue
            rows = [r for r in records if (r["lanes"], r["validators"], r["validator_mode"]) == (lanes, validators, mode)]
            engine[f"{folder} L{lanes} V{validators} {mode}"] = {
                "runs": len(rows), "scenario": rows[0]["scenario"],
                "median_approval_per_second": median(r["accepted_per_second"] for r in rows),
                "median_settled_per_second": median(r["settled_throughput"] for r in rows),
                "median_cpu_seconds_per_million_accepted": median(1e6 * r["cpu_seconds"] / r["accepted"] for r in rows)}
    verdict = {}
    for key in ("e10-validators L2 V2 concurrent_2", "e10-validators L4 V2 concurrent_2"):
        if key in engine:
            settled = engine[key]["median_settled_per_second"]
            verdict[key] = {f"over {pr} uniform w4": settled / prior[f"{pr} m1-uniform-100k w4"]["median_completion_per_second"]
                            for pr in ("PR #16", "PR #18") if f"{pr} m1-uniform-100k w4" in prior}
    summary["E6"] = {"label": "separate runs, not paired; different trace size and spend rule",
                     "prior": prior, "engine": engine, "settled_ratio": verdict,
                     "uniform_concurrent_validators_confirmed": len(verdict) == 2 and all(
                         len(d) == 2 and all(v >= 1.0 for v in d.values()) for d in verdict.values()),
                     "p99": "not compared: prior submit p99 is per-chunk wall time, engine p99 is queue plus approval"}


def e8(root, summary, scaling):
    uniform = scaling.get("uniform")
    if not uniform or 4 not in uniform["median_rate"]:
        return
    records = valid(load(root / "e2-scaling-uniform" / "records.jsonl"))
    per_payment = median(r["cpu_seconds"] / r["accepted"] for r in records if r["lanes"] == 4)
    lane_rate = uniform["median_rate"][4] / 4
    summary["E8"] = {"label": "projection, not a measurement",
                     "lane_cores_for_1m_per_second": 1_000_000 / lane_rate,
                     "total_cores_for_1m_per_second_from_cpu_seconds": 1_000_000 * per_payment,
                     "median_cpu_seconds_per_accepted_L4": per_payment,
                     "median_rate_per_lane_L4": lane_rate}


def write_claims(root, output, summary):
    fields = [
        "claim", "metric", "median", "min", "max", "runs", "measurement", "layer",
        "scenario_file", "bench_config", "raw_file", "record_filter", "commit", "hardware", "os",
    ]
    layer = "native-guarantee (partial: accountability work kept; no QMDB, certificates or challenges)"
    record_cache = {}
    claims = []

    def value_text(value):
        if value is None:
            return ""
        if isinstance(value, bool):
            return str(value).lower()
        if isinstance(value, float):
            if value == float("inf"):
                return "censored"
            return format(value, ".12g")
        return str(value)

    def source(folder, filter_text, predicate, record_name="records.jsonl", bench_config=None, extra_raw=()):
        folder = Path(folder)
        record_path = root / folder / record_name
        cache_key = record_path.as_posix()
        if cache_key not in record_cache:
            record_cache[cache_key] = load(record_path) or []
        records = [record for record in record_cache[cache_key] if predicate(record)]
        if not records:
            raise ValueError(f"no records match claims filter in {record_path}: {filter_text}")

        config_path = Path(bench_config) if bench_config else record_path.parent / "bench.toml"
        raw_paths = [record_path, *[Path(path) for path in extra_raw]]
        if not config_path.is_file():
            raise ValueError(f"claims config does not exist: {config_path}")
        missing_raw = [path for path in raw_paths if not path.is_file()]
        if missing_raw:
            raise ValueError(f"claims raw file does not exist: {missing_raw[0]}")

        scenarios = sorted({record.get("scenario") for record in records if record.get("scenario")})
        scenario_paths = [Path("scenarios") / f"{scenario}.toml" for scenario in scenarios]
        missing_scenarios = [path for path in scenario_paths if not path.is_file()]
        if missing_scenarios:
            raise ValueError(f"claims scenario file does not exist: {missing_scenarios[0]}")
        return {
            "records": records,
            "scenario_file": [path.as_posix() for path in scenario_paths],
            "bench_config": config_path.as_posix(),
            "raw_file": [path.as_posix() for path in raw_paths],
            "record_filter": f"{folder.as_posix()}: {filter_text}",
        }

    def add(claim, metric, value, measurement, sources, runs=None, minimum=None, maximum=None):
        records = [record for item in sources for record in item["records"]]
        claims.append([
            claim,
            metric,
            value_text(value),
            value_text(minimum),
            value_text(maximum),
            value_text(runs),
            measurement,
            layer,
            "; ".join(dict.fromkeys(path for item in sources for path in item["scenario_file"])),
            "; ".join(dict.fromkeys(item["bench_config"] for item in sources)),
            "; ".join(dict.fromkeys(path for item in sources for path in item["raw_file"])),
            "; ".join(item["record_filter"] for item in sources),
            "; ".join(sorted({record["commit"][:12] for record in records if record.get("commit")})),
            "; ".join(sorted({record["hardware"] for record in records if record.get("hardware")})),
            "; ".join(sorted({record["os"] for record in records if record.get("os")})),
        ])

    def engine_source(folder, filter_text, predicate):
        return source(folder, filter_text, lambda record: record.get("valid") and predicate(record))

    for scenario, entry in summary["E1"].items():
        baseline = source(
            "e1-baseline",
            f"scenario={scenario}, strategy=bajillion-partial, valid=true",
            lambda record: record.get("scenario") == scenario
            and record.get("strategy") == "bajillion-partial" and record.get("valid"),
        )
        workload = "uniform" if "uniform" in scenario else "repeated-pairs"
        add(f"OP-E1-{workload}-operator-only", "accepted_per_second",
            entry["operator_only_median"], "operator-only rate", [baseline], entry["runs"])
        add(f"OP-E1-{workload}-with-validator", "completion_payments_per_second",
            entry["with_validator_median"], "through-final-close rate", [baseline], entry["runs"])

    e2_sources = {}
    for workload, entry in summary["E2"].items():
        folder = f"e2-scaling-{workload}"
        scenario = entry["scenario"]

        def source_for_lanes(lanes):
            selected_lanes = set(lanes)
            filter_text = f"scenario={scenario}, valid=true, lanes={','.join(map(str, sorted(selected_lanes)))}, driver=closed"
            return engine_source(
                folder, filter_text,
                lambda record: record.get("scenario") == scenario
                and record.get("lanes") in selected_lanes and record.get("driver") == "closed",
            )

        for lanes, rate in entry["median_rate"].items():
            lane_source = source_for_lanes([lanes])
            e2_sources[(workload, lanes)] = lane_source
            add(f"OP-E2-{workload}-L{lanes}-approval-rate", "accepted_per_second",
                rate, "closed-loop approval rate", [lane_source], entry["runs"][lanes])
            add(f"OP-E2-{workload}-L{lanes}-p99", "latency_p99_ms",
                entry["median_p99_ms"][lanes], "closed-loop submit-to-outcome p99", [lane_source],
                entry["runs"][lanes])
            add(f"OP-E2-{workload}-L{lanes}-backpressure", "backpressure_events_per_run",
                entry["backpressure_median"][lanes], "median backpressure events per run", [lane_source],
                entry["runs"][lanes])
            if lanes != 1:
                speed_sources = source_for_lanes([1, lanes])
                add(f"OP-E2-{workload}-L{lanes}-speedup", "speedup_over_L1",
                    entry["speedup"][lanes], "approval-only speedup over one lane",
                    [speed_sources], entry["runs"][lanes])

        all_lanes = source_for_lanes(entry["median_rate"].keys())
        add(f"OP-E2-{workload}-amdahl-fraction", "amdahl_parallel_fraction",
            entry["amdahl_parallel_fraction"], "Amdahl fit to lane speedups", [all_lanes],
            sum(entry["runs"].values()))

        if "a_L1_over_E1_operator_only" in entry:
            ratio = entry["a_L1_over_E1_operator_only"]
            baseline_scenario = WORKLOAD_BASELINE[scenario]
            baseline_source = source(
                "e1-baseline",
                f"scenario={baseline_scenario}, strategy=bajillion-partial, valid=true",
                lambda record: record.get("scenario") == baseline_scenario
                and record.get("strategy") == "bajillion-partial" and record.get("valid"),
            )
            add(f"OP-E2-{workload}-L1-over-E1", "paired_rate_ratio", ratio["ratio"],
                "paired bootstrap ratio; 95% CI bounds in min/max",
                [e2_sources[(workload, 1)], baseline_source], ratio["pairs"], ratio["low"], ratio["high"])
        for key, label_text in (("b_L4_over_L1", "L4-over-L1"), ("c_p99_L4_over_L1", "L4-over-L1-p99")):
            if key in entry:
                ratio = entry[key]
                metric = "paired_rate_ratio" if key == "b_L4_over_L1" else "paired_p99_ratio"
                add(f"OP-E2-{workload}-{label_text}", metric, ratio["ratio"],
                    "paired bootstrap ratio; 95% CI bounds in min/max",
                    [source_for_lanes([1, 4])], ratio["pairs"], ratio["low"], ratio["high"])

    for lanes in (1, 6):
        lane_source = e2_sources[("uniform", lanes)]
        if lanes == 1:
            settled_rate = summary["E6"]["engine"][
                "e2-scaling-uniform L1 V0 deferred"
            ]["median_settled_per_second"]
        else:
            settled_rate = median(record["settled_throughput"] for record in lane_source["records"])
        add(f"OP-E2-uniform-L{lanes}-through-final-close", "completion_payments_per_second",
            settled_rate, "finite-trace completion including deferred validation at final close",
            [lane_source], summary["E2"]["uniform"]["runs"][lanes])

    for series, rates in summary["E3"]["median_p99_ms"].items():
        for rate, p99 in rates.items():
            if p99 is None:
                continue
            if series.startswith("old adapter"):
                inline = source(
                    "e3-inline-close", f"phase=confirmed, strategy=bajillion-partial, offered_rate={rate}",
                    lambda record: record.get("phase") == "confirmed"
                    and record.get("strategy") == "bajillion-partial"
                    and record.get("offered_rate") == rate,
                    record_name="points.jsonl", bench_config=Path("bench/e3-inline-close.toml"),
                )
                evidence = inline
            else:
                validator_mode = "deferred" if series.endswith("deferred") else "concurrent_1"
                engine = engine_source(
                    "e3-engine",
                    f"valid=true, lanes=1, validator_mode={validator_mode}, offered_rate={rate}",
                    lambda record: record.get("lanes") == 1 and record.get("validator_mode") == validator_mode
                    and record.get("offered_rate") == rate,
                )
                evidence = engine
            add(f"OP-E3-{series.split(',')[0].replace(' ', '-')}-{int(rate)}", "latency_p99_ms",
                p99, "scheduled-arrival p99", [evidence])

    for lanes, rate in ((4, 42_000.0), (6, 31_000.0)):
        entry = summary["E4"][f"L{lanes}"]["points"][rate]
        old = source(
            f"e4-latency-L{lanes}",
            f"lanes={lanes}, offered_rate={rate}, measured repetitions",
            lambda record: record.get("lanes") == lanes and record.get("offered_rate") == rate,
        )
        add(f"OP-E4-PR7-L{lanes}-{int(rate)}-passes", "amendment_pass_runs",
            entry["passes"], "Amendment 1 passes / runs", [old], entry["runs"])

    all_e4r = []
    passing_e4r = []
    for lane_name, entry in summary["E4r"]["lanes"].items():
        lanes = int(lane_name[1:])
        folder = f"e4r-latency-{lane_name}"
        for rate, point in entry["points"].items():
            rate_source = source(
                folder,
                f"lanes={lanes}, offered_rate={rate}, repetition!=null, warmup=false",
                lambda record: record.get("lanes") == lanes and record.get("offered_rate") == rate
                and record.get("repetition") is not None and not record.get("warmup"),
            )
            add(f"OP-E4r-L{lanes}-{int(rate)}-passes", "amendment_pass_runs",
                point["passes"], "Amendment 1 passes / runs", [rate_source], point["runs"])
            all_e4r.extend(point["detail"])
            passing_e4r.extend(run for run in point["detail"] if run["pass"])

    e4r_all_source = [
        source(
            f"e4r-latency-L{lanes}",
            f"lanes={lanes}, measured repetitions",
            lambda record, lanes=lanes: record.get("lanes") == lanes
            and record.get("repetition") is not None and not record.get("warmup"),
        )
        for lanes in (4, 6)
    ]
    add("OP-E4r-R2-passing-runs", "amendment_pass_runs", len(passing_e4r),
        "passing runs / measured runs", e4r_all_source, len(all_e4r))
    if passing_e4r:
        max_wait = max(run["wait_fraction"] for run in passing_e4r) * 100
        add("OP-E4r-R2-max-passing-wait", "max_credit_wait_percent", max_wait,
            "maximum credit-wait fraction among passing runs", e4r_all_source, len(passing_e4r))
    slow_lane_skews = [
        run["lane_skew_p99_ms"]
        for lane_entry in summary["E4r"]["lanes"].values()
        for rate, point in lane_entry["points"].items() if rate <= 35_000
        for run in point["detail"] if run["p99_class"] == "S" and run["lane_skew_p99_ms"] is not None
    ]
    if slow_lane_skews:
        add("OP-E4r-S-low-rate-lane-skew", "lane_skew_p99_ms", median(slow_lane_skews),
            "per-run p99 skew among low-rate S failures; min/max give the observed range",
            e4r_all_source, len(slow_lane_skews), min(slow_lane_skews), max(slow_lane_skews))

    failure_classes = summary["E4r"]["p99_failure_classes"]
    for label, threshold, category, claim_name in (
        ("high", 49_000, "W", "R3-W-high-rate"),
        ("low", 35_000, "S", "R4-S-low-rate"),
    ):
        grouped = [
            counts for key, counts in failure_classes.items()
            if (int(key.split()[-1]) >= threshold if label == "high" else int(key.split()[-1]) <= threshold)
        ]
        category_count = sum(counts[category] for counts in grouped)
        total = sum(sum(counts.values()) for counts in grouped)
        selected_sources = [
            source(
                f"e4r-latency-L{lanes}",
                f"valid=true, p99 failed, offered_rate {'>=' if label == 'high' else '<='} {threshold}",
                lambda record, lanes=lanes, threshold=threshold, label=label: record.get("lanes") == lanes
                and record.get("valid") and not record.get("pass_p99")
                and (record.get("offered_rate", 0) >= threshold if label == "high"
                     else record.get("offered_rate", 0) <= threshold),
            )
            for lanes in (4, 6)
            if any(key.startswith(f"L{lanes} ") and
                   (int(key.split()[-1]) >= threshold if label == "high"
                    else int(key.split()[-1]) <= threshold)
                   for key in failure_classes)
        ]
        add(f"OP-E4r-{claim_name}-count", f"{category}_failure_count", category_count,
            f"{category} failures / p99 failures", selected_sources, total)
        if total:
            add(f"OP-E4r-{claim_name}-share", f"{category}_failure_percent",
                100 * category_count / total, "share of p99 failures", selected_sources, total)

    for share, entry in summary["E5"]["shares"].items():
        share_value = int(share.rstrip("%"))
        folder = f"e5-hot-payer-{share_value}"
        scenario = f"e5-hot-payer-{share_value}-400k-deferred"
        for lanes, rate in entry["median_rate"].items():
            rate_source = engine_source(
                folder, f"scenario={scenario}, valid=true, lanes={lanes}",
                lambda record, scenario=scenario, lanes=lanes: record.get("scenario") == scenario
                and record.get("lanes") == lanes,
            )
            runs = entry.get(f"L{lanes}", {}).get("runs", len(rate_source["records"]))
            add(f"OP-E5-{share_value}-L{lanes}-median-rate", "accepted_per_second",
                rate, "finite-trace approval rate", [rate_source], runs)

        for lanes in (4, 6):
            lane_key = f"L{lanes}"
            lane = entry[lane_key]
            combined_source = engine_source(
                folder, f"scenario={scenario}, valid=true, lanes in (1,{lanes})",
                lambda record, scenario=scenario, lanes=lanes: record.get("scenario") == scenario
                and record.get("lanes") in (1, lanes),
            )
            lane_source = engine_source(
                folder, f"scenario={scenario}, valid=true, lanes={lanes}",
                lambda record, scenario=scenario, lanes=lanes: record.get("scenario") == scenario
                and record.get("lanes") == lanes,
            )
            add(f"OP-E5-{share_value}-L{lanes}-predicted-rate", "predicted_accepted_per_second",
                lane["predicted_rate"], "rate(L=1) divided by busiest payment share", [combined_source],
                lane["runs"])
            add(f"OP-E5-{share_value}-L{lanes}-measured-predicted-ratio", "measured_over_predicted",
                lane["measured_over_predicted"], "paired ratio; 95% CI bounds in min/max",
                [combined_source], lane["runs"], *lane["measured_over_predicted_95"])
            add(f"OP-E5-{share_value}-L{lanes}-busiest-busy", "busiest_lane_busy_fraction",
                lane["busiest_lane_busy_fraction"], "median busiest-lane busy fraction",
                [lane_source], lane["runs"])
            add(f"OP-E5-{share_value}-L{lanes}-other-busy", "other_lanes_busy_fraction",
                lane["other_lanes_busy_fraction"], "median busy fraction of other lanes",
                [lane_source], lane["runs"])
        gain = 100 * (entry["median_rate"][6] / entry["median_rate"][4] - 1)
        if share_value == 50:
            add("OP-E5-50-L4-to-L6-gain", "rate_gain_percent", gain,
                "finite-trace median rate gain from L4 to L6",
                [engine_source(
                    folder, f"scenario={scenario}, valid=true, lanes in (4,6)",
                    lambda record, scenario=scenario: record.get("scenario") == scenario
                    and record.get("lanes") in (4, 6),
                )], 5)

    prior = summary["E6"]["prior"]["PR #18 m1-uniform-100k w4"]
    prior_source = source(
        "e6-prior/pr18-m4-spin-pool",
        "scenario=m1-uniform-100k, strategy=bajillion-partial, workers=4, valid=true",
        lambda record: record.get("scenario") == "m1-uniform-100k"
        and record.get("strategy") == "bajillion-partial" and record.get("workers") == 4
        and record.get("valid"),
    )
    add("OP-E6-PR18-uniform-w4-throughput", "completion_payments_per_second",
        prior["median_completion_per_second"], "finite-trace completion rate", [prior_source], prior["runs"])
    for lanes, engine_key in ((2, "e10-validators L2 V2 concurrent_2"),
                              (4, "e10-validators L4 V2 concurrent_2")):
        entry = summary["E6"]["engine"][engine_key]
        engine = engine_source(
            "e10-validators",
            f"scenario={entry['scenario']}, valid=true, lanes={lanes}, validators=2, validator_mode=concurrent_2",
            lambda record, lanes=lanes: record.get("lanes") == lanes and record.get("validators") == 2
            and record.get("validator_mode") == "concurrent_2",
        )
        add(f"OP-E6-engine-L{lanes}-V2-throughput", "settled_throughput_per_second",
            entry["median_settled_per_second"], "through-final-close rate", [engine], entry["runs"])
        ratio = summary["E6"]["settled_ratio"][engine_key]["over PR #18 uniform w4"]
        add(f"OP-E6-engine-L{lanes}-V2-over-PR18", "unpaired_rate_ratio",
            ratio, "unpaired ratio across different traces and harnesses", [engine, prior_source], entry["runs"])

    e8 = summary["E8"]
    e8_source = engine_source(
        "e2-scaling-uniform",
        "scenario=e-uniform-400k-deferred, valid=true, lanes=4, driver=closed",
        lambda record: record.get("scenario") == "e-uniform-400k-deferred" and record.get("lanes") == 4,
    )
    add("OP-E8-L4-rate-per-lane", "accepted_per_second_per_lane",
        e8["median_rate_per_lane_L4"], "L4 median approval rate divided by four lanes",
        [e8_source], summary["E2"]["uniform"]["runs"][4])
    target_rate = e8["lane_cores_for_1m_per_second"] * e8["median_rate_per_lane_L4"]
    add("OP-E8-one-million-target", "projected_target_per_second", target_rate,
        "projection target, not a measurement", [e8_source], summary["E2"]["uniform"]["runs"][4])
    add("OP-E8-lane-cores", "projected_lane_cores", e8["lane_cores_for_1m_per_second"],
        "projected lane cores for one million approvals/s", [e8_source], summary["E2"]["uniform"]["runs"][4])
    add("OP-E8-total-cores", "projected_total_cores", e8["total_cores_for_1m_per_second_from_cpu_seconds"],
        "projected total process cores for one million approvals/s", [e8_source],
        summary["E2"]["uniform"]["runs"][4])
    add("OP-E8-cpu-seconds-per-accepted", "cpu_seconds_per_accepted",
        e8["median_cpu_seconds_per_accepted_L4"], "median process CPU seconds per accepted payment",
        [e8_source], summary["E2"]["uniform"]["runs"][4])

    for lane_name, entry in summary["E9"].items():
        lanes = int(lane_name[1:])
        profile_folder = f"e9-profile-L{lanes}/run"
        profile_source = engine_source(
            profile_folder, f"valid=true, lanes={lanes}",
            lambda record, lanes=lanes: record.get("lanes") == lanes,
        )
        profile_source["raw_file"].append((root / f"e9-profile-L{lanes}" / "perf-symbols.txt").as_posix())
        for field in ("signature_percent", "shared_percent", "other_percent"):
            add(f"OP-E9-{lane_name}-{field}", field, entry[field],
                "share of self-time samples from perf profile",
                [profile_source], 1)
        if lane_name == "L1":
            l1_rate = summary["E2"]["uniform"]["median_rate"][1]
            add("OP-E9-L1-inverse-approval-rate", "approval_time_per_payment_us",
                1_000_000 / l1_rate,
                "inverse of median L1 approval rate; profile shows signature work dominates",
                [e2_sources[("uniform", 1)], profile_source],
                summary["E2"]["uniform"]["runs"][1])
        if lane_name == "L4":
            add("OP-E9-L4-largest-shared-symbol", "largest_shared_symbol_percent",
                entry["largest_shared_symbol"][0], f"largest shared symbol: {entry['largest_shared_symbol'][1]}",
                [profile_source], 1)

    for config, entry in summary["E10"].items():
        lanes, validators = (int(value) for value in config.replace("L", "").replace("V", "").split("-"))
        evidence = engine_source(
            "e10-validators",
            f"scenario=e-uniform-400k-deferred, valid=true, lanes={lanes}, validators={validators}",
            lambda record, lanes=lanes, validators=validators: record.get("lanes") == lanes
            and record.get("validators") == validators,
        )
        for suffix, metric, value, measurement in (
            ("approval", "accepted_per_second", entry["median_accepted_per_second"], "approval rate"),
            ("settled", "settled_throughput_per_second", entry["median_settled_throughput"],
             "through-final-close rate"),
            ("capacity", "predicted_validator_capacity_per_second", entry["predicted_cap"],
             "modeled validator capacity V × 32,000/s"),
            ("backlog", "max_validator_backlog", entry["median_max_validator_backlog"],
             "median maximum validator backlog"),
        ):
            add(f"OP-E10-{config}-{suffix}", metric, value, measurement, [evidence], entry["runs"])
        if config == "L4-V2":
            add("OP-E10-L4-V2-throughput-per-validator", "settled_rows_per_second_per_validator",
                entry["median_settled_throughput"] / validators,
                "median settled throughput divided by two validators",
                [evidence], entry["runs"])

    l3 = summary["E10"]["L3-V3"]["median_settled_throughput"]
    old_validator = summary["E1"]["e-uniform-400k"]["with_validator_median"]
    e10_source = engine_source(
        "e10-validators", "valid=true, lanes=3, validators=3",
        lambda record: record.get("lanes") == 3 and record.get("validators") == 3,
    )
    baseline_source = source(
        "e1-baseline",
        "scenario=e-uniform-400k, strategy=bajillion-partial, valid=true",
        lambda record: record.get("scenario") == "e-uniform-400k"
        and record.get("strategy") == "bajillion-partial" and record.get("valid"),
    )
    add("OP-E10-L3-V3-over-E1-with-validator", "throughput_ratio",
        l3 / old_validator, "end-to-end rate relative to E1 with validator",
        [e10_source, baseline_source], summary["E10"]["L3-V3"]["runs"])

    with (output / "claims.csv").open("w", newline="") as claims_file:
        writer = csv.writer(claims_file, lineterminator="\n")
        writer.writerow(fields)
        writer.writerows(claims)


def json_safe(value):
    """Replace a censored (infinite) median with the string "censored"; strict JSON has no Infinity."""
    if isinstance(value, float) and value == float("inf"):
        return "censored"
    if isinstance(value, dict):
        return {key: json_safe(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [json_safe(item) for item in value]
    return value


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    root, output = Path(sys.argv[1]), Path(sys.argv[2])
    output.mkdir(parents=True, exist_ok=True)
    summary = {"machine": MACHINE}
    baseline = e1(root, summary)
    scaling = e2(root, output, summary, baseline)
    e3(root, output, summary)
    e4(root, output, summary)
    e4r(root, output, summary)
    e5(root, output, summary)
    e6(root, summary)
    e8(root, summary, scaling)
    e9(root, output, summary)
    e10(root, output, summary)
    write_claims(root, output, summary)
    text = json.dumps(json_safe(summary), indent=2, sort_keys=True, default=str, allow_nan=False)
    (output / "summary.json").write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
