use crate::ledger::{Decision, Reason};
use crate::scenario::Scenario;
use crate::spend::{BalanceBook, TransferError};
use crate::trace::{verifying_keys, Payment};
use ed25519_dalek::{Signature, VerifyingKey};
use std::collections::HashSet;

/// Admission state shared by the strategies: the same base checks, in the same order, for each.
pub struct Admission {
    initial_balance: u64,
    pub(super) balances: Vec<u64>,
    state: AdmissionState,
    keys: Vec<VerifyingKey>,
}

/// Duplicate-id and sequence state shared by engines that keep balances separately.
pub struct AdmissionState {
    accounts: usize,
    next_seq: Vec<u64>,
    seen_ids: HashSet<u64>,
}

struct Prepared<T> {
    payer: usize,
    next_seq: u64,
    transfer: T,
}

pub struct PreparedAdmission {
    prepared: Prepared<(usize, usize, u64, u64)>,
}

pub struct PreparedLaneAdmission {
    prepared: Prepared<crate::spend::Transfer>,
    epoch: Option<u64>,
    payee_is_local: bool,
}

trait TransferBook {
    type Transfer;

    fn prepare(
        &self,
        payer: usize,
        payee: usize,
        amount: u64,
    ) -> Result<Self::Transfer, TransferError>;

    fn commit(&mut self, transfer: Self::Transfer);
}

struct InlineBalances<'a> {
    balances: &'a mut [u64],
}

impl TransferBook for InlineBalances<'_> {
    type Transfer = (usize, usize, u64, u64);

    fn prepare(
        &self,
        payer: usize,
        payee: usize,
        amount: u64,
    ) -> Result<Self::Transfer, TransferError> {
        let debited = self.balances[payer]
            .checked_sub(amount)
            .ok_or(TransferError::InsufficientFunds)?;
        let credited = self.balances[payee]
            .checked_add(amount)
            .ok_or(TransferError::PayeeOverflow)?;
        Ok((payer, payee, debited, credited))
    }

    fn commit(&mut self, (payer, payee, debited, credited): Self::Transfer) {
        self.balances[payer] = debited;
        self.balances[payee] = credited;
    }
}

struct BookBalances<'a> {
    balances: &'a mut BalanceBook,
    epoch: Option<u64>,
    payee_is_local: bool,
}

impl TransferBook for BookBalances<'_> {
    type Transfer = crate::spend::Transfer;

    fn prepare(
        &self,
        payer: usize,
        payee: usize,
        amount: u64,
    ) -> Result<Self::Transfer, TransferError> {
        self.balances
            .prepare_lane_transfer(payer, payee, amount, self.payee_is_local)
    }

    fn commit(&mut self, transfer: Self::Transfer) {
        self.balances
            .commit_lane_transfer(transfer, self.epoch, self.payee_is_local);
    }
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
            state: AdmissionState::new(scenario.accounts),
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

    /// Checks the payer signature of each payment, as a group. Entry `i` is false when payment
    /// `i` names an unknown payer or its signature is invalid.
    ///
    /// The group is first checked with ed25519 batch verification. If that fails, every
    /// signature is checked on its own with `verify_strict`, so one bad signature costs one
    /// extra pass and cannot reject its neighbours.
    pub fn verify_many(&self, payments: &[Payment]) -> Vec<bool> {
        let mut known = Vec::with_capacity(payments.len());
        let mut messages = Vec::with_capacity(payments.len());
        let mut signatures = Vec::with_capacity(payments.len());
        let mut keys = Vec::with_capacity(payments.len());
        for (index, payment) in payments.iter().enumerate() {
            if let Some(key) = self.keys.get(payment.payer as usize) {
                known.push(index);
                messages.push(payment.signing_message());
                signatures.push(Signature::from_bytes(&payment.signature));
                keys.push(*key);
            }
        }
        let mut verified = vec![false; payments.len()];
        let message_refs: Vec<&[u8]> = messages.iter().map(|message| message.as_ref()).collect();
        if ed25519_dalek::verify_batch(&message_refs, &signatures, &keys).is_ok() {
            for index in known {
                verified[index] = true;
            }
        } else {
            for (position, index) in known.into_iter().enumerate() {
                verified[index] = keys[position]
                    .verify_strict(message_refs[position], &signatures[position])
                    .is_ok();
            }
        }
        verified
    }

    /// Like the strategies' admission, but the caller supplies the payer-authorization check.
    /// `authorized` runs at the position of the signature check and only for in-range accounts.
    pub fn admit_with(&mut self, payment: &Payment, authorized: impl FnOnce() -> bool) -> Decision {
        let prepared = match self.prepare_with(payment, || {
            if authorized() {
                Ok(())
            } else {
                Err(Reason::InvalidSignature)
            }
        }) {
            Ok(prepared) => prepared,
            Err(decision) => return decision,
        };
        self.commit_prepared(prepared);
        Decision::Accepted
    }

    pub fn prepare_with(
        &mut self,
        payment: &Payment,
        authorized: impl FnOnce() -> Result<(), Reason>,
    ) -> Result<PreparedAdmission, Decision> {
        let balances = InlineBalances {
            balances: &mut self.balances,
        };
        let prepared = self
            .state
            .prepare_with_transfer_book(payment, authorized, &balances)?;
        Ok(PreparedAdmission { prepared })
    }

    pub fn commit_prepared(&mut self, prepared: PreparedAdmission) {
        let mut balances = InlineBalances {
            balances: &mut self.balances,
        };
        self.state
            .commit_prepared_transfer(prepared.prepared, &mut balances);
    }

    /// Balances after every admitted payment.
    pub fn balances(&self) -> &[u64] {
        &self.balances
    }

    pub fn reset(&mut self) {
        self.balances.fill(self.initial_balance);
        self.state.reset();
    }
}

