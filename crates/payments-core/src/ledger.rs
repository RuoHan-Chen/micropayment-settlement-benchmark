use crate::scenario::Scenario;
use crate::spend::{BalanceBook, TransferError};
use crate::trace::{verifying_keys, Payment};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Duplicate,
    InvalidSignature,
    RequestMismatch,
    OutOfOrder,
    InsufficientFunds,
    Malformed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum Decision {
    Accepted,
    Rejected(Reason),
}

/// Applies payments in trace order with spendability determined by the scenario's rule.
pub struct ReferenceLedger {
    balances: BalanceBook,
    next_seq: Vec<u64>,
    seen_ids: HashSet<u64>,
    verifying_keys: Vec<VerifyingKey>,
    scenario: Scenario,
    position: u64,
}

impl ReferenceLedger {
    pub fn new(scenario: &Scenario) -> Self {
        scenario
            .validate()
            .expect("scenario must be valid before creating a ledger");
        Self {
            balances: BalanceBook::new(
                scenario.accounts,
                scenario.initial_balance,
                scenario.spend_rule,
            ),
            next_seq: vec![0; scenario.accounts as usize],
            seen_ids: HashSet::new(),
            verifying_keys: verifying_keys(scenario),
            scenario: scenario.clone(),
            position: 0,
        }
    }

    pub fn apply(&mut self, payment: &Payment) -> Decision {
        let position = self.position;
        self.position = self
            .position
            .checked_add(1)
            .expect("ledger position overflowed u64");
        let epoch = self.scenario.epoch_of(position);
        self.balances.advance_to_epoch(epoch);

        if !self.seen_ids.insert(payment.id) {
            return Decision::Rejected(Reason::Duplicate);
        }

        let payer = payment.payer as usize;
        let payee = payment.payee as usize;
        if payer >= self.balances.balances().len() || payee >= self.balances.balances().len() {
            return Decision::Rejected(Reason::Malformed);
        }
        let signature = Signature::from_bytes(&payment.signature);
        if self.verifying_keys[payer]
            .verify_strict(&payment.signing_message(), &signature)
            .is_err()
        {
            return Decision::Rejected(Reason::InvalidSignature);
        }
        if payer == payee || payment.amount == 0 {
            return Decision::Rejected(Reason::Malformed);
        }
        if payment.seq != self.next_seq[payer] {
            return Decision::Rejected(Reason::OutOfOrder);
        }
        let transfer = match self.balances.prepare_transfer(payer, payee, payment.amount) {
            Ok(transfer) => transfer,
            Err(TransferError::InsufficientFunds) => {
                return Decision::Rejected(Reason::InsufficientFunds)
            }
            Err(TransferError::PayeeOverflow) => return Decision::Rejected(Reason::Malformed),
        };
        let Some(next_seq) = self.next_seq[payer].checked_add(1) else {
            return Decision::Rejected(Reason::Malformed);
        };

        self.balances.commit_transfer(transfer, epoch);
        self.next_seq[payer] = next_seq;
        Decision::Accepted
    }

    pub fn state_hash(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        for balance in self.balances.balances() {
            hasher.update(balance.to_le_bytes());
        }
        hasher.finalize().into()
    }

    pub fn balances(&self) -> &[u64] {
        self.balances.balances()
    }

    pub fn spendable(&self, account: usize) -> u64 {
        self.balances.spendable(account)
    }
}
