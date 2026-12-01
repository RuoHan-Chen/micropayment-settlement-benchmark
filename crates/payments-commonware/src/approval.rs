use commonware_clearing::bajillion::{
    Admission as Admitted, Amounts, Epoch, Namespace, Request, State, Verified,
};
use commonware_cryptography::{
    ed25519::{PrivateKey, PublicKey, Signature},
    sha256::Digest,
    Sha256,
};
pub use payments_client::{FIRST_EPOCH, NAMESPACE_BYTES, OPERATOR_SEED};

pub type Map = Amounts<PublicKey, u64>;
pub type SenderState = State<PublicKey, Digest>;
pub type SignedRequest = Request<PublicKey, Digest, u64>;

pub struct Approved {
    pub state: SenderState,
    pub payments: Map,
    pub signature: Signature,
    pub acknowledgement: Signature,
}

pub fn verify_request<'a>(
    request: &'a SignedRequest,
    namespace: &Namespace,
    epoch: Epoch,
) -> Option<Verified<'a, PublicKey, Digest, u64>> {
    request.verify::<Sha256>(namespace, epoch).ok()
}

pub fn request_matches(
    request: &SignedRequest,
    payer: &PublicKey,
    payee: &PublicKey,
    amount: u64,
) -> bool {
    if &request.account != payer || request.batch.len() != 1 {
        return false;
    }
    request
        .batch
        .iter()
        .next()
        .is_some_and(|(account, value)| account == payee && value == amount)
}

#[allow(clippy::type_complexity)]
pub fn admit_and_countersign(
    verified: Verified<'_, PublicKey, Digest, u64>,
    latest: Option<(&SenderState, &Map)>,
    previous: &Digest,
    operator: &PrivateKey,
    namespace: &Namespace,
) -> Option<Approved> {
    let Admitted::New {
        state,
        payments,
        signature,
    } = verified.admit::<Sha256>(latest, previous).ok()?
    else {
        return None;
    };
    let acknowledgement = state.acknowledge(operator, namespace);

    Some(Approved {
        state,
        payments,
        signature,
        acknowledgement,
    })
}
