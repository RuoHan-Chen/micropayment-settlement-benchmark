use super::*;
use commonware_clearing::bajillion::{Limits, Namespace, Row};
use commonware_codec::{Decode, Encode};
use commonware_cryptography::ed25519::PublicKey;
use payments_client::{Client, SignedRequest, NAMESPACE_BYTES};
use payments_commonware::{approval::SignedClose, BajillionPartial};
use payments_core::{
    ledger::{Reason, ReferenceLedger},
    manifest,
    scenario::Workload,
    strategy::Strategy,
    Scenario, SpendRule, TraceGenerator,
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

type SharedRecords = Arc<Mutex<Vec<(u64, Decision)>>>;

struct CaptureSink(SharedRecords);

impl OutcomeSink for CaptureSink {
    fn record(&mut self, payment_id: u64, decision: Decision) {
        self.0.lock().unwrap().push((payment_id, decision));
    }
}

fn sinks(lanes: usize) -> (Vec<Box<dyn OutcomeSink>>, SharedRecords) {
    let records = Arc::new(Mutex::new(Vec::new()));
    let sinks = (0..lanes)
        .map(|_| Box::new(CaptureSink(Arc::clone(&records))) as Box<dyn OutcomeSink>)
        .collect();
    (sinks, records)
}

fn scenario(workload: Workload, payments: u64) -> Scenario {
    let mut scenario = Scenario::new(0x51a7, payments);
    scenario.accounts = 1_000;
    scenario.workload = workload;
    scenario.spend_rule = SpendRule::DeferredTwoEpochs;
    scenario.epoch_length = Some(500);
    scenario
}

fn bajillion_authorizer(scenario: &Scenario) -> BajillionAuthorizer {
    let client = Client::new(scenario, Namespace::new(NAMESPACE_BYTES));
    BajillionAuthorizer::new(client.accounts().to_vec())
}

struct RejectFirstAuthorizer;

#[derive(Default)]
struct RejectFirstState {
    rejected_once: bool,
    accepted_total: u128,
}

impl Authorizer for RejectFirstAuthorizer {
    type Request = ();
    type SenderState = RejectFirstState;
    type Handoff = u128;

    fn authorize(
        &self,
        _request: &Self::Request,
        payment: &payments_core::Payment,
        _epoch: u64,
        sender: &mut Self::SenderState,
        admit: &mut dyn FnMut(&mut dyn FnMut() -> Result<(), Reason>) -> Decision,
    ) -> Decision {
        let mut authorize = || Ok(());
        let decision = admit(&mut authorize);
        if decision == Decision::Accepted && !sender.rejected_once {
            sender.rejected_once = true;
            Decision::Rejected(Reason::Malformed)
        } else {
            if decision == Decision::Accepted {
                sender.accepted_total += u128::from(payment.amount);
            }
            decision
        }
    }

    fn handoff(&self, _account: u32, sender: &Self::SenderState) -> Option<Self::Handoff> {
        (sender.accepted_total != 0).then_some(sender.accepted_total)
    }

    fn handoff_credit_total(&self, handoff: &Self::Handoff) -> u128 {
        *handoff
    }

    fn roll_epoch(&self, _sender: &mut Self::SenderState) {}
}

struct UnitSettler;

impl Settler<u128> for UnitSettler {
    type Close = ();

    fn settle(&mut self, _epoch: u64, _handoffs: Vec<(u32, u128)>) -> Self::Close {}
}

struct UnitValidator;

impl CloseValidator<()> for UnitValidator {
    fn validate(&self, _close: &()) -> bool {
        true
    }
}

fn reference(
    scenario: &Scenario,
) -> (
    Vec<payments_core::Payment>,
    Vec<Decision>,
    Vec<u64>,
    manifest::Counts,
) {
    let expected = manifest::run(scenario);
    let payments: Vec<_> = TraceGenerator::new(scenario).collect();
    let decisions: Vec<_> = expected
        .manifest
        .iter()
        .map(|entry| entry.decision)
        .collect();
    let mut ledger = ReferenceLedger::new(scenario);
    for (payment, decision) in payments.iter().zip(&decisions) {
        assert_eq!(ledger.apply(payment), *decision);
    }
    (
        payments,
        decisions,
        ledger.balances().to_vec(),
        expected.counts,
    )
}

fn requests_for_trace(
    scenario: &Scenario,
    payments: &[payments_core::Payment],
    decisions: &[Decision],
    immediate_batch: Option<usize>,
) -> Vec<Option<SignedRequest>> {
    let namespace = Namespace::new(NAMESPACE_BYTES);
    let mut client = Client::new(scenario, namespace);
    let mut requests = Vec::with_capacity(payments.len());
    let mut pending = 0;
    for (position, (payment, decision)) in payments.iter().zip(decisions).enumerate() {
        let request = client
            .prepare(payment)
            .map(|prepared| client.record(prepared, *decision == Decision::Accepted));
        requests.push(request);

        if scenario.spend_rule == SpendRule::DeferredTwoEpochs {
            if (position as u64 + 1).is_multiple_of(scenario.epoch_length.unwrap()) {
                client.roll_epoch();
            }
        } else if *decision == Decision::Accepted {
            pending += 1;
            if immediate_batch == Some(pending) {
                client.roll_epoch();
                pending = 0;
            }
        }
    }
    requests
}

fn decision_groups(records: &[(u64, Decision)]) -> BTreeMap<u64, Vec<Decision>> {
    let mut grouped = BTreeMap::<u64, Vec<Decision>>::new();
    for (id, decision) in records {
        grouped.entry(*id).or_default().push(*decision);
    }
    grouped
}

fn expected_groups(
    payments: &[payments_core::Payment],
    decisions: &[Decision],
) -> BTreeMap<u64, Vec<Decision>> {
    let mut grouped = BTreeMap::<u64, Vec<Decision>>::new();
    for (payment, decision) in payments.iter().zip(decisions) {
        grouped.entry(payment.id).or_default().push(*decision);
    }
    grouped
}

fn wait_for_close<S, V>(engine: &Engine<BajillionAuthorizer, S, V>, epoch: u64) -> BajillionClose
where
    S: Settler<Row<PublicKey, u64>, Close = BajillionClose>,
    V: CloseValidator<BajillionClose>,
{
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(close) = engine.take_close(epoch) {
            return close;
        }
        assert!(
            Instant::now() < deadline,
            "close for epoch {epoch} not settled"
        );
        thread::yield_now();
    }
}

