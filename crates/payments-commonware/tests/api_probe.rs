//! Feasibility probe for Open Questions 1–2 in
//! `docs/designs/bajillion-operator-engine.md`.
//!
//! `types_cross_threads` checks thread-safety bounds and the borrowed `Verified` lifetime.
//! `lanes_produce_the_same_close` moves signed requests through real lane threads and compares
//! their checked closes. `one_state_covers_k_payments` compares sequential single-payment
//! requests with one aggregated request and exercises multi-receiver batches.

use commonware_clearing::bajillion::{
    Admission, Amounts, AmountsError, Checkpoint, Close, Epoch, Flow, Matrix, Namespace, Queue,
    Request, RequestError, Row, Signatures, State, States, Summary, Verified, Withdrawal,
};
use commonware_codec::Encode;
use commonware_cryptography::{
    ed25519::{PrivateKey, PublicKey, Signature},
    sha256::Digest,
    Sha256, Signer,
};
use commonware_parallel::Sequential;
use std::{
    collections::HashMap,
    sync::{mpsc::sync_channel, Arc},
    thread,
};

type Map = Amounts<PublicKey, u64>;
type SignedRequest = Request<PublicKey, Digest, u64>;
type SenderState = State<PublicKey, Digest>;
type SignedClose = Close<PublicKey, PublicKey, u64>;

const NAMESPACE: &[u8] = b"_PAYMENTS_OPERATOR_API_PROBE";
const FIRST_EPOCH: Epoch = 1;

fn send<T: Send>() {}

fn sync<T: Sync>() {}

fn static_type<T: 'static>() {}

fn assert_verified_send<'a>(_: Option<Verified<'a, PublicKey, Digest, u64>>) {
    send::<Verified<'a, PublicKey, Digest, u64>>();
}

// Verified borrows its Request, so verify and admit stay in that request's thread and scope;
// lanes move the owned Request through the channel, not the borrow.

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
        summary: Summary::genesis::<PublicKey, u64>(Digest::from([0; 32])),
        matrix: Matrix::empty(),
    }
}

fn assert_types_cross_threads() {
    macro_rules! assert_send_sync_static {
        ($($type:ty),+ $(,)?) => {
            $(
                send::<$type>();
                sync::<$type>();
                static_type::<$type>();
            )+
        };
    }

    assert_send_sync_static!(
        SignedRequest,
        States<PublicKey, Digest, u64>,
        SenderState,
        Signatures<PublicKey>,
        Map,
        Admission<PublicKey, Digest, u64>,
        Row<PublicKey, u64>,
        SignedClose,
        Flow<u64>,
        Checkpoint<PublicKey, Sha256, u64>,
        Matrix<PublicKey, Sha256, u64>,
        Summary<Sha256>,
        Queue<PublicKey, u64>,
        Namespace,
        RequestError,
        PublicKey,
        PrivateKey,
        Signature,
        Digest,
        Sequential,
    );
    assert_verified_send(None);
    println!(
        "types_cross_threads: all owned protocol types are Send + Sync + 'static; \
         Verified<'a, ..> is Send"
    );
}

#[test]
fn types_cross_threads() {
    assert_types_cross_threads();
}

fn close_for_rows(
    rows: Vec<Row<PublicKey, u64>>,
    operator: &PrivateKey,
    namespace: &Namespace,
) -> SignedClose {
    SignedClose::assemble::<Sha256, _>(
        operator,
        namespace,
        &empty_queue(FIRST_EPOCH),
        rows,
        Vec::<Withdrawal<PublicKey, u64>>::new(),
        0,
        0,
        &Sequential,
    )
    .expect("admitted rows assemble")
    .0
}

