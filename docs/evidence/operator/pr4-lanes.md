# PR 4: sender-owned lanes

Machine: shared Linux cloud VM, Intel Xeon, 8 logical CPUs, 31.3 GiB RAM;
`rustc 1.95.0 (59807616e 2026-04-14)`.

## Implementation and parity

`payments-engine` runs one bounded-channel lane per sender partition and a
credits thread for deferred settlement. The engine reuses core admission
ordering, `BalanceBook`, and Commonware's shared approval functions. The
deferred payee-overflow check uses the lane-owned total at the existing check
position; the engine's total-supply bound makes it unreachable. Immediate
spending is restricted to one lane. `Scenario::validate` remains unchanged.
The generic `Authorizer` has a default verification-count hook; the Bajillion
implementation excludes its missing-request callback so `None` preserves the
adapter's zero-verification count.

The parity test builds all sender requests with `payments_client::Client`
before starting each engine. It compares every payment ID's decision and the
final total balances against `manifest::run` and `ReferenceLedger`. All rows
matched; every run had zero faults, and verified/acknowledged counts were
identical across lane counts.

| Workload (5,003 payments) | Lanes | Accepted | Rejected | Decisions and balances |
|---|---:|---:|---:|---|
| uniform | 1 | 4,956 | 47 | matched |
| uniform | 2 | 4,956 | 47 | matched |
| uniform | 4 | 4,956 | 47 | matched |
| uniform | 6 | 4,956 | 47 | matched |
| uniform | 8 | 4,956 | 47 | matched |
| repeated pairs (100 pairs) | 1 | 4,962 | 41 | matched |
| repeated pairs (100 pairs) | 2 | 4,962 | 41 | matched |
| repeated pairs (100 pairs) | 4 | 4,962 | 41 | matched |
| repeated pairs (100 pairs) | 6 | 4,962 | 41 | matched |
| repeated pairs (100 pairs) | 8 | 4,962 | 41 | matched |
| hot recipient (10, 800,000 ppm) | 1 | 4,959 | 44 | matched |
| hot recipient (10, 800,000 ppm) | 2 | 4,959 | 44 | matched |
| hot recipient (10, 800,000 ppm) | 4 | 4,959 | 44 | matched |
| hot recipient (10, 800,000 ppm) | 6 | 4,959 | 44 | matched |
| hot recipient (10, 800,000 ppm) | 8 | 4,959 | 44 | matched |
| tight balance (20 accounts, 200 initial, epoch 50) | 1 | 3,066 | 1,937 | matched |
| tight balance (20 accounts, 200 initial, epoch 50) | 2 | 3,066 | 1,937 | matched |
| tight balance (20 accounts, 200 initial, epoch 50) | 4 | 3,066 | 1,937 | matched |
| tight balance (20 accounts, 200 initial, epoch 50) | 6 | 3,066 | 1,937 | matched |
| tight balance (20 accounts, 200 initial, epoch 50) | 8 | 3,066 | 1,937 | matched |

The tight-balance test also verifies that DeferredTwoEpochs has strictly more
insufficient-funds rejections than the same scenario under Immediate. The
one-lane Immediate test matches `BajillionPartial` on smoke and uniform 10K
with batch size 100: decisions, verified/acknowledged/fault counters, and final
balances.

Additional tests cover duplicate IDs within a lane, per-sender outcome order,
Immediate with multiple lanes, out-of-range payers, missing-request fault and
verification counters, and rejection of an oversupplied scenario
(`accounts = 2`, `initial_balance = u64::MAX`).

## Verification

- `cargo test -p payments-engine -- --nocapture`: 8 passed; parity output above.
- `cargo test -p payments-core -p payments-commonware -p payments-client`:
  34 core, 7 commonware unit, 3 commonware integration, and 2 client tests
  passed.
- `cargo fmt --all --check`: passed.
- `cargo clippy --workspace --all-targets -- -D warnings`: passed.
- `cargo test --workspace`: final rerun 72 passed, 0 failed. The initial run
  hit the timing-sensitive
  `payments-bench::saturation::tests::a_light_load_is_sustainable_and_an_overload_is_not`
  test. An isolated rerun failed once on queue slope and passed on the next run
  (1 passed, 0 failed). The saturation test source is unchanged, but
  `gateway-model` uses the shared core `Admission` path modified here; the
  intermittent failure is not claimed to be unrelated to that refactor.
- `cargo run --release -p payments-core --bin smoke -- scenarios/smoke.toml`:
  passed; all invariants true.
- `cargo run --release -p payments-core --bin smoke -- scenarios/m0-uniform-10k.toml`:
  passed; all invariants true.
- Both requested Immediate replay commands with `--batch-size 100` passed;
  all three strategies matched the reference for uniform and repeated-pairs.
- `cargo run --release -p payments-bench --bin finite -- bench/smoke.toml /tmp/payments-smoke`:
  wrote 3 records.
- `git diff --check`: passed.

No new external dependency or `unsafe` was added. The engine reads the shared
protocol constants through `payments-commonware::approval`, which re-exports
the single source in `payments-client`; this keeps `payments-client` a
dev-dependency of the engine. No Commonware API conflict was found. The
`Authorizer::verification_count` default method is an additive inferred API
detail to preserve missing-request counter semantics. No PR 5/6 work or
performance benchmark run was included.

## Reviewer follow-up: request binding

The request signature is now checked against the payment submitted to the
lane: the request account must equal the payer public key and its signed batch
must contain exactly one entry for the payee and amount. The lane authorizer
uses public account keys from the same `Client` account list. The legacy
`BajillionPartial` adapter applies the same check. Mismatches have a dedicated
`request_mismatch` reason; amount, payee, and payer mismatch tests assert
rejection, and the amount mismatch test asserts balances are unchanged.

Admission now prepares its balance transfer and next sequence without
committing them. The authorizer admits and countersigns before the lane or
adapter commits; if the authorizer rejects after preparation, the payment is
rejected with balances and sequence unchanged, and the lane records a fault.
The regression test rejects the first prepared payment, then accepts a second
payment at the same sequence to prove the sequence was not advanced.

Reviewer-fix verification:

- `cargo test -p payments-engine -p payments-commonware`: passed (10 engine
  unit tests, 8 commonware unit tests, and 3 commonware integration tests).
- `cargo fmt --all --check`: passed.
- `cargo clippy --workspace --all-targets -- -D warnings`: passed.
