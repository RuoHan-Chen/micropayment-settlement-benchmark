# E4: open-loop latency under load, L=4 and L=6

Machine: shared Linux cloud-agent VM, 8 logical CPUs, pinned. Raw records: `results/linux-smoke/operator/e4-latency-L{4,6}/` (commit `e13bc2e`, clean). Configs: `bench/e4-latency-L{4,6}.toml`. Rates come from the pre-committed rule: {0.3, 0.5, 0.6, 0.7, 0.8, 0.9} × the E2 median uniform rate (70,692/s at L=4, 105,427/s at L=6), rounded down to 1,000/s. 1 warm-up + 5 runs per rate; 5 s warm-up + 20 s measured; uniform, deferred rule, deferred validation. Latency is approval latency from scheduled arrival. Figure: `results/linux-smoke/operator/analysis/e4-p99.png`.

**Prediction:** under Amendment 1, a sustainable rate exists at L=4 and at L=6.

| L | Offered /s | Median p99 (ms) | Runs passing Amendment 1 | Median backpressure events |
|---|---:|---:|---:|---:|
| 4 | 21,000 | 13.9 | 2/5 | 3 |
| 4 | 35,000 | 76.7 | 0/5 | 77 |
| 4 | **42,000** | **3.6** | **5/5** | 9 |
| 4 | 49,000 | undefined | 1/5 | 374 |
| 4 | 56,000 | undefined | 0/5 | 493 |
| 4 | 63,000 | 126.5 | 0/5 | 989 |
| 6 | **31,000** | **4.6** | **4/5** | 0 |
| 6 | 52,000 | 6.1 | 3/5 | 89 |
| 6 | 63,000 | 29.5 | 2/5 | 338 |
| 6 | 73,000 | 36.7 | 1/5 | 393 |
| 6 | 84,000 | 223.7 | 0/5 | 2,129 |
| 6 | 94,000 | 310.2 | 0/5 | 5,698 |

"Undefined" means more than 1% of payments never finished in at least three of the five runs.

**Result: not shown at L=4; shown at L=6.** At L=4, 42,000/s passes 5/5 but 21,000/s (2/5) and 35,000/s (0/5) fail, and a real capacity cannot pass at a high rate and fail below it, so no stable sustainable rate is claimed at L=4. L=6 passes 4/5 at 31,000/s (29% of its closed-loop rate) and misses at 52,000/s by one run (3/5). A shuffled-order rerun is planned.

**What explains it.**
- Failures follow settlement backpressure. Runs that fail the 10 ms limit mostly have dozens to thousands of lane waits for the previous epoch's credits; passing runs mostly have under 20. When the single settlement thread falls behind, a lane stops at the epoch boundary, and arrivals queue behind it.
- That is why sustainable rates sit far below closed-loop rates. The epoch rate depends on the offered rate (1,000 payments per epoch), not on the lane count, so at a given rate both lane counts load the one settlement thread equally.
- Six lanes are not worse than four. The grids differ, because each is scaled to its own closed-loop rate: L=6 has no point between 31,000/s and 52,000/s. At comparable rates L=6 passes more often: 3/5 at 52,000/s against 1/5 for L=4 at 49,000/s, and 2/5 against 0/5 at 63,000/s. Neither sustains much above about 40,000–50,000/s. The highest sustainable rate at L=6 lies somewhere in 31,000–52,000/s and was not located.
- The curve is not monotonic at L=4: 35,000/s fails every run, while 42,000/s passes every run. Its backpressure is higher too (median 77 against 9). The cause is not identified. Rates ran in ascending order within each repetition (the harness shuffles run configurations, not rates), so time-correlated VM noise cannot be ruled out.
- Sustainable here is a grid result. The true limit lies between grid points and is not bisected.
