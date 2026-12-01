//! Partial Bajillion adapter over the store-free helpers of `commonware-clearing`.
//!
//! Covered, with the crate's own functions: the sender's states and signatures
//! (`Request::states`, `States::sign`), the operator's acknowledgement path (`Request::verify`,
//! `Verified::admit`, `State::acknowledge`), the operator's close (`Close::assemble`) and the
//! validator's check (`Close::check`).
//!
//! Not covered: `Checked::settle` and `Proposal::apply` (QMDB balances and payout log),
//! certificates, the ledger, receipts, challenges, deposits and withdrawals. Balances here are a
//! plain vector updated with `Flow::settle`, and the checkpoint's balances root is a placeholder.
//! Results from this adapter are partial native-guarantee results: the operator countersignature
//! and the signed-close check stay on (the crate has no switch for them), so they must not be
//! placed in the normalized-mechanism layer beside the baselines.
//!
//! One close of the harness is one Bajillion epoch. Duplicate, sequence and funds rules are the
//! deployment's admission policy and come from `payments_core`, so decisions match the reference
//! ledger. The payer's authorization is its Bajillion state signature, not the trace signature.

pub mod approval;

use crate::approval::{
    admit_and_countersign, request_matches, verify_request, Approved, Map, SenderState,
};
use commonware_clearing::bajillion::{
    Checkpoint, Close, Epoch, Flow, Matrix, Namespace, Queue, Row, Summary, Withdrawal,
};
use commonware_codec::EncodeSize;
use commonware_cryptography::{
    ed25519::{PrivateKey, PublicKey, Signature},
    sha256::Digest,
    Sha256, Signer,
};
use commonware_parallel::Sequential;
use payments_client::{Client, SignedRequest, FIRST_EPOCH, NAMESPACE_BYTES, OPERATOR_SEED};
use payments_core::ledger::{Decision, Reason};
use payments_core::scenario::Scenario;
use payments_core::strategy::{Admission, ApplyError, Artifact, Strategy};
use payments_core::trace::Payment;
use std::collections::{BTreeMap, HashMap};

type SignedClose = Close<PublicKey, PublicKey, u64>;
/// A signed close with each touched account's flow, as `Close::assemble` returns them.
type Held = (SignedClose, Vec<(PublicKey, Flow<u64>)>);

/// A payer's latest countersigned state in the open epoch.
struct Latest {
    state: SenderState,
    payments: Map,
    signature: Signature,
    /// The operator's countersignature, which a deployment returns to the sender.
    #[allow(dead_code)]
    acknowledgement: Signature,
}

/// Work the adapter did, for reporting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub requests_verified: u64,
    pub states_acknowledged: u64,
    pub closes_checked: u64,
    /// Accepted payments whose Bajillion admission failed. Always zero for a correct adapter.
    pub faults: u64,
}

pub struct BajillionPartial {
    scenario: Scenario,
    namespace: Namespace,
    operator: PrivateKey,
    accounts: Vec<PublicKey>,
    index: HashMap<PublicKey, u32>,
    empty_root: Digest,
    /// One request per trace position, built by the simulated senders before timing.
    requests: Vec<Option<SignedRequest>>,
    cursor: usize,
    admission: Admission,
    epoch: Epoch,
    latest: BTreeMap<u32, Latest>,
    /// Root of each payer's row in the last close.
    previous: HashMap<u32, Digest>,
    pending: usize,
    held: Option<Held>,
    checkpoint: Checkpoint<PublicKey, Sha256, u64>,
    settled: Vec<u64>,
    counters: Counters,
}

fn empty_queue(epoch: Epoch) -> Queue<PublicKey, u64> {
    Queue {
        epoch,
        deposits: Vec::new(),
        required_deposits: 0,
        forced_withdrawals: Vec::new(),
        required_forced_withdrawals: 0,
    }
}