fn run_deferred(
    scenario: &Scenario,
    lanes: usize,
    payments: &[payments_core::Payment],
    decisions: &[Decision],
    expected_balances: &[u64],
) -> (EngineReport, Vec<(u64, Decision)>, Vec<Vec<u8>>) {
    run_deferred_mode(
        scenario,
        lanes,
        payments,
        decisions,
        expected_balances,
        ValidatorMode::Deferred,
        Duration::ZERO,
    )
}

fn run_deferred_mode(
    scenario: &Scenario,
    lanes: usize,
    payments: &[payments_core::Payment],
    decisions: &[Decision],
    expected_balances: &[u64],
    validator_mode: ValidatorMode,
    pause_after_marker: Duration,
) -> (EngineReport, Vec<(u64, Decision)>, Vec<Vec<u8>>) {
    let requests = requests_for_trace(scenario, payments, decisions, None);
    let (sinks, records) = sinks(lanes);
    let engine = Engine::new(
        EngineConfig {
            lanes,
            queue_capacity: 32,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: validator_mode,
        },
        bajillion_authorizer(scenario),
        sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    )
    .unwrap();
    let epoch_length = scenario.epoch_length.unwrap();
    let mut epoch = 0;
    let mut closes = Vec::new();
    for (position, (payment, request)) in payments.iter().zip(requests).enumerate() {
        engine.submit(payment.clone(), request).unwrap();
        if (position as u64 + 1).is_multiple_of(epoch_length) {
            engine.end_epoch(epoch).unwrap();
            if !pause_after_marker.is_zero() {
                thread::sleep(pause_after_marker);
            }
            closes.push(
                wait_for_close(&engine, epoch)
                    .signed_close
                    .encode()
                    .to_vec(),
            );
            epoch += 1;
        }
    }
    if !(payments.len() as u64).is_multiple_of(epoch_length) {
        engine.end_epoch(epoch).unwrap();
        if !pause_after_marker.is_zero() {
            thread::sleep(pause_after_marker);
        }
        closes.push(
            wait_for_close(&engine, epoch)
                .signed_close
                .encode()
                .to_vec(),
        );
    }
    let report = engine.shutdown().unwrap();
    assert_eq!(report.balances, expected_balances);
    assert_eq!(report.closes, closes.len() as u64);
    assert_eq!(report.closes_valid, report.closes);
    assert_eq!(report.closes_invalid, 0);
    assert!(report.valid);
    let records = records.lock().unwrap().clone();
    (report, records, closes)
}

