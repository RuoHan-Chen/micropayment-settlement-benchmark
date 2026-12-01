# E10: concurrent validators, (L, V) = (2, 2), (3, 3), (4, 2)

Machine: shared Linux cloud-agent VM, 8 logical CPUs, pinned (validators after the lanes). Raw records: `results/linux-smoke/operator/e10-validators/` (commit `09c6f88`, clean). Config: `bench/e10-validators.toml`. 1 warm-up + 5 runs each, closed loop, uniform 400,000 payments, deferred rule. Throughput through the final close (`settled_throughput`) is a finite-trace completion rate. Figure: `results/linux-smoke/operator/analysis/e10-validators.png`.

**Prediction:** uniform throughput is capped near V × 32,000 rows/s by the validator.

| (L, V) | Approval /s (median) | Through final close /s (median) | V × 32,000 | Max validator backlog (median, closes) |
|---|---:|---:|---:|---:|
| (2, 2) | 37,115 | 36,500 | 64,000 | 3 |
| (3, 3) | 51,335 | 50,142 | 96,000 | 4 |
| (4, 2) | 72,976 | 58,562 | 64,000 | 70 |

**Result: confirmed by the pre-committed test** (settled ≤ 1.1 × cap and backlog > 1) **for all three, but only (4, 2) actually tests the claim.** At (2, 2) and (3, 3) the lanes are slower than the validators; settled throughput tracks the approval rate and the backlog stays at 3–4 closes. At (4, 2) the lanes approve about 73,000/s, two validators finish at about 58,600/s (29,300 per validator, near E1's ~31,000 rows/s), and up to 70 closes queue. The validator is the bottleneck exactly when L × one-lane rate exceeds V × ~30,000.

With concurrent validators, settled throughput is 3–5× the operator-mode figures from E2 (10,700–21,700/s with deferred validation).
