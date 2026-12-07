//! Centralized-engine baseline (E12). Accounts are sharded across worker threads by
//! `account % shards`. A payment is routed to its payer's shard worker, which checks the payer
//! signature and then locks the payer's and payee's shards (in index order) to debit and credit.
//! An optional delay is spent holding both locks on cross-shard transfers, modeling the
//! coordination a distributed ledger needs. Same trace and signature check as the engine bench;
//! no Commonware countersignature, so absolute rates favor this baseline.

use payments_bench::environment::Environment;
use payments_core::{strategy::Admission, Payment, Scenario, TraceGenerator};
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    slice,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    name: String,
    scenario: PathBuf,
    shards: Vec<usize>,
    repetitions: u32,
    #[serde(default)]
    warmup: u32,
    #[serde(default)]
    cross_shard_delay_us: Vec<u64>,
    #[serde(default = "queue_capacity")]
    queue_capacity: usize,
    #[serde(default = "max_run_seconds")]
    max_run_seconds: f64,
}

fn max_run_seconds() -> f64 {
    60.0
}

fn queue_capacity() -> usize {
    256
}

#[derive(Serialize)]
struct Record<'a> {
    bench: &'a str,
    scenario: &'a str,
    engine: &'static str,
    shards: usize,
    cross_shard_delay_us: u64,
    repetition: u32,
    payments: usize,
    accepted: u64,
    rejected: u64,
    cross_shard: u64,
    wall_seconds: f64,
    accepted_per_second: f64,
    #[serde(flatten)]
    environment: &'a Environment,
}

struct Totals {
    accepted: u64,
    rejected: u64,
    cross_shard: u64,
}

fn run(
    scenario: &Scenario,
    payments: &Arc<Vec<Payment>>,
    shards: usize,
    delay: Duration,
    capacity: usize,
    deadline: Duration,
) -> Result<(Totals, f64), String> {
    let per_shard = scenario.accounts as usize / shards + 1;
    let books: Arc<Vec<Mutex<Vec<u64>>>> = Arc::new(
        (0..shards)
            .map(|_| Mutex::new(vec![scenario.initial_balance; per_shard]))
            .collect(),
    );
    let mut senders = Vec::with_capacity(shards);
    let mut workers = Vec::with_capacity(shards);
    for _ in 0..shards {
        let (sender, receiver) = mpsc::sync_channel::<usize>(capacity);
        senders.push(sender);
        let admission = Admission::new(scenario);
        let accounts = scenario.accounts as usize;
        let (books, payments) = (Arc::clone(&books), Arc::clone(payments));
        workers.push(thread::spawn(move || {
            let mut totals = Totals {
                accepted: 0,
                rejected: 0,
                cross_shard: 0,
            };
            let mut next_seq = vec![0_u64; accounts];
            for index in receiver {
                let payment = &payments[index];
                let (payer, payee) = (payment.payer as usize, payment.payee as usize);
                if payer >= accounts
                    || payee >= accounts
                    || payer == payee
                    || payment.amount == 0
                    || payment.seq != next_seq[payer]
                    || !admission.verify_many(slice::from_ref(payment))[0]
                {
                    totals.rejected += 1;
                    continue;
                }
                let (from, to) = (payer % shards, payee % shards);
                let accepted = if from == to {
                    let mut book = books[from].lock().unwrap();
                    transfer(
                        &mut book,
                        payer / shards,
                        &mut None,
                        payee / shards,
                        payment.amount,
                    )
                } else {
                    totals.cross_shard += 1;
                    let (low, high) = (from.min(to), from.max(to));
                    let mut low_book = books[low].lock().unwrap();
                    let mut high_book = books[high].lock().unwrap();
                    let started = Instant::now();
                    while started.elapsed() < delay {
                        std::hint::spin_loop();
                    }
                    let (payer_book, payee_book) = if from == low {
                        (&mut *low_book, &mut *high_book)
                    } else {
                        (&mut *high_book, &mut *low_book)
                    };
                    transfer(
                        payer_book,
                        payer / shards,
                        &mut Some(payee_book),
                        payee / shards,
                        payment.amount,
                    )
                };
                if accepted {
                    next_seq[payer] += 1;
                    totals.accepted += 1;
                } else {
                    totals.rejected += 1;
                }
            }
            totals
        }));
    }
    let started = Instant::now();
    let mut over_deadline = false;
    for (index, payment) in payments.iter().enumerate() {
        if index % 1024 == 0 && started.elapsed() > deadline {
            over_deadline = true;
            break;
        }
        senders[payment.payer as usize % shards]
            .send(index)
            .expect("worker stopped");
    }
    drop(senders);
    let mut sum = Totals {
        accepted: 0,
        rejected: 0,
        cross_shard: 0,
    };
    for worker in workers {
        let totals = worker.join().expect("worker panicked");
        sum.accepted += totals.accepted;
        sum.rejected += totals.rejected;
        sum.cross_shard += totals.cross_shard;
    }
    let elapsed = started.elapsed();
    if over_deadline || elapsed > deadline {
        return Err(format!(
            "run exceeded max_run_seconds ({:.0}s) at {shards} shards",
            deadline.as_secs_f64()
        ));
    }
    Ok((sum, elapsed.as_secs_f64()))
}