fn run_lanes(lanes: usize) -> (Vec<u8>, usize, usize) {
    const SENDERS: usize = 64;
    const PAYMENTS: usize = 2_000;
    const SEED: u64 = 11;

    let sender_keys: Vec<PrivateKey> = (0..SENDERS as u64).map(PrivateKey::from_seed).collect();
    let sender_accounts: Vec<PublicKey> = sender_keys.iter().map(|key| key.public_key()).collect();
    let namespace = Arc::new(Namespace::new(NAMESPACE));
    let operator = Arc::new(PrivateKey::from_seed(u64::MAX));
    let operator_public = Arc::new(operator.public_key());
    let empty_root = Map::empty().root::<Sha256>();

    let mut latest = HashMap::<usize, (SenderState, Map)>::new();
    let mut requests = Vec::with_capacity(PAYMENTS);
    for payment in 0..PAYMENTS {
        let sender_index = (payment * 17 + SEED as usize) % SENDERS;
        let offset = 1 + ((payment * 7 + sender_index) % (SENDERS - 1));
        let receiver_index = (sender_index + offset) % SENDERS;
        let batch = Map::new([(sender_accounts[receiver_index].clone(), 1)]).unwrap();
        let states = Request::states::<Sha256>(
            FIRST_EPOCH,
            sender_accounts[sender_index].clone(),
            batch,
            latest
                .get(&sender_index)
                .map(|(state, payments)| (state, payments)),
            &empty_root,
        )
        .unwrap();
        let request = states.sign(&sender_keys[sender_index], &namespace);
        latest.insert(sender_index, (states.current, states.payments));
        requests.push((sender_index, request));
    }

    let mut senders = Vec::with_capacity(lanes);
    let mut workers = Vec::with_capacity(lanes);
    for _ in 0..lanes {
        let (tx, rx) = sync_channel::<(usize, SignedRequest)>(128);
        senders.push(tx);
        let namespace = Arc::clone(&namespace);
        let operator = Arc::clone(&operator);
        let operator_public = Arc::clone(&operator_public);
        workers.push(thread::spawn(move || {
            let mut latest = HashMap::<usize, (SenderState, Map, Signature)>::new();
            while let Ok((sender_index, request)) = rx.recv() {
                let verified = request
                    .verify::<Sha256>(namespace.as_ref(), FIRST_EPOCH)
                    .expect("request signature verifies");
                let latest_for_sender = latest
                    .get(&sender_index)
                    .map(|(state, payments, _)| (state, payments));
                let Admission::New {
                    state,
                    payments,
                    signature,
                } = verified
                    .admit::<Sha256>(latest_for_sender, &empty_root)
                    .expect("request extends the sender state")
                else {
                    panic!("each request is new");
                };
                let acknowledgement = state.acknowledge(operator.as_ref(), namespace.as_ref());
                assert!(state.verify_acknowledgement(
                    namespace.as_ref(),
                    operator_public.as_ref(),
                    &acknowledgement
                ));
                latest.insert(sender_index, (state, payments, signature));
            }
            latest
                .into_values()
                .map(|(state, payments, signature)| Row {
                    account: state.account,
                    payments,
                    signature,
                })
                .collect::<Vec<_>>()
        }));
    }

    for (sender_index, request) in requests {
        senders[sender_index % lanes]
            .send((sender_index, request))
            .expect("lane remains open");
    }
    drop(senders);

    let rows: Vec<Row<PublicKey, u64>> = workers
        .into_iter()
        .flat_map(|worker| worker.join().expect("lane joins"))
        .collect();
    let close = close_for_rows(rows, operator.as_ref(), namespace.as_ref());
    let row_count = close.rows().len();
    let entry_count = close.rows().iter().map(|row| row.payments.len()).sum();
    let encoded = close.encode();
    close
        .check::<Sha256>(
            namespace.as_ref(),
            operator_public.as_ref(),
            &genesis(),
            &empty_queue(FIRST_EPOCH),
            &Sequential,
        )
        .expect("close passes the genesis check");
    println!(
        "lanes={lanes} rows={row_count} entries={entry_count} encoded_bytes={}",
        encoded.len()
    );
    (encoded.to_vec(), row_count, entry_count)
}

#[test]
fn lanes_produce_the_same_close() {
    let (one_lane, one_rows, one_entries) = run_lanes(1);
    let (four_lanes, four_rows, four_entries) = run_lanes(4);
    assert_eq!(one_rows, 64);
    assert_eq!(one_rows, four_rows);
    assert_eq!(one_entries, four_entries);
    assert_eq!(one_lane, four_lanes);
    println!("lanes_produce_the_same_close: L=1 and L=4 closes are byte-identical");
}

fn approve_request(
    request: SignedRequest,
    latest: Option<(&SenderState, &Map)>,
    previous: &Digest,
    operator: &PrivateKey,
    namespace: &Namespace,
) -> (SenderState, Map, Signature, Signature) {
    let verified = request
        .verify::<Sha256>(namespace, FIRST_EPOCH)
        .expect("sender state signature verifies");
    let Admission::New {
        state,
        payments,
        signature,
    } = verified
        .admit::<Sha256>(latest, previous)
        .expect("request is admissible")
    else {
        panic!("request is new");
    };
    let acknowledgement = state.acknowledge(operator, namespace);
    (state, payments, signature, acknowledgement)
}

fn assert_close_checks(
    state: &SenderState,
    payments: &Map,
    signature: &Signature,
    operator: &PrivateKey,
    namespace: &Namespace,
) {
    let row = Row {
        account: state.account.clone(),
        payments: payments.clone(),
        signature: signature.clone(),
    };
    let (close, _) = SignedClose::assemble::<Sha256, _>(
        operator,
        namespace,
        &empty_queue(state.epoch),
        [row],
        Vec::<Withdrawal<PublicKey, u64>>::new(),
        0,
        0,
        &Sequential,
    )
    .expect("row assembles");
    close
        .check::<Sha256>(
            namespace,
            &operator.public_key(),
            &genesis(),
            &empty_queue(state.epoch),
            &Sequential,
        )
        .expect("close passes the genesis check");
}

