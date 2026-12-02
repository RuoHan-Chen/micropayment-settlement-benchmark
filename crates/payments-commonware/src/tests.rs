use super::*;
use commonware_codec::Encode;
use commonware_cryptography::Hasher;
use payments_core::strategy::hash_balances;
use payments_core::{run, TraceGenerator, Workload};

fn scenario(workload: Workload, payments: u64) -> Scenario {
    let mut scenario: Scenario =
        toml::from_str(include_str!("../../../scenarios/m0-uniform-10k.toml")).unwrap();
    scenario.workload = workload;
    scenario.payments = payments;
    scenario.accounts = 200;
    scenario
}

/// Replays the trace, closing every `batch_size` accepted payments, and checks every decision,
/// the balances after each close and the final hash against the reference ledger.
fn replay_matches(scenario: &Scenario, batch_size: usize) -> Counters {
    let reference = run(scenario);
    let payments: Vec<Payment> = TraceGenerator::new(scenario).collect();
    let decisions: Vec<Decision> = reference.manifest.iter().map(|e| e.decision).collect();
    let mut adapter = BajillionPartial::new(scenario, &payments, &decisions, batch_size);
    for round in 0..2 {
        for (payment, expected) in payments.iter().zip(&decisions) {
            assert_eq!(adapter.submit(payment), *expected, "round {round}");
            if adapter.pending() >= batch_size {
                let artifact = adapter.close().unwrap();
                assert!(artifact.entries() > 0 && artifact.encoded_len() > 0);
                adapter.apply(&artifact).unwrap();
                assert_eq!(adapter.settled_balances(), adapter.admitted_balances());
            }
        }
        if let Some(artifact) = adapter.close() {
            adapter.apply(&artifact).unwrap();
        }
        assert_eq!(
            hash_balances(adapter.settled_balances()),
            reference.final_hash
        );
        let counters = adapter.counters();
        assert_eq!(counters.faults, 0);
        assert_eq!(counters.states_acknowledged, reference.counts.accepted);
        if round == 0 {
            adapter.reset();
        } else {
            return counters;
        }
    }
    unreachable!()
}

#[test]
fn uniform_trace_matches_reference() {
    let counters = replay_matches(&scenario(Workload::Uniform, 2_000), 100);
    assert!(counters.closes_checked >= 19);
}

#[test]
fn repeated_pair_trace_matches_reference() {
    let mut scenario = scenario(Workload::RepeatedPairs { pairs: 20 }, 2_000);
    scenario.initial_balance = 10_000_000;
    replay_matches(&scenario, 100);
}

#[test]
fn hot_recipient_trace_matches_reference() {
    let workload = Workload::HotRecipient {
        recipients: 5,
        hot_share_ppm: 800_000,
    };
    replay_matches(&scenario(workload, 2_000), 100);
}

#[test]
fn hot_payer_trace_matches_reference() {
    let workload = Workload::HotPayer {
        payers: 5,
        hot_share_ppm: 800_000,
    };
    replay_matches(&scenario(workload, 2_000), 100);
}

#[test]
fn single_payment_closes_match_reference() {
    replay_matches(&scenario(Workload::Uniform, 300), 1);
}

#[test]
fn close_is_rejected_by_the_validator_after_tampering_with_the_checkpoint() {
    let scenario = scenario(Workload::Uniform, 50);
    let reference = run(&scenario);
    let payments: Vec<Payment> = TraceGenerator::new(&scenario).collect();
    let decisions: Vec<Decision> = reference.manifest.iter().map(|e| e.decision).collect();
    let mut adapter = BajillionPartial::new(&scenario, &payments, &decisions, 1_000);
    for payment in &payments {
        adapter.submit(payment);
    }
    let artifact = adapter.close().unwrap();
    // A validator whose checkpoint is one epoch ahead must refuse the close.
    adapter.checkpoint.summary.epoch += 1;
    let before = adapter.settled_balances().to_vec();
    assert_eq!(adapter.apply(&artifact), Err(ApplyError::Malformed));
    assert_eq!(adapter.settled_balances(), before);
}

#[test]
fn a_request_for_another_epoch_is_refused() {
    let scenario = scenario(Workload::Uniform, 50);
    let reference = run(&scenario);
    let payments: Vec<Payment> = TraceGenerator::new(&scenario).collect();
    let decisions: Vec<Decision> = reference.manifest.iter().map(|e| e.decision).collect();
    let mut adapter = BajillionPartial::new(&scenario, &payments, &decisions, 1_000);
    adapter.epoch = 7;
    assert_eq!(
        adapter.submit(&payments[0]),
        Decision::Rejected(Reason::InvalidSignature)
    );
}

