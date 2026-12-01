use super::*;
use commonware_clearing::bajillion::Namespace;
use payments_client::{Client, SignedRequest, NAMESPACE_BYTES};
use payments_commonware::BajillionPartial;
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
    sync::{Arc, Mutex},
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

impl Authorizer for RejectFirstAuthorizer {
    type Request = ();
    type SenderState = bool;

    fn authorize(
        &self,
        _request: &Self::Request,
        _payment: &payments_core::Payment,
        _epoch: u64,
        sender: &mut Self::SenderState,
        admit: &mut dyn FnMut(&mut dyn FnMut() -> Result<(), Reason>) -> Decision,
    ) -> Decision {
        let mut authorize = || Ok(());
        let decision = admit(&mut authorize);
        if decision == Decision::Accepted && !*sender {
            *sender = true;
            Decision::Rejected(Reason::Malformed)
        } else {
            decision
        }
    }

    fn roll_epoch(&self, _sender: &mut Self::SenderState) {}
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

fn run_deferred(
    scenario: &Scenario,
    lanes: usize,
    payments: &[payments_core::Payment],
    decisions: &[Decision],
    expected_balances: &[u64],
) -> (EngineReport, Vec<(u64, Decision)>) {
    let requests = requests_for_trace(scenario, payments, decisions, None);
    let (sinks, records) = sinks(lanes);
    let engine = Engine::new(
        EngineConfig {
            lanes,
            queue_capacity: 32,
            scenario: scenario.clone(),
            on_thread_start: None,
        },
        bajillion_authorizer(scenario),
        sinks,
    )
    .unwrap();
    let epoch_length = scenario.epoch_length.unwrap();
    let mut epoch = 0;
    for (position, (payment, request)) in payments.iter().zip(requests).enumerate() {
        engine.submit(payment.clone(), request).unwrap();
        if (position as u64 + 1).is_multiple_of(epoch_length) {
            engine.end_epoch(epoch).unwrap();
            epoch += 1;
        }
    }
    if !(payments.len() as u64).is_multiple_of(epoch_length) {
        engine.end_epoch(epoch).unwrap();
    }
    let report = engine.shutdown().unwrap();
    assert_eq!(report.balances, expected_balances);
    let records = records.lock().unwrap().clone();
    (report, records)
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
        if name == "tight_balance" {
            let mut immediate = scenario.clone();
            immediate.spend_rule = SpendRule::Immediate;
            immediate.epoch_length = None;
            let immediate_counts = manifest::run(&immediate).counts;
            assert!(counts.insufficient_funds > immediate_counts.insufficient_funds);
        }
        let mut previous_counts = None;
        for lanes in [1, 2, 4, 6, 8] {
            let (report, records) =
                run_deferred(&scenario, lanes, &payments, &decisions, &balances);
            assert_eq!(
                decision_groups(&records),
                expected_groups(&payments, &decisions)
            );
            assert_eq!(report.faults, 0);
            assert_eq!(report.acknowledged, counts.accepted);
            let lane_counts = (report.verified, report.acknowledged);
            if let Some(previous) = previous_counts {
                assert_eq!(lane_counts, previous);
            }
            previous_counts = Some(lane_counts);
            println!(
                "parity workload={name} lanes={lanes} accepted={} rejected={} matched=true",
                counts.accepted,
                counts.rejected()
            );
        }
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
    let (report, records) = run_deferred(&scenario, 4, &payments, &decisions, ledger.balances());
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
    let (report, records) = run_deferred(&scenario, 4, &payments, &decisions, &balances);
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
            },
            bajillion_authorizer(&scenario),
            outcome_sinks,
        )
        .unwrap();
        let mut epoch = 0;
        for ((payment, request), expected) in payments.iter().zip(requests).zip(&decisions) {
            engine.submit(payment.clone(), request).unwrap();
            assert_eq!(adapter.submit(payment), *expected);
            if adapter.pending() >= 100 {
                let close = adapter.close().unwrap();
                adapter.apply(&close).unwrap();
                engine.end_epoch(epoch).unwrap();
                epoch += 1;
            }
        }
        if let Some(close) = adapter.close() {
            adapter.apply(&close).unwrap();
            engine.end_epoch(epoch).unwrap();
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
        },
        bajillion_authorizer(&scenario),
        sinks,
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
        },
        bajillion_authorizer(&scenario),
        outcome_sinks,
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
            },
            BajillionAuthorizer::new(accounts.clone()),
            outcome_sinks,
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
        },
        bajillion_authorizer(&scenario),
        outcome_sinks,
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
        },
        RejectFirstAuthorizer,
        outcome_sinks,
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
        },
        bajillion_authorizer(&scenario),
        outcome_sinks,
    );
    assert_eq!(result.err(), Some(EngineError::OversuppliedScenario));
}
