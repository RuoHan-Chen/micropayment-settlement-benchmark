# E1: old adapter baseline (operator-only and with validator)

Machine: shared Linux cloud-agent VM, 8 logical CPUs. Raw records: `results/linux-smoke/operator/e1-baseline/` (commit `09c6f88`, clean worktree). Config: `bench/e1-baseline.toml`. 1 warm-up + 5 runs per scenario; 400,000 payments, `Immediate` (the adapter's only rule), close every 1,000. Finite-trace completion, not sustainable throughput.

**Prediction:** operator-only about 22,000/s on uniform; with-validator about 12,600/s. Remeasure both.

| Scenario | Operator-only (median, /s) | With validator (median, /s) | Submit / close / validator check (median s) |
|---|---:|---:|---|
| uniform | 20,980 | 12,547 | 18.09 / 0.79 / 12.67 |
| repeated pairs | 21,927 | 20,385 | 17.98 / 0.08 / 1.35 |

Operator-only = `accepted / (submit_seconds + close_seconds)`; with validator = `completion_payments_per_second`.

**Result: close to the prediction.** Operator-only is 5% below the 22,000/s estimate on uniform; with-validator matches 12,600/s. The validator's close check is the difference on uniform: about 31,000 rows/s (395,985 rows in 12.67 s), the figure E10 assumes. Repeated pairs has only 100 distinct (sender, receiver) entries per close, so its check is cheap.
