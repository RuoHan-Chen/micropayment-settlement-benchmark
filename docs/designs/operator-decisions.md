# Operator engine: current design decisions

This is a living explanation of **current** decisions for the operator work in
`bajillion-operator-engine.md`. It is not an event log. When a decision is
replaced, update or remove the obsolete entry rather than leaving contradictory
directions here. Historical reasoning and measurements remain in PRs, `PROGRESS.md`
and the raw evidence.

For each implementation PR, update this file if the design changes. State the
choice, why it matters, the alternative rejected, and whether the owner approved
it or the implementer inferred it. An inferred choice is not owner-approved:
record it and surface consequential choices at the PR gate. Keep routine
implementation details in the PR explainer, not here. A future tutor should be
able to trace each current choice back to the PR and evidence.

| Current choice | Why / alternative | Decision source |
|---|---|---|
| Study operator approval throughput first; leave server, x402/MPP and chain integration for the hackathon. | The class needs a measured bottleneck and a before/after result; shipping a whole payment product now would obscure that experiment. | Owner, office hours 2026-11-30 |
| Implement sender-owned lanes with a reusable engine and separate request-building client. | Bajillion's sender-local state permits parallel admission without a shared receiver lock. A staged single-admission pipeline is the fallback if the Commonware API blocks lanes. | Owner, office hours; feasibility verified by PR 1 probe (`docs/evidence/operator/pr1-api-probe.md`) |
| Keep the existing adapter as baseline and use one shared Bajillion verification/admission/countersigning implementation. | Prevents baseline and new engine from silently doing different cryptographic work; remeasure the baseline after extraction. | Owner, engineering review D4 |
| Keep `NAMESPACE_BYTES`, `FIRST_EPOCH`, and `OPERATOR_SEED` in `payments-client` as the single source for sender/adapter protocol values (**inferred, not owner-approved**). | `Client` uses `FIRST_EPOCH`; the adapter imports the namespace and operator seed from the same crate, avoiding duplicate constants. A separate constants crate was not needed. | PR 3 implementation inference; `docs/evidence/operator/pr3-client.md` |
| Measure operator-only and with-validator throughput separately. | The validator's close check is a separate participant and its signature work would cap a single shared settlement thread. Operator-only closes are validated after timing; never describe that rate as whole-system sustainable throughput. | Owner, engineering review D2 |
| Ship a scenario-shared `SpendRule` and `epoch_length` for the generator and reference ledger; default to `Immediate`. `DeferredTwoEpochs` makes credits received in epoch `e` spendable at the first operation in `e+2`, derived from zero-based trace position outside signed bytes. | A ledger-only change can reject one payment and cascade into later sequence errors. Keeping the epoch out of payment bytes preserves the existing signed trace format. | Owner, engineering review D3; implemented in PR 2 |
| Treat the two-epoch delay as a stricter experimental rule, not a claim that every Bajillion deployment requires it; report the protocol difference and note stalls if close falls behind. | Deterministic async close without approval-path coordination. | Owner, office hours; explicitly note protocol difference in results |
| Use total balances, including locked credits, for reported balances, state hashes, manifests and conservation; expose spendable balance separately for decisions (**inferred, not owner-approved**). | Keeps reporting and hashes tied to total value while the release queue changes spendability; using spendable balances in hashes would make release itself alter the total-state commitment. | PR 2 implementation inference; `docs/evidence/operator/pr2-spend-rule.md` |
| Reject `epoch_length` with `Immediate` and require a positive length with `DeferredTwoEpochs` (**inferred, not owner-approved**). | Prevents inactive epoch configuration from being silently accepted and prevents division by zero. | PR 2 implementation inference |
| Keep existing strategy replay and payments-bench finite/saturation loading Immediate-only; reject deferred scenarios until PR 4 (**inferred, not owner-approved**). | Prevents strategy decision logic from silently using Immediate semantics for a deferred trace; `smoke` remains available for both rules. | PR 2 implementation inference |
| Use `epoch_length = 1000` in the three deferred scenario copies for the PR 2 report (**inferred, not owner-approved**). | Provides a deterministic report setting; the design does not select a production epoch length. | PR 2 report inference |
| Hold scheduled-arrival approval p99 at or below 10 ms; for new saturation runs, require correctness, final queue at most 1%, and a 95% queue-slope upper bound at most 0.1% of offered rate in at least 4/5 confirmed runs. | The previous zero-slope upper-bound rule rejects nearly flat healthy queues. Do not retroactively relabel old runs or call finite completion throughput sustainable. | Owner, office hours; proposed new criterion, not measured yet |
| Compare 1, 2, 4 and 6 lanes on the shared 8-CPU Linux VM, pinning threads and stating the processor budget. | Reserve capacity for the driver and settlement; show the 8-lane case as oversubscribed. A 1M/s claim is a projection until measured. | Owner, office hours and engineering review D6 |
| Ship a stack of small PRs, stopping at each increment gate and between phases. | The owner wants to inspect and learn every increment; Phase 3 must already produce a complete class result before optional extensions. | Owner, engineering review D1 |
| Add core correctness and regression tests alongside each PR; defer malformed-input, worker-panic, shutdown and randomized robustness tests to Phase 4. | Protect old results and lane/epoch semantics now; do not expose the engine to untrusted external traffic until the deferred checks exist. | Owner, engineering review D5 |
| Preserve raw records, configs, profiles, figures, claim rows and a result note for each experiment; write a new operator report. | Keeps positive and negative results explainable and reusable for class presentations; do not overwrite earlier study reports. | Owner, engineering review D6 |
| Explore E7 as aggregated batches per request after operator scaling is measured; define `k` as logical payments per request (inferred, not owner-approved). | Commonware admits a cumulative map with one amount per receiver, but does not retain per-payment identity; payment IDs, duplicate detection and per-payment funds checks become deployment responsibilities. | PR 1 probe; `k` definition inferred, not owner-approved |

The implementer must remove any choice here that is no longer in the latest
design and update the handoff plan in the same PR. Do not erase historical PR
explainers or raw results.
