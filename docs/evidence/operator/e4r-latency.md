# E4 rerun: shuffled order with epoch timing

Machine: shared Linux cloud-agent VM, 8 logical CPUs, threads pinned. The method is as in PR 7's E4 (Amendment 1: 1 warm-up + 5 runs, 5 s warm-up + 20 s measurement, same scenarios and seeds), except that every repetition runs its rates in a seeded random order (`order_index`). L=6 adds 42,000/s. Predictions and the classification rule were committed before any run: [`e4r-predictions.md`](e4r-predictions.md). Raw records: `results/linux-smoke/operator/e4r-latency-L{4,6}/records.jsonl` (30/30 and 35/35 valid, clean commit `255110c`). Analysis: `python3 scripts/analyze_operator.py results/linux-smoke/operator results/linux-smoke/operator/analysis` (block `E4r`, figure `e4r-shuffled.png`).

![E4 rerun](../../../results/linux-smoke/operator/analysis/e4r-shuffled.png)

| Rate | L=4 PR 7 (ascending) | L=4 rerun | L=6 PR 7 (ascending) | L=6 rerun |
|---|---:|---:|---:|---:|
| 21,000/s | 2/5 | **4/5** | | |
| 31,000/s | | | 4/5 | 2/5 |
| 35,000/s | 0/5 | 2/5 | | |
| 42,000/s | 5/5 | 1/5 | not run | **4/5** |
| 49,000/s | 1/5 | 0/5 | | |
| 52,000/s | | | 3/5 | **5/5** |
| 56,000/s | 0/5 | 0/5 | | |
| 63,000/s | 0/5 | 0/5 | 2/5 | 2/5 |
| 73,000–94,000/s | | | 0–1/5 | 0/5 |

Runs that failed the p99 condition, by class (W = a lane waited for credits ≥ 1% of run time; S = lane skew p99 > 10 ms; N = neither):

| | W | S | N |
|---|---:|---:|---:|
| L=4, ≤ 35,000/s | 0 | 3 | 1 |
| L=4, 42,000–63,000/s | 6 | 12 | 1 |
| L=6, 31,000–52,000/s | 0 | 3 | 1 |
| L=6, 63,000–94,000/s | 17 | 1 | 0 |

**Predictions**

| | Prediction | Result |
|---|---|---|
| R1 | L=4 is no longer non-monotonic | **Confirmed.** 4/5, 2/5, 1/5, then 0/5 |
| R2 | Passing runs have wait fraction < 1% | **Confirmed.** All 20 passing runs are below 0.3% |
| R3 | At ≥ 49,000/s, at least 60% of failing runs are W | **Confirmed.** 22 of 33 (67%) |
| R4 | At ≤ 35,000/s, failing runs are mostly N | **Refuted.** 5 of 7 are S, 2 are N |
| R5 | At 42,000/s, L=6 passes at least as many runs as L=4 | **Confirmed.** 4/5 against 1/5 |

**What this shows**
- **No single highest sustainable rate can be named from these runs.** At 10 ms p99, pass/fail does not reproduce between runs: L=4 at 42,000/s changed from 5/5 in PR 7 to 1/5 in the rerun, and L=6 at 31,000/s changed from 4/5 to 2/5.
- **L=6 is still non-monotonic at its lowest rate:** 31,000/s passes 2/5. So shuffling does not explain every low-rate failure.
- **Two failure modes:**
  - **Overload (W):** at high rates, lanes spend 1.4–6% of the run blocked waiting for credits. This is the settlement-paced regime PR 7 described.
  - **Slow lane (S):** at lower rates, one lane hands its epoch over 17–30 ms after the median lane, without waiting on credits. Passing runs are mostly 1–9 ms; two reach 12.6 and 13.7 ms.
- **The late lane is a different lane from epoch to epoch and run to run.** Per-lane payment counts are balanced within 0.6%. So S is not payment imbalance and not one bad CPU.
- **Inference, not measured: stalls of individual lane threads on the shared VM.** S failures at low rates, where lanes sleep between payments, fit vCPU wake-up or steal delays. The records cannot show steal time; recording `/proc/stat` steal per run would test this.
- **Settlement lag** (credits published minus the latest handoff) has a p99 of 7–11 ms in passing runs and up to 25 ms in failing ones. Settlement is not the trigger in S runs, but it adds to the tail.

**Deviation:** run time was about 2.75 min per point including setup, against about 1 min planned: 1 h 35 min for L=4 and 2 h 33 min for L=6.
