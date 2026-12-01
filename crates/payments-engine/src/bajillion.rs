use crate::Authorizer;
use commonware_clearing::bajillion::Namespace;
use commonware_cryptography::{
    ed25519::{PrivateKey, PublicKey},
    sha256::Digest,
    Sha256, Signer,
};
use payments_commonware::approval::{
    admit_and_countersign, request_matches, verify_request, Map, SenderState, SignedRequest,
    FIRST_EPOCH, NAMESPACE_BYTES, OPERATOR_SEED,
};
use payments_core::{
    ledger::{Decision, Reason},
    trace::Payment,
};

#[derive(Default)]
pub struct BajillionSenderState {
    latest: Option<(SenderState, Map)>,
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
            .map(|(state, payments)| (state, payments));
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
        sender.latest = Some((approved.state, approved.payments));
        Decision::Accepted
    }

    fn roll_epoch(&self, sender: &mut Self::SenderState) {
        sender.previous = sender.latest.take().map(|(state, _)| state.payments);
    }

    fn verification_count(&self, request: &Self::Request, callback_calls: u64) -> u64 {
        if request.is_some() {
            callback_calls
        } else {
            0
        }
    }
}