fn credit_boundary_fixture() -> (
    Scenario,
    Vec<payments_core::Payment>,
    Vec<Decision>,
    Vec<u64>,
) {
    for seed in 0..1_024 {
        let mut scenario = Scenario::new(seed, 3);
        scenario.accounts = 2;
        scenario.initial_balance = 10;
        scenario.amount_min = 1;
        scenario.amount_max = 20;
        scenario.rejection_ppm = 0;
        scenario.spend_rule = SpendRule::DeferredTwoEpochs;
        scenario.epoch_length = Some(1);
        let (payments, decisions, balances, _) = reference(&scenario);
        let first = &payments[0];
        let delayed_sender = first.payee;
        if decisions[0] == Decision::Accepted
            && payments[1].payer == delayed_sender
            && decisions[1] == Decision::Rejected(Reason::InsufficientFunds)
            && payments[2].payer == delayed_sender
            && payments[2].amount > scenario.initial_balance
            && payments[2].amount <= scenario.initial_balance + first.amount
            && decisions[2] == Decision::Accepted
        {
            return (scenario, payments, decisions, balances);
        }
    }
    panic!("no deterministic trace demonstrated the two-epoch credit boundary");
}

fn wait_for_records(records: &SharedRecords, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while records.lock().unwrap().len() < count {
        assert!(
            Instant::now() < deadline,
            "lane did not record {count} outcomes"
        );
        thread::yield_now();
    }
}

#[test]
fn lane_count_parity() {
    let workloads = [
        ("uniform", Workload::Uniform, 5_003),
        (
            "repeated_pairs",
            Workload::RepeatedPairs { pairs: 100 },
            5_003,
        ),
        (
            "hot_recipient",
            Workload::HotRecipient {
                recipients: 10,
                hot_share_ppm: 800_000,
            },
            5_003,
        ),
        (
            "hot_payer",
            Workload::HotPayer {
                payers: 10,
                hot_share_ppm: 800_000,
            },
            5_003,
        ),
    ];
    let mut scenarios = workloads
        .into_iter()
        .map(|(name, workload, payments)| (name, scenario(workload, payments)))
        .collect::<Vec<_>>();
    let mut tight = Scenario::new(0x8eed, 5_003);
    tight.accounts = 20;
    tight.initial_balance = 200;
    tight.spend_rule = SpendRule::DeferredTwoEpochs;
    tight.epoch_length = Some(50);
    scenarios.push(("tight_balance", tight));

    for (name, scenario) in scenarios {
        let (payments, decisions, balances, counts) = reference(&scenario);
        assert!(counts.rejected() > 0);
        assert_eq!(counts.total(), scenario.payments);
        if name == "tight_balance" {
            let mut immediate = scenario.clone();
            immediate.spend_rule = SpendRule::Immediate;
            immediate.epoch_length = None;
            let immediate_counts = manifest::run(&immediate).counts;
            assert!(counts.insufficient_funds > immediate_counts.insufficient_funds);
        }
        let mut previous_counts = None;
        let mut previous_closes = None;
        for lanes in [1, 2, 4, 6, 8] {
            let (report, records, closes) =
                run_deferred(&scenario, lanes, &payments, &decisions, &balances);
            assert_eq!(
                decision_groups(&records),
                expected_groups(&payments, &decisions)
            );
            assert_eq!(report.faults, 0);
            assert_eq!(report.acknowledged, counts.accepted);
            assert_eq!(report.lane_payments.iter().sum::<u64>(), scenario.payments);
            assert_eq!(report.lane_payments.len(), lanes);
            assert_eq!(report.lane_busy_ns.len(), lanes);
            for (&lane_payments, &lane_busy_ns) in
                report.lane_payments.iter().zip(&report.lane_busy_ns)
            {
                if lane_payments > 0 {
                    assert!(
                        lane_busy_ns > 0,
                        "lane with {lane_payments} submissions had no busy time"
                    );
                }
            }
            let lane_counts = (report.verified, report.acknowledged);
            if let Some(previous) = previous_counts {
                assert_eq!(lane_counts, previous);
            }
            previous_counts = Some(lane_counts);
            if let Some(previous) = &previous_closes {
                assert_eq!(&closes, previous);
            }
            previous_closes = Some(closes);
            println!(
                "parity workload={name} lanes={lanes} accepted={} rejected={} matched=true",
                counts.accepted,
                counts.rejected()
            );
        }
    }
}

#[test]
fn epoch_handoff_all_lanes_gathered_close_matches() {
    let (scenario, payments, decisions, balances) = credit_boundary_fixture();
    let mut expected_closes = None;
    for lanes in [1, 2, 4, 6, 8] {
        let (_, _, closes) = run_deferred(&scenario, lanes, &payments, &decisions, &balances);
        if let Some(expected) = &expected_closes {
            assert_eq!(&closes, expected);
        }
        expected_closes = Some(closes);
    }
}