impl AdmissionState {
    pub fn new(accounts: u32) -> Self {
        let accounts = accounts as usize;
        Self {
            accounts,
            next_seq: vec![0; accounts],
            seen_ids: HashSet::new(),
        }
    }

    /// Admits a payment using the shared balance book while preserving the strategy check order.
    pub fn admit_with_balance_book(
        &mut self,
        payment: &Payment,
        authorized: impl FnOnce() -> bool,
        balances: &mut BalanceBook,
        epoch: Option<u64>,
        payee_is_local: bool,
    ) -> Decision {
        let prepared = match self.prepare_with_balance_book(
            payment,
            || {
                if authorized() {
                    Ok(())
                } else {
                    Err(Reason::InvalidSignature)
                }
            },
            balances,
            epoch,
            payee_is_local,
        ) {
            Ok(prepared) => prepared,
            Err(decision) => return decision,
        };
        self.commit_prepared_with_balance_book(prepared, balances);
        Decision::Accepted
    }

    pub fn prepare_with_balance_book(
        &mut self,
        payment: &Payment,
        authorized: impl FnOnce() -> Result<(), Reason>,
        balances: &mut BalanceBook,
        epoch: Option<u64>,
        payee_is_local: bool,
    ) -> Result<PreparedLaneAdmission, Decision> {
        let book = BookBalances {
            balances,
            epoch,
            payee_is_local,
        };
        let prepared = self.prepare_with_transfer_book(payment, authorized, &book)?;
        Ok(PreparedLaneAdmission {
            prepared,
            epoch,
            payee_is_local,
        })
    }

    pub fn commit_prepared_with_balance_book(
        &mut self,
        prepared: PreparedLaneAdmission,
        balances: &mut BalanceBook,
    ) {
        let PreparedLaneAdmission {
            prepared,
            epoch,
            payee_is_local,
        } = prepared;
        let mut book = BookBalances {
            balances,
            epoch,
            payee_is_local,
        };
        self.commit_prepared_transfer(prepared, &mut book);
    }

    fn prepare_with_transfer_book<B: TransferBook>(
        &mut self,
        payment: &Payment,
        authorized: impl FnOnce() -> Result<(), Reason>,
        balances: &B,
    ) -> Result<Prepared<B::Transfer>, Decision> {
        if !self.seen_ids.insert(payment.id) {
            return Err(Decision::Rejected(Reason::Duplicate));
        }
        let payer = payment.payer as usize;
        let payee = payment.payee as usize;
        if payer >= self.accounts || payee >= self.accounts {
            return Err(Decision::Rejected(Reason::Malformed));
        }
        if let Err(reason) = authorized() {
            return Err(Decision::Rejected(reason));
        }
        if payer == payee || payment.amount == 0 {
            return Err(Decision::Rejected(Reason::Malformed));
        }
        if payment.seq != self.next_seq[payer] {
            return Err(Decision::Rejected(Reason::OutOfOrder));
        }
        let transfer = match balances.prepare(payer, payee, payment.amount) {
            Ok(transfer) => transfer,
            Err(TransferError::InsufficientFunds) => {
                return Err(Decision::Rejected(Reason::InsufficientFunds))
            }
            Err(TransferError::PayeeOverflow) => return Err(Decision::Rejected(Reason::Malformed)),
        };
        let Some(next_seq) = self.next_seq[payer].checked_add(1) else {
            return Err(Decision::Rejected(Reason::Malformed));
        };
        Ok(Prepared {
            payer,
            next_seq,
            transfer,
        })
    }

