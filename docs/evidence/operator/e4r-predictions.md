# E4 rerun predictions (committed before any rerun)

Why: in PR 7's E4, L=4 was non-monotonic. 21,000/s passed 2/5 runs and 35,000/s passed 0/5, yet 42,000/s passed 5/5. Rates ran in ascending order within each repetition, so a quiet stretch on the shared VM could explain it. The owner approved a shuffled-order rerun with added timing instrumentation.

Machine: shared Linux cloud-agent VM, 8 logical CPUs. Method: as PR 7's E4 (Amendment 1, 1 warm-up + 5 repetitions, 5 s warm-up + 20 s measurement, the same scenarios and seeds). One change: `shuffle_rates = true`, so every repetition runs its offered rates in a seeded random order, recorded in `order_index`.

- `bench/e4r-latency-L4.toml`: L=4 at 21,000, 35,000, 42,000, 49,000, 56,000 and 63,000/s. Same grid as PR 7.
- `bench/e4r-latency-L6.toml`: L=6 at PR 7's grid (31,000, 52,000, 63,000, 73,000, 84,000 and 94,000/s), plus 42,000/s so that L=4 and L=6 share one rate.

New per-run measurements:
- `lane_backpressure_wait_seconds`: per lane, time blocked at an epoch boundary waiting for the previous epoch's credits.
- `epoch_handoff_ms`: per lane and epoch, when the lane handed the epoch to settlement.
- `epoch_credits_ms`: per epoch, when settlement published that epoch's credits.

Derived per run:
- **wait fraction** = the largest lane's wait time ÷ run wall time;
- **lane skew p99** = the 99th percentile over epochs of (latest − median lane handoff);
- **settlement lag p99** = the 99th percentile over epochs of (credits published − latest handoff).

Classification of each run that fails the p99 condition, applied in this order:
- **W (waiting):** wait fraction ≥ 1%.
- **S (slow lane):** not W, and lane skew p99 > 10 ms.
- **N (neither):** everything else, attributed to noise outside the engine's measured stages.

Predictions:
- **R1:** with shuffled order, L=4 is not again non-monotonic. No rate passes ≥ 4/5 while a lower rate passes ≤ 1/5.
- **R2:** passing runs have wait fraction < 1%.
- **R3:** at offered rates ≥ 49,000/s, at least 60% of failing runs are W.
- **R4:** at offered rates ≤ 35,000/s, failing runs, if any, are mostly N rather than W or S. The PR 7 runs at 21,000/s failed with only 0–4 waits.
- **R5:** at 42,000/s, L=6 passes at least as many runs as L=4.