#[test]
fn duplicate_id_inside_a_lane() {
    let scenario = scenario(Workload::Uniform, 2);
    let first = TraceGenerator::new(&scenario).next().unwrap();
    let payments = vec![first.clone(), first];
    let mut ledger = ReferenceLedger::new(&scenario);
    let decisions: Vec<_> = payments
        .iter()
        .map(|payment| ledger.apply(payment))
        .collect();
    assert_eq!(decisions[1], Decision::Rejected(Reason::Duplicate));
    let (report, records, _) = run_deferred(&scenario, 4, &payments, &decisions, ledger.balances());
    assert_eq!(report.faults, 0);
    assert_eq!(
        decision_groups(&records),
        expected_groups(&payments, &decisions)
    );
}

#[test]
fn per_sender_order_preserved() {
    let scenario = scenario(Workload::Uniform, 1_000);
    let (payments, decisions, balances, _) = reference(&scenario);
    let (report, records, _) = run_deferred(&scenario, 4, &payments, &decisions, &balances);
    assert_eq!(report.faults, 0);
    let payer_by_id: BTreeMap<_, _> = payments
        .iter()
        .map(|payment| (payment.id, payment.payer))
        .collect();
    for payer in 0..scenario.accounts {
        let expected: Vec<_> = payments
            .iter()
            .filter(|payment| payment.payer == payer)
            .map(|payment| payment.id)
            .collect();
        let actual: Vec<_> = records
            .iter()
            .filter(|(id, _)| payer_by_id.get(id) == Some(&payer))
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(actual, expected, "sender {payer}");
    }
}

#[test]
fn one_lane_immediate_equals_old_adapter() {
    for name in ["smoke.toml", "m0-uniform-10k.toml"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scenarios")
            .join(name);
        let scenario = Scenario::load(path).unwrap();
        let result = manifest::run(&scenario);
        let payments: Vec<_> = TraceGenerator::new(&scenario).collect();
        let decisions: Vec<_> = result.manifest.iter().map(|entry| entry.decision).collect();
        let requests = requests_for_trace(&scenario, &payments, &decisions, Some(100));
        let mut adapter = BajillionPartial::new(&scenario, &payments, &decisions, 100);
        let (outcome_sinks, records) = sinks(1);
        let engine = Engine::new(
            EngineConfig {
                lanes: 1,
                queue_capacity: 32,
                scenario: scenario.clone(),
                on_thread_start: None,
                validator: ValidatorMode::Deferred,
            },
            bajillion_authorizer(&scenario),
            outcome_sinks,
            BajillionSettler::new(),
            BajillionValidator::new(),
        )
        .unwrap();
        let mut epoch = 0;
        let mut adapter_closes = Vec::new();
        let mut engine_closes = Vec::new();
        for ((payment, request), expected) in payments.iter().zip(requests).zip(&decisions) {
            engine.submit(payment.clone(), request).unwrap();
            assert_eq!(adapter.submit(payment), *expected);
            if adapter.pending() >= 100 {
                let close = adapter.close().unwrap();
                adapter_closes.push(adapter.held_close_bytes().unwrap());
                adapter.apply(&close).unwrap();
                engine.end_epoch(epoch).unwrap();
                engine_closes.push(
                    wait_for_close(&engine, epoch)
                        .signed_close
                        .encode()
                        .to_vec(),
                );
                epoch += 1;
            }
        }
        if let Some(close) = adapter.close() {
            adapter_closes.push(adapter.held_close_bytes().unwrap());
            adapter.apply(&close).unwrap();
            engine.end_epoch(epoch).unwrap();
            engine_closes.push(
                wait_for_close(&engine, epoch)
                    .signed_close
                    .encode()
                    .to_vec(),
            );
        }
        let report = engine.shutdown().unwrap();
        assert_eq!(
            records.lock().unwrap().as_slice(),
            payments
                .iter()
                .zip(&decisions)
                .map(|(payment, decision)| (payment.id, *decision))
                .collect::<Vec<_>>()
                .as_slice()
        );
        let counters = adapter.counters();
        assert_eq!(report.verified, counters.requests_verified);
        assert_eq!(report.acknowledged, counters.states_acknowledged);
        assert_eq!(report.faults, counters.faults);
        assert_eq!(report.balances, adapter.settled_balances());
        assert_eq!(engine_closes, adapter_closes);
        assert!(report.valid);
        assert_eq!(report.lane_backpressure_wait_ns, vec![0]);
    }
}

