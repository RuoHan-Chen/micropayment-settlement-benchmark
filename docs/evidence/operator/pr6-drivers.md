# PR 6: bounded engine-driver smoke

This is a bounded correctness smoke, not a performance result or sustainability
claim. It exercises closed-loop runs with deferred and concurrent validators,
plus one low-rate open-loop point.

Command:

```sh
cargo run --release -p payments-bench --bin engine -- bench/engine-smoke.toml /home/ubuntu/pr6-engine-smoke-v3
```

The config uses 1,000 accounts, 10,000 deferred payments, 500-payment epochs,
one repetition, and an open-loop point at 2,000 offered payments/s with 0.1 s
warmup and 0.3 s measurement. Every record is checked against the answer key,
reference balances, and `EngineReport.valid`.

Shared Linux cloud-agent VM (Intel Xeon, 8 logical CPUs, 31.3 GiB RAM); these
are correctness-smoke observations, not performance claims:

| Driver | Lanes | Validators | Accepted | Valid | Pinned | Backpressure | p99 (ms) | Settled throughput (accepted/s, finite) | Final queue |
|---|---:|---:|---:|---|---|---:|---:|---:|---:|
| closed | 2 | 1 | 9,897 | true | true | 6 | 12.753486 | 36,182.063405 | — |
| closed | 2 | 0 | 9,897 | true | true | 5 | 12.942766 | 18,310.718902 | — |
| open | 1 | 0 | 792 | true | true | 0 | 1.424834 | — | 0 |
| closed | 1 | 0 | 9,897 | true | true | 0 | 12.765507 | 12,677.321001 | — |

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

No PR 7 experiments were run and no results were written under `results/`.
