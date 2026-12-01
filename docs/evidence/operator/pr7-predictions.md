# PR 7 predictions (committed before any PR 7 run)

Status: predictions and operational definitions for operator Phase 3, PR 7. Written and committed before any experiment in this PR was run. A refuted prediction is kept and explained in its results note, not removed.

Machine for every run: the shared Linux cloud-agent VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM). No Apple M4 run is part of PR 7.

## Common method

- One warm-up, then 5 measured repetitions per configuration, in the harness's shuffled order. Identical scenario seeds for every compared configuration.
- **Median:** the median of the 5 measured repetitions.
- **Paired bootstrap interval** for a ratio between two configurations A and B: repetitions are paired by repetition index; resample the 5 pairs with replacement 10,000 times (fixed seed 7), take median(A) / median(B) for each resample, and report the 2.5th and 97.5th percentiles.
- A run counts only if its record is `valid` (decisions match the answer key, balances match, every close validates, no limit tripped).
- **Sustainable rate (Amendment 1):** a rate is sustainable when at least 4 of 5 confirmed runs pass all four checks: correctness; approval p99 from scheduled arrival at most 10 ms; final queue at most 1% of the work offered; 95% upper bound of the queue-growth slope at most 0.1% of the offered rate.
- Closed-loop numbers are finite-trace completion rates, never sustainable TPS.
- Engine runs use `DeferredTwoEpochs` with `epoch_length = 1000`. The old adapter accepts only `Immediate` scenarios, so its baselines use the same seed, accounts and workload under `Immediate`. With `initial_balance` far above two epochs of spending, PR 2 found the rule changed no decisions, so the traces are comparable; each results note restates this.

## Predictions

| # | Run | Prediction | Confirmed when |
|---|---|---|---|
| E1 | Old adapter (`bajillion-partial`), finite bench, 1M payments, uniform and repeated pairs, close every 1,000 | Operator-only ≈ 22,000/s on uniform; with-validator ≈ 12,600/s. Both are remeasured rather than assumed | Reported; E1 is a baseline, not a pass/fail claim. Operator-only = `accepted / (submit_seconds + close_seconds)`; with-validator = `completion_payments_per_second` |
| E2 | Engine, closed loop, operator mode (deferred validator), L = 1, 2, 4, 6, same two 1M workloads | (a) L=1 within 10% of the E1 operator-only baseline. (b) L=4 at least 3× L=1. (c) closed-loop p99 at L=4 at most 2× L=1 | (a) the L1/E1 ratio of medians is in [0.9, 1.1]; (b) the L4/L1 median ratio is ≥ 3.0; (c) the L4/L1 ratio of median `latency_p99_ms` is ≤ 2.0. The rate is `accepted_per_second`. The closed-loop p99 includes bounded-queue wait and is descriptive |
| E3 | Open loop, 1,000 payments per close, offered 2,000, 4,000, 8,000 and 12,000/s: old adapter with inline close and inline validator check (saturation harness) vs the engine at L=1 with deferred validation and with one concurrent validator | Wherever the inline version's p99 exceeds 10 ms, the engine stays at or under 10 ms | At every rate where the inline median p99 is above 10 ms, the engine's median p99 is ≤ 10 ms (each engine validator mode judged separately) |
| E4 | Engine, open loop, L = 4 and 6, rate grid fixed below | At least one rate is sustainable at each L | At least one grid rate meets Amendment 1 at that L |
| E9 | `perf` CPU profile of the engine's timed run, closed loop, uniform 1M, L = 1 and 4 | At L=4, signature work is still the largest share, and no shared symbol exceeds 5% of samples | Self-time shares per symbol class, defined below |
| E10 | Engine, closed loop, concurrent validators, (L, V) = (2, 2), (3, 3), (4, 2), uniform 1M | Throughput through the final close is capped near V × 32,000 rows/s by the validator | The median `settled_throughput` is at most 1.1 × V × 32,000, and validator backlog grows during the run (`max_validator_backlog` > 1) |
| E8 | Projection from E2 | Cores needed for 1M approvals/s | Labeled projection, two ways: (i) lane cores = 1,000,000 / (median L4 rate / 4); (ii) total cores = 1,000,000 × median `cpu_seconds / accepted` at L=4, which includes driver and settlement. Not a measurement |

## E4 rate grid rule

The grid is fixed by this rule before E4 runs, from E2's uniform results: rates = {0.3, 0.5, 0.6, 0.7, 0.8, 0.9} × the E2 median uniform `accepted_per_second` at the same L, rounded down to the nearest 1,000/s. Warm-up 5 s, measured 20 s, queue sampled every 100 ms, slope over the final 25%.

## E9 symbol classes

Self-time samples from `perf report --no-children --sort symbol`, restricted to the timed run (perf is enabled only around the driver's timed region):

- **Signature work:** symbols matching `ed25519|curve25519|edwards|montgomery|scalar|field|sha2|sha256|sha512|Sha256|Sha512|compress|decompress|verify|sign`, case-insensitive.
- **Shared symbols:** synchronization and allocation that lanes could contend on: `futex|mpsc|sync_channel|Mutex|Condvar|pthread_mutex|pthread_cond|__lll_lock|malloc|free|realloc|_int_malloc|_int_free|cfree|sched_yield|parking|park|unpark`, case-insensitive.
- Everything else is reported by top symbols.

E9 is confirmed if, at L=4, signature work has the largest share among the classes and every individual shared symbol is ≤ 5% of samples.

## Method change before any run

The engine harness caps `limits.max_run_seconds` at 60 s, a safety bound from PR 6 that is kept. A 1M-payment closed run at one lane (approval plus the deferred validation inside shutdown) would not reliably fit. So E1, E2, E8, E9 and E10 use 400,000-payment traces with the same seed, accounts and workload as `m1-uniform-1m` and `m1-repeated-pairs-1m` (`scenarios/e-*-400k*.toml`), with 60 s limits. Every prediction and criterion above is unchanged; only the trace length differs from the "1M" written in the table.
