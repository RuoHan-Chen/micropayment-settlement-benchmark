# Review of Stages 00 to 07

Purpose: check whether the work supports its conclusions and whether the findings are worth presenting. All numbers are Linux cloud-agent smoke results; none is an M4 headline number.

## Verdict

The method is sound and four findings are supported by the data. The project does not answer its motivating question in full, because settlement is free in this model, and two of the reported results are weaker than their tables suggest. The findings are worth presenting as an engineering study of where the cost of micropayment processing lies. They are not a throughput record, a ranking of products or evidence about Base.

## What holds up

| Area | Why it holds |
|---|---|
| Correctness | The reference ledger is a separate implementation. Every one of the 541 measured runs and saturation points reproduced its decisions and final balance hash. |
| Fair comparison | Same seeded trace, same binary, shuffled strategy order within each repetition, one worker. |
| "Verification is the bottleneck" | Three independent measurements agree: per-payment timing (Stage 03), the saturation knee (Stage 04) and the CPU profile (Stage 07, 92.4% of samples). |
| Stage 07 | Hypothesis committed before the code, before and after interleaved in one process, 10 pairs, all intervals exclude zero, the latency cost is reported. |
| Labels | Finite-trace completion is never called throughput; `bajillion-partial` is never called Bajillion. |

## What is weaker than it looks

1. **The motivating cost is not modeled.** The project starts from "settling each payment is expensive", but in memory a settlement costs under 0.1% of a run. "Batching and netting do not raise throughput" is therefore a statement about this model only. With a disk flush or a chain transaction per settlement, batching would matter. The only settlement cost measured is bytes.
2. **The saturation result is censored.** Each strategy was confirmed at four rates (50, 70, 80 and 90% of the knee). All three medians equal the highest tested rate, 25,742/s. The reported differences of plus or minus 572/s come from single repetitions dropping one grid step, not from the strategies. The honest reading is "all three sustain at least 25,742/s and fail near 29,900/s".
3. **Bajillion was first measured at an unfavourable close size.** The Stage 05 and 06 statement that its close is larger than the raw payments on the uniform workload holds only at 1,000 payments per close. The close-size sweep added in this review shows 49.8 bytes per payment at 100,000 per close. `docs/report.md` finding 3 was corrected.
4. **Bajillion numbers are a lower bound on cost.** The adapter omits the database settle and apply steps, certificates and challenges. No native Commonware timing exists in this project.
5. **Stage 07 is a known technique.** Ed25519 batch verification is standard. Its value here is the demonstration that the profile, not the design's list of candidates, picked the right target. It was measured on a closed loop only.
6. **Scale and hardware.** One worker, 10,000 accounts, at most 1M payments, 3 to 10 repetitions, a shared VM. The hot-recipient workload and 4 workers were never run.
7. **External systems.** Circle and TigerBeetle appear only through published documents. No measured comparison with them exists.

## Added during this review

- Close-size sweep: `bench/m3-close-{100,10000,100000}.toml`, 72 records, all valid, results in `results/linux-smoke/m3-close-*`. Together with `m3-bajillion` (1,000 per close) it gives four close sizes.
- `scripts/plot_class.py` and five figures in `report/linux-smoke/class/`.
- `docs/class-report.md`.

## Significance

Worth sharing, with the claims kept to these four:

1. In an in-memory payment path the cost is checking signatures (about 33 of 35 microseconds per payment), so batching or netting settlement does not change throughput. Grouping signature checks does: 2.4 times the completion rate, for 24 times the p99 acknowledgement time.
2. Netting saves settlement data in proportion to how many payments each account makes inside one close: from 2.4 times smaller than raw payments to 2,400 times smaller across the tested range. Counted in entries it can even lose: 0.5 payments per entry when accounts rarely repeat.
3. Accountability has a measurable price. The partial Bajillion path uses 1.4 to 2.4 times the CPU of plain netting and about 3.5 times the settlement bytes on repeated pairs, before its database work is counted.
4. Measurement method matters: the highest confirmed sustainable rate (25,742/s) is 14% below the finite-trace rate (about 30,000/s), and results within 10% of the knee were noise on shared hardware.

Not supported and should not be claimed: any TPS figure for Bajillion, Circle or TigerBeetle; any statement about Base; any M4 number; that batching is useless in general.
