# Nanopayment Architectures: Primer and Comparison

Status: Stage 00 research note. All facts are taken from the primary sources listed at the end and were fetched on 2026-11-28. Estimates are labeled **estimate**. Nothing here is a measurement from this project.

## The shared problem

A $0.000001 payment is worth less than the cost of replicating it, settling it on-chain, and indexing it. All three systems below speed up the acknowledgement and make settlement cheaper per payment. They do it in three ways:

1. **Batching:** keep every payment, but amortize the fixed cost (fsync, replication, one on-chain transaction) across many of them.
2. **Netting:** collapse many payments into fewer balance changes before settlement.
3. **Trust model:** decide who may lie, and how they get caught.

## 1. Commonware Bajillion (`commonware-clearing`)

### How it works

- **Roles:** senders, receivers, an operator the sender chooses, a committee of validators, and a settlement ledger (the chain) that holds deposits.
- **Payment = state update, not a transfer:**
  - In each epoch, a payer keeps a vector with one entry per recipient. Each entry holds the cumulative amount and a payment count.
  - To pay, the payer increments one entry, then signs its sequence number, cumulative debit, vector Merkle root and previous-epoch root.
  - The operator verifies the request and countersigns it. That countersignature is a **binding receipt**, and it reaches the payer in one round trip.
  - The recipient can serve the request as soon as it holds the receipt.
- **Repeated payments are free to settle:** repeated payments from `a` to `b` in an epoch collapse into one `(amount, count)` entry. Payers update only their own vectors, so payments to a hot recipient from many payers can be accepted in parallel.
- **Close (netting):**
  - At the end of an epoch the operator publishes a *dealing*: the active accounts, each sender's final signed state, and the cumulative entries.
  - Each validator re-derives every account's new balance and checks that total debits equal total credits.
  - It then updates three authenticated QMDB stores (balances, an activity log, a payout log) and signs a 32-byte close commitment.
- **Certificate:**
  - At least `f+1` validator signatures, aggregated as BLS12-381 multisignatures. That guarantees at least one honest validator checked and retained the whole close.
  - The commitment plus a 100-validator certificate is about 101 bytes; the close descriptor is 192 bytes.
  - The chain stores only commitments, counts, deadlines and claimed payout ranges.
- **Accountability:**
  - The operator cannot steal; it can only omit or contradict.
  - Anyone holding a receipt can prove a debit mismatch, an entry mismatch or an acknowledgement fork in one on-chain call. Complete challenges are 1.1 KB or less.
  - Users can force recovery through the chain if the operator disappears or censors them.

### What the current crate gives you

v2026.11.0 is marked ALPHA and needs Rust 1.95 or newer.

- Pure protocol helpers:
  - payer state and signing;
  - operator-side `Request::verify`, `Verified::admit` and `Receipt::issue`;
  - `Close::assemble`;
  - validator-side `Close::check`.
- QMDB-backed validator steps: `Checked::settle` and `Checked::apply`.
- No network layer, no deployed settlement contract, and no benchmark target.

### Published evidence

Blog post "Keep the Change", AWS c8a.4xlarge (16 vCPU), 1M live accounts, 512-recipient pool:

| Active payers | Dealing | Operator prepare | Validator durable vote |
|---|---|---|---|
| 1,000 | 103 KB | 1.15 ms | 14.0 ms |
| 10,000 | 1.03 MB | 12.1 ms | 70.7 ms |
| 100,000 | 10.3 MB | 140 ms | 581 ms |
| 1,000,000 | 103 MB | 1.60 s | 6.14 s |

**Not published:** the operator's sustained acknowledgement throughput, p99 acknowledgement latency under load, and end-to-end payments per second.

## 2. Circle Gateway Nanopayments

### How it works

- **Deposit:**
  - The agent deposits USDC once into the Gateway smart contract, which gives it a unified balance across supported chains.
  - The service is live on 11 EVM chains, including Base.
- **Pay:**
  1. The merchant answers with HTTP 402.
  2. The agent signs an **EIP-3009** authorization for the exact amount, down to $0.000001.
  3. The merchant, or a facilitator, submits the authorization to Nanopayments.
  4. Circle verifies the signature, checks the balance, deducts the amount off-chain immediately, and returns success.
  5. The merchant treats the payment as final and serves the resource.
