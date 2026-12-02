# Operator Report: Can a Bajillion Operator Scale With Its Senders?

All measurements are from the shared Linux cloud-agent VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM, Ubuntu 22.04, release build, Rust 1.95.0), recorded from clean commits. The VM is shared with other tenants, so quote every number with that machine. Closed-loop rates are finite-trace completion rates, never sustainable throughput. This report adds to `docs/report.md` and `docs/class-report.md` and does not replace them.

Raw records: `results/linux-smoke/operator/`. Every analysis figure and summary-derived number below regenerates with one command:

```sh
python3 scripts/analyze_operator.py results/linux-smoke/operator results/linux-smoke/operator/analysis
```

Claims index: [operator claims CSV](../results/linux-smoke/operator/analysis/claims.csv).

Per-experiment notes, with predictions, intervals and explanations, are in `docs/evidence/operator/e*.md`. Predictions were committed before any run (`docs/evidence/operator/pr7-predictions.md`).

## One-paragraph summary

The Bajillion paper says the operator is the bottleneck and must "parallelize up to the number of senders", but publishes no measurement. We built an operator engine that gives each sender to exactly one lane (thread), moved epoch closing to a separate settlement thread and validation to its own stage, and checked every run against a reference ledger. End to end, with validation running alongside, three lanes plus three validator threads complete 50,142 payments/s through the final close, 4.0× the old single-thread operator's 12,547/s, using six worker threads instead of one, on eight pinned CPUs once the driver and settlement threads are counted (E10). Approval alone rose almost in step with lanes: 18,336/s at one lane to 105,427/s at six (5.75×, approval only; validation deferred and excluded) on uniform traffic, with no shared hot spot in the profile; signature cryptography is 86–91% of CPU. Moving the close off the approval thread removes the old operator's ~34 ms p99 floor at 2,000–8,000 payments/s. The costs: one lane is probably slower than the old single-thread operator (0.87×; the 95% interval 0.78–0.99 overlaps the ±10% band), a single settlement thread starts to fall behind at four or more lanes, validation needs its own cores (modeled at V × 32,000/s), and at high load on this shared VM tail latency is erratic. Under scheduled load, 10 ms p99 pass/fail does not reproduce between runs: L4 at 42,000/s changed from 5/5 in PR 7 to 1/5 in the rerun, and L6 at 31,000/s changed from 4/5 to 2/5. L6 also fails at its lowest tested rate, so no single highest sustainable rate is reported. E5 confirms that the busiest lane caps hot-payer throughput but refutes the ±15% prediction; at 50% hot share, L4 to L6 adds only 3%. E6 found 2 lanes plus 2 validators comparable to PR #18 in unpaired runs (1.06×), and 4 lanes plus 2 validators faster in unpaired runs with different traces and harnesses (1.70×); repeated pairs and p99 are not compared.

## Findings

### 1. Approval scales with lanes (E2)

![E2 lane scaling](../results/linux-smoke/operator/analysis/e2-scaling.png)

Approval only (closed loop; validation deferred and excluded from the timing):

| Workload | L=1 | L=2 | L=4 | L=6 |
|---|---:|---:|---:|---:|
| uniform (/s) | 18,336 | 37,344 | 70,692 | 105,427 |
| repeated pairs (/s) | 19,279 | 38,192 | 68,500 | 91,392 |

- 4 lanes reach 3.86× one lane on uniform (paired bootstrap 95% interval 3.01–4.47) and 3.55× on repeated pairs (3.48–4.04): the ≥ 3× prediction holds. An Amdahl fit gives a parallel fraction of 0.991 (uniform) and 0.949 (repeated pairs).
- Closed-loop p99 stays at 17–21 ms at every lane count (L4/L1 = 1.10×); it is measured from submit to outcome, so it is mostly time waiting in a 256-deep lane queue plus the approval itself, not latency from a scheduled arrival; it is descriptive only and not a latency result (E3 and E4 measure latency).
- Repeated pairs has only about 100 active senders, so `sender % 6` spreads them unevenly; that is why it scales less at six lanes (inference).
- Through the final close, including the deferred validation that runs single-threaded at shutdown, uniform runs complete at 10,700/s (L=1) to 21,746/s (L=6); at one lane that is below the old operator's 12,547/s with validator. E10, with validators running alongside, is the end-to-end test.
- **Probably slower:** one lane is 0.87× the old operator's operator-only rate (E1: 20,980/s uniform); the 95% interval (0.78–0.99) overlaps the ±10% band, so the prediction is not cleanly refuted. Likely cost: the driver-to-lane channel, outcome sink and separate settlement thread (hypothesis; not measured).

