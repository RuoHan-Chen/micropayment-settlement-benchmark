# E6: engine against PR #16 and PR #18 (recorded results)

**Prediction** (design, committed before the runs it uses): at 4 workers, the engine matches or beats PR #16 and PR #18 throughput with a lower p99.

**Method:** no new runs.
- PR #16's and PR #18's `bajillion-partial` records are copied into `results/linux-smoke/operator/e6-prior/` from their branches (see its README). PR #16 used a Rayon pool and PR #18 a spin-then-park pool; both parallelize verification inside one operator.
- Engine numbers come from E2 and E10.
- `python3 scripts/analyze_operator.py results/linux-smoke/operator results/linux-smoke/operator/analysis` writes block `E6`.

Everything is on the shared Linux VM with 8 logical CPUs. These are **separate runs, not paired**, and the setups differ:
- **Trace:** PR #16/#18 use 100K payments with the immediate spend rule; the engine uses 400K with `DeferredTwoEpochs`.
- **Harness:** PR #16/#18 use the finite harness; the engine uses the closed-loop engine driver.
- **Threads:** PR #16/#18 use 4 compute threads; the engine uses lanes, validators, settlement and driver threads.

**Uniform (medians of 5 runs)**

| System | Compute threads | Through final close /s | Approval only /s | CPU s per 1M accepted |
|---|---|---:|---:|---:|
| PR #16, 1 worker | 1 | 12,626 | | 81.1 |
| PR #16, 4 workers | 4 | 31,372 | | 105.9 |
| PR #18, 4 workers | 4 | 34,501 | | 96.3 |
| Engine, 1 lane, validation deferred | 1 lane + settlement | 10,700 | 18,336 | 106.2 |
| Engine, 4 lanes, validation deferred | 4 lanes + settlement | 19,239 | 70,692 | 97.1 |
| **Engine, 2 lanes + 2 validators** | 4 + settlement + driver | **36,500** | 37,115 | 94.5 |
| Engine, 3 lanes + 3 validators | 6 + settlement + driver | 50,142 | 51,335 | 97.3 |
| **Engine, 4 lanes + 2 validators** | 6 + settlement + driver | **58,562** | 72,976 | 90.9 |

**Repeated pairs (medians of 5 runs)**

| System | Through final close /s | Approval only /s | CPU s per 1M |
|---|---:|---:|---:|
| PR #16, 4 workers | 49,740 | | 71.8 |
| PR #18, 4 workers | 61,920 | | 59.5 |
| Engine, 4 lanes, validation deferred | 54,960 | 68,500 | 56.4 |

**Result**
- **Throughput on uniform: confirmed, with caveats.**
  - **2 lanes + 2 validators,** the same 4 compute workers plus settlement and driver threads: 1.06× PR #18 and 1.16× PR #16 through the final close.
  - **4 lanes + 2 validators:** 1.70× and 1.87×, but it uses more CPUs.
- **Repeated pairs: not shown.**
  - E10 has no repeated-pairs run with concurrent validators.
  - With deferred validation, the engine (54,960/s) is below PR #18 (61,920/s), though its approval rate alone (68,500/s) is above it.
- **Lower p99: not tested.**
  - PR #16/#18's "submit p99" is the wall time of one 4-payment chunk, excluding close pauses.
  - The engine's closed-loop p99 is queue wait plus approval.
  - The metrics measure different things, so no p99 comparison is made.
  - E3 is the latency experiment that does compare like with like, against the inline-close adapter.
- **CPU per payment is similar** (91–106 s per 1M on uniform), but the CPU windows are not verified to be identical, so it is not part of the verdict.
- **Interpretation:** the engine's advantage comes from taking validation and settlement off the approval path, not from faster signature work. Per-payment CPU is about the same as PR #18.