- **Settle:**
  - Thousands of authorizations are batched and verified inside a **trusted execution environment (TEE)**.
  - The TEE signs one batch transaction; the on-chain contract checks that signature and then updates balances.
- **Trust model:**
  - It is non-custodial in the sense that only the user's key can authorize a payment, so Circle cannot forge one.
  - Correctness and liveness depend on Circle's hosted service, the TEE's integrity, and the on-chain verifier. No public receipt or challenge protocol is described.

### Published evidence

- "Instant verification": merchants can act "within hundreds of milliseconds".
- Unified liquidity moves across chains in "under 500 milliseconds".
- Batches cover "thousands of transactions".
- No reproducible sustained-TPS or p99-under-load result has been published.

## 3. TigerBeetle

### How it works

- **What it is:** a replicated, strongly consistent double-entry ledger. A cluster has six replicas, uses Viewstamped Replication consensus, and keeps a hash-chained append-only log of *prepares*.
- **Batching:**
  - Each prepare is a batch of about 8 thousand transfers. Replication and I/O prefetch are amortized per prepare.
  - Changes from 32 prepares are written to disk together. The checkpoint advances every 1,024 prepares.
- **Execution:**
  - The hot path is a single thread, with static allocation and io_uring.
  - Deterministic execution makes replicas converge. Storage faults are repaired from other replicas.
- **No netting:** every transfer stays individually represented and queryable. TigerBeetle gets its speed from amortization, not compression.
- **Trust model:** a crash- and storage-fault-tolerant replicated database run by one organization. It is not a protocol for parties who don't trust each other: there are no receipts, challenges or on-chain settlement.

### Published evidence

- The architecture document claims "a single core can easily scale to 1mil TPS" with careful engineering. This is a design claim, not a reproducible benchmark.
- `softwaremill/tb-perf` is an open TigerBeetle-vs-PostgreSQL harness with closed-loop and open-loop modes and p50–p99.9 latency output. Its README publishes no headline numbers, and its multi-node cloud mode is unfinished.

## Comparison

| | Commonware Bajillion | Circle Nanopayments | TigerBeetle |
|---|---|---|---|
| Fast path | Operator countersigns the payer's signed cumulative state (one round trip) | Hosted verification of an EIP-3009 authorization against an off-chain balance | Client batch committed through replicated consensus |
| Reduction technique | **Netting**: one row per active account, one entry per (payer, recipient) pair per epoch | **Batching**: thousands of authorizations per on-chain transaction | **Batching**: about 8K transfers per prepare; nothing is netted |
| What reaches the chain or durable store | About 101 B commitment plus certificate per close; full data held by validators off-chain | One TEE-signed batch transaction | Every transfer, durably replicated |
| Who you trust | f+1 validators include at least one honest checker. The operator can't steal, and misbehavior is provable with a receipt | Circle's service and TEE, plus the on-chain verifier | The cluster operator; tolerates crash and storage faults, not malicious participants |
| Finality | Receipt immediately; settlement final when admitted on-chain; challenge window afterwards | "Final" to the merchant at verification; on-chain after the batch lands | Final at commit |
| Maturity | ALPHA library, no deployed product | Live on mainnet, 11 chains | Production database |
| Published throughput | Settlement-stage timings only | Latency claims only | Architecture claim; open harness without published headline results |

### Pros and cons

**Commonware Bajillion**

- **Pros:**
  - The strongest accountability of the three: the operator can't steal and is challengeable with 1.1 KB or less of evidence.
  - Settlement cost grows with *active accounts*, not payments, so repeated payments are essentially free to settle.
  - Payments to a hot recipient from many payers can be processed in parallel.
- **Cons:**
  - ALPHA, with no deployed chain contract.
  - Complex: epochs, challenges and data availability for validators.
  - Every validator retains full account state.
  - Users or watchers must stay online through the challenge window.
  - The operator's acknowledgement throughput has not been published.

**Circle Nanopayments**

- **Pros:**
  - Live today with a simple developer story: x402 plus a signature.
  - Gas-free for the payer.
  - Unified liquidity across chains.
