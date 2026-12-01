use crate::generator::TraceGenerator;
use crate::ledger::{Decision, Reason, ReferenceLedger};
use crate::manifest;
use crate::scenario::{Scenario, SpendRule};
use crate::trace::{derive_signing_keys, sign_payment, Payment};
use crate::Counts;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::PathBuf;

const BASE_SCENARIOS: &[&str] = &[
    "smoke",
    "m0-uniform-10k",
    "m0-repeated-pairs-10k",
    "m1-uniform-10k",
    "m1-repeated-pairs-10k",
    "m1-uniform-100k",
    "m1-repeated-pairs-100k",
    "m2-hot-recipient-100k",
    "m1b-uniform-stream",
];

struct Golden {
    name: &'static str,
    trace_checksum: &'static str,
    final_hash: &'static str,
    checkpoints_hash: &'static str,
    counts: Counts,
}

const GOLDENS: &[Golden] = &[
    Golden {
        name: "smoke",
        trace_checksum: "2aaf4895fd278df7db9e38c6990045c06155050cece85ce75309888dbce7a8a4",
        final_hash: "44f4b4216c4f435e3a538b4420c35b02de1fc2142475a8dc1c4fa00fbafaf1d3",
        checkpoints_hash: "77e45ae68d702e869c61fb079a4ad60a8d008afcbd1c543b99ebf97c57f7250d",
        counts: Counts {
            accepted: 96,
            duplicate: 2,
            invalid_signature: 0,
            out_of_order: 1,
            insufficient_funds: 1,
            malformed: 0,
        },
    },
    Golden {
        name: "m0-uniform-10k",
        trace_checksum: "537534498e120429cee2cbd71f7ab19a539d9be6aeee40c97087ce4bded51e3a",
        final_hash: "ada9bc1dfadb28f3ec8a0ba773c405084119050516eb192d264cce36ffb1071e",
        checkpoints_hash: "7cfde1d7d5f960503823138f3730daf2477cd752db3d9addd6baa728c1ad285e",
        counts: Counts {
            accepted: 9908,
            duplicate: 31,
            invalid_signature: 0,
            out_of_order: 31,
            insufficient_funds: 30,
            malformed: 0,
        },
    },
    Golden {
        name: "m0-repeated-pairs-10k",
        trace_checksum: "c9684115db841e1df5f0787a01e7be0e2100be0acfaa39d77775e85f1acca9f4",
        final_hash: "0bc58cc517738a11612c8d16d4f4bc3d60393e729b9dc83ef290bdd5423734ff",
        checkpoints_hash: "ad0479464653e68e26ae93696174ec0da4435fd2f36ca27262d87d74dfb11696",
        counts: Counts {
            accepted: 9898,
            duplicate: 34,
            invalid_signature: 0,
            out_of_order: 34,
            insufficient_funds: 34,
            malformed: 0,
        },
    },
    Golden {
        name: "m1-uniform-10k",
        trace_checksum: "537534498e120429cee2cbd71f7ab19a539d9be6aeee40c97087ce4bded51e3a",
        final_hash: "ada9bc1dfadb28f3ec8a0ba773c405084119050516eb192d264cce36ffb1071e",
        checkpoints_hash: "7cfde1d7d5f960503823138f3730daf2477cd752db3d9addd6baa728c1ad285e",
        counts: Counts {
            accepted: 9908,
            duplicate: 31,
            invalid_signature: 0,
            out_of_order: 31,
            insufficient_funds: 30,
            malformed: 0,
        },
    },
    Golden {
        name: "m1-repeated-pairs-10k",
        trace_checksum: "0a63eb2d9609623a2a93cbb1346af25b7ff5b30dbf8f0a2da7996146e24cfa55",
        final_hash: "351352710d94729887a3f1d36a26addc37881145d70d1b257f8d5276ce547f88",
        checkpoints_hash: "c4f780bd99ac5ee0ce2671970ad873d6787c1a40d6b40a2158d43b0de8cd9cc0",
        counts: Counts {
            accepted: 9898,
            duplicate: 34,
            invalid_signature: 0,
            out_of_order: 34,
            insufficient_funds: 34,
            malformed: 0,
        },
    },
    Golden {
        name: "m1-uniform-100k",
        trace_checksum: "e0a1e3f65f3ff694b0fddf6a4268ae9906ea3504b83e213fdc71d143fdccb12c",
        final_hash: "32464d48667617f01592c675469cba1861f24daad55348ee7d6c282c40a1f9c7",
        checkpoints_hash: "9c8b8403f98be18e698329b0f921809b9ad4bd43bbf435e094f097fc2040f3a7",
        counts: Counts {
            accepted: 98994,
            duplicate: 336,
            invalid_signature: 0,
            out_of_order: 335,
            insufficient_funds: 335,
            malformed: 0,
        },
    },
    Golden {
        name: "m1-repeated-pairs-100k",
        trace_checksum: "4de9129b5b1362a98f8ef964e139ed3370a5f52f1eb9b42b69e1fa62ba83f48c",
        final_hash: "854c0d23f91d237d0e776bc1b4fe0c21441f2702f9d6f019d3276ad7767d74c2",
        checkpoints_hash: "ff6b02271018aea4587c2b1c15ce9fb7c558b5f146bca1e28bcbc2af9b0ad502",
        counts: Counts {
            accepted: 99035,
            duplicate: 322,
            invalid_signature: 0,
            out_of_order: 322,
            insufficient_funds: 321,
            malformed: 0,
        },
    },
    Golden {
        name: "m2-hot-recipient-100k",
        trace_checksum: "568633142dae3cd8202d42242a88ebc4af1e0fc6c31a979691be30c1c70f5ddd",
        final_hash: "238af741854435df0a81e58bb053b1c84be7fc5bc825ee4602da5db8814158d8",
        checkpoints_hash: "9e266cd6cdae794fc65b63c9e004e09c2ad401127092a3b15d4ec820e4bbfc74",
        counts: Counts {
            accepted: 99060,
            duplicate: 314,
            invalid_signature: 0,
            out_of_order: 313,
            insufficient_funds: 313,
            malformed: 0,
        },
    },
    Golden {
        name: "m1b-uniform-stream",
        trace_checksum: "13c616e59e831ab99a4d45fd662ad05794451d1c99e7ec629f415873d92eaa25",
        final_hash: "cae61c82b884005e80e9b3388ae8da1fc6d6dd21eae9de307b4f7037487bbe46",
        checkpoints_hash: "480d90d803bbad259622725498f743ba83bcc9957d0fd1e237a6c91f0be0d57c",
        counts: Counts {
            accepted: 1,
            duplicate: 0,
            invalid_signature: 0,
            out_of_order: 0,
            insufficient_funds: 0,
            malformed: 0,
        },
    },
];