### 2. Where the time goes (E9)

![E9 profile](../results/linux-smoke/operator/analysis/e9-profile.png)

At four lanes, 90.7% of self-time samples are ed25519 field arithmetic and SHA-2; the largest synchronization or allocator symbol is `malloc` at 0.32%. The lanes do not contend. Each approval costs about 54 µs of mostly signature work, so the remaining levers are fewer signatures per payment (E7, Phase 4) or more cores.

### 3. Closing an epoch no longer stalls approvals (E3)

![E3 p99](../results/linux-smoke/operator/analysis/e3-p99.png)

| Offered /s | Old adapter, inline close (p99 ms) | Engine L=1 (p99 ms, deferred / concurrent validator) |
|---:|---:|---:|
| 2,000 | 34.2 | 1.5 / 0.4 |
| 4,000 | 32.4 | 0.3 / 0.3 |
| 8,000 | 34.2 | 2.2 / 2.4 |
| 12,000 | 831.1 | 71.5 / 69.1 |

The old adapter assembles and checks each 1,000-payment close on the approval thread (~32 ms), so its p99 never drops below ~30 ms. The engine meets 10 ms at 2,000–8,000/s. At 12,000/s (about 65% of one lane's closed-loop rate) some runs stay at ~3 ms and others reach hundreds of ms; the cause is not identified.

### 4. Latency under load (E4 rerun)

![E4 rerun](../results/linux-smoke/operator/analysis/e4r-shuffled.png)

| L | Rerun rates passing Amendment 1 | Result |
|---|---|---|
| 4 | 21,000/s: 4/5; 35,000/s: 2/5; 42,000/s: 1/5; 0/5 at ≥49,000/s | Monotonic in the rerun (R1), but 42,000/s went from 5/5 in PR 7 to 1/5 |
| 6 | 31,000/s: 2/5; 42,000/s: 4/5; 52,000/s: 5/5; 63,000/s: 2/5; 0/5 at 73,000–94,000/s | The lowest tested rate also fails in some runs |

At 10 ms p99, the same offered rate does not produce a repeatable pass/fail result: L4 at 42,000/s went from 5/5 in PR 7 to 1/5 in the rerun, and L6 at 31,000/s from 4/5 to 2/5. No single highest sustainable rate is reported.

Two p99 failure modes stand out:
- **Credit wait (W):** 22 of 33 failures at ≥49,000/s.
- **Slow-lane skew (S):** 5 of 7 failures at ≤35,000/s had 17–30 ms skew. The explanation that VM thread stalls cause this is an inference, not measured.

The queue-rule recheck found no E3/E4/E4r run that failed only on queue criteria; every failure was decided by p99 or correctness. Among p99-passing runs, final queue depth used at most 1.6% of its limit, and the queue-slope upper bound used at most 62% of its limit (E4 L6; at most 31% elsewhere). The open-loop queue-sampling fix therefore cannot change any recorded verdict, and no reruns are needed.

### 5. Validation needs its own cores (E10)

![E10 validators](../results/linux-smoke/operator/analysis/e10-validators.png)

| (L, V) | Approval /s | Through final close /s | V × 32,000 |
|---|---:|---:|---:|
| (2, 2) | 37,115 | 36,500 | 64,000 |
| (3, 3) | 51,335 | 50,142 | 96,000 |
| (4, 2) | 72,976 | 58,562 | 64,000 |

Each validator checks about 29,000–31,000 rows/s (E1, E10). The validator becomes the bottleneck when the lanes approve faster than V × ~30,000/s, as at (4, 2), where 70 closes queue. With validation deferred to the end (operator mode) the whole run, including the final close, completes at only 10,700–21,700/s.

### 6. Settlement is the next bottleneck

In closed loop, lanes wait for the previous epoch's credits only when the single settlement thread is behind. Median backpressure events per run on uniform: 0 at L=1, 2 at L=2, 801 at L=4 and 1,397 at L=6. Closed-loop approvals still scaled, but under scheduled load (E4) these waits are what break the 10 ms limit. Sharding settlement, or giving it more than one thread, is the obvious next design step (not measured).

### 7. Hot-payer behavior (E5)

![E5 hot payer](../results/linux-smoke/operator/analysis/e5-hot-payer.png)

The busiest lane cap is confirmed, but the ±15% prediction based on payment share is refuted. The table shows median finite-trace approval rate, the prediction, its ratio and interval, and lane busy fractions:

| Hot share | L | Median /s | Predicted /s | Measured ÷ predicted (95% interval) | Busiest lane busy | Other lanes busy (median) |
|---|---:|---:|---:|---:|---:|---:|
| 10% | 1 | 16,758 | | | | |
| 10% | 4 | 43,601 | 51,605 | 0.84 (0.83–0.90) | 0.97 | 0.56 |
| 10% | 6 | 54,251 | 67,067 | 0.81 (0.70–0.84) | 0.97 | 0.47 |
| 25% | 1 | 12,446 | | | | |
| 25% | 4 | 20,623 | 28,485 | 0.72 (0.69–0.90) | 0.98 | 0.23 |
| 25% | 6 | 22,330 | 33,274 | 0.67 (0.67–0.83) | 0.98 | 0.17 |
| 50% | 1 | 6,993 | | | | |
| 50% | 4 | 7,974 | 11,212 | 0.71 (0.67–0.72) | 0.99 | 0.06 |
| 50% | 6 | 8,222 | 12,001 | 0.69 (0.67–0.72) | 0.99 | 0.04 |

The hot lane runs 97–99% busy while other lanes are mostly idle (4–56%). At 50% hot share, adding lanes from L4 to L6 improves the median rate by only 3%. The shortfall is consistent with the O(k) work in `Verified::admit`: each request merges the sender's cumulative `Amounts` and rebuilds its Merkle root, where k is the number of distinct receivers paid so far in the epoch.

The work-weighted model is **post hoc, not pre-committed**. This describes the observed data; it is not a validated prediction.

### 8. Comparison with earlier attempts (E6)

No new runs were made. The comparison uses separate runs on the shared Linux VM with different traces, spend rules, harnesses and thread layouts. For uniform traffic:

| Configuration | Through final close /s | Comparison |
|---|---:|---|
| PR #18, 4 workers | 34,501 | Baseline |
| Engine, 2 lanes + 2 validators | 36,500 | Comparable to PR #18 (1.06×, unpaired) |
| Engine, 4 lanes + 2 validators | 58,562 | Faster in unpaired runs with different traces and harnesses (1.70×) |

These are not like-for-like rankings. PR #16/#18 use 100K payments with the immediate spend rule and the finite harness; the engine uses 400K with `DeferredTwoEpochs` and its closed-loop driver. Repeated pairs and p99 are not compared.

### 9. Projection (E8): labeled projection, not a measurement

At the measured 17,673 approvals/s per lane (E2, L=4), 1,000,000 approvals/s needs about 57 lane cores; counting all process CPU (97 µs per payment, including validation) about 97 cores. Settlement (one thread) would not keep up at that size without changes (inference).

## Predictions scorecard

| # | Prediction | Verdict |
|---|---|---|
| E1 | Old adapter ≈ 22,000/s operator-only, ≈ 12,600/s with validator | Close: 20,980 and 12,547 |
| E2a | One lane within 10% of E1 operator-only | Probably slower: 0.87×, but the interval (0.78–0.99) overlaps the band |
| E2b | Four lanes ≥ 3× one lane (approval only) | Confirmed (3.86× uniform, 3.55× repeated pairs) |
| E2c | p99 at four lanes ≤ 2× one lane | Confirmed (1.10×) |
| E3 | Engine ≤ 10 ms p99 wherever inline > 10 ms | Confirmed at 2,000–8,000/s; refuted at 12,000/s |
| E4 | The 10 ms p99 pass/fail result reproduces between runs | No: L4 at 42,000/s changed from 5/5 to 1/5; L6 at 31,000/s changed from 4/5 to 2/5 |
| R1 | L4 pass counts are no longer non-monotonic | Confirmed (4/5, 2/5, 1/5, then 0/5) |
| R2 | Passing runs have credit-wait fraction below 1% | Confirmed (all 20 passing runs were below 0.3%) |
| R3 | At ≥49,000/s, at least 60% of failures are W | Confirmed (22 of 33, 67%) |
| R4 | At ≤35,000/s, low-rate failures are mostly N | Refuted (5 of 7 were S; 2 were N) |
| R5 | L6 passes at least as many runs as L4 at 42,000/s | Confirmed (4/5 vs 1/5) |
| E5 | Busiest lane caps hot-payer throughput; rate is within ±15% of payment-share prediction | Cap confirmed; prediction refuted |
| E6 | Compare uniform finite-trace end-to-end throughput with PR #16/#18 | 2+2 is comparable to PR #18; 4+2 is faster in unpaired runs with different traces and harnesses. Repeated pairs and p99 are not compared |
| E9 | Signature work largest; no shared symbol > 5% | Confirmed (90.7%; max 0.32%) |
| E10 | Throughput capped near V × 32,000 | Supported only at (4, 2); at (2, 2) and (3, 3) the lanes were the limit, so they do not test the cap |
| E8 | Projection | ≈ 57 lane cores / ≈ 97 total cores |

## Suggested talk order

1. Approval is the bottleneck: about 54 µs of signature work per payment.
2. The lanes design: one lane per sender, settlement and validation on their own threads.
3. E2 scaling chart (approval only), with the 4.0× end-to-end figure from E10.
4. E9 profile: 91% signature work, no lock contention.
5. E3 latency chart: the ~34 ms close stall removed at 2,000–8,000/s.
6. New bottlenecks: the E10 chart, and E4 with its caveat.
7. E5 hot-payer result: the busiest lane cap, the refuted ±15% prediction and O(k) admission cost.
8. Projection (E8): about 57–97 cores for 1M approvals/s.

## Trade-offs

- **Throughput vs tail latency.** Lanes multiply throughput without raising closed-loop p99; but on a shared VM, open-loop p99 at high load is erratic (E3 at 12,000/s, E4).
- **Throughput vs provability.** Operator mode approves fast because validation is deferred; with validators on, throughput through the final close is capped at about 30,000/s per validator core.
- **Settlement size vs delay.** `DeferredTwoEpochs` lets settlement run beside approvals without locks, at the cost of received money being spendable two epochs later (the paper's rule allows it one close later). In these traces it changed no decision.

## Caveats

- Shared VM: other tenants can stall any run. Five repetitions and medians are the only defence; dedicated hardware was not available.
- PR 7's E4 rates ran in ascending order; the E4 rerun shuffled rates, but pass/fail still varies between runs.
- Traces are 400,000 payments (not 1M) so a one-lane run fits the harness's time limit.
- The old adapter runs `Immediate`, the engine `DeferredTwoEpochs`; decisions were identical in every compared trace.
- One profile per lane count. The cause of E2a's 13% gap and E3's 12,000/s split is not measured.
- E5 and E6 are included from Phase 4. E7 (bundling) remains unrun pending owner authorization.

## Status-report material

| Section | Content |
|---|---|
| Project overview | Bajillion moves the cost of micropayments from settlement to approval; this project tests whether the approving operator scales with senders, as the paper requires, by building and measuring a sender-sharded operator engine. |
| Performance challenge | Approval is ~54 µs of signature work per payment on one core; the old operator also stalls ~32 ms per 1,000-payment close. Trade-offs: throughput vs tail latency, throughput vs provability, settlement size vs delay. |
| Experimental setup | Shared Linux VM, 8 logical CPUs, pinned threads (driver CPU 0, settlement CPU 1, lanes CPU 2+, validators after), 400,000-payment uniform and repeated-pairs traces, deferred spend rule, closed- and open-loop drivers, answer-key check on every run, 1 warm-up + 5 runs, medians with paired bootstrap intervals. |
| Performance engineering approach | Predictions committed first; baseline (E1); scaling curve and Amdahl fit (E2); interference (E3); shuffled latency rerun (E4); hot payer (E5); earlier-attempt comparison (E6); profile (E9); validator scaling (E10); projection (E8). |
| Progress and next steps | Engine and experiments (PRs 4–10) are complete. Next: owner review, then an owner decision on E7 or settlement sharding; robustness tests remain optional. |
