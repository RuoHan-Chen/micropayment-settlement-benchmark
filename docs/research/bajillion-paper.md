# Bajillion paper: reference notes

Status: background reference for future agents. This is the paper that inspired the study. Read it before changing the operator design. Quotes are taken from the paper; the mapping to this repo is our interpretation and is labeled as such.

- **Citation:** Patrick O'Grady and Guru-Vamsi Policharla (Commonware, Inc.). *Bajillion: Cryptographic Clearing for Micropayments.* arXiv:2611.21883v1 [cs.CR], 16 Nov 2026. <https://arxiv.org/abs/2611.21883>
- **Local copy:** [`bajillion-paper-2611.21883v1.pdf`](bajillion-paper-2611.21883v1.pdf), redistributed under the paper's [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) license, unmodified. SHA-256 `1cb863644cbaeab0693ca914135e7b224448bd2f594521c286cb1e55244c2a39`.
- **What the paper is:** a protocol, an ideal functionality (`F_clearing`) and a security proof (Theorem 1). It has no implementation, benchmark, throughput or latency figure. The implementation we measure is Commonware's `commonware-clearing` crate (see [`architecture-primer.md`](architecture-primer.md)), which may differ in detail from the paper.

## Problem and goals

AI agents paying per request could mean "tens or even hundreds of millions of payments per second", each as small as $0.000001. On-chain fees per payment exceed the payment, so the net effect of an epoch is posted instead. The paper's four goals:

1. **Senders never dispute.** Short-lived agents never monitor the chain and are never debited more than they signed.
2. **Immediate finalization.** A posted close is final at once, with no challenge window.
3. **Operator scales with senders.** "The operator is the bottleneck in this system as every single micropayment request flows through it." It must be "parallelized up to the number of senders", even when senders pay the same receiver. **This goal is the research question of this repo's operator engine.**
4. **Guaranteed exit.** Users can always withdraw, even from an unresponsive or malicious operator.

## Protocol in brief (Section 4)

- **Roles:** senders (short-lived agents), receivers (long-lived services that can raise disputes), one untrusted operator, a validity oracle `F_validity` (realized by an honest-majority committee), and a ledger contract holding deposits.
- **Sender state:** per epoch, a payments map `P[A, eid]` of the cumulative amount paid to each receiver. To pay a batch `X = {(B_i, x_i)}`, the sender adds each `x_i` and signs `st = (eid, A, Com(P'), Com(P[A, eid-1]))`, which commits to both the new map and the previous epoch's map.
- **Operator checks**, using only that sender's state: right epoch and account; valid signature; `m >= 1`, `x_i > 0`, distinct receivers; sum of `x_i` at most `live(A) = Bal[A] - sum_B Auth[cur][A][B]`; the previous-epoch commitment matches; and the new commitment equals the old map plus the batch. It then countersigns. The countersignature is the **preconfirmation**: the receiver will be paid or the protocol halts.
- **Close:** the operator sends the settlement matrix `S = Auth[eid]` and each active sender's last countersigned state. `F_validity` checks every sender signature against `S[A]` and the previous matrix, and requires every resulting balance to be non-negative, then posts the balances.
- **Guarantees against a malicious operator:** it can only omit preconfirmed payments. It cannot mint, double spend, debit beyond authorization, or misdirect. A receiver that proves an omission halts the protocol; a halt returns finalized balances and does not restore the omitted payment.
- **Pipelined sends:** a sender can sign two states for the same batch (epochs `eid` and `eid + 1`). The previous-epoch commitment guarantees that at most one can be settled, so retries across an epoch boundary never double charge.
- **Deposits and withdrawals:** via ledger queues (deposits, forced withdrawals) and signed soft withdrawals through the operator. A deposit is spendable only after a close processes it.
- **Censorship:** "Our definition provides no censorship resistance: an operator can block any payment requests", but the operator is non-custodial and cannot block exits.

## Spend rule (Sections 3 and 4.1)

- The conservative rule spends only from finalized balance: incoming transfers become spendable after the close that credits them. The paper notes that making incoming funds usable in the same epoch "make[s] scaling much more challenging", because "an operator must synchronize across all of the threads before approving a transfer request".
- Section 4.1 allows an honest operator to also count funds the current close is certain to credit, synchronizing only periodically. `F_validity` still checks every close, so this changes only which requests are approved.

## Close size and succinct variant (Section 4.1)

- Unlike NOCUST-style commit chains, which record each transfer for both sender and receiver, Bajillion's matrix has **one entry per (sender, receiver) pair, however many payments were made**. That is why requests from different senders are independent.
- The matrix can grow quadratically with accounts. A sketched zk-SNARK variant posts only data linear in active accounts and changes the challenge to "receipts add up to more than the posted credit total". The paper does not formalize it.

## How this repo maps to the paper (our interpretation)

| Paper | This repo |
|---|---|
| Goal 3: operator parallel up to the number of senders | Sender-owned lanes in `payments-engine` (`sender % L`); experiments E2, E4 and E5 in `docs/designs/bajillion-operator-engine.md` |
| Operator checks only the sender's own state | Each lane holds only its senders' state; no locks between lanes |
| Conservative spend rule; synchronization cost of same-epoch credits | `SpendRule::DeferredTwoEpochs`. It is stricter than the paper's rule (after the crediting close): credits for epoch `e` become spendable at `e + 2`, so closing `e` can overlap epoch `e + 1` without stalling lanes. `Immediate` is allowed with one lane only |
| `F_validity` checks the close | Validator stage (`CloseValidator`) |
| One matrix entry per (sender, receiver) | k payments to one receiver in a request are summed into one entry; payment IDs are tracked outside Bajillion |
| Previous-epoch commitment `Com(P[A, eid-1])` | The request's previous root |
| No censorship resistance; single operator | The study measures one honest operator; lanes do not change the trust model |
| Theorem 1 security proof | Not re-checked here. Challenges, halts, deposits, withdrawals and pipelined sends are not exercised by this repo's benchmarks |