fn scenario_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../scenarios")
        .join(format!("{name}.toml"))
}

fn deferred_scenario(epoch_length: u64) -> Scenario {
    let mut scenario = Scenario::new(17, 0);
    scenario.accounts = 3;
    scenario.initial_balance = 10;
    scenario.spend_rule = SpendRule::DeferredTwoEpochs;
    scenario.epoch_length = Some(epoch_length);
    scenario.validate().unwrap();
    scenario
}

fn signed(scenario: &Scenario, id: u64, payer: u32, payee: u32, amount: u64, seq: u64) -> Payment {
    let keys = derive_signing_keys(scenario);
    sign_payment(id, payer, payee, amount, seq, &keys[payer as usize])
}

fn send(
    ledger: &mut ReferenceLedger,
    scenario: &Scenario,
    id: u64,
    payer: u32,
    payee: u32,
    amount: u64,
    seq: u64,
) -> Decision {
    ledger.apply(&signed(scenario, id, payer, payee, amount, seq))
}

#[test]
fn existing_scenarios_are_byte_identical() {
    assert_eq!(BASE_SCENARIOS.len(), GOLDENS.len());
    for (name, golden) in BASE_SCENARIOS.iter().zip(GOLDENS) {
        assert_eq!(*name, golden.name);
        let scenario = Scenario::load(scenario_path(name)).unwrap();
        let run = manifest::run(&scenario);
        let mut checkpoints = Sha256::new();
        for (position, hash) in &run.checkpoints {
            checkpoints.update(position.to_le_bytes());
            checkpoints.update(hash);
        }
        assert_eq!(
            hex::encode(run.trace_checksum),
            golden.trace_checksum,
            "{name}"
        );
        assert_eq!(hex::encode(run.final_hash), golden.final_hash, "{name}");
        assert_eq!(
            hex::encode(checkpoints.finalize()),
            golden.checkpoints_hash,
            "{name}"
        );
        assert_eq!(run.counts, golden.counts, "{name}");
        if *name == "smoke" {
            assert_eq!(
                serde_json::to_string(&run.header).unwrap(),
                r#"{"generator_version":"1","seed":7,"accounts":100,"payments":100,"amount_min":1,"amount_max":100,"workload":{"kind":"uniform"},"rejection_ppm":50000,"initial_balance":10000}"#
            );
        }
    }
}