#[test]
fn immediate_with_many_lanes_is_rejected() {
    let scenario = Scenario::new(7, 1);
    let (sinks, _) = sinks(2);
    let result = Engine::new(
        EngineConfig {
            lanes: 2,
            queue_capacity: 1,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    );
    assert_eq!(result.err(), Some(EngineError::ImmediateWithMultipleLanes));
}

#[test]
fn out_of_range_account_is_rejected_without_panic() {
    let scenario = scenario(Workload::Uniform, 1);
    let mut payment = TraceGenerator::new(&scenario).next().unwrap();
    payment.payer = scenario.accounts + 10;
    let (outcome_sinks, records) = sinks(4);
    let engine = Engine::new(
        EngineConfig {
            lanes: 4,
            queue_capacity: 1,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        outcome_sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    )
    .unwrap();
    engine.submit(payment.clone(), None).unwrap();
    let report = engine.shutdown().unwrap();
    assert_eq!(
        records.lock().unwrap().as_slice(),
        &[(payment.id, Decision::Rejected(Reason::Malformed))]
    );
    assert_eq!(
        report.balances,
        vec![scenario.initial_balance; scenario.accounts as usize]
    );
}

#[test]
fn signed_request_must_match_payment_fields() {
    let mut scenario = Scenario::new(0x1a2b, 1);
    scenario.accounts = 4;
    let payment = TraceGenerator::new(&scenario).next().unwrap();
    let mut client = Client::new(&scenario, Namespace::new(NAMESPACE_BYTES));
    let prepared = client.prepare(&payment).unwrap();
    let request = client.record(prepared, true);
    let accounts = client.accounts().to_vec();

    let mut wrong_amount = payment.clone();
    wrong_amount.amount += 1;
    let mut wrong_payee = payment.clone();
    wrong_payee.payee = (payment.payee + 1) % scenario.accounts;
    if wrong_payee.payee == wrong_payee.payer {
        wrong_payee.payee = (wrong_payee.payee + 1) % scenario.accounts;
    }
    let mut wrong_payer = payment.clone();
    wrong_payer.payer = (payment.payer + 1) % scenario.accounts;
    if wrong_payer.payer == wrong_payer.payee {
        wrong_payer.payer = (wrong_payer.payer + 1) % scenario.accounts;
    }

    for payment in [wrong_amount, wrong_payee, wrong_payer] {
        let (outcome_sinks, records) = sinks(1);
        let engine = Engine::new(
            EngineConfig {
                lanes: 1,
                queue_capacity: 8,
                scenario: scenario.clone(),
                on_thread_start: None,
                validator: ValidatorMode::Deferred,
            },
            BajillionAuthorizer::new(accounts.clone()),
            outcome_sinks,
            BajillionSettler::new(),
            BajillionValidator::new(),
        )
        .unwrap();
        engine
            .submit(payment.clone(), Some(request.clone()))
            .unwrap();
        let report = engine.shutdown().unwrap();
        assert_eq!(
            records.lock().unwrap().as_slice(),
            &[(payment.id, Decision::Rejected(Reason::RequestMismatch))]
        );
        assert_eq!(
            report.balances,
            vec![scenario.initial_balance; scenario.accounts as usize]
        );
    }
}

#[test]
fn missing_request_matches_bajillion_adapter_fault_accounting() {
    let scenario = Scenario::new(9, 1);
    let payment = TraceGenerator::new(&scenario).next().unwrap();
    let (outcome_sinks, records) = sinks(1);
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 1,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        outcome_sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    )
    .unwrap();
    engine.submit(payment.clone(), None).unwrap();
    let report = engine.shutdown().unwrap();
    assert_eq!(
        records.lock().unwrap().as_slice(),
        &[(payment.id, Decision::Rejected(Reason::Malformed))]
    );
    assert_eq!(report.verified, 0);
    assert_eq!(report.acknowledged, 0);
    assert_eq!(report.faults, 1);
    assert!(!report.valid);
    assert_eq!(
        report.balances,
        vec![scenario.initial_balance; scenario.accounts as usize]
    );
}

#[test]
fn authorizer_rejection_does_not_commit_balance_or_sequence() {
    let scenario = Scenario::new(0xdead, 2);
    let first = TraceGenerator::new(&scenario).next().unwrap();
    let mut second = first.clone();
    second.id += 1;
    let (outcome_sinks, records) = sinks(1);
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 8,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        RejectFirstAuthorizer,
        outcome_sinks,
        UnitSettler,
        UnitValidator,
    )
    .unwrap();
    engine.submit(first.clone(), ()).unwrap();
    engine.submit(second.clone(), ()).unwrap();
    let report = engine.shutdown().unwrap();

    assert_eq!(
        records.lock().unwrap().as_slice(),
        &[
            (first.id, Decision::Rejected(Reason::Malformed)),
            (second.id, Decision::Accepted),
        ]
    );
    let mut expected = vec![scenario.initial_balance; scenario.accounts as usize];
    expected[first.payer as usize] -= first.amount;
    expected[first.payee as usize] += first.amount;
    assert_eq!(report.balances, expected);
    assert_eq!(report.faults, 1);
    assert!(!report.valid);
}

