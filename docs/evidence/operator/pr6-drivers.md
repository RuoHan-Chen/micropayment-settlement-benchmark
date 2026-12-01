# PR 6: bounded engine-driver smoke

This is a bounded correctness smoke, not a performance result or sustainability
claim. It exercises closed-loop runs with deferred and concurrent validators,
plus one low-rate open-loop point.

Command:

```sh
cargo run --release -p payments-bench --bin engine -- bench/engine-smoke.toml /home/ubuntu/pr6-engine-smoke-v4
```

The config uses 1,000 accounts, 10,000 deferred payments, 500-payment epochs,
one repetition, and an open-loop point at 2,000 offered payments/s with 0.1 s
warmup and 0.3 s measurement. Every record is checked against the answer key,
reference balances, and `EngineReport.valid`.

Shared Linux cloud-agent VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM); these
are correctness-smoke observations, not performance claims:

| Driver | Lanes | Validators | Accepted | Valid | Pinned | Backpressure | p99 (ms) | Settled throughput (accepted/s, finite) | Final queue |
|---|---:|---:|---:|---|---|---:|---:|---:|---:|
| closed | 2 | 1 | 9,897 | true | true | 5 | 13.009103 | 35,839.761350 | — |
| closed | 2 | 0 | 9,897 | true | true | 6 | 13.256850 | 18,435.417435 | — |
| open | 1 | 0 | 792 | true | true | 0 | 0.250569 | — | 0 |
| closed | 1 | 0 | 9,897 | true | true | 0 | 13.075580 | 12,560.412704 | — |

All four records matched every answer-key decision and reference balance and
reported `EngineReport.valid = true`. All four records were pinned. The open
point passed correctness, p99, final-queue, and queue-slope checks. Closed-loop
p99 is descriptive only; the 10 ms Amendment 1 threshold applies to open-loop
points.

Closed-loop service latency is submit-to-outcome latency (includes
bounded-queue wait); descriptive only. `submit_wait_ns_total` separately
records time spent inside bounded submit calls. `settled_elapsed_seconds`
includes shutdown, final close assembly, and validation, and
`settled_throughput` is accepted payments divided by that elapsed time. Both
closed-loop rates are finite-completion measurements, never
sustainable-throughput claims. Open-loop latency remains measured from
scheduled arrival.

At the start of `run_bench`, only `records.jsonl` and `records.csv` are
truncated. A warmup-limit regression seeds those files and unrelated
`bench.toml`/text files, then confirms an early error leaves the record files
empty and preserves the unrelated contents.

The v4 release smoke wrote four valid records; the open-loop record's final
queue was zero and all four Amendment 1 flags passed. These are bounded
correctness-smoke observations only, not performance claims.

No PR 7 experiments were run and no results were written under `results/`.