#[test]
fn deferred_credit_not_spendable_in_epoch_e() {
    let scenario = deferred_scenario(2);
    let mut ledger = ReferenceLedger::new(&scenario);

    assert_eq!(
        send(&mut ledger, &scenario, 0, 0, 1, 10, 0),
        Decision::Accepted
    );
    assert_eq!(ledger.spendable(1), 10);
    assert_eq!(ledger.balances(), &[0, 20, 10]);
    assert_eq!(
        send(&mut ledger, &scenario, 1, 1, 2, 11, 0),
        Decision::Rejected(Reason::InsufficientFunds)
    );
    assert_eq!(ledger.spendable(1), 10);
    assert_eq!(ledger.balances(), &[0, 20, 10]);
}

#[test]
fn deferred_credit_not_spendable_in_epoch_e_plus_1() {
    let scenario = deferred_scenario(2);
    let mut ledger = ReferenceLedger::new(&scenario);

    let credit = signed(&scenario, 0, 0, 1, 10, 0);
    assert_eq!(ledger.apply(&credit), Decision::Accepted);
    assert_eq!(ledger.apply(&credit), Decision::Rejected(Reason::Duplicate));
    assert_eq!(
        send(&mut ledger, &scenario, 1, 1, 2, 11, 0),
        Decision::Rejected(Reason::InsufficientFunds)
    );
    assert_eq!(ledger.spendable(1), 10);
    assert_eq!(ledger.balances(), &[0, 20, 10]);
}

#[test]
fn deferred_credit_spendable_in_epoch_e_plus_2() {
    let scenario = deferred_scenario(2);
    let mut ledger = ReferenceLedger::new(&scenario);

    assert_eq!(
        send(&mut ledger, &scenario, 0, 0, 1, 10, 0),
        Decision::Accepted
    );
    for id in 1..=3 {
        assert_eq!(
            send(&mut ledger, &scenario, id, 1, 2, 11, 0),
            Decision::Rejected(Reason::InsufficientFunds)
        );
    }
    assert_eq!(ledger.spendable(1), 10);
    assert_eq!(
        send(&mut ledger, &scenario, 4, 1, 2, 15, 0),
        Decision::Accepted
    );
    assert_eq!(ledger.spendable(1), 5);
    assert_eq!(ledger.balances(), &[0, 5, 25]);
}

#[test]
fn generator_follows_rule_no_out_of_order_cascade() {
    let mut deferred = Scenario::new(31, 5_000);
    deferred.accounts = 20;
    deferred.initial_balance = 200;
    deferred.spend_rule = SpendRule::DeferredTwoEpochs;
    deferred.epoch_length = Some(50);
    deferred.validate().unwrap();

    let mut generator = TraceGenerator::new(&deferred);
    let payments: Vec<_> = generator.by_ref().collect();
    let intended = generator.intended_outcomes().to_vec();
    let mut ledger = ReferenceLedger::new(&deferred);
    let decisions: Vec<_> = payments
        .iter()
        .map(|payment| ledger.apply(payment))
        .collect();
    assert_eq!(decisions, intended);

    let mut seen_ids = HashSet::new();
    let mut next_seq = vec![0_u64; deferred.accounts as usize];
    let mut injected_out_of_order = 0_u64;
    for (payment, decision) in payments.iter().zip(&decisions) {
        let payer = payment.payer as usize;
        if !seen_ids.insert(payment.id) {
            assert_eq!(*decision, Decision::Rejected(Reason::Duplicate));
            continue;
        }
        if payment.seq != next_seq[payer] {
            assert_eq!(*decision, Decision::Rejected(Reason::OutOfOrder));
            injected_out_of_order += 1;
            continue;
        }
        assert_ne!(*decision, Decision::Rejected(Reason::OutOfOrder));
        if *decision == Decision::Accepted {
            next_seq[payer] += 1;
        }
    }

    let deferred_run = manifest::run(&deferred);
    assert_eq!(deferred_run.counts.out_of_order, injected_out_of_order);
    assert_eq!(
        deferred_run
            .manifest
            .iter()
            .map(|entry| entry.decision)
            .collect::<Vec<_>>(),
        intended
    );
    let deferred_total: u128 = ledger
        .balances()
        .iter()
        .map(|balance| u128::from(*balance))
        .sum();
    assert_eq!(
        deferred_total,
        u128::from(deferred.initial_balance) * u128::from(deferred.accounts)
    );

    let mut immediate = deferred.clone();
    immediate.spend_rule = SpendRule::Immediate;
    immediate.epoch_length = None;
    let immediate_run = manifest::run(&immediate);
    assert!(
        deferred_run.counts.insufficient_funds > immediate_run.counts.insufficient_funds,
        "deferred={} immediate={}",
        deferred_run.counts.insufficient_funds,
        immediate_run.counts.insufficient_funds
    );
}

