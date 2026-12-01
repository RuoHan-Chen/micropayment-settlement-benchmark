# PR 9 predictions (committed before any PR 9 run)

Machine: shared Linux cloud-agent VM, 8 logical CPUs. Method as in `pr7-predictions.md`: 1 warm-up + 5 runs, shuffled configurations, medians, paired bootstrap intervals, valid records only. Closed-loop rates are finite-trace completion rates.

**Workload `hot_payer`:** with probability `hot_share_ppm` the payer is one of the first `payers` accounts (here account 0 only), otherwise a uniform account; the payee is any other account, uniform. Scenarios `scenarios/e5-hot-payer-{10,25,50}-400k-deferred.toml` (seed 1, 10,000 accounts, 400,000 payments, `DeferredTwoEpochs`, `epoch_length = 1000`). Each runs at L = 1, 4, 6, closed loop, operator mode.

**E5 prediction:** throughput is capped by the busiest lane. Quantitatively, with `b` = the busiest lane's share of payments (from the new per-lane counts), the predicted rate at L lanes is `rate(L=1) / b`, where `rate(L=1)` is the same workload's one-lane median. Confirmed if the measured median at L = 4 and L = 6 is within ±15% of `rate(L=1) / b` for every share (10%, 25%, 50%), and the busiest lane's busy fraction (busy time ÷ run wall time) is at least 0.8 while the other lanes' median is below it.

Expected `b` from the workload alone: share + (1 − share) / L. For example 0.325 at 10% and L = 4, and 0.583 at 50% and L = 6.
