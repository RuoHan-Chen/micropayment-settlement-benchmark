use crate::{Authorizer, CloseValidator, Settler};
use commonware_clearing::bajillion::{Namespace, Row};
use commonware_cryptography::{
    ed25519::{PrivateKey, PublicKey},
    sha256::Digest,
    Sha256, Signer,
};
use payments_commonware::approval::{
    admit_and_countersign, assemble_close, check_close, checkpoint_after_close, genesis_checkpoint,
    request_matches, verify_request, CloseCheckpoint, Map, SenderState, SignedClose, SignedRequest,
    FIRST_EPOCH, NAMESPACE_BYTES, OPERATOR_SEED,
};
use payments_core::{
    ledger::{Decision, Reason},
    trace::Payment,
};

#[derive(Default)]
pub struct BajillionSenderState {
    latest: Option<(
        SenderState,
        Map,
        commonware_cryptography::ed25519::Signature,
    )>,
    previous: Option<Digest>,
}

pub struct BajillionAuthorizer {
    namespace: Namespace,
    operator: PrivateKey,
    empty_root: Digest,
    accounts: Vec<PublicKey>,
}

impl BajillionAuthorizer {
    pub fn new(accounts: Vec<PublicKey>) -> Self {
        Self {
            namespace: Namespace::new(NAMESPACE_BYTES),
            operator: PrivateKey::from_seed(OPERATOR_SEED),
            empty_root: Map::empty().root::<Sha256>(),
            accounts,
        }
    }
}

impl Authorizer for BajillionAuthorizer {
    type Request = Option<SignedRequest>;
    type SenderState = BajillionSenderState;
    type Handoff = Row<PublicKey, u64>;

    fn authorize(
        &self,
        request: &Self::Request,
        payment: &Payment,
        epoch: u64,
        sender: &mut Self::SenderState,
        admit: &mut dyn FnMut(&mut dyn FnMut() -> Result<(), Reason>) -> Decision,
    ) -> Decision {
        let Some(request) = request.as_ref() else {
            let decision = {
                let mut unverified = || Ok(());
                admit(&mut unverified)
            };
            return if decision == Decision::Accepted {
                Decision::Rejected(Reason::Malformed)
            } else {
                decision
            };
        };

        let mut verified = None;
        let decision = {
            let mut verify = || {
                let Some(request_verified) =
                    verify_request(request, &self.namespace, FIRST_EPOCH + epoch)
                else {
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
            };
            admit(&mut verify)
        };
        if decision != Decision::Accepted {
            return decision;
        }
        let Some(verified) = verified else {
            return Decision::Rejected(Reason::Malformed);
        };
        let latest = sender
            .latest
            .as_ref()
            .map(|(state, payments, _)| (state, payments));
        let approved = admit_and_countersign(
            verified,
            latest,
            sender.previous.as_ref().unwrap_or(&self.empty_root),
            &self.operator,
            &self.namespace,
        );
        let Some(approved) = approved else {
            return Decision::Rejected(Reason::Malformed);
        };
        sender.latest = Some((approved.state, approved.payments, approved.signature));
        Decision::Accepted
    }

    fn handoff(&self, _account: u32, sender: &Self::SenderState) -> Option<Self::Handoff> {
        sender
            .latest
            .as_ref()
            .map(|(state, payments, signature)| Row {
                account: state.account.clone(),
                payments: payments.clone(),
                signature: signature.clone(),
            })
    }

    fn handoff_credit_total(&self, handoff: &Self::Handoff) -> u128 {
        handoff
            .payments
            .iter()
            .map(|(_, amount)| u128::from(amount))
            .sum()
    }

    fn roll_epoch(&self, sender: &mut Self::SenderState) {
        sender.previous = sender.latest.take().map(|(state, _, _)| state.payments);
    }

    fn verification_count(&self, request: &Self::Request, callback_calls: u64) -> u64 {
        if request.is_some() {
            callback_calls
        } else {
            0
        }
    }
}

#[derive(Clone)]
pub struct BajillionClose {
    pub epoch: u64,
    pub signed_close: SignedClose,
    pub previous_checkpoint: CloseCheckpoint,
}

pub struct BajillionSettler {
    namespace: Namespace,
    operator: PrivateKey,
    checkpoint: CloseCheckpoint,
}

impl BajillionSettler {
    pub fn new() -> Self {
        Self {
            namespace: Namespace::new(NAMESPACE_BYTES),
            operator: PrivateKey::from_seed(OPERATOR_SEED),
            checkpoint: genesis_checkpoint(),
        }
    }
}

impl Default for BajillionSettler {
    fn default() -> Self {
        Self::new()
    }
}

impl Settler<Row<PublicKey, u64>> for BajillionSettler {
    type Close = BajillionClose;

    fn settle(&mut self, epoch: u64, handoffs: Vec<(u32, Row<PublicKey, u64>)>) -> Self::Close {
        let rows = handoffs.into_iter().map(|(_, row)| row).collect();
        let signed_epoch = FIRST_EPOCH + epoch;
        let assembled = assemble_close(signed_epoch, rows, &self.operator, &self.namespace)
            .expect("settlement handoffs are admitted sender rows");
        let previous_checkpoint = self.checkpoint.clone();
        self.checkpoint = checkpoint_after_close(&assembled.close, &previous_checkpoint);
        BajillionClose {
            epoch,
            signed_close: assembled.close,
            previous_checkpoint,
        }
    }
}

pub struct BajillionValidator {
    namespace: Namespace,
    operator: PublicKey,
}

impl BajillionValidator {
    pub fn new() -> Self {
        Self {
            namespace: Namespace::new(NAMESPACE_BYTES),
            operator: PrivateKey::from_seed(OPERATOR_SEED).public_key(),
        }
    }
}

impl Default for BajillionValidator {
    fn default() -> Self {
        Self::new()
    }
}

impl CloseValidator<BajillionClose> for BajillionValidator {
    fn validate(&self, close: &BajillionClose) -> bool {
        check_close(
            &close.signed_close,
            &self.namespace,
            &self.operator,
            &close.previous_checkpoint,
        )
        .is_some()
    }
}
