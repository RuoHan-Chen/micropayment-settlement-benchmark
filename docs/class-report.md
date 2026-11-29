# Class Report: Where Does the Cost of a Micropayment Go?

All measurements are from a shared Linux VM (Intel Xeon, 8 logical CPUs, Ubuntu 22.04, release build, one worker). They are smoke results. Rerun the commands in `docs/report.md` on the Apple M4 before quoting any number as a headline result. The course rubric was never provided, so the structure below is a proposal to adapt.

## One-paragraph summary

We replayed identical signed payment traces through five settlement strategies, and separately ran Commonware's own Bajillion benchmark and TigerBeetle on the same machine. On the shared traces we and checked every run against a reference ledger. In memory, batching and netting did not make payments faster, because 92% of the CPU goes to checking signatures and settlement is nearly free. What batching and netting change is how much data must be settled, and that depends on how often the same accounts appear inside one batch. Commonware's Bajillion mechanism adds accountability (signed running totals that a validator re-checks) and pays for it in CPU and bytes. Following the profile, grouping signature checks raised the completion rate 2.4 times at the cost of a 24 times longer p99 wait.

## Findings

### 1. The four strategies

![How the strategies work](../report/linux-smoke/class/1-how-strategies-work.png)

All four admit payments the same way (check, then accept or reject) and differ in what they hand to settlement.

### 2. Signature checking is the cost, not settlement

![Where the time goes](../report/linux-smoke/class/2-where-time-goes.png)

- One ed25519 check takes about 33 microseconds out of about 35 per payment.
- Individual, ordered-batch and net-clearing all complete about 29,000 to 30,000 payments/s and all sustain at least 25,742 payments/s with p99 under 10 ms. Their differences are within noise.
- Source: `results/linux-smoke/m1-1m`, `m1b-saturation`, `docs/evidence/stage-07/profile-before.txt`.

### 3. Speed: accountability costs CPU, grouped checking buys it back

![Completion rate](../report/linux-smoke/class/3-completion-rate.png)

- `bajillion-partial` completes 12,700 payments/s on uniform and 20,600 on repeated pairs, against about 29,000 for the baselines. The operator checks and countersigns each payment, and the validator re-checks one signature per active payer.
- Grouped signature checking was measured on the three baselines only, not on the Bajillion path.

### 4. Netting saves data only when accounts repeat inside a close

![Settlement bytes against close size](../report/linux-smoke/class/4-bytes-vs-close-size.png)

| Workload, 100K payments | Payments per close | Raw payments | Net clearing | Bajillion partial |
|---|---:|---:|---:|---:|
| Uniform | 1,000 | 96 bytes | 36.2 | 132.3 |
| Uniform | 100,000 | 96 | 2.0 | 49.8 |
| Repeated pairs | 1,000 | 96 | 4.0 | 13.8 |
| Repeated pairs | 100,000 | 96 | 0.04 | 0.14 |

- Bytes are per accepted payment. Larger closes and repeated accounts both raise the number of payments each row covers.
- Bajillion's rows carry a payer signature, so it stays about 3.5 times larger than plain netting on repeated pairs, and it is larger than the raw payments when almost every payment in a close has a different payer.
- Source: `results/linux-smoke/m3-bajillion` and `m3-close-*`.

### 5. The optimization is a trade, not a free win

![Throughput and latency trade](../report/linux-smoke/class/5-throughput-latency-trade.png)

- Checking signatures in groups of 64: 30,020 to 72,501 payments/s, 34.2 to 14.1 CPU seconds per million, identical decisions on all 120 runs. Paired 95% interval: +42,515 plus or minus 514 payments/s.
- p99 time to acknowledge rises from 45 to 1,103 microseconds, because each payment waits for its group.
- Source: `results/linux-smoke/m4-verify-batch`, `docs/evidence/stage-07/paired-summary.md`.

### 6. Method lessons

- A finite-trace rate is not a sustainable rate: the highest rate confirmed under scheduled arrivals was 14% below it.
- Within 10% of the limit, results on shared hardware were noise (11 of 45 points passed at random).
- The design's strict "queue must not grow" rule failed 58 of 60 steady points and needed a tolerance.

### 7. Bajillion beside the other protocols

![Rates, each with its own unit](../report/linux-smoke/protocols/6-protocol-rates.png)

