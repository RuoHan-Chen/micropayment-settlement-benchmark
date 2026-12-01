use commonware_clearing::bajillion::{
    Admission as Admitted, Amounts, AssemblyError, Checkpoint, Close, Epoch, Flow, Matrix,
    Namespace, Queue, Request, Row, State, Summary, Verified, Withdrawal,
};
use commonware_cryptography::{
    ed25519::{PrivateKey, PublicKey, Signature},
    sha256::Digest,
    Sha256,
};
use commonware_parallel::Sequential;
pub use payments_client::{FIRST_EPOCH, NAMESPACE_BYTES, OPERATOR_SEED};

pub type Map = Amounts<PublicKey, u64>;
pub type SenderState = State<PublicKey, Digest>;
pub type SignedRequest = Request<PublicKey, Digest, u64>;
pub type SignedClose = Close<PublicKey, PublicKey, u64>;
pub type CloseCheckpoint = Checkpoint<PublicKey, Sha256, u64>;

pub struct AssembledClose {
    pub close: SignedClose,
    pub flows: Vec<(PublicKey, Flow<u64>)>,
}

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

pub fn assemble_close(
    epoch: Epoch,
    rows: Vec<Row<PublicKey, u64>>,
    operator: &PrivateKey,
    namespace: &Namespace,
) -> Result<AssembledClose, AssemblyError> {
    let (close, flows) = SignedClose::assemble::<Sha256, _>(
        operator,
        namespace,
        &empty_queue(epoch),
        rows,
        Vec::<Withdrawal<PublicKey, u64>>::new(),
        0,
        0,
        &Sequential,
    )?;
    Ok(AssembledClose { close, flows })
}

pub fn check_close(
    close: &SignedClose,
    namespace: &Namespace,
    operator: &PublicKey,
    parent: &CloseCheckpoint,
) -> Option<CloseCheckpoint> {
    let epoch = close.epoch();
    close
        .clone()
        .check::<Sha256>(
            namespace,
            operator,
            parent,
            &empty_queue(epoch),
            &Sequential,
        )
        .ok()?;
    Some(checkpoint_after_close(close, parent))
}

pub fn checkpoint_after_close(close: &SignedClose, parent: &CloseCheckpoint) -> CloseCheckpoint {
    let matrix = close.matrix::<Sha256>(&Sequential);
    CloseCheckpoint {
        summary: Summary {
            epoch: close.epoch(),
            matrix: matrix.root(),
            ..parent.summary
        },
        matrix,
    }
}

pub fn genesis_checkpoint() -> CloseCheckpoint {
    Checkpoint {
        // The balances root is a placeholder: this adapter has no QMDB balances database.
        summary: Summary::genesis::<PublicKey, u64>(Digest::from([0; 32])),
        matrix: Matrix::empty(),
    }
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
