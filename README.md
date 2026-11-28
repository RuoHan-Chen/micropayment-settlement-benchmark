# Micropayment Settlement Benchmark

This performance-engineering project compares four ways to process high-volume micropayments:

1. Individual per-payment apply.
2. Ordered transaction batching.
3. Plain net clearing.
4. Commonware Bajillion, where its supported interfaces permit a fair comparison.

Circle Gateway Nanopayments is included as a black-box architecture comparison because its batching engine and reproducible throughput data are not public.

## Status

Design approved and implementation not started. The next increment is a bounded Commonware feasibility spike.

Read these files in order:

1. [`docs/designs/bajillion-benchmark-study.md`](docs/designs/bajillion-benchmark-study.md) for the full research design.
2. [`docs/implementation-plan.md`](docs/implementation-plan.md) for staged implementation packets.
3. [`PROGRESS.md`](PROGRESS.md) for the current authorized increment and evidence.
4. [`AGENTS.md`](AGENTS.md) for repository-wide agent instructions.

## Ground Rules

- The Apple M4 with 24 GB RAM is the authoritative benchmark machine.
- Cloud-agent and CI results are correctness and portability evidence, not headline performance results.
- No paid cloud service, public-service stress test, mainnet funds, or real credentials are required.
- Every increment stops at its completion gate and is reviewed before the next begins.

## Planned Workspace

The Rust workspace starts empty. Crates are added only after the Commonware feasibility spike identifies the compatible toolchain and integration boundary.

