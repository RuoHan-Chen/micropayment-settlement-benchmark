# E3: settlement interference, open loop, 1,000 payments per close

Machine: shared Linux cloud-agent VM, 8 logical CPUs. Raw records: `results/linux-smoke/operator/e3-inline-close/` (saturation harness, fixed rates) and `results/linux-smoke/operator/e3-engine/` (commit `09c6f88`, clean). Configs: `bench/e3-inline-close.toml`, `bench/e3-engine.toml`. 5 confirmed runs per point (the engine also had 1 warm-up); 5 s warm-up + 30 s measured; seed 2, 10,000 accounts, uniform. The old adapter runs `Immediate`, the engine `DeferredTwoEpochs`. Latency is approval latency from scheduled arrival. Figure: `results/linux-smoke/operator/analysis/e3-p99.png`.

**Prediction:** wherever the inline version's p99 exceeds 10 ms, the engine stays at or under 10 ms.

Median p99 (ms) and Amendment 1 passes out of 5:

| Offered /s | Old adapter, inline close + check | Engine L=1, deferred validation | Engine L=1, 1 concurrent validator |
|---:|---:|---:|---:|
| 2,000 | 34.2 (0/5) | 1.5 (5/5) | 0.4 (5/5) |
| 4,000 | 32.4 (0/5) | 0.3 (5/5) | 0.3 (4/5) |
| 8,000 | 34.2 (0/5) | 2.2 (4/5) | 2.4 (4/5) |
| 12,000 | 831.1 (0/5) | 71.5 (1/5) | 69.1 (2/5) |

An undefined p99 (more than 1% of payments unfinished, one inline run at 12,000/s) counts as infinitely slow.

**Result: confirmed at 2,000–8,000/s, refuted at 12,000/s.** The inline adapter is above 10 ms at every rate, so every rate tests the prediction.

**What explains it.**
- The inline adapter's p99 sits near 30–35 ms at any load. Every 1,000 payments it assembles and checks a close on the approval thread, about 32 ms at E1's ~31,000 rows/s, and arrivals queue behind it. This is the stall the engine was designed to remove.
- The engine at 2,000–8,000/s keeps p99 at 0.3–2.4 ms in both validator modes. Closing an epoch happens on the settlement thread, so it no longer blocks approvals. Sustainable at those rates by Amendment 1, except for one 8,000/s run per mode and one 4,000/s concurrent run.
- At 12,000/s (about 65% of one lane's closed-loop rate from E2), runs split: some have p99 around 3–15 ms, others 70–800 ms with queues of thousands. Backpressure was 0, so settlement did not block the lane. The cause is not identified. Episodes of stall on the shared VM, like those seen in the earlier saturation study, are one hypothesis.
