# PR 6: bounded engine-driver smoke

This is a bounded correctness smoke, not a performance result or sustainability
claim. It exercises closed-loop runs with deferred and concurrent validators,
plus one low-rate open-loop point.

Command:

```sh
cargo run --release -p payments-bench --bin engine -- bench/engine-smoke.toml /home/ubuntu/pr6-engine-smoke
```

The config uses 1,000 accounts, 10,000 deferred payments, 500-payment epochs,
one repetition, and an open-loop point at 2,000 offered payments/s with 0.1 s
warmup and 0.3 s measurement. Every record is checked against the answer key,
reference balances, and `EngineReport.valid`.

| Driver | Lanes | Validators | Accepted | Valid | Pinned | Backpressure | p99 (ms) |
|---|---:|---:|---:|---|---|---:|---:|
| closed | 2 | 1 | 9,897 | true | true | 5 | 28.017916 |
| closed | 2 | 0 | 9,897 | true | true | 2 | 13.839062 |
| open | 1 | 0 | 792 | true | true | 0 | 0.27137 |
| closed | 1 | 0 | 9,897 | true | true | 0 | 13.990354 |

All four records matched every answer-key decision and reference balance and
reported `EngineReport.valid = true`. The open point passed correctness, p99,
final-queue, and queue-slope checks. Closed-loop p99 is descriptive only; the
10 ms Amendment 1 threshold applies to open-loop points.

No PR 7 experiments were run and no results were written under `results/`.