- **Cons:**
  - Trusts Circle and the TEE. There is no public fraud proof: a merchant's "finality" is Circle's promise.
  - No netting is described; every authorization is included in a batch.
  - No published load results.

**TigerBeetle**

- **Pros:**
  - A mature, heavily tested, strongly consistent ledger.
  - Keeps a full audit trail.
  - High single-core efficiency.
- **Cons:**
  - Not a blockchain settlement protocol.
  - Trusts its operator.
  - Settlement cost still grows with payment count, because every transfer is retained.

## Can Bajillion enable millions of TPS on Base?

**Short answer:** plausibly, for netting-friendly workloads, but only in the sense of "millions of off-chain payments per second, each settled through one small Base transaction per epoch". Base itself cannot run millions of transactions per second. No one has yet demonstrated the off-chain half at that rate.

**Base's on-chain ceiling** (Base docs):

- 200 ms blocks.
- A 40,000,000 gas limit per block, so 200,000,000 gas/s at the limit and 40,000,000 gas/s at the fee-market target.
- **Estimate:** a plain ERC-20 transfer costs on the order of 50k gas. That gives about 4,000 TPS at the gas limit and about 800 TPS at the target. One on-chain transfer per payment can't come close to a million per second.

**Why Bajillion changes the equation:**

- What it posts per epoch is constant-size: about 101 B of commitment and certificate plus a 192 B descriptor.
- **Estimate:** one BLS certificate check per close probably costs a few hundred thousand gas. That is a small fraction of one 40M-gas block, so Base blockspace is not the bottleneck.

**The real bottlenecks are off-chain:**

1. **Operator acknowledgement path:**
   - Every request needs a signature check, a Merkle update and a countersignature.
   - **Estimate:** a million requests per second means on the order of a million signature verifications plus a million signatures per second. That probably takes tens of cores, or several operators.
   - This is the number the blog does not publish, and the one this project's controlled benchmark can bound.
2. **Validator close:**
   - Published: 6.14 s for 1M active payers on 16 vCPU.
   - With 1M active payers and, say, a 10 s epoch, each payer would need about 10 payments per epoch to average 1M payments/s. Validators would finish each close inside the epoch.
   - Validator cost grows with distinct active payers and payer–recipient pairs, not with repeat payments.
   - So "millions of TPS" is realistic for repeated-pair workloads (for example, agents paying the same APIs) and much harder for all-unique-pair traffic.
3. **Dealing bandwidth:**
   - 103 MB per close at 1M active payers, sent to every validator.
   - For a 100-validator committee, that is about 10 GB of operator egress per close unless a CDN serves it.
4. **Unresolved protocol and deployment pieces:**
   - A Base settlement contract.
   - BLS12-381 verification on Base (needs the EIP-2537 precompiles; I haven't verified Base support).
   - Challenge-window length.
   - Watcher availability.

**Verdict:**

- The design can put millions of payments per second of *economic activity* behind a trickle of Base transactions, because settlement cost tracks active accounts, not payments.
- Whether one operator can *acknowledge* millions per second is unmeasured.
- The current crate has no network layer or contract, so any "millions of TPS on Base" claim today would be a projection, not a result.

## Sources

- Commonware, "Keep the Change" (Bajillion): <https://commonware.xyz/blogs/clearing.html>
- `commonware-clearing` source at monorepo commit `40723078231ef912d06e98f88583467d8a845585`: <https://github.com/commonwarexyz/monorepo/tree/main/clearing>
- Circle, "A Deep Dive into Circle Nanopayments": <https://www.circle.com/blog/a-deep-dive-into-circle-nanopayments-gas-free-usdc-transfers>
- Circle, "Nanopayments powered by Circle Gateway is now live on mainnet": <https://www.circle.com/blog/nanopayments-powered-by-circle-gateway-is-now-live-on-mainnet>
- TigerBeetle architecture: <https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/ARCHITECTURE.md>
- softwaremill/tb-perf: <https://github.com/softwaremill/tb-perf>
- Base throughput and limits: <https://docs.base.org/base-chain/network-information/throughput-and-limits>
