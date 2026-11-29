use crate::ledger::{Decision, Reason};
use crate::scenario::Scenario;
use crate::trace::{verifying_keys, Payment};
use ed25519_dalek::{Signature, VerifyingKey};
use std::collections::HashSet;

/// Admission state shared by the strategies: the same base checks, in the same order, for each.
pub struct Admission {
    initial_balance: u64,
    pub(super) balances: Vec<u64>,
    next_seq: Vec<u64>,
    seen_ids: HashSet<u64>,
    keys: Vec<VerifyingKey>,
}

impl Admission {
    pub fn new(scenario: &Scenario) -> Self {
        scenario
            .validate()
            .expect("scenario must be valid before creating a strategy");
        let accounts = scenario.accounts as usize;
        Self {
            initial_balance: scenario.initial_balance,
            balances: vec![scenario.initial_balance; accounts],
            next_seq: vec![0; accounts],
            seen_ids: HashSet::new(),
            keys: verifying_keys(scenario),
        }
    }

    /// Checks one payment and, when accepted, moves the amount so later payments can spend it.
    pub(super) fn admit(&mut self, payment: &Payment) -> Decision {
        let signature = Signature::from_bytes(&payment.signature);
        let key = self.keys.get(payment.payer as usize).copied();
        self.admit_with(payment, || {
            key.is_some_and(|key| {
                key.verify_strict(&payment.signing_message(), &signature)
                    .is_ok()
            })
        })
    }

    /// Like the strategies' admission, but the caller supplies the payer-authorization check.
    /// `authorized` runs at the position of the signature check and only for in-range accounts.
    pub fn admit_with(&mut self, payment: &Payment, authorized: impl FnOnce() -> bool) -> Decision {
        if !self.seen_ids.insert(payment.id) {
            return Decision::Rejected(Reason::Duplicate);
        }
        let payer = payment.payer as usize;
        let payee = payment.payee as usize;
        if payer >= self.balances.len() || payee >= self.balances.len() {
            return Decision::Rejected(Reason::Malformed);
        }
        if !authorized() {
            return Decision::Rejected(Reason::InvalidSignature);
        }
        if payer == payee || payment.amount == 0 {
            return Decision::Rejected(Reason::Malformed);
        }
        if payment.seq != self.next_seq[payer] {
            return Decision::Rejected(Reason::OutOfOrder);
        }
        let Some(debited) = self.balances[payer].checked_sub(payment.amount) else {
            return Decision::Rejected(Reason::InsufficientFunds);
        };
        let Some(credited) = self.balances[payee].checked_add(payment.amount) else {
            return Decision::Rejected(Reason::Malformed);
        };
        let Some(next_seq) = self.next_seq[payer].checked_add(1) else {
            return Decision::Rejected(Reason::Malformed);
        };
        self.balances[payer] = debited;
        self.balances[payee] = credited;
        self.next_seq[payer] = next_seq;
        Decision::Accepted
    }

    /// Balances after every admitted payment.
    pub fn balances(&self) -> &[u64] {
        &self.balances
    }

    pub fn reset(&mut self) {
        self.balances.fill(self.initial_balance);
        self.next_seq.fill(0);
        self.seen_ids.clear();
    }
}
