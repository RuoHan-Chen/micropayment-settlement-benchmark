# Operator Phase 1, PR 1: Commonware API feasibility probe

Machine: shared Linux cloud VM, 8 logical CPUs. Dependency: `commonware-clearing =2026.11.0`.

## Commands and output

```text
$ rustc --version
rustc 1.95.0 (59807616e 2026-04-14)
$ nproc
8
```

Probe command:

```sh
cargo test -p payments-commonware --test api_probe -- --nocapture
```

Output (verbatim):

```text
Blocking waiting for file lock on package cache
Blocking waiting for file lock on package cache
Blocking waiting for file lock on package cache
Blocking waiting for artifact directory
   Compiling payments-commonware v0.1.0 (/home/ubuntu/repos/payments/crates/payments-commonware)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 1.93s
     Running tests/api_probe.rs (target/debug/deps/api_probe-689321217a0c9cf6)

running 3 tests
types_cross_threads: all owned protocol types are Send + Sync + 'static; Verified<'a, ..> is Send
test types_cross_threads ... ok
Amounts::new duplicate receiver: Err(AmountsError::Duplicate)
k=1 path=A requests=1 operator_request_signature_verifications=1 sender_signatures=2 countersignatures=1
k=1 path=B requests=1 operator_request_signature_verifications=1 sender_signatures=2 countersignatures=1 receipt_amount=3
k=4 path=A requests=4 operator_request_signature_verifications=4 sender_signatures=8 countersignatures=4
k=4 path=B requests=1 operator_request_signature_verifications=1 sender_signatures=2 countersignatures=1 receipt_amount=12
k=16 path=A requests=16 operator_request_signature_verifications=16 sender_signatures=32 countersignatures=16
k=16 path=B requests=1 operator_request_signature_verifications=1 sender_signatures=2 countersignatures=1 receipt_amount=48
k=64 path=A requests=64 operator_request_signature_verifications=64 sender_signatures=128 countersignatures=64
k=64 path=B requests=1 operator_request_signature_verifications=1 sender_signatures=2 countersignatures=1 receipt_amount=192
one request with different receivers: receivers=64
test one_state_covers_k_payments ... ok
lanes=1 rows=64 entries=576 encoded_bytes=29324
lanes=4 rows=64 entries=576 encoded_bytes=29324
lanes_produce_the_same_close: L=1 and L=4 closes are byte-identical
test lanes_produce_the_same_close ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.43s
```

## Open Question 1: types and sender-owned lanes

**Answer: YES.** The compile-time assertions in `tests/api_probe.rs` establish
`Send + Sync + 'static` for all listed owned request, state, signature, amount,
admission, row, close, flow, checkpoint, matrix, summary, queue, namespace,
error, key, digest and sequential-strategy types. The test also establishes
`Verified<'a, ..>: Send`.

- `commonware-cryptography-2026.11.0/src/lib.rs:115` requires `Signer:
  Random + Send + Sync + Clone + 'static`.
- `commonware-parallel-2026.11.0/src/lib.rs:656` requires `Strategy: Clone +
  Send + Sync + fmt::Debug + 'static`.
- `payment.rs:445-448` shows `Verified<'a, ..>` borrowing both the `Request`
  and its sender signature. Its lifetime is not `'static`; `verify` and
  `admit` must therefore stay in the request's thread and scope. The lane
  pipeline moves the owned request through the channel before verifying it;
  this borrow does not require a fallback pipeline.
- The clearing source contains no `Rc`, `RefCell`, `NonNull`, `*const` or
  `*mut` occurrences. The tested protocol values are owned data.
- `bajillion/mod.rs:274-277` explicitly describes account-to-shard routing,
  separate shard admission and assembling shard rows into one close.
  `bajillion/mod.rs:300-304` requires admitting one sender's states in one
  place at a time (O2). The tested fixed `sender_index % L` routing leaves
  each sender's latest state in one lane, satisfying O2.

The L=1 and L=4 runs both admitted 2,000 requests, assembled 64 rows with 576
entries, and passed `Close::check` against genesis. Their encoded closes were
byte-identical (29,324 bytes).

## Open Question 2: one state covering multiple payments

**Answer: YES, with aggregation caveats.**

- `amounts.rs:72` constructs an `Amounts` batch; `amounts.rs:87-88` rejects
  duplicate accounts with `AmountsError::Duplicate`.
- `payment.rs:250` accepts a `batch: Amounts<P, A>` in `Request::states`.
  `payment.rs:309` verifies a request, `payment.rs:460` admits it, and
  `payment.rs:103` acknowledges the resulting state. `payment.rs:532` issues
  receipts.
- For repeated payments to one receiver, one request/state represents them
  only as one aggregated receiver entry of `k * amount`. The batch contains no
  per-payment identity, so payment IDs, duplicate detection, and per-payment
  funds checks become deployment responsibilities. Admission is all-or-nothing
  for the batch; this is an inference from the batch-level API.
- Every accepted state is cumulative over the epoch's map. A batch can also
  contain multiple receiver entries; validator decoding limits these through
  `close.rs:361-365` (`Limits.receivers`).
- For each of `k = 1, 4, 16, 64`, the sequential path performed k request
  signature verifications, k acknowledgements, and carried 2k sender
  signatures. The aggregated path performed one verification and one
  acknowledgement and carried two sender signatures. Both paths produced the
  same map and payment root and passed close checks. The aggregated request
  issued one receipt for the cumulative amount. A separate request with 64
  distinct receivers also passed admission and close checking.

**E7 remains feasible as aggregated batches.** Recommend defining `k` as
logical payments per request and reporting the lost per-payment identity; this
definition is inferred, not owner-approved.

## Open Question 3: finality

**Answer: immediate finality, matching the paper.** `bajillion/mod.rs:7-8`
says the ledger posts a summary once a certificate verifies and that the post
is final at once; a challenge may halt the ledger but does not revert a post.
`bajillion/mod.rs:359-361` further says later posted closes stay final after a
challenge. There is no challenge window. This is documentation evidence only:
the probe has no ledger or certificate path, so it does not execute posting or
challenge behavior. This question is not blocking.

## Decision and observations

**GO: sender-owned lanes**, conditional on the probe tests passing. The staged
single-admission-thread fallback is not needed.

The crate admits epoch `e+1` against a floor until `close(e)` is applied
(`bajillion/mod.rs:263-266`). The plan's `DeferredTwoEpochs` credit rule is
stricter than the crate requires. This is an observation, not a blocking
change, and is consistent with the existing operator decision.

The crate is ALPHA and pinned to `=2026.11.0`; treat API compatibility as
version-specific.

## Verification

| Command | Result |
|---|---|
| `cargo test -p payments-commonware --test api_probe -- --nocapture` | Passed: 3 tests. Verbatim output is recorded above. |
| `cargo fmt --all --check` | Passed. |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed. |
| `cargo test --workspace` | Passed: 53 tests, 0 failed. The first two parallel runs intermittently failed the existing timing-sensitive saturation test; its focused and serial runs passed, and a third standard run passed. |
| `git diff --check` | Passed. |