#[test]
fn signed_request_must_match_payment_fields() {
    let scenario = scenario(Workload::Uniform, 1);
    let original = TraceGenerator::new(&scenario).next().unwrap();
    let payments = [original.clone()];
    let decisions = [Decision::Accepted];
    let mut wrong_amount = original.clone();
    wrong_amount.amount += 1;
    let mut wrong_payee = original.clone();
    wrong_payee.payee = (original.payee + 1) % scenario.accounts;
    if wrong_payee.payee == wrong_payee.payer {
        wrong_payee.payee = (wrong_payee.payee + 1) % scenario.accounts;
    }
    let mut wrong_payer = original.clone();
    wrong_payer.payer = (original.payer + 1) % scenario.accounts;
    if wrong_payer.payer == wrong_payer.payee {
        wrong_payer.payer = (wrong_payer.payer + 1) % scenario.accounts;
    }

    for payment in [wrong_amount, wrong_payee, wrong_payer] {
        let mut adapter = BajillionPartial::new(&scenario, &payments, &decisions, 1_000);
        let before = adapter.admitted_balances().to_vec();
        assert_eq!(
            adapter.submit(&payment),
            Decision::Rejected(Reason::RequestMismatch)
        );
        assert_eq!(adapter.admitted_balances(), before);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AdapterResult {
    decision_hash: String,
    counters: Counters,
    close_hash: String,
    final_hash: String,
}

struct AdapterGolden {
    scenario: &'static str,
    batch_size: usize,
    decision_hash: &'static str,
    counters: Counters,
    close_hash: &'static str,
    final_hash: &'static str,
}

const ADAPTER_GOLDENS: [AdapterGolden; 8] = [
    AdapterGolden {
        scenario: "smoke",
        batch_size: 100,
        decision_hash: "6cedbe60a10a7564e91f109096f68f9ae5668cfb311051283f320cdf965dac99",
        counters: Counters {
            requests_verified: 98,
            states_acknowledged: 96,
            closes_checked: 1,
            faults: 0,
        },
        close_hash: "8ea572fa55cbf2bf5287609e9bc26caaa484d3749ff3540f8cf9ddaab2d9a549",
        final_hash: "44f4b4216c4f435e3a538b4420c35b02de1fc2142475a8dc1c4fa00fbafaf1d3",
    },
    AdapterGolden {
        scenario: "smoke",
        batch_size: 1_000,
        decision_hash: "6cedbe60a10a7564e91f109096f68f9ae5668cfb311051283f320cdf965dac99",
        counters: Counters {
            requests_verified: 98,
            states_acknowledged: 96,
            closes_checked: 1,
            faults: 0,
        },
        close_hash: "8ea572fa55cbf2bf5287609e9bc26caaa484d3749ff3540f8cf9ddaab2d9a549",
        final_hash: "44f4b4216c4f435e3a538b4420c35b02de1fc2142475a8dc1c4fa00fbafaf1d3",
    },
    AdapterGolden {
        scenario: "m0-uniform-10k",
        batch_size: 100,
        decision_hash: "f799facd95f23eb338e9a2368a6c2ae987bf941207f72a1cf3f1f9b9891aabcf",
        counters: Counters {
            requests_verified: 9_969,
            states_acknowledged: 9_908,
            closes_checked: 100,
            faults: 0,
        },
        close_hash: "cd419f9975d4c48a3469e70868ba2987dbd099575327be9afe58daa2aedec9cc",
        final_hash: "ada9bc1dfadb28f3ec8a0ba773c405084119050516eb192d264cce36ffb1071e",
    },
    AdapterGolden {
        scenario: "m0-uniform-10k",
        batch_size: 1_000,
        decision_hash: "f799facd95f23eb338e9a2368a6c2ae987bf941207f72a1cf3f1f9b9891aabcf",
        counters: Counters {
            requests_verified: 9_969,
            states_acknowledged: 9_908,
            closes_checked: 10,
            faults: 0,
        },
        close_hash: "78818257aa3d0feec03323f1cf621b85329285b8ebb02467c79ae7b039578cbb",
        final_hash: "ada9bc1dfadb28f3ec8a0ba773c405084119050516eb192d264cce36ffb1071e",
    },
    AdapterGolden {
        scenario: "m0-repeated-pairs-10k",
        batch_size: 100,
        decision_hash: "cf3e3f7bc49d00640e61f7c0494a24bba8b541ad6e063f9e3c921f7ec29919a4",
        counters: Counters {
            requests_verified: 9_966,
            states_acknowledged: 9_898,
            closes_checked: 99,
            faults: 0,
        },
        close_hash: "f01d371cddc3b2b48fd54c93aa7aa21e33e25f1e675016bb85fa4232c8437c67",
        final_hash: "0bc58cc517738a11612c8d16d4f4bc3d60393e729b9dc83ef290bdd5423734ff",
    },
    AdapterGolden {
        scenario: "m0-repeated-pairs-10k",
        batch_size: 1_000,
        decision_hash: "cf3e3f7bc49d00640e61f7c0494a24bba8b541ad6e063f9e3c921f7ec29919a4",
        counters: Counters {
            requests_verified: 9_966,
            states_acknowledged: 9_898,
            closes_checked: 10,
            faults: 0,
        },
        close_hash: "bdb489a357e80738ceecfdf5fda14a920f8062b459602d722ee9053380d8f083",
        final_hash: "0bc58cc517738a11612c8d16d4f4bc3d60393e729b9dc83ef290bdd5423734ff",
    },
    AdapterGolden {
        scenario: "hot-recipient-10k",
        batch_size: 100,
        decision_hash: "9b72bb3c7bcd75df4e5c4729ced4b04a46ec9ad46a9943b4f042831bd084e24e",
        counters: Counters {
            requests_verified: 9_971,
            states_acknowledged: 9_913,
            closes_checked: 100,
            faults: 0,
        },
        close_hash: "db4e5fb25ab8a2df1dba2b3d42c81d802ea98986bf8ef94a72299fb17960ca62",
        final_hash: "aa7a98480e4bcbbdac50ce88c90e214b7542f00d5abff6f1e10c44d34d9819a4",
    },
    AdapterGolden {
        scenario: "hot-recipient-10k",
        batch_size: 1_000,
        decision_hash: "9b72bb3c7bcd75df4e5c4729ced4b04a46ec9ad46a9943b4f042831bd084e24e",
        counters: Counters {
            requests_verified: 9_971,
            states_acknowledged: 9_913,
            closes_checked: 10,
            faults: 0,
        },
        close_hash: "a5a662f31a9cbc7fb7055e00eef1a7b5836ee52ec182786db4bfdc3d6ecc14f1",
        final_hash: "aa7a98480e4bcbbdac50ce88c90e214b7542f00d5abff6f1e10c44d34d9819a4",
    },
];

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

fn adapter_result(scenario: &Scenario, batch_size: usize) -> AdapterResult {
    let reference = run(scenario);
    let payments: Vec<Payment> = TraceGenerator::new(scenario).collect();
    let decisions: Vec<Decision> = reference
        .manifest
        .iter()
        .map(|entry| entry.decision)
        .collect();
    let mut adapter = BajillionPartial::new(scenario, &payments, &decisions, batch_size);
    let mut previous = None;

    for round in 0..2 {
        let mut decision_bytes = Vec::new();
        let mut close_bytes = Vec::new();
        for (payment, expected) in payments.iter().zip(&decisions) {
            let actual = adapter.submit(payment);
            assert_eq!(actual, *expected, "round {round}");
            decision_bytes.extend_from_slice(&serde_json::to_vec(&actual).unwrap());
            if adapter.pending() >= batch_size {
                let artifact = adapter.close().unwrap();
                assert!(artifact.entries() > 0 && artifact.encoded_len() > 0);
                close_bytes.extend_from_slice(adapter.held.as_ref().unwrap().0.encode().as_ref());
                adapter.apply(&artifact).unwrap();
                assert_eq!(adapter.settled_balances(), adapter.admitted_balances());
            }
        }
        if let Some(artifact) = adapter.close() {
            close_bytes.extend_from_slice(adapter.held.as_ref().unwrap().0.encode().as_ref());
            adapter.apply(&artifact).unwrap();
        }
        assert_eq!(
            hash_balances(adapter.settled_balances()),
            reference.final_hash
        );
        let result = AdapterResult {
            decision_hash: Sha256::hash(&[&decision_bytes]).to_string(),
            counters: adapter.counters(),
            close_hash: Sha256::hash(&[&close_bytes]).to_string(),
            final_hash: hex(&hash_balances(adapter.settled_balances())),
        };
        assert_eq!(result.counters.faults, 0);
        assert_eq!(
            result.counters.states_acknowledged,
            reference.counts.accepted
        );
        if round == 0 {
            previous = Some(result);
            adapter.reset();
        } else {
            assert_eq!(previous.as_ref(), Some(&result));
            return result;
        }
    }
    unreachable!()
}

#[test]
fn old_adapter_decisions_unchanged() {
    let mut hot_recipient: Scenario =
        toml::from_str(include_str!("../../../scenarios/m0-uniform-10k.toml")).unwrap();
    hot_recipient.workload = Workload::HotRecipient {
        recipients: 10,
        hot_share_ppm: 800_000,
    };

    let scenarios = [
        (
            "smoke",
            toml::from_str(include_str!("../../../scenarios/smoke.toml")).unwrap(),
        ),
        (
            "m0-uniform-10k",
            toml::from_str(include_str!("../../../scenarios/m0-uniform-10k.toml")).unwrap(),
        ),
        (
            "m0-repeated-pairs-10k",
            toml::from_str(include_str!(
                "../../../scenarios/m0-repeated-pairs-10k.toml"
            ))
            .unwrap(),
        ),
        ("hot-recipient-10k", hot_recipient),
    ];
    let mut goldens = ADAPTER_GOLDENS.iter();
    for (name, scenario) in scenarios {
        for batch_size in [100, 1_000] {
            let result = adapter_result(&scenario, batch_size);
            let golden = goldens.next().unwrap();
            assert_eq!(golden.scenario, name);
            assert_eq!(golden.batch_size, batch_size);
            assert_eq!(result.decision_hash, golden.decision_hash);
            assert_eq!(result.counters, golden.counters);
            assert_eq!(result.close_hash, golden.close_hash);
            assert_eq!(result.final_hash, golden.final_hash);
        }
    }
    assert!(goldens.next().is_none());
}
