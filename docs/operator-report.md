# Operator Report: Can a Bajillion Operator Scale With Its Senders?

All measurements are from the shared Linux cloud-agent VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM, Ubuntu 22.04, release build, Rust 1.95.0), recorded in PR 7 from clean commits. The VM is shared with other tenants, so quote every number with that machine. Closed-loop rates are finite-trace completion rates, never sustainable throughput. This report adds to `docs/report.md` and `docs/class-report.md` and does not replace them.

Raw records: `results/linux-smoke/operator/`. Every figure and number below regenerates with one command:

```sh
python3 scripts/analyze_operator.py results/linux-smoke/operator results/linux-smoke/operator/analysis
```

Per-experiment notes, with predictions, intervals and explanations, are in `docs/evidence/operator/e*.md`. Predictions were committed before any run (`docs/evidence/operator/pr7-predictions.md`).

## One-paragraph summary

The Bajillion paper says the operator is the bottleneck and must "parallelize up to the number of senders", but publishes no measurement. We built an operator engine that gives each sender to exactly one lane (thread), moved epoch closing to a separate settlement thread and validation to its own stage, and checked every run against a reference ledger. End to end, with validation running alongside, three lanes plus three validator threads complete 50,142 payments/s through the final close, 4.0× the old single-thread operator's 12,547/s, using six worker threads instead of one, on eight pinned CPUs once the driver and settlement threads are counted (E10). Approval alone rose almost in step with lanes: 18,336/s at one lane to 105,427/s at six (5.75×, approval only; validation deferred and excluded) on uniform traffic, with no shared hot spot in the profile; signature cryptography is 86–91% of CPU. Moving the close off the approval thread removes the old operator's ~34 ms p99 floor at 2,000–8,000 payments/s. The costs: one lane is probably slower than the old single-thread operator (0.87×; the 95% interval 0.78–0.99 overlaps the ±10% band), a single settlement thread starts to fall behind at four or more lanes, validation needs its own cores at about 30,000 rows/s each, and at high load on this shared VM tail latency is erratic. Under scheduled load there is no stable sustainable rate at four lanes (21,000/s passes 2 of 5 runs, 35,000/s 0 of 5, 42,000/s 5 of 5, with rates in ascending order); six lanes passed 4 of 5 at their lowest tested rate, 31,000/s. Failures coincide with the single settlement thread falling behind.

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

### 4. Latency under load (E4)

![E4 p99](../results/linux-smoke/operator/analysis/e4-p99.png)

| L | Runs passing Amendment 1, by offered rate | Verdict |
|---|---|---|
| 4 | 21,000/s: 2/5; 35,000/s: 0/5; 42,000/s: 5/5; 49,000/s: 1/5; 56,000/s: 0/5; 63,000/s: 0/5 | No stable sustainable rate: 42,000/s passes while two lower rates fail |
| 6 | 31,000/s: 4/5; 52,000/s: 3/5; 63,000/s: 2/5; 73,000/s: 1/5; 84,000/s and 94,000/s: 0/5 | Passes at its lowest tested rate, 31,000/s; true limit not located |

Failing runs coincide with settlement backpressure: lanes wait at the epoch boundary for credits from the single settlement thread, and arrivals queue behind them. At a given offered rate the epoch rate is the same for any lane count, so the one settlement thread limits both. Six lanes are not worse than four: their grid had no point between 31,000/s and 52,000/s, and at comparable rates they pass more often (3/5 at 52,000/s against 1/5 for four lanes at 49,000/s; 2/5 against 0/5 at 63,000/s). A real capacity cannot pass at a high rate and fail below it, so the 42,000/s pass at L=4 is not read as a sustainable rate. Rates ran in ascending order within each repetition, so a quiet stretch on the shared VM may explain it; a shuffled-order rerun is planned.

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

### 7. Projection (E8): labeled projection, not a measurement

At the measured 17,673 approvals/s per lane (E2, L=4), 1,000,000 approvals/s needs about 57 lane cores; counting all process CPU (97 µs per payment, including validation) about 97 cores. Settlement (one thread) would not keep up at that size without changes (inference).

## Predictions scorecard

| # | Prediction | Verdict |
|---|---|---|
| E1 | Old adapter ≈ 22,000/s operator-only, ≈ 12,600/s with validator | Close: 20,980 and 12,547 |
| E2a | One lane within 10% of E1 operator-only | Probably slower: 0.87×, but the interval (0.78–0.99) overlaps the band |
| E2b | Four lanes ≥ 3× one lane (approval only) | Confirmed (3.86× uniform, 3.55× repeated pairs) |
| E2c | p99 at four lanes ≤ 2× one lane | Confirmed (1.10×) |
| E3 | Engine ≤ 10 ms p99 wherever inline > 10 ms | Confirmed at 2,000–8,000/s; refuted at 12,000/s |
| E4 | A sustainable rate exists at L=4 and L=6 | Not shown at L=4 (non-monotonic: 21,000/s 2/5, 35,000/s 0/5, 42,000/s 5/5); L=6 passes 4/5 at 31,000/s |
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
7. Projection (E8): about 57–97 cores for 1M approvals/s.

## Trade-offs

- **Throughput vs tail latency.** Lanes multiply throughput without raising closed-loop p99; but on a shared VM, open-loop p99 at high load is erratic (E3 at 12,000/s, E4).
- **Throughput vs provability.** Operator mode approves fast because validation is deferred; with validators on, throughput through the final close is capped at about 30,000/s per validator core.
- **Settlement size vs delay.** `DeferredTwoEpochs` lets settlement run beside approvals without locks, at the cost of received money being spendable two epochs later (the paper's rule allows it one close later). In these traces it changed no decision.

## Caveats

- Shared VM: other tenants can stall any run. Five repetitions and medians are the only defence; dedicated hardware was not available.
- E4 rates ran in ascending order within each repetition (the harness shuffles configurations, not rates).
- Traces are 400,000 payments (not 1M) so a one-lane run fits the harness's time limit.
- The old adapter runs `Immediate`, the engine `DeferredTwoEpochs`; decisions were identical in every compared trace.
- One profile per lane count. The cause of E2a's 13% gap and E3's 12,000/s split is not measured.
- E5 (hot payer), E6 (comparison with PR #16/#18) and E7 (bundling) are Phase 4 and not in this report.

## Status-report material

| Section | Content |
|---|---|
| Project overview | Bajillion moves the cost of micropayments from settlement to approval; this project tests whether the approving operator scales with senders, as the paper requires, by building and measuring a sender-sharded operator engine. |
| Performance challenge | Approval is ~54 µs of signature work per payment on one core; the old operator also stalls ~32 ms per 1,000-payment close. Trade-offs: throughput vs tail latency, throughput vs provability, settlement size vs delay. |
| Experimental setup | Shared Linux VM, 8 logical CPUs, pinned threads (driver CPU 0, settlement CPU 1, lanes CPU 2+, validators after), 400,000-payment uniform and repeated-pairs traces, deferred spend rule, closed- and open-loop drivers, answer-key check on every run, 1 warm-up + 5 runs, medians with paired bootstrap intervals. |
| Performance engineering approach | Predictions committed first; baseline (E1); scaling curve and Amdahl fit (E2); interference (E3); latency vs load (E4); profile (E9); validator scaling (E10); projection (E8). |
| Progress and next steps | Done: engine (PRs 4–6), experiments (PR 7), this report (PR 8). Next: hot-payer workload (E5), comparison with earlier attempts (E6), bundling k payments per signature (E7), optional robustness tests. |