#[test]
fn epoch_from_position_boundary() {
    let scenario = deferred_scenario(2);
    assert_eq!(scenario.epoch_of(1), Some(0));
    assert_eq!(scenario.epoch_of(2), Some(1));
    assert_eq!(scenario.epoch_of(4), Some(2));

    let immediate = Scenario::new(17, 0);
    assert_eq!(immediate.epoch_of(0), None);

    let mut ledger = ReferenceLedger::new(&scenario);
    assert_eq!(
        send(&mut ledger, &scenario, 0, 2, 0, 11, 0),
        Decision::Rejected(Reason::InsufficientFunds)
    );
    assert_eq!(
        send(&mut ledger, &scenario, 1, 0, 1, 10, 0),
        Decision::Accepted
    );
    assert_eq!(
        send(&mut ledger, &scenario, 2, 1, 2, 15, 0),
        Decision::Rejected(Reason::InsufficientFunds)
    );
    assert_eq!(
        send(&mut ledger, &scenario, 3, 1, 2, 15, 0),
        Decision::Rejected(Reason::InsufficientFunds)
    );
    assert_eq!(
        send(&mut ledger, &scenario, 4, 1, 2, 15, 0),
        Decision::Accepted
    );
}

#[test]
fn empty_epoch_and_epoch_with_only_rejections() {
    let scenario = deferred_scenario(2);
    let mut ledger = ReferenceLedger::new(&scenario);

    let credit = signed(&scenario, 0, 0, 1, 10, 0);
    assert_eq!(ledger.apply(&credit), Decision::Accepted);
    assert_eq!(ledger.apply(&credit), Decision::Rejected(Reason::Duplicate));
    for id in 1..=2 {
        assert_eq!(
            send(&mut ledger, &scenario, id, 1, 2, 11, 0),
            Decision::Rejected(Reason::InsufficientFunds)
        );
    }
    assert_eq!(
        send(&mut ledger, &scenario, 3, 1, 2, 15, 0),
        Decision::Accepted
    );

    let empty_scenario = deferred_scenario(2);
    let empty_run = manifest::run(&empty_scenario);
    let initial_hash = ReferenceLedger::new(&empty_scenario).state_hash();
    assert_eq!(empty_run.final_hash, initial_hash);
    assert_eq!(empty_run.counts, Counts::default());
}

#[test]
fn scenario_spend_rule_validation() {
    let constructed = Scenario::new(1, 0);
    assert_eq!(constructed.spend_rule, SpendRule::Immediate);
    assert_eq!(constructed.epoch_length, None);

    let default = Scenario::from_toml("seed = 1\npayments = 0\n").unwrap();
    assert_eq!(default.spend_rule, SpendRule::Immediate);
    assert_eq!(default.epoch_length, None);

    let missing_epoch =
        Scenario::from_toml("seed = 1\npayments = 1\nspend_rule = \"deferred_two_epochs\"\n")
            .unwrap_err();
    assert_eq!(
        missing_epoch.to_string(),
        "deferred_two_epochs requires epoch_length"
    );

    let zero_epoch = Scenario::from_toml(
        "seed = 1\npayments = 1\nspend_rule = \"deferred_two_epochs\"\nepoch_length = 0\n",
    )
    .unwrap_err();
    assert_eq!(zero_epoch.to_string(), "epoch_length must be positive");

    let immediate_epoch =
        Scenario::from_toml("seed = 1\npayments = 1\nepoch_length = 10\n").unwrap_err();
    assert_eq!(
        immediate_epoch.to_string(),
        "epoch_length only applies to deferred_two_epochs"
    );

    assert!(Scenario::from_toml(
        "seed = 1\npayments = 1\nspend_rule = \"unknown\"\nepoch_length = 10\n"
    )
    .is_err());
}