#[test]
fn fault_marks_run_invalid_even_when_close_is_valid() {
    let mut scenario = Scenario::new(23, 1);
    scenario.spend_rule = SpendRule::DeferredTwoEpochs;
    scenario.epoch_length = Some(1);
    let payment = TraceGenerator::new(&scenario).next().unwrap();
    let (sinks, records) = sinks(1);
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 4,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        RejectFirstAuthorizer,
        sinks,
        UnitSettler,
        UnitValidator,
    )
    .unwrap();
    engine.submit(payment.clone(), ()).unwrap();
    engine.end_epoch(0).unwrap();
    let report = engine.shutdown().unwrap();
    assert_eq!(
        records.lock().unwrap()[0].1,
        Decision::Rejected(Reason::Malformed)
    );
    assert_eq!(
        report.balances,
        vec![scenario.initial_balance; scenario.accounts as usize]
    );
    assert_eq!(report.faults, 1);
    assert_eq!(report.closes, 1);
    assert_eq!(report.closes_valid, report.closes);
    assert_eq!(report.closes_invalid, 0);
    assert!(!report.valid);
}

struct MisreportingAuthorizer(BajillionAuthorizer);

impl Authorizer for MisreportingAuthorizer {
    type Request = Option<SignedRequest>;
    type SenderState = <BajillionAuthorizer as Authorizer>::SenderState;
    type Handoff = Row<PublicKey, u64>;

    fn authorize(
        &self,
        request: &Self::Request,
        payment: &payments_core::Payment,
        epoch: u64,
        sender: &mut Self::SenderState,
        admit: &mut dyn FnMut(&mut dyn FnMut() -> Result<(), Reason>) -> Decision,
    ) -> Decision {
        self.0.authorize(request, payment, epoch, sender, admit)
    }

    fn handoff(&self, account: u32, sender: &Self::SenderState) -> Option<Self::Handoff> {
        self.0.handoff(account, sender)
    }

    fn handoff_credit_total(&self, handoff: &Self::Handoff) -> u128 {
        self.0.handoff_credit_total(handoff) + 1
    }

    fn roll_epoch(&self, sender: &mut Self::SenderState) {
        self.0.roll_epoch(sender);
    }

    fn verification_count(&self, request: &Self::Request, callback_calls: u64) -> u64 {
        self.0.verification_count(request, callback_calls)
    }
}

#[test]
fn credit_handoff_mismatch_marks_run_invalid() {
    let mut scenario = Scenario::new(29, 1);
    scenario.spend_rule = SpendRule::DeferredTwoEpochs;
    scenario.epoch_length = Some(1);
    let (payments, decisions, balances, _) = reference(&scenario);
    let requests = requests_for_trace(&scenario, &payments, &decisions, None);
    let (sinks, _) = sinks(1);
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 4,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        MisreportingAuthorizer(bajillion_authorizer(&scenario)),
        sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    )
    .unwrap();
    engine
        .submit(payments[0].clone(), requests[0].clone())
        .unwrap();
    engine.end_epoch(0).unwrap();
    let report = engine.shutdown().unwrap();
    assert_eq!(report.balances, balances);
    assert_eq!(report.faults, 0);
    assert_eq!(report.closes_valid, report.closes);
    assert!(!report.valid);
}

#[test]
fn oversupplied_scenario_is_rejected() {
    let mut scenario = Scenario::new(8, 1);
    scenario.accounts = 2;
    scenario.initial_balance = u64::MAX;
    let (outcome_sinks, _) = sinks(1);
    let result = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 1,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        outcome_sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    );
    assert_eq!(result.err(), Some(EngineError::OversuppliedScenario));
}