![CPU and settlement bytes](../report/linux-smoke/protocols/7-protocol-cost.png)

| System | Measured here | Unit and boundary | What you trust |
|---|---:|---|---|
| Baselines (individual, batch, net) | about 29,700/s | payments, finite trace, memory | one process |
| Circle-style model (`gateway-model`) | about 15,700/s | payments, finite trace, memory | an enclave (model: one process) |
| Bajillion partial adapter | 12,600 to 20,500/s | payments, finite trace, memory | operator plus validator check, no database |
| Bajillion native validator | 67,000/s | payer rows per epoch, full `receive-apply`, 16 threads | one honest validator in f+1 |
| TigerBeetle | 423,000 to 789,000/s | transfers to a local data file, no signatures | the database operator |

- These rows are not one ranking: the units and the guarantees differ. Say this before showing the chart.
- The Circle-style model is our local model of Circle's published mechanism. Circle Gateway itself was not run, contacted or measured.
- The model checks each signature twice (accept, then enclave): 65 CPU seconds per million payments on both workloads. Bajillion's cost follows active payers: 50 on repeated pairs, 82 on uniform.
- Bajillion's validators process one signed row per payer per epoch, however many payments it covers. That is where its scaling argument comes from, and it only pays off when payers make many payments per epoch.
- TigerBeetle is 15 to 25 times faster per operation mostly because it checks no signatures and trusts its operator.
- Full tables, the guarantee matrix and limits: `docs/protocol-comparison.md`.

## What not to claim

- No TPS figure for Circle Gateway: only our model of its mechanism was measured. The Commonware and TigerBeetle numbers are from this Linux VM, each with its own unit, and are not their published results.
- No "X is faster than Y" across systems. Units, timer boundaries and guarantees differ.
- Nothing about Base. "Millions of TPS on Base" is a projection discussed in `docs/research/architecture-primer.md`, not a result.
- Not "batching is useless". Settlement is free in this in-memory model; with a disk flush or a chain transaction per settlement, batching would matter. This is the main limitation and should be said out loud.
- `bajillion-partial` is not Bajillion. It leaves out the database steps, certificates and challenges, so it understates the real cost.

## Suggested structure for the class

For a 12 to 13 minute talk; the same order works as section headings for a written report.

| # | Section | Time | Content | Figure |
|---|---|---:|---|---|
| 1 | Motivation | 1 min | Micropayments are too small to settle one by one. Systems batch, net or add accountability. Which part of the work does each one save? | none |
| 2 | The four strategies | 2 min | Walk the three-payment example through each strategy. | Figure 1 |
| 3 | Method | 2 min | Same seeded trace for every strategy; reference ledger checks every run; finite-trace rate against sustainable rate; one worker, in memory. | none |
| 4 | Result 1: the bottleneck | 1.5 min | Signatures are 92% of CPU; the three baselines tie. | Figures 2 and 3 |
| 5 | Result 2: settlement size | 2 min | Compression depends on repeats per close; Bajillion pays about 3.5 times for signed rows. | Figure 4 |
| 6 | Result 3: optimization | 1 min | Profile, hypothesis, paired test, 2.4 times rate, 24 times p99. | Figure 5 |
| 6b | Result 4: Bajillion beside Circle-style and TigerBeetle | 2 min | Same machine, different units and guarantees: per payment, per payer per epoch, per unsigned transfer. | Figures 6 and 7 |
| 7 | Limitations | 1 min | Settlement cost not modeled, partial Bajillion adapter, shared Linux VM, one worker. | none |
| 8 | Takeaways | 1 min | Optimize what the profile shows; netting helps only with repeats; accountability has a measurable price. | none |

Backup material for questions: the saturation frontier (`report/linux-smoke/figures/saturation-frontier.png`), the architecture comparison (`docs/research/architecture-primer.md`) and the claim map (`report/linux-smoke/claims.csv`).

## Before submitting

1. Rerun on the M4 and regenerate the figures (`docs/report.md`, plus `bench/m3-close-*.toml` and `bench/m4-verify-batch.toml`, then `python3 scripts/plot_class.py results/m4 report/m4/class`).
2. Check the course's AI-assistance policy and rubric, and state how this work was produced.
3. Read `docs/review.md` for the weaknesses a grader is most likely to raise.
