# E5: hot payer

Machine: shared Linux cloud-agent VM, 8 logical CPUs, threads pinned. Closed loop, operator mode (validation deferred), so rates are finite-trace approval completion rates, not sustainable throughput. Raw records: `results/linux-smoke/operator/e5-hot-payer-{10,25,50}/records.jsonl`, 15/15 valid each, 1 warm-up + 5 runs. Analysis: `python3 scripts/analyze_operator.py results/linux-smoke/operator results/linux-smoke/operator/analysis` (block `E5` of `summary.json`, figure `e5-hot-payer.png`).

**Workload:** account 0 is the payer for 10%, 25% or 50% of 400,000 payments. Other payers and all payees are uniform over 10,000 accounts, under `DeferredTwoEpochs` with 1,000 payments per epoch.

**Prediction** (`pr9-predictions.md`): rate(L) is within ±15% of rate(L=1) ÷ b, where b is the busiest lane's share of payments. The busiest lane must be ≥ 80% busy, and the other lanes less busy than it.

![E5](../../../results/linux-smoke/operator/analysis/e5-hot-payer.png)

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

**Result: the busiest-lane cap is confirmed, but the quantitative prediction is refuted.**
- **Busy fractions:** the lane holding account 0 runs 97–99% busy, while the other lanes are mostly idle (4–56%).
- **Adding lanes barely helps once the hot share is large:** at 50%, going from 4 to 6 lanes adds 3%.
- **Below the prediction:** every measured rate falls 16–33% under rate(L=1) ÷ b. The intervals of four of the six points lie entirely below 0.85; 10% and 25% at L=4 reach 0.90 and are inconclusive on their own. Intervals are paired bootstrap intervals for rate(L) ÷ rate(L=1) by repetition, scaled by b (b is the same in every repetition, because the trace is fixed).

**Why: per-payment cost grows with the sender's activity in the epoch.** Commonware's `Verified::admit` merges the sender's cumulative per-epoch `Amounts` with the new batch, then recomputes their Merkle root (`commonware-clearing` 2026.11.0, `bajillion/payment.rs` and `amounts.rs`: `combine`, `root`). So one request costs O(k), where k is the number of distinct receivers the sender has paid so far this epoch. The hot sender pays about 100, 250 or 500 receivers per epoch, so its payments are the expensive ones.

| Hot share | Hot lane µs per payment (L=4) | Other lanes µs per payment (L=4) |
|---|---:|---:|
| 10% | 67.3 | 57.2 |
| 25% | 107.5 | 58.6 |
| 50% | 196.6 | 62.4 |

The hot lane's per-payment figure mixes the hot sender's payments with ordinary ones. This cost also explains why rate(L=1) itself falls, from 16,758/s at 10% to 6,993/s at 50%; uniform traffic in E2 ran at 18,336/s.

**Post-hoc model (not pre-committed):** weight by work instead of payment count. With w = the hot lane's share of total lane busy time, rate(L=1) ÷ w gives measured ÷ model = 0.94–0.97 for all six points. The remaining 3–6% is plausibly the pinned-lane overhead seen in E2 (inference).

**Backpressure:** median waits per run are 648 (L=4) and 1,973 (L=6) at 10%, and 0–5 at 25% and 50%. Once one lane dominates, settlement easily keeps up with it.

**Meaning:** splitting by sender cannot parallelize one sender. In Bajillion a sender's per-epoch cost is also superlinear in the distinct receivers it pays, so a hot payer that pays many receivers is limited twice: by its single lane, and by O(k) work per request. A hot payer paying a few repeat receivers would keep k small (inference; not measured).

**Method deviation:** the E5-50 run cap was raised from 60 s to the existing 120 s engine bound, in its own commit before the runs. The first warm-up hit 60 s, and memory peaked at 0.88 GiB.