#[test]
fn one_state_covers_k_payments() {
    const AMOUNT: u64 = 3;
    let sender = PrivateKey::from_seed(1);
    let sender_public = sender.public_key();
    let receiver = PrivateKey::from_seed(2).public_key();
    let operator = PrivateKey::from_seed(u64::MAX);
    let namespace = Namespace::new(NAMESPACE);
    let empty_root = Map::empty().root::<Sha256>();

    assert!(matches!(
        Map::new([(receiver.clone(), AMOUNT), (receiver.clone(), AMOUNT + 1)]),
        Err(AmountsError::Duplicate)
    ));
    println!("Amounts::new duplicate receiver: Err(AmountsError::Duplicate)");

    for k in [1_u64, 4, 16, 64] {
        let mut path_a: Option<(SenderState, Map, Signature, Signature)> = None;
        for _ in 0..k {
            let batch = Map::new([(receiver.clone(), AMOUNT)]).unwrap();
            let states = Request::states::<Sha256>(
                FIRST_EPOCH,
                sender_public.clone(),
                batch,
                path_a
                    .as_ref()
                    .map(|(state, payments, _, _)| (state, payments)),
                &empty_root,
            )
            .unwrap();
            let request = states.sign(&sender, &namespace);
            path_a = Some(approve_request(
                request,
                path_a
                    .as_ref()
                    .map(|(state, payments, _, _)| (state, payments)),
                &empty_root,
                &operator,
                &namespace,
            ));
        }
        let (state_a, payments_a, signature_a, _) = path_a.unwrap();
        let batch_b = Map::new([(receiver.clone(), k * AMOUNT)]).unwrap();
        let states_b = Request::states::<Sha256>(
            FIRST_EPOCH,
            sender_public.clone(),
            batch_b,
            None,
            &empty_root,
        )
        .unwrap();
        let request_b = states_b.sign(&sender, &namespace);
        let (state_b, payments_b, signature_b, acknowledgement_b) =
            approve_request(request_b, None, &empty_root, &operator, &namespace);

        assert_eq!(state_a.payments, state_b.payments);
        assert_eq!(state_a.payments, payments_a.root::<Sha256>());
        assert_eq!(state_b.payments, payments_b.root::<Sha256>());
        assert_eq!(payments_a, payments_b);
        assert_eq!(payments_b.get(&receiver), k * AMOUNT);
        assert_close_checks(&state_a, &payments_a, &signature_a, &operator, &namespace);
        assert_close_checks(&state_b, &payments_b, &signature_b, &operator, &namespace);
        let receipts =
            commonware_clearing::bajillion::Receipt::<PublicKey, PublicKey, Digest, u64>::issue::<
                Sha256,
            >(
                &state_b,
                &signature_b,
                &acknowledgement_b,
                &payments_b,
                [receiver.clone()],
            )
            .expect("receipt matches the aggregated map");
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].amount, k * AMOUNT);

        println!(
            "k={k} path=A requests={k} operator_request_signature_verifications={k} \
             sender_signatures={} countersignatures={k}",
            2 * k
        );
        println!(
            "k={k} path=B requests=1 operator_request_signature_verifications=1 \
             sender_signatures=2 countersignatures=1 receipt_amount={}",
            receipts[0].amount
        );
    }

    const RECEIVERS: usize = 64;
    let multi_sender = PrivateKey::from_seed(10_000);
    let multi_sender_public = multi_sender.public_key();
    let receivers: Vec<PublicKey> = (0..RECEIVERS as u64)
        .map(|seed| PrivateKey::from_seed(seed + 20_000).public_key())
        .collect();
    let multi_batch =
        Map::new(receivers.iter().cloned().map(|receiver| (receiver, AMOUNT))).unwrap();
    let multi_states = Request::states::<Sha256>(
        FIRST_EPOCH,
        multi_sender_public,
        multi_batch,
        None,
        &empty_root,
    )
    .unwrap();
    let multi_request = multi_states.sign(&multi_sender, &namespace);
    let (multi_state, multi_payments, multi_signature, _) =
        approve_request(multi_request, None, &empty_root, &operator, &namespace);
    assert_eq!(multi_payments.len(), RECEIVERS);
    assert_close_checks(
        &multi_state,
        &multi_payments,
        &multi_signature,
        &operator,
        &namespace,
    );
    println!("one request with different receivers: receivers={RECEIVERS}");
}