fn genesis() -> Checkpoint<PublicKey, Sha256, u64> {
    Checkpoint {
        // The balances root is a placeholder: no QMDB balances database exists here.
        summary: Summary::genesis::<PublicKey, u64>(Digest::from([0; 32])),
        matrix: Matrix::empty(),
    }
}

impl BajillionPartial {
    /// Builds the adapter and every sender request for `payments`.
    ///
    /// `decisions` are the reference decisions and `batch_size` is the number of accepted
    /// payments per close. A sender extends its payment map only after an accepted payment and
    /// starts a new map after each close, so it must know both. The harness must close exactly
    /// when `batch_size` accepted payments are pending.
    pub fn new(
        scenario: &Scenario,
        payments: &[Payment],
        decisions: &[Decision],
        batch_size: usize,
    ) -> Self {
        assert_eq!(payments.len(), decisions.len(), "one decision per payment");
        assert!(batch_size > 0, "batch size must be positive");
        let namespace = Namespace::new(NAMESPACE_BYTES);
        let mut client = Client::new(scenario, namespace.clone());
        let accounts = client.accounts().to_vec();
        let index = accounts
            .iter()
            .enumerate()
            .map(|(position, account)| (account.clone(), position as u32))
            .collect();
        let empty_root = Map::empty().root::<Sha256>();

        let mut requests = Vec::with_capacity(payments.len());
        let mut pending = 0;
        for (payment, decision) in payments.iter().zip(decisions) {
            let Some(prepared) = client.prepare(payment) else {
                requests.push(None);
                continue;
            };
            requests.push(Some(
                client.record(prepared, *decision == Decision::Accepted),
            ));
            if *decision == Decision::Accepted {
                pending += 1;
                if pending == batch_size {
                    client.roll_epoch();
                    pending = 0;
                }
            }
        }

        let admission = Admission::new(scenario);
        let settled = admission.balances().to_vec();
        Self {
            scenario: scenario.clone(),
            namespace,
            operator: PrivateKey::from_seed(OPERATOR_SEED),
            accounts,
            index,
            empty_root,
            requests,
            cursor: 0,
            admission,
            epoch: FIRST_EPOCH,
            latest: BTreeMap::new(),
            previous: HashMap::new(),
            pending: 0,
            held: None,
            checkpoint: genesis(),
            settled,
            counters: Counters::default(),
        }
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }
}