fn transfer(
    payer_book: &mut [u64],
    payer: usize,
    payee_book: &mut Option<&mut Vec<u64>>,
    payee: usize,
    amount: u64,
) -> bool {
    let Some(debited) = payer_book[payer].checked_sub(amount) else {
        return false;
    };
    let credit = match payee_book {
        Some(book) => &mut book[payee],
        None => &mut payer_book[payee],
    };
    let Some(credited) = credit.checked_add(amount) else {
        return false;
    };
    *credit = credited;
    payer_book[payer] = debited;
    true
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (config_path, out) = match (args.next(), args.next()) {
        (Some(config), Some(out)) => (PathBuf::from(config), PathBuf::from(out)),
        _ => return Err("usage: central <config.toml> <output-dir>".into()),
    };
    let config: Config = toml::from_str(&fs::read_to_string(&config_path)?)?;
    let base = config_path.parent().unwrap_or(Path::new("."));
    let scenario = Scenario::load(base.join(&config.scenario))?;
    let scenario_name = config
        .scenario
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scenario")
        .to_string();
    let payments = Arc::new(TraceGenerator::new(&scenario).collect::<Vec<_>>());
    let environment = Environment::capture();
    fs::create_dir_all(&out)?;
    let mut records = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(out.join("records.jsonl.partial"))?;
    let delays = if config.cross_shard_delay_us.is_empty() {
        vec![0]
    } else {
        config.cross_shard_delay_us.clone()
    };
    for &delay_us in &delays {
        for &shards in &config.shards {
            for repetition in 0..config.warmup + config.repetitions {
                let (totals, wall_seconds) = run(
                    &scenario,
                    &payments,
                    shards,
                    Duration::from_micros(delay_us),
                    config.queue_capacity,
                    Duration::from_secs_f64(config.max_run_seconds),
                )?;
                if repetition < config.warmup {
                    continue;
                }
                let record = Record {
                    bench: &config.name,
                    scenario: &scenario_name,
                    engine: "central-sharded",
                    shards,
                    cross_shard_delay_us: delay_us,
                    repetition: repetition - config.warmup,
                    payments: payments.len(),
                    accepted: totals.accepted,
                    rejected: totals.rejected,
                    cross_shard: totals.cross_shard,
                    wall_seconds,
                    accepted_per_second: totals.accepted as f64 / wall_seconds,
                    environment: &environment,
                };
                writeln!(records, "{}", serde_json::to_string(&record)?)?;
                println!(
                    "delay={delay_us}us shards={shards} rep={} accepted/s={:.0}",
                    record.repetition, record.accepted_per_second
                );
            }
        }
    }
    drop(records);
    fs::rename(out.join("records.jsonl.partial"), out.join("records.jsonl"))?;
    Ok(())
}