#[test]
fn credit_pickup_at_e1_e2_boundary() {
    let (scenario, payments, decisions, balances) = credit_boundary_fixture();
    assert_eq!(decisions[1], Decision::Rejected(Reason::InsufficientFunds));
    assert_eq!(decisions[2], Decision::Accepted);
    let (report, records, _) = run_deferred(&scenario, 1, &payments, &decisions, &balances);
    assert!(report.valid);
    assert_eq!(
        decision_groups(&records),
        expected_groups(&payments, &decisions)
    );
}

struct BlockingSettler {
    inner: BajillionSettler,
    started: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
}

impl Settler<Row<PublicKey, u64>> for BlockingSettler {
    type Close = BajillionClose;

    fn settle(&mut self, epoch: u64, handoffs: Vec<(u32, Row<PublicKey, u64>)>) -> Self::Close {
        if epoch == 0 {
            self.started.send(()).unwrap();
            self.release.recv().unwrap();
        }
        self.inner.settle(epoch, handoffs)
    }
}

#[test]
fn settlement_behind_lane_waits_and_counts() {
    let (scenario, payments, decisions, balances) = credit_boundary_fixture();
    let requests = requests_for_trace(&scenario, &payments, &decisions, None);
    let (sinks, records) = sinks(1);
    let (started_sender, started_receiver) = mpsc::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 16,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        sinks,
        BlockingSettler {
            inner: BajillionSettler::new(),
            started: started_sender,
            release: release_receiver,
        },
        BajillionValidator::new(),
    )
    .unwrap();
    engine
        .submit(payments[0].clone(), requests[0].clone())
        .unwrap();
    engine.end_epoch(0).unwrap();
    started_receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    engine
        .submit(payments[1].clone(), requests[1].clone())
        .unwrap();
    engine.end_epoch(1).unwrap();
    wait_for_records(&records, 2);
    thread::sleep(Duration::from_millis(20));
    release_sender.send(()).unwrap();
    engine
        .submit(payments[2].clone(), requests[2].clone())
        .unwrap();
    engine.end_epoch(2).unwrap();
    let report = engine.shutdown().unwrap();
    assert!(report.backpressure_events >= 1);
    assert_eq!(report.lane_backpressure_wait_ns.len(), 1);
    assert!(report.lane_backpressure_wait_ns[0] > 0);
    assert_eq!(report.balances, balances);
    assert!(report.valid);
    assert_eq!(
        decision_groups(&records.lock().unwrap()),
        expected_groups(&payments, &decisions)
    );
}

#[test]
fn normal_run_no_backpressure() {
    let scenario = scenario(Workload::Uniform, 1_003);
    let (payments, decisions, balances, _) = reference(&scenario);
    let (report, records, _) = run_deferred_mode(
        &scenario,
        4,
        &payments,
        &decisions,
        &balances,
        ValidatorMode::Deferred,
        Duration::from_millis(20),
    );
    assert_eq!(
        decision_groups(&records),
        expected_groups(&payments, &decisions)
    );
    assert_eq!(report.backpressure_events, 0);
}

#[test]
fn epoch_timings_cover_handoffs_and_follow_settlement_order() {
    let scenario = scenario(Workload::Uniform, 1_003);
    let (payments, decisions, balances, _) = reference(&scenario);
    let (report, _, _) = run_deferred(&scenario, 4, &payments, &decisions, &balances);

    assert_eq!(report.epoch_credits_ns.len(), 3);
    assert_eq!(report.epoch_handoff_ns.len(), 4);
    for lane_handoffs in &report.epoch_handoff_ns {
        assert_eq!(lane_handoffs.len(), report.epoch_credits_ns.len() + 1);
        assert!(lane_handoffs.windows(2).all(|times| times[0] <= times[1]));
    }
    for (epoch, credits_ns) in report.epoch_credits_ns.iter().enumerate() {
        let latest_handoff = report
            .epoch_handoff_ns
            .iter()
            .map(|lane_handoffs| lane_handoffs[epoch])
            .max()
            .unwrap();
        assert!(*credits_ns >= latest_handoff);
    }
}

#[test]
fn deferred_validator_validates_every_close() {
    let scenario = scenario(Workload::Uniform, 1_003);
    let (payments, decisions, balances, _) = reference(&scenario);
    let (report, _, _) = run_deferred(&scenario, 2, &payments, &decisions, &balances);
    assert_eq!(report.closes, 3);
    assert_eq!(report.closes_valid, report.closes);
    assert_eq!(report.closes_invalid, 0);
}