impl Strategy for BajillionPartial {
    fn name(&self) -> &'static str {
        "bajillion-partial"
    }

    /// The operator's path: verify the sender's state signature, apply the admission policy,
    /// admit the state against the sender's record and countersign it.
    fn submit(&mut self, payment: &Payment) -> Decision {
        let Some(request) = self.requests.get(self.cursor) else {
            return Decision::Rejected(Reason::Malformed);
        };
        self.cursor += 1;
        let epoch = self.epoch;
        let namespace = &self.namespace;
        let counters = &mut self.counters;
        let mut verified = None;
        let prepared = match self.admission.prepare_with(payment, || match request {
            None => Ok(()),
            Some(request) => {
                counters.requests_verified += 1;
                let Some(request_verified) = verify_request(request, namespace, epoch) else {
                    return Err(Reason::InvalidSignature);
                };
                let Some((payer, payee)) = self
                    .accounts
                    .get(payment.payer as usize)
                    .zip(self.accounts.get(payment.payee as usize))
                else {
                    return Err(Reason::Malformed);
                };
                if !request_matches(request, payer, payee, payment.amount) {
                    return Err(Reason::RequestMismatch);
                }
                verified = Some(request_verified);
                Ok(())
            }
        }) {
            Ok(prepared) => prepared,
            Err(decision) => return decision,
        };
        let Some(verified) = verified else {
            self.counters.faults += 1;
            return Decision::Rejected(Reason::Malformed);
        };
        let latest = self.latest.get(&payment.payer);
        let admitted = admit_and_countersign(
            verified,
            latest.map(|latest| (&latest.state, &latest.payments)),
            self.previous
                .get(&payment.payer)
                .unwrap_or(&self.empty_root),
            &self.operator,
            &self.namespace,
        );
        let Some(Approved {
            state,
            payments,
            signature,
            acknowledgement,
        }) = admitted
        else {
            self.counters.faults += 1;
            return Decision::Rejected(Reason::Malformed);
        };
        self.admission.commit_prepared(prepared);
        self.counters.states_acknowledged += 1;
        self.latest.insert(
            payment.payer,
            Latest {
                state,
                payments,
                signature,
                acknowledgement,
            },
        );
        self.pending += 1;
        Decision::Accepted
    }

    fn pending(&self) -> usize {
        self.pending
    }

    /// The operator assembles and signs the close of the open epoch.
    fn close(&mut self) -> Option<Artifact> {
        if self.pending == 0 {
            return None;
        }
        let latest = std::mem::take(&mut self.latest);
        self.previous = latest
            .iter()
            .map(|(payer, latest)| (*payer, latest.state.payments))
            .collect();
        let rows: Vec<Row<PublicKey, u64>> = latest
            .into_iter()
            .map(|(payer, latest)| Row {
                account: self.accounts[payer as usize].clone(),
                payments: latest.payments,
                signature: latest.signature,
            })
            .collect();
        let entries = rows.iter().map(|row| row.payments.iter().len()).sum();
        let (close, flows) = SignedClose::assemble::<Sha256, _>(
            &self.operator,
            &self.namespace,
            &empty_queue(self.epoch),
            rows,
            Vec::<Withdrawal<PublicKey, u64>>::new(),
            0,
            0,
            &Sequential,
        )
        .expect("rows come from admitted states");
        let encoded_len = close.encode_size();
        self.held = Some((close, flows));
        self.epoch += 1;
        self.pending = 0;
        Some(Artifact::Held {
            entries,
            encoded_len,
        })
    }

    /// The validator checks the close against the last checkpoint. Balances are then settled
    /// with `Flow::settle` on a plain vector, standing in for the QMDB settle and apply steps.
    fn apply(&mut self, artifact: &Artifact) -> Result<(), ApplyError> {
        if !matches!(artifact, Artifact::Held { .. }) {
            return Err(ApplyError::WrongArtifact);
        }
        let (close, flows) = self.held.take().ok_or(ApplyError::WrongArtifact)?;
        let epoch = close.epoch();
        // `Close::check` consumes the close and keeps its matrix private, so the matrix the next
        // check needs is rebuilt here. A validator using `Checked::settle` gets it from QMDB.
        let matrix = close.matrix::<Sha256>(&Sequential);
        close
            .check::<Sha256>(
                &self.namespace,
                &self.operator.public_key(),
                &self.checkpoint,
                &empty_queue(epoch),
                &Sequential,
            )
            .map_err(|_| ApplyError::Malformed)?;
        self.counters.closes_checked += 1;

        let mut updates = Vec::with_capacity(flows.len());
        for (account, flow) in &flows {
            let position = *self.index.get(account).ok_or(ApplyError::Malformed)?;
            let settled = flow
                .settle(self.settled[position as usize])
                .map_err(|_| ApplyError::Overdraft(position))?;
            updates.push((position as usize, settled.balance));
        }
        for (position, balance) in updates {
            self.settled[position] = balance;
        }
        self.checkpoint = Checkpoint {
            summary: Summary {
                epoch,
                matrix: matrix.root(),
                ..self.checkpoint.summary
            },
            matrix,
        };
        Ok(())
    }

    fn admitted_balances(&self) -> &[u64] {
        self.admission.balances()
    }

    fn settled_balances(&self) -> &[u64] {
        &self.settled
    }

    fn reset(&mut self) {
        self.admission = Admission::new(&self.scenario);
        self.settled = self.admission.balances().to_vec();
        self.cursor = 0;
        self.epoch = FIRST_EPOCH;
        self.latest.clear();
        self.previous.clear();
        self.pending = 0;
        self.held = None;
        self.checkpoint = genesis();
        self.counters = Counters::default();
    }
}

#[cfg(test)]
mod tests;