    fn commit_prepared_transfer<B: TransferBook>(
        &mut self,
        prepared: Prepared<B::Transfer>,
        balances: &mut B,
    ) {
        balances.commit(prepared.transfer);
        self.next_seq[prepared.payer] = prepared.next_seq;
    }

    fn reset(&mut self) {
        self.next_seq.fill(0);
        self.seen_ids.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::TraceGenerator;
    use crate::strategy;

    fn scenario() -> Scenario {
        let mut scenario = Scenario::new(11, 300);
        scenario.accounts = 20;
        scenario
    }

    #[test]
    fn a_forged_signature_fails_alone_in_a_verified_group() {
        let scenario = scenario();
        let mut payments: Vec<Payment> = TraceGenerator::new(&scenario).take(40).collect();
        payments[7].signature[3] ^= 1;
        payments[21].payer = scenario.accounts;
        let verified = Admission::new(&scenario).verify_many(&payments);
        for (index, verified) in verified.iter().enumerate() {
            assert_eq!(*verified, index != 7 && index != 21, "payment {index}");
        }
    }

    #[test]
    fn grouped_verification_gives_the_decisions_of_per_payment_submission() {
        let scenario = scenario();
        let mut payments: Vec<Payment> = TraceGenerator::new(&scenario).collect();
        payments[5].signature[0] ^= 1;
        for (mut single, mut grouped) in strategy::all(&scenario)
            .into_iter()
            .zip(strategy::all(&scenario))
        {
            for group in payments.chunks(16) {
                let verified = grouped.verify_many(group).unwrap();
                for (payment, verified) in group.iter().zip(verified) {
                    assert_eq!(
                        grouped.submit_verified(payment, verified),
                        single.submit(payment),
                        "{}",
                        single.name()
                    );
                }
            }
            assert_eq!(grouped.admitted_balances(), single.admitted_balances());
        }
    }

    /// Known limit of the grouped path: a payer who adds a low-order point to `R` gets a
    /// signature that `verify_strict` always rejects but batch verification accepts about half
    /// the time. Grouped verification is therefore not decision-equivalent on adversarial input.
    #[test]
    fn grouped_verification_can_accept_a_signature_the_per_payment_path_rejects() {
        use curve25519_dalek::constants::{ED25519_BASEPOINT_POINT, EIGHT_TORSION};
        use curve25519_dalek::scalar::Scalar;
        use sha2::{Digest, Sha512};

        let scenario = scenario();
        let mut payment = TraceGenerator::new(&scenario).next().unwrap();
        let key = &crate::trace::derive_signing_keys(&scenario)[payment.payer as usize];
        let message = payment.signing_message();
        let nonce = Scalar::from(7u64);
        let commitment = (ED25519_BASEPOINT_POINT * nonce + EIGHT_TORSION[4]).compress();
        let challenge = Scalar::from_hash(
            Sha512::new()
                .chain_update(commitment.as_bytes())
                .chain_update(key.verifying_key().as_bytes())
                .chain_update(message),
        );
        let response = nonce + challenge * key.to_scalar();
        payment.signature[..32].copy_from_slice(commitment.as_bytes());
        payment.signature[32..].copy_from_slice(response.as_bytes());

        let mut single = Admission::new(&scenario);
        assert_eq!(
            single.admit(&payment),
            Decision::Rejected(Reason::InvalidSignature)
        );
        let grouped = Admission::new(&scenario);
        let accepted = (0..64).any(|_| grouped.verify_many(std::slice::from_ref(&payment))[0]);
        assert!(accepted, "batch verification never accepted the signature");
    }
}