#[test]
fn concurrent_validator_keeps_up() {
    let scenario = scenario(Workload::Uniform, 1_003);
    let (payments, decisions, balances, _) = reference(&scenario);
    let (report, _, _) = run_deferred_mode(
        &scenario,
        2,
        &payments,
        &decisions,
        &balances,
        ValidatorMode::Concurrent { threads: 2 },
        Duration::ZERO,
    );
    assert_eq!(report.closes_valid, report.closes);
    assert_eq!(report.closes_invalid, 0);
    assert!(report.max_validator_backlog > 0);
    assert!(report.valid);
}

struct CorruptingSettler(BajillionSettler);

impl Settler<Row<PublicKey, u64>> for CorruptingSettler {
    type Close = BajillionClose;

    fn settle(&mut self, epoch: u64, handoffs: Vec<(u32, Row<PublicKey, u64>)>) -> Self::Close {
        let mut close = self.0.settle(epoch, handoffs);
        if epoch == 0 {
            let mut encoded = close.signed_close.encode().to_vec();
            let last = encoded.len() - 1;
            encoded[last] ^= 1;
            close.signed_close = SignedClose::decode_cfg(
                encoded,
                &Limits {
                    rows: 10_000,
                    receivers: 10_000,
                    withdrawals: 0,
                },
            )
            .unwrap();
        }
        close
    }
}

#[test]
fn invalid_close_marks_run_invalid() {
    let mut scenario = Scenario::new(17, 1);
    scenario.spend_rule = SpendRule::DeferredTwoEpochs;
    scenario.epoch_length = Some(1);
    let (payments, decisions, balances, _) = reference(&scenario);
    let requests = requests_for_trace(&scenario, &payments, &decisions, None);
    let (sinks, _) = sinks(1);
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 4,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        sinks,
        CorruptingSettler(BajillionSettler::new()),
        BajillionValidator::new(),
    )
    .unwrap();
    engine
        .submit(payments[0].clone(), requests[0].clone())
        .unwrap();
    engine.end_epoch(0).unwrap();
    wait_for_close(&engine, 0);
    let report = engine.shutdown().unwrap();
    assert_eq!(report.balances, balances);
    assert_eq!(report.closes, 1);
    assert_eq!(report.closes_invalid, 1);
    assert_eq!(report.closes_valid, 0);
    assert!(!report.valid);
}

fn run_open_epoch(
    explicit_end_epoch: bool,
    payment_count: usize,
) -> (EngineReport, BTreeMap<u64, Vec<u8>>) {
    let scenario = scenario(Workload::Uniform, 4);
    let (payments, decisions, _, _) = reference(&scenario);
    assert!(decisions[..payment_count].contains(&Decision::Accepted) || payment_count == 0);
    let requests = requests_for_trace(&scenario, &payments, &decisions, None);
    let (sinks, _) = sinks(1);
    let engine = Engine::new(
        EngineConfig {
            lanes: 1,
            queue_capacity: 16,
            scenario: scenario.clone(),
            on_thread_start: None,
            validator: ValidatorMode::Deferred,
        },
        bajillion_authorizer(&scenario),
        sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    )
    .unwrap();
    for (payment, request) in payments.iter().zip(requests).take(payment_count) {
        engine.submit(payment.clone(), request).unwrap();
    }
    let taken_close = if explicit_end_epoch {
        engine.end_epoch(0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(close) = engine.take_close(0) {
                break Some(close);
            }
            assert!(Instant::now() < deadline, "explicit epoch close timed out");
            thread::yield_now();
        }
    } else {
        None
    };
    let (report, unclaimed) = engine.shutdown_with_closes().unwrap();
    let closes = match taken_close {
        Some(close) => {
            assert!(unclaimed.is_empty());
            BTreeMap::from([(0, close.signed_close.encode().to_vec())])
        }
        None => unclaimed
            .into_iter()
            .map(|(epoch, close)| (epoch, close.signed_close.encode().to_vec()))
            .collect(),
    };
    (report, closes)
}

#[test]
fn shutdown_without_final_end_epoch_closes_open_epoch() {
    let (explicit_report, explicit_closes) = run_open_epoch(true, 4);
    let (shutdown_report, shutdown_closes) = run_open_epoch(false, 4);
    assert_eq!(explicit_report.closes, 1);
    assert_eq!(shutdown_report.closes, 1);
    assert_eq!(shutdown_report.closes_valid, 1);
    assert!(shutdown_report.valid);
    assert_eq!(shutdown_closes[&0], explicit_closes[&0]);

    let (idle_report, idle_closes) = run_open_epoch(false, 0);
    assert_eq!(idle_report.closes, 0);
    assert!(idle_closes.is_empty());
}
