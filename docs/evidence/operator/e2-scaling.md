# E2: lane scaling, closed loop, operator mode

Machine: shared Linux cloud-agent VM, 8 logical CPUs; threads pinned (driver CPU 0, settlement CPU 1, lanes CPU 2+), all records `pinned = true`. Raw records: `results/linux-smoke/operator/e2-scaling-{uniform,repeated-pairs}/` (commit `09c6f88`, clean). 1 warm-up + 5 runs per L; 400,000 payments, `DeferredTwoEpochs`, `epoch_length = 1000`; closes validated after timing (operator mode). Rate = `accepted_per_second`, a finite-trace completion rate, not sustainable throughput. Same seed, accounts and workload as E1; Immediate and deferred give identical decisions here (395,985 and 395,978 accepted).

Figure: `results/linux-smoke/operator/analysis/e2-scaling.png`.

| Workload | L=1 | L=2 | L=4 | L=6 | Amdahl parallel fraction |
|---|---:|---:|---:|---:|---:|
| uniform (median /s) | 18,336 | 37,344 | 70,692 | 105,427 | 0.991 |
| speedup | 1.00× | 2.04× | 3.86× | 5.75× | |
| repeated pairs (median /s) | 19,279 | 38,192 | 68,500 | 91,392 | 0.949 |
| speedup | 1.00× | 1.98× | 3.55× | 4.74× | |

| Prediction | Uniform | Repeated pairs | Verdict |
|---|---|---|---|
| (a) L=1 within 10% of E1 operator-only | 0.874× [0.781, 0.986] | 0.879× [0.798, 1.000] | **Probably slower** (12–13%); both intervals overlap the ±10% band, so not cleanly refuted |
| (b) L=4 ≥ 3× L=1 | 3.86× [3.01, 4.47] | 3.55× [3.48, 4.04] | **Confirmed** |
| (c) closed-loop p99 at L=4 ≤ 2× L=1 | 1.10× [0.53, 1.32] | 1.10× [0.97, 1.14] | **Confirmed** |

Brackets are paired bootstrap 95% intervals (10,000 resamples). Closed-loop p99 is 17–21 ms at every L; it includes waiting in the 256-deep lane queue and is descriptive only.

**What explains it.**
- Approval scales almost linearly on uniform. Each lane touches only its own senders, and E9 shows no shared symbol above 0.4% of samples.
- Repeated pairs scales less well at L=6. Its 100 sender–receiver pairs leave only about 100 active senders, so `sender % 6` gives lanes uneven work. This is an inference from the workload; per-lane counts were not recorded.
- (a) One lane is about 54 µs per payment against the old adapter's 45 µs. The cause is not measured. The likely candidates are the work the old single-thread loop doesn't do: the driver-to-lane channel, the outcome sink and the separate settlement thread. That is a hypothesis.
- Settlement falls behind at 4+ lanes: median 801 (uniform) and 179 (repeated pairs) backpressure events at L=4, and 1,397 and 1,745 at L=6, against 0–2 at L ≤ 2. Lanes still scaled, so the pauses are short, but settlement (one thread) is the next bottleneck.
- Throughput through the final close, which includes the deferred validation inside shutdown, is only 10,700/s to 21,746/s (L=1 to L=6). Operator mode moves validation off the approval path; it does not make it faster. See E10.
