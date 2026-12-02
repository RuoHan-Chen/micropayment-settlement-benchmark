//! Closed- and open-loop drivers for the operator engine.

use crate::{
    config::Limits,
    environment::Environment,
    finite::process_cpu_seconds,
    output::write_records_with_csv_exclusions,
    saturation::{censored_percentile_ms, slope_with_upper_bound},
    watchdog::Watchdog,
};
use payments_client::{Client, Namespace, SignedRequest, NAMESPACE_BYTES};
use payments_core::{
    ledger::{Decision, ReferenceLedger},
    manifest,
    scenario::{Scenario, SpendRule},
    trace::Payment,
    TraceGenerator,
};
use payments_engine::{
    BajillionAuthorizer, BajillionSettler, BajillionValidator, Engine, EngineConfig, EngineReport,
    OutcomeSink, ThreadRole, ValidatorMode,
};
use rand::seq::SliceRandom;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const SHUFFLE_SEED: u64 = 0x6f70_6572_6174_6f72;
const DEFAULT_QUEUE_CAPACITY: usize = 256;
const SAFETY_CHECK_INTERVAL: usize = 1_024;

type BajillionEngine = Engine<BajillionAuthorizer, BajillionSettler, BajillionValidator>;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DriverKind {
    #[default]
    Closed,
    Open,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConcurrentValidator {
    concurrent: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ValidatorConfig {
    Deferred(ValidatorName),
    Concurrent(ConcurrentValidator),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValidatorName {
    Deferred,
}

impl ValidatorConfig {
    fn threads(&self) -> usize {
        match self {
            Self::Deferred(_) => 0,
            Self::Concurrent(config) => config.concurrent,
        }
    }

    fn engine_mode(&self) -> ValidatorMode {
        match self {
            Self::Deferred(_) => ValidatorMode::Deferred,
            Self::Concurrent(config) => ValidatorMode::Concurrent {
                threads: config.concurrent,
            },
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Deferred(_) => "deferred".to_string(),
            Self::Concurrent(config) => format!("concurrent_{}", config.concurrent),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineRunConfig {
    pub lanes: usize,
    pub validator: ValidatorConfig,
    /// Overrides the bench-wide driver for mixed smoke configurations.
    #[serde(default)]
    pub driver: Option<DriverKind>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineBenchConfig {
    pub name: String,
    pub scenario: PathBuf,
    pub runs: Vec<EngineRunConfig>,
    #[serde(default)]
    pub driver: DriverKind,
    pub repetitions: u32,
    #[serde(default)]
    pub warmup: u32,
    #[serde(default = "enabled")]
    pub seed_check: bool,
    #[serde(default)]
    pub oversubscribed: bool,
    #[serde(default = "default_queue_capacity")]
    pub queue_capacity: usize,
    #[serde(default)]
    pub offered_rates: Vec<f64>,
    #[serde(default)]
    pub shuffle_rates: bool,
    #[serde(default = "default_warmup_seconds")]
    pub warmup_seconds: f64,
    #[serde(default = "default_measure_seconds")]
    pub measure_seconds: f64,
    #[serde(default = "default_queue_sample_interval_ms")]
    pub queue_sample_interval_ms: u64,
    #[serde(default = "default_p99_limit_ms")]
    pub p99_limit_ms: f64,
    #[serde(default = "default_final_window_fraction")]
    pub final_window_fraction: f64,
    #[serde(default = "default_queue_slope_tolerance")]
    pub queue_slope_tolerance: f64,
    #[serde(default = "default_final_queue_limit")]
    pub final_queue_limit: f64,
    #[serde(default)]
    pub limits: Limits,
}

impl EngineBenchConfig {
    pub fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        let config: Self = toml::from_str(&std::fs::read_to_string(path)?)?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), Box<dyn Error>> {
        if self.name.is_empty() || self.runs.is_empty() {
            return Err("name and runs must not be empty".into());
        }
        if self.repetitions == 0 || self.queue_capacity == 0 {
            return Err("repetitions and queue_capacity must be positive".into());
        }
        let any_open = self
            .runs
            .iter()
            .any(|run| run.driver.unwrap_or(self.driver) == DriverKind::Open);
        if any_open {
            if self.offered_rates.is_empty()
                || self
                    .offered_rates
                    .iter()
                    .any(|rate| !rate.is_finite() || *rate <= 0.0)
            {
                return Err("open-loop offered_rates must be positive and non-empty".into());
            }
            let duration = self.warmup_seconds + self.measure_seconds;
            if !self.warmup_seconds.is_finite()
                || self.warmup_seconds <= 0.0
                || !self.measure_seconds.is_finite()
                || self.measure_seconds <= 0.0
                || !duration.is_finite()
                || duration > self.limits.max_run_seconds
            {
                return Err("open-loop windows must be positive and within max_run_seconds".into());
            }
            if self.queue_sample_interval_ms == 0 {
                return Err("queue_sample_interval_ms must be positive".into());
            }
            let final_window_samples = self.measure_seconds * self.final_window_fraction * 1_000.0
                / self.queue_sample_interval_ms as f64;
            if !self.final_window_fraction.is_finite()
                || self.final_window_fraction <= 0.0
                || self.final_window_fraction > 1.0
                || final_window_samples < 3.0
            {
                return Err("final window must contain at least three queue samples".into());
            }
            if !self.p99_limit_ms.is_finite()
                || self.p99_limit_ms <= 0.0
                || !self.queue_slope_tolerance.is_finite()
                || !(0.0..1.0).contains(&self.queue_slope_tolerance)
                || !self.final_queue_limit.is_finite()
                || !(0.0..=1.0).contains(&self.final_queue_limit)
            {
                return Err("open-loop limits and fractions are out of range".into());
            }
        }
        let limits = &self.limits;
        if !(limits.max_rss_gib > 0.0
            && limits.max_rss_gib <= 12.0
            && limits.max_run_seconds > 0.0
            && limits.max_run_seconds <= 120.0)
            || limits.rss_sample_interval_ms == 0
            || limits.rss_sample_interval_ms > 1_000
        {
            return Err("limits must stay within the harness safety bounds".into());
        }
        for run in &self.runs {
            if run.lanes == 0 {
                return Err("each run requires at least one lane".into());
            }
            if matches!(run.validator, ValidatorConfig::Concurrent(ref validator) if validator.concurrent == 0)
            {
                return Err("concurrent validator threads must be positive".into());
            }
            validate_processor_budget(run.lanes, run.validator.threads(), self.oversubscribed)?;
        }
        Ok(())
    }

    fn validate_scenario(&self, scenario: &Scenario) -> Result<(), Box<dyn Error>> {
        for run in &self.runs {
            if scenario.spend_rule == SpendRule::Immediate && run.lanes != 1 {
                return Err("Immediate scenarios are supported only with one lane".into());
            }
            if scenario.spend_rule != SpendRule::Immediate
                && scenario.spend_rule != SpendRule::DeferredTwoEpochs
            {
                return Err("engine bench scenarios must use deferred_two_epochs".into());
            }
            if run.driver.unwrap_or(self.driver) == DriverKind::Open {
                for rate in &self.offered_rates {
                    let offered = (rate * (self.warmup_seconds + self.measure_seconds)).ceil();
                    if !offered.is_finite() || offered > scenario.payments as f64 {
                        return Err(format!(
                            "scenario has too few payments for offered rate {rate}"
                        )
                        .into());
                    }
                }
            }
        }
        Ok(())
    }

    fn load_scenario(&self, config_path: &Path) -> Result<Scenario, Box<dyn Error>> {
        let base = config_path.parent().unwrap_or(Path::new("."));
        let scenario = Scenario::load(base.join(&self.scenario))?;
        self.validate_scenario(&scenario)?;
        Ok(scenario)
    }
}

fn enabled() -> bool {
    true
}

fn default_queue_capacity() -> usize {
    DEFAULT_QUEUE_CAPACITY
}

fn default_warmup_seconds() -> f64 {
    0.25
}

fn default_measure_seconds() -> f64 {
    1.0
}

fn default_queue_sample_interval_ms() -> u64 {
    10
}

fn default_p99_limit_ms() -> f64 {
    10.0
}

fn default_final_window_fraction() -> f64 {
    0.5
}

fn default_queue_slope_tolerance() -> f64 {
    0.001
}

fn default_final_queue_limit() -> f64 {
    0.01
}

pub fn validate_processor_budget(
    lanes: usize,
    validators: usize,
    oversubscribed: bool,
) -> Result<(), String> {
    if lanes == 0 {
        return Err("at least one lane is required".to_string());
    }
    let workers = lanes
        .checked_add(validators)
        .ok_or_else(|| "lane and validator count overflow".to_string())?;
    if workers > 6 && !oversubscribed {
        return Err(format!(
            "L + V must be at most 6 unless oversubscribed=true (got {workers})"
        ));
    }
    Ok(())
}

pub fn cpu_assignments(lanes: usize, validators: usize) -> BTreeMap<String, usize> {
    let mut assignments = BTreeMap::new();
    assignments.insert("driver".to_string(), 0);
    assignments.insert("settlement".to_string(), 1);
    for lane in 0..lanes {
        assignments.insert(format!("lane_{lane}"), lane + 2);
    }
    for validator in 0..validators {
        assignments.insert(format!("validator_{validator}"), lanes + validator + 2);
    }
    assignments
}

#[derive(Clone)]
struct Pinning {
    planned: BTreeMap<String, usize>,
    enabled: bool,
    initial_reason: Option<String>,
    actual: Arc<Mutex<BTreeMap<String, Option<usize>>>>,
    errors: Arc<Mutex<Vec<String>>>,
}

impl Pinning {
    fn new(lanes: usize, validators: usize, open_scheduler: bool) -> Self {
        let mut planned = cpu_assignments(lanes, validators);
        if open_scheduler {
            planned.insert("driver_scheduler".to_string(), 0);
        }
        let available = thread::available_parallelism().map_or(1, |value| value.get());
        let required = planned.values().copied().collect::<BTreeSet<_>>().len();
        let initial_reason = (available < required).then(|| {
            format!("available_parallelism reports {available} CPUs; {required} are required")
        });
        let actual = planned
            .keys()
            .map(|role| (role.clone(), None))
            .collect::<BTreeMap<_, _>>();
        Self {
            planned,
            enabled: initial_reason.is_none(),
            initial_reason,
            actual: Arc::new(Mutex::new(actual)),
            errors: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn apply(&self, role: &str) {
        if !self.enabled {
            return;
        }
        let Some(cpu) = self.planned.get(role).copied() else {
            if let Ok(mut errors) = self.errors.lock() {
                errors.push(format!("no CPU assignment exists for role {role}"));
            }
            return;
        };
        match pin_current_thread(cpu) {
            Ok(()) => {
                if let Ok(mut actual) = self.actual.lock() {
                    actual.insert(role.to_string(), Some(cpu));
                }
            }
            Err(error) => {
                if let Ok(mut errors) = self.errors.lock() {
                    errors.push(format!("{role} CPU {cpu}: {error}"));
                }
            }
        }
    }

    fn apply_driver(&self) {
        self.apply("driver");
    }

    fn apply_driver_scheduler(&self) {
        self.apply("driver_scheduler");
    }

    fn thread_hook(&self) -> Option<Arc<dyn Fn(ThreadRole) + Send + Sync>> {
        if !self.enabled {
            return None;
        }
        let pinning = self.clone();
        Some(Arc::new(move |role| match role {
            ThreadRole::Lane(lane) => pinning.apply(&format!("lane_{lane}")),
            ThreadRole::Settlement => pinning.apply("settlement"),
            ThreadRole::Validator(index) => pinning.apply(&format!("validator_{index}")),
        }))
    }

    fn result(&self) -> (bool, Option<String>, BTreeMap<String, Option<usize>>) {
        let actual = self
            .actual
            .lock()
            .map(|actual| actual.clone())
            .unwrap_or_default();
        let errors = self
            .errors
            .lock()
            .map(|errors| errors.clone())
            .unwrap_or_default();
        let pinned = self.enabled
            && errors.is_empty()
            && !actual.is_empty()
            && actual.values().all(Option::is_some);
        let reason = self.initial_reason.clone().or_else(|| {
            if !errors.is_empty() {
                Some(errors.join("; "))
            } else if !pinned {
                Some("not all thread roles were pinned".to_string())
            } else {
                None
            }
        });
        (pinned, reason, actual)
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn pin_current_thread(cpu: usize) -> Result<(), String> {
    if cpu >= std::mem::size_of::<libc::cpu_set_t>() * 8 {
        return Err("CPU id is outside cpu_set_t".to_string());
    }
    // SAFETY: the set is initialized before CPU_SET writes the selected in-range CPU, and the
    // kernel reads exactly the cpu_set_t size passed to sched_setaffinity.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    unsafe {
        libc::CPU_ZERO(&mut set);
        libc::CPU_SET(cpu, &mut set);
        if libc::sched_setaffinity(
            0,
            std::mem::size_of::<libc::cpu_set_t>(),
            &set as *const libc::cpu_set_t,
        ) != 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn pin_current_thread(_cpu: usize) -> Result<(), String> {
    Err("CPU affinity is supported only on Linux".to_string())
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineRecord {
    pub bench: String,
    pub scenario: String,
    pub driver: DriverKind,
    pub repetition: u32,
    pub order_index: usize,
    pub lanes: usize,
    pub validators: usize,
    pub validator_mode: String,
    pub oversubscribed: bool,
    pub pinned: bool,
    pub pinning_reason: Option<String>,
    pub cpu_assignment: BTreeMap<String, Option<usize>>,
    pub offered_rate: Option<f64>,
    pub accepted: u64,
    pub rejected: u64,
    pub accepted_in_window: Option<u64>,
    pub lane_payments: Vec<u64>,
    pub lane_busy_seconds: Vec<f64>,
    pub lane_busy_fraction: Vec<f64>,
    pub lane_backpressure_wait_seconds: Vec<f64>,
    pub epoch_handoff_ms: Vec<Vec<f64>>,
    pub epoch_credits_ms: Vec<f64>,
    pub wall_seconds: f64,
    pub accepted_per_second: f64,
    pub throughput_kind: &'static str,
    pub settled_elapsed_seconds: Option<f64>,
    pub settled_throughput: Option<f64>,
    /// Total time spent inside bounded submit calls, reported separately.
    pub submit_wait_ns_total: u64,
    /// Closed-loop submit-to-outcome latency (includes bounded-queue wait); descriptive only.
    pub latency_p50_ms: Option<f64>,
    /// Closed-loop submit-to-outcome latency (includes bounded-queue wait); descriptive only.
    pub latency_p95_ms: Option<f64>,
    /// Closed-loop submit-to-outcome latency (includes bounded-queue wait); descriptive only.
    pub latency_p99_ms: Option<f64>,
    /// Closed-loop submit-to-outcome latency (includes bounded-queue wait); descriptive only.
    pub latency_max_ms: Option<f64>,
    pub warmup_seconds: Option<f64>,
    pub measure_seconds: Option<f64>,
    pub queue_final_depth: Option<u64>,
    pub queue_max_depth: Option<u64>,
    pub queue_slope: Option<f64>,
    pub queue_slope_upper_95: Option<f64>,
    pub pass_correctness: Option<bool>,
    pub pass_p99: Option<bool>,
    pub pass_final_queue: Option<bool>,
    pub pass_queue_slope: Option<bool>,
    pub backpressure_events: u64,
    pub closes: u64,
    pub closes_valid: u64,
    pub closes_invalid: u64,
    pub max_validator_backlog: u64,
    pub cpu_seconds: f64,
    pub peak_rss_bytes: u64,
    pub decisions_match: bool,
    pub correctness_error: Option<String>,
    pub balances_match: bool,
    pub engine_valid: bool,
    pub faults: u64,
    pub valid: bool,
    pub limit_reason: Option<String>,
    pub seed: u64,
    #[serde(flatten)]
    pub environment: Environment,
}

struct PreparedScenario {
    name: String,
    payments: Vec<Payment>,
    decisions: Vec<Decision>,
}

fn prepare_scenario(
    scenario: &Scenario,
    path: &Path,
    seed_check: bool,
) -> Result<PreparedScenario, Box<dyn Error>> {
    let answer = manifest::run(scenario);
    let payments = TraceGenerator::new(scenario).collect::<Vec<_>>();
    let decisions = answer
        .manifest
        .iter()
        .map(|entry| entry.decision)
        .collect::<Vec<_>>();
    if payments.len() != decisions.len() {
        return Err("trace and answer key lengths differ".into());
    }
    if seed_check {
        let repeated = TraceGenerator::new(scenario).collect::<Vec<_>>();
        if repeated.len() != payments.len()
            || repeated
                .iter()
                .zip(&payments)
                .any(|(left, right)| left.canonical_bytes() != right.canonical_bytes())
        {
            return Err("scenario seed did not reproduce an identical payment trace".into());
        }
    }
    let mut ledger = ReferenceLedger::new(scenario);
    for (payment, expected) in payments.iter().zip(&decisions) {
        if ledger.apply(payment) != *expected {
            return Err("manifest decisions diverged from ReferenceLedger".into());
        }
    }
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("scenario path has no file name")?
        .to_string();
    Ok(PreparedScenario {
        name,
        payments,
        decisions,
    })
}

fn prepare_requests(
    scenario: &Scenario,
    payments: &[Payment],
    decisions: &[Decision],
) -> Vec<Option<Box<SignedRequest>>> {
    let mut client = Client::new(scenario, Namespace::new(NAMESPACE_BYTES));
    let mut requests = Vec::with_capacity(payments.len());
    let epoch_length = scenario.epoch_length;
    for (position, (payment, decision)) in payments.iter().zip(decisions).enumerate() {
        let request = client
            .prepare(payment)
            .map(|prepared| client.record(prepared, *decision == Decision::Accepted))
            .map(Box::new);
        requests.push(request);
        if let Some(length) = epoch_length {
            if scenario.spend_rule == SpendRule::DeferredTwoEpochs
                && (position as u64 + 1).is_multiple_of(length)
            {
                client.roll_epoch();
            }
        }
    }
    requests
}

fn reference_balances(scenario: &Scenario, payments: &[Payment], count: usize) -> Vec<u64> {
    let mut ledger = ReferenceLedger::new(scenario);
    for payment in payments.iter().take(count) {
        ledger.apply(payment);
    }
    ledger.balances().to_vec()
}

type StartQueues = Arc<Vec<Mutex<VecDeque<usize>>>>;
type StartTimes = Arc<Mutex<Vec<Option<Instant>>>>;
type QueueSampleMark = (Instant, usize);

struct TimedOutcome {
    id: u64,
    position: Option<usize>,
    decision: Decision,
    completed_at: Instant,
    latency_ns: Option<u64>,
}

struct TimedSink {
    lane: usize,
    starts: StartQueues,
    sender: Sender<TimedOutcome>,
}

impl OutcomeSink for TimedSink {
    fn record(&mut self, payment_id: u64, decision: Decision) {
        let completed_at = Instant::now();
        let start = self
            .starts
            .get(self.lane)
            .and_then(|starts| starts.lock().ok())
            .and_then(|mut starts| starts.pop_front());
        let _ = self.sender.send(TimedOutcome {
            id: payment_id,
            position: start,
            decision,
            completed_at,
            latency_ns: None,
        });
    }
}

fn timed_sinks(
    lanes: usize,
    positions: usize,
) -> (
    Vec<Box<dyn OutcomeSink>>,
    Receiver<TimedOutcome>,
    StartQueues,
    StartTimes,
) {
    let (sender, receiver) = mpsc::channel();
    let starts = Arc::new(
        (0..lanes)
            .map(|_| Mutex::new(VecDeque::new()))
            .collect::<Vec<_>>(),
    );
    let start_times = Arc::new(Mutex::new(vec![None; positions]));
    let sinks = (0..lanes)
        .map(|lane| {
            Box::new(TimedSink {
                lane,
                starts: Arc::clone(&starts),
                sender: sender.clone(),
            }) as Box<dyn OutcomeSink>
        })
        .collect();
    (sinks, receiver, starts, start_times)
}

fn routed_lane(payer: u32, accounts: u32, lanes: usize) -> usize {
    if payer < accounts {
        payer as usize % lanes
    } else {
        0
    }
}

fn record_start(
    starts: &StartQueues,
    payer: u32,
    accounts: u32,
    lanes: usize,
    position: usize,
    at: Option<Instant>,
    start_times: &StartTimes,
) {
    if let Some(at) = at {
        record_start_time(start_times, position, at);
    }
    if let Some(queue) = starts.get(routed_lane(payer, accounts, lanes)) {
        if let Ok(mut queue) = queue.lock() {
            queue.push_back(position);
        }
    }
}

fn record_start_time(start_times: &StartTimes, position: usize, at: Instant) {
    if let Ok(mut start_times) = start_times.lock() {
        if let Some(start_time) = start_times.get_mut(position) {
            *start_time = Some(at);
        }
    }
}

fn assign_latencies(outcomes: &mut [TimedOutcome], start_times: &StartTimes) {
    let Ok(start_times) = start_times.lock() else {
        return;
    };
    for outcome in outcomes {
        outcome.latency_ns = outcome
            .position
            .and_then(|position| start_times.get(position).copied().flatten())
            .map(|at| {
                outcome
                    .completed_at
                    .saturating_duration_since(at)
                    .as_nanos() as u64
            });
    }
}

fn create_engine(
    scenario: Scenario,
    run: &EngineRunConfig,
    queue_capacity: usize,
    pinning: &Pinning,
    sinks: Vec<Box<dyn OutcomeSink>>,
) -> Result<BajillionEngine, String> {
    let accounts = Client::new(&scenario, Namespace::new(NAMESPACE_BYTES))
        .accounts()
        .to_vec();
    Engine::new(
        EngineConfig {
            lanes: run.lanes,
            queue_capacity,
            scenario,
            on_thread_start: pinning.thread_hook(),
            validator: run.validator.engine_mode(),
        },
        BajillionAuthorizer::new(accounts),
        sinks,
        BajillionSettler::new(),
        BajillionValidator::new(),
    )
    .map_err(|error| error.to_string())
}

fn mark_boundary(
    engine: &BajillionEngine,
    scenario: &Scenario,
    position: usize,
    next_epoch: &mut u64,
) -> Result<(), String> {
    if let Some(length) = scenario.epoch_length {
        if scenario.spend_rule == SpendRule::DeferredTwoEpochs
            && (position as u64 + 1).is_multiple_of(length)
        {
            engine
                .end_epoch(*next_epoch)
                .map_err(|error| error.to_string())?;
            *next_epoch += 1;
        }
    }
    Ok(())
}

fn finish_epochs(
    engine: &BajillionEngine,
    scenario: &Scenario,
    count: usize,
    next_epoch: u64,
) -> Result<(), String> {
    if count == 0 {
        return Ok(());
    }
    if scenario.spend_rule == SpendRule::Immediate {
        return engine.end_epoch(0).map_err(|error| error.to_string());
    }
    let length = scenario
        .epoch_length
        .ok_or_else(|| "deferred scenario has no epoch_length".to_string())?;
    if !(count as u64).is_multiple_of(length) {
        engine
            .end_epoch(next_epoch)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn driver_limit_reason(
    watchdog: &Watchdog,
    start: Instant,
    max_run: Duration,
) -> Option<&'static str> {
    if watchdog.over_limit() {
        Some("memory_or_swap_limit")
    } else if start.elapsed() > max_run {
        Some("time_limit")
    } else {
        None
    }
}

struct PerfControl {
    control: File,
    acknowledgement: BufReader<File>,
    enabled: bool,
}

impl PerfControl {
    fn from_environment(measured: bool) -> Result<Option<Self>, String> {
        if !measured {
            return Ok(None);
        }
        let control_path = std::env::var_os("PAYMENTS_PERF_CTL_FIFO");
        let acknowledgement_path = std::env::var_os("PAYMENTS_PERF_ACK_FIFO");
        match (control_path, acknowledgement_path) {
            (None, None) => Ok(None),
            (Some(_), None) | (None, Some(_)) => Err(
                "PAYMENTS_PERF_CTL_FIFO and PAYMENTS_PERF_ACK_FIFO must be set together"
                    .to_string(),
            ),
            (Some(control_path), Some(acknowledgement_path)) => {
                let control =
                    OpenOptions::new()
                        .write(true)
                        .open(&control_path)
                        .map_err(|error| {
                            format!(
                                "open perf control FIFO {}: {error}",
                                PathBuf::from(&control_path).display()
                            )
                        })?;
                let acknowledgement = OpenOptions::new()
                    .read(true)
                    .open(&acknowledgement_path)
                    .map_err(|error| {
                        format!(
                            "open perf acknowledgement FIFO {}: {error}",
                            PathBuf::from(&acknowledgement_path).display()
                        )
                    })?;
                Ok(Some(Self {
                    control,
                    acknowledgement: BufReader::new(acknowledgement),
                    enabled: false,
                }))
            }
        }
    }

    fn command(&mut self, command: &str) -> Result<(), String> {
        self.control
            .write_all(format!("{command}\n").as_bytes())
            .map_err(|error| format!("write perf {command} command: {error}"))?;
        self.control
            .flush()
            .map_err(|error| format!("flush perf {command} command: {error}"))?;
        if command == "enable" {
            self.enabled = true;
        }
        let mut acknowledgement = String::new();
        self.acknowledgement
            .read_line(&mut acknowledgement)
            .map_err(|error| format!("read perf {command} acknowledgement: {error}"))?;
        let acknowledgement = acknowledgement
            .trim_matches(|character: char| character == '\0' || character.is_whitespace());
        if acknowledgement != "ack" {
            return Err(format!(
                "unexpected perf {command} acknowledgement: {:?}",
                acknowledgement
            ));
        }
        if command == "disable" {
            self.enabled = false;
        }
        Ok(())
    }
}

impl Drop for PerfControl {
    fn drop(&mut self) {
        if self.enabled {
            let _ = self.command("disable");
        }
    }
}

struct DriverRuntime {
    pinning: Pinning,
    watchdog: Arc<Watchdog>,
    max_run: Duration,
    profile_control: bool,
}

struct ClosedOutput {
    report: EngineReport,
    outcomes: Vec<TimedOutcome>,
    first_submit: Option<Instant>,
    expected_outcomes: usize,
    execution_seconds: f64,
    cpu_seconds: f64,
    submit_wait_ns_total: u64,
    limit_reason: Option<&'static str>,
}

fn run_closed(
    scenario: Scenario,
    run: EngineRunConfig,
    queue_capacity: usize,
    runtime: DriverRuntime,
    payments: Vec<Payment>,
    requests: Vec<Option<Box<SignedRequest>>>,
) -> Result<ClosedOutput, String> {
    let DriverRuntime {
        pinning,
        watchdog,
        max_run,
        profile_control,
    } = runtime;
    let (sinks, receiver, starts, start_times) = timed_sinks(run.lanes, payments.len());
    let worker_start_times = Arc::clone(&start_times);
    let worker = thread::spawn(move || {
        pinning.apply_driver();
        let engine = create_engine(scenario.clone(), &run, queue_capacity, &pinning, sinks)?;
        let mut perf_control = PerfControl::from_environment(profile_control)?;
        if let Some(perf_control) = perf_control.as_mut() {
            perf_control.command("enable")?;
        }
        let cpu_start = process_cpu_seconds();
        let start = Instant::now();
        let mut first_submit = None;
        let mut next_epoch = 0;
        let mut submitted_count = 0;
        let mut submit_wait_ns_total = 0u64;
        let mut limit_reason = driver_limit_reason(&watchdog, start, max_run);
        for (position, (payment, request)) in payments.iter().zip(requests).enumerate() {
            if limit_reason.is_some() {
                break;
            }
            let submit_started = Instant::now();
            first_submit.get_or_insert(submit_started);
            record_start(
                &starts,
                payment.payer,
                scenario.accounts,
                run.lanes,
                position,
                None,
                &worker_start_times,
            );
            record_start_time(&worker_start_times, position, submit_started);
            engine
                .submit(payment.clone(), request.map(|request| *request))
                .map_err(|error| error.to_string())?;
            let submit_returned = Instant::now();
            submit_wait_ns_total = submit_wait_ns_total.saturating_add(
                submit_returned
                    .saturating_duration_since(submit_started)
                    .as_nanos() as u64,
            );
            submitted_count = position + 1;
            mark_boundary(&engine, &scenario, position, &mut next_epoch)?;
            if position.is_multiple_of(SAFETY_CHECK_INTERVAL) {
                limit_reason = driver_limit_reason(&watchdog, start, max_run);
            }
        }
        finish_epochs(&engine, &scenario, submitted_count, next_epoch)?;
        let report = engine.shutdown();
        let execution_seconds = start.elapsed().as_secs_f64();
        let cpu_seconds = process_cpu_seconds() - cpu_start;
        if let Some(perf_control) = perf_control.as_mut() {
            perf_control.command("disable")?;
        }
        let report = report.map_err(|error| error.to_string())?;
        Ok::<_, String>((
            report,
            first_submit,
            submitted_count,
            execution_seconds,
            cpu_seconds,
            submit_wait_ns_total,
            limit_reason,
        ))
    });
    let (
        report,
        first_submit,
        expected_outcomes,
        execution_seconds,
        cpu_seconds,
        submit_wait_ns_total,
        limit_reason,
    ) = worker
        .join()
        .map_err(|_| "closed-loop driver thread panicked".to_string())??;
    let mut outcomes = receiver.into_iter().collect::<Vec<_>>();
    outcomes.sort_by_key(|outcome| outcome.position.unwrap_or(usize::MAX));
    assign_latencies(&mut outcomes, &start_times);
    Ok(ClosedOutput {
        report,
        outcomes,
        first_submit,
        expected_outcomes,
        execution_seconds,
        cpu_seconds,
        submit_wait_ns_total,
        limit_reason,
    })
}

enum OpenMessage {
    Submit {
        position: usize,
        payment: Payment,
        request: Option<Box<SignedRequest>>,
    },
    Stop,
}

struct OpenOutput {
    report: EngineReport,
    outcomes: Vec<TimedOutcome>,
    queue_samples: Vec<(f64, u64)>,
    queue_final_depth: u64,
    queue_max_depth: u64,
    offered_total: usize,
    first_measured: usize,
    offered_in_window: usize,
    accepted_in_window: u64,
    measurement_end: Instant,
    wall_seconds: f64,
    execution_seconds: f64,
    cpu_seconds: f64,
    submit_wait_ns_total: u64,
    limit_reason: Option<&'static str>,
}

fn run_open(
    scenario: Scenario,
    run: EngineRunConfig,
    config: &EngineBenchConfig,
    runtime: DriverRuntime,
    payments: &[Payment],
    mut requests: Vec<Option<Box<SignedRequest>>>,
    rate: f64,
) -> Result<OpenOutput, String> {
    let DriverRuntime {
        pinning,
        watchdog,
        max_run,
        ..
    } = runtime;
    let total_seconds = config.warmup_seconds + config.measure_seconds;
    let offered_total = (rate * total_seconds).ceil() as usize;
    if offered_total > payments.len() {
        return Err("open-loop point offers more payments than the scenario contains".to_string());
    }
    let first_measured = (rate * config.warmup_seconds).ceil() as usize;
    let lanes = run.lanes;
    let accounts = scenario.accounts;
    let (sinks, receiver, starts, start_times) = timed_sinks(lanes, offered_total);
    let (message_sender, message_receiver) = mpsc::channel::<OpenMessage>();
    let (ready_sender, ready_receiver) = mpsc::channel::<Result<(), String>>();
    let worker_scenario = scenario.clone();
    let queue_capacity = config.queue_capacity;
    let worker_pinning = pinning.clone();
    let worker = thread::spawn(move || {
        worker_pinning.apply_driver();
        let engine = match create_engine(
            worker_scenario.clone(),
            &run,
            queue_capacity,
            &worker_pinning,
            sinks,
        ) {
            Ok(engine) => engine,
            Err(error) => {
                let _ = ready_sender.send(Err(error.clone()));
                return Err(error);
            }
        };
        let _ = ready_sender.send(Ok(()));
        let cpu_start = process_cpu_seconds();
        let mut next_epoch = 0;
        let mut submitted_count = 0;
        let mut submit_wait_ns_total = 0u64;
        while let Ok(message) = message_receiver.recv() {
            match message {
                OpenMessage::Submit {
                    position,
                    payment,
                    request,
                } => {
                    let request = request.map(|request| *request);
                    let submit_started = Instant::now();
                    engine
                        .submit(payment, request)
                        .map_err(|error| error.to_string())?;
                    submit_wait_ns_total = submit_wait_ns_total.saturating_add(
                        Instant::now()
                            .saturating_duration_since(submit_started)
                            .as_nanos() as u64,
                    );
                    submitted_count = position + 1;
                    mark_boundary(&engine, &worker_scenario, position, &mut next_epoch)?;
                }
                OpenMessage::Stop => break,
            }
        }
        finish_epochs(&engine, &worker_scenario, submitted_count, next_epoch)?;
        let report = engine.shutdown().map_err(|error| error.to_string())?;
        Ok::<_, String>((
            report,
            process_cpu_seconds() - cpu_start,
            submit_wait_ns_total,
        ))
    });
    ready_receiver
        .recv()
        .map_err(|_| "open-loop driver failed before becoming ready".to_string())??;

    pinning.apply_driver_scheduler();
    let start = Instant::now();
    let end = start + Duration::from_secs_f64(total_seconds);
    let run_deadline = start + max_run;
    let sample_interval = Duration::from_millis(config.queue_sample_interval_ms);
    let mut next_position = 0usize;
    let mut next_sample = Duration::from_secs_f64(config.warmup_seconds);
    let mut queue_sample_marks = Vec::new();
    let mut limit_reason = None;
    'schedule: loop {
        let now = Instant::now();
        if let Some(reason) = driver_limit_reason(&watchdog, start, max_run) {
            limit_reason = Some(reason);
            break;
        }
        while next_position < offered_total {
            let offset = scheduled_offset(next_position, rate);
            let scheduled_at = start + offset;
            if scheduled_at > now {
                break;
            }
            record_start(
                &starts,
                payments[next_position].payer,
                accounts,
                lanes,
                next_position,
                Some(scheduled_at),
                &start_times,
            );
            message_sender
                .send(OpenMessage::Submit {
                    position: next_position,
                    payment: payments[next_position].clone(),
                    request: requests[next_position].take(),
                })
                .map_err(|_| {
                    "open-loop driver stopped before all arrivals were submitted".to_string()
                })?;
            next_position += 1;
            if (next_position - 1).is_multiple_of(SAFETY_CHECK_INTERVAL) {
                if let Some(reason) = driver_limit_reason(&watchdog, start, max_run) {
                    limit_reason = Some(reason);
                    break 'schedule;
                }
            }
        }
        let sample_at = Instant::now().min(end);
        if start + next_sample <= sample_at {
            record_queue_sample(
                &mut queue_sample_marks,
                sample_at,
                arrivals_due(
                    sample_at.saturating_duration_since(start),
                    rate,
                    offered_total,
                ),
            );
            while start + next_sample <= sample_at {
                next_sample += sample_interval;
            }
        }
        if now >= end {
            break;
        }
        let next_arrival = if next_position < offered_total {
            start + scheduled_offset(next_position, rate)
        } else {
            end
        };
        let next_event = next_arrival
            .min(start + next_sample)
            .min(end)
            .min(run_deadline);
        wait_until(next_event);
    }
    let measurement_end = limit_reason.map_or(end, |_| Instant::now());
    record_queue_sample(
        &mut queue_sample_marks,
        measurement_end,
        arrivals_due(
            measurement_end.saturating_duration_since(start),
            rate,
            offered_total,
        ),
    );
    message_sender
        .send(OpenMessage::Stop)
        .map_err(|_| "open-loop driver stopped before shutdown".to_string())?;
    drop(message_sender);
    let (report, cpu_seconds, submit_wait_ns_total) = worker
        .join()
        .map_err(|_| "open-loop driver thread panicked".to_string())??;
    let execution_seconds = start.elapsed().as_secs_f64();
    let mut outcomes = receiver.into_iter().collect::<Vec<_>>();
    outcomes.sort_by_key(|outcome| outcome.position.unwrap_or(usize::MAX));
    assign_latencies(&mut outcomes, &start_times);
    let queue_samples = queue_samples_from_outcomes(queue_sample_marks, &outcomes, start);
    let accepted_in_window = outcomes
        .iter()
        .filter(|outcome| {
            outcome
                .position
                .is_some_and(|position| position >= first_measured)
                && outcome.completed_at <= measurement_end
                && outcome.decision == Decision::Accepted
        })
        .count() as u64;
    let queue_final_depth = queue_samples.last().map_or(0, |(_, depth)| *depth);
    let queue_max_depth = queue_samples
        .iter()
        .map(|(_, depth)| *depth)
        .max()
        .unwrap_or(0);
    Ok(OpenOutput {
        report,
        outcomes,
        queue_samples,
        queue_final_depth,
        queue_max_depth,
        offered_total: next_position,
        first_measured,
        offered_in_window: next_position.saturating_sub(first_measured),
        accepted_in_window,
        measurement_end,
        wall_seconds: execution_seconds,
        execution_seconds,
        cpu_seconds,
        submit_wait_ns_total,
        limit_reason,
    })
}

fn scheduled_offset(position: usize, rate: f64) -> Duration {
    Duration::from_nanos((position as f64 / rate * 1e9) as u64)
}

fn arrivals_due(elapsed: Duration, rate: f64, offered_total: usize) -> usize {
    if offered_total == 0 {
        return 0;
    }
    let estimate = (elapsed.as_secs_f64() * rate).floor() as usize;
    let mut due = estimate.saturating_add(1).min(offered_total);
    while due > 0 && scheduled_offset(due - 1, rate) > elapsed {
        due -= 1;
    }
    while due < offered_total && scheduled_offset(due, rate) <= elapsed {
        due += 1;
    }
    due
}

fn wait_until(deadline: Instant) {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return;
        }
        if remaining > Duration::from_micros(200) {
            thread::sleep(remaining - Duration::from_micros(100));
        } else {
            std::hint::spin_loop();
        }
    }
}

fn record_queue_sample(samples: &mut Vec<QueueSampleMark>, sample_at: Instant, submitted: usize) {
    if let Some((last_at, last_submitted)) = samples.last_mut() {
        if *last_at == sample_at {
            *last_submitted = submitted;
            return;
        }
    }
    samples.push((sample_at, submitted));
}

fn queue_samples_from_outcomes(
    samples: Vec<QueueSampleMark>,
    outcomes: &[TimedOutcome],
    start: Instant,
) -> Vec<(f64, u64)> {
    let mut completed_at = outcomes
        .iter()
        .map(|outcome| outcome.completed_at)
        .collect::<Vec<_>>();
    completed_at.sort_unstable();
    samples
        .into_iter()
        .map(|(sample_at, submitted)| {
            let completed = completed_at.partition_point(|at| *at <= sample_at);
            (
                sample_at.saturating_duration_since(start).as_secs_f64(),
                submitted.saturating_sub(completed) as u64,
            )
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct Amendment1Flags {
    pass_correctness: bool,
    pass_p99: bool,
    pass_final_queue: bool,
    pass_queue_slope: bool,
}

fn evaluate_amendment1(
    correctness: bool,
    p99_ms: Option<f64>,
    final_queue: u64,
    offered_in_window: usize,
    slope_upper_95: Option<f64>,
    offered_rate: f64,
    config: &EngineBenchConfig,
) -> Amendment1Flags {
    Amendment1Flags {
        pass_correctness: correctness,
        pass_p99: p99_ms.is_some_and(|p99| p99 <= config.p99_limit_ms),
        pass_final_queue: (final_queue as f64)
            <= offered_in_window as f64 * config.final_queue_limit,
        pass_queue_slope: slope_upper_95
            .is_some_and(|upper| upper <= offered_rate * config.queue_slope_tolerance),
    }
}

fn percentile_ms(sorted: &[u64], quantile: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (quantile * sorted.len() as f64).ceil() as usize;
    sorted
        .get(rank.clamp(1, sorted.len()) - 1)
        .map(|value| *value as f64 / 1e6)
}

struct RecordContext<'a> {
    config: &'a EngineBenchConfig,
    scenario: &'a Scenario,
    input: &'a PreparedScenario,
    run: &'a EngineRunConfig,
    driver: DriverKind,
    repetition: u32,
    order_index: usize,
    offered_rate: Option<f64>,
    pinning: &'a Pinning,
    expected_balances: &'a [u64],
    environment: &'a Environment,
    watchdog: &'a Watchdog,
}

fn build_record(context: RecordContext<'_>, output: DriverOutput) -> EngineRecord {
    let RecordContext {
        config,
        scenario,
        input,
        run,
        driver,
        repetition,
        order_index,
        offered_rate,
        pinning,
        expected_balances,
        environment,
        watchdog,
    } = context;
    let (pinned, pinning_reason, cpu_assignment) = pinning.result();
    let mut limit_reason = output.limit_reason.map(str::to_string);
    if limit_reason.is_none() && watchdog.over_limit() {
        limit_reason = Some("memory_or_swap_limit".to_string());
    }
    if limit_reason.is_none() && output.execution_seconds > config.limits.max_run_seconds {
        limit_reason = Some("time_limit".to_string());
    }
    let mut outcomes = output.outcomes;
    outcomes.sort_by_key(|outcome| outcome.position.unwrap_or(usize::MAX));
    let outcome_count_matches = outcomes.len() == output.expected_outcomes;
    let correctness_error = outcomes
        .iter()
        .find_map(|outcome| match outcome.position {
            None => Some(format!("outcome {} has no submit position", outcome.id)),
            Some(position) if position >= output.expected_outcomes => Some(format!(
                "outcome {} has out-of-range position {position}",
                outcome.id
            )),
            Some(position) if position >= input.payments.len() => Some(format!(
                "outcome {} has unknown position {position}",
                outcome.id
            )),
            Some(position) if input.payments[position].id != outcome.id => Some(format!(
                "position {position}: expected payment {}, got {}",
                input.payments[position].id, outcome.id
            )),
            Some(position) if input.decisions[position] != outcome.decision => Some(format!(
                "payment {} at position {position}: expected {:?}, got {:?}",
                outcome.id, input.decisions[position], outcome.decision
            )),
            Some(_) => None,
        })
        .or_else(|| {
            (!outcome_count_matches).then(|| {
                format!(
                    "expected {} outcomes, got {}",
                    output.expected_outcomes,
                    outcomes.len()
                )
            })
        });
    let correct = correctness_error.is_none();
    let accepted = outcomes
        .iter()
        .filter(|outcome| outcome.decision == Decision::Accepted)
        .count() as u64;
    let rejected = outcomes.len() as u64 - accepted;
    let actual_balances_match = output.report.balances == expected_balances;
    let correctness_valid =
        correct && outcome_count_matches && actual_balances_match && output.report.valid;
    let valid = correctness_valid && limit_reason.is_none();
    let mut latencies = outcomes
        .iter()
        .filter_map(|outcome| outcome.latency_ns)
        .collect::<Vec<_>>();
    latencies.sort_unstable();
    let latency_max_ms = latencies.last().map(|nanos| *nanos as f64 / 1e6);
    let lane_busy_seconds: Vec<_> = output
        .report
        .lane_busy_ns
        .iter()
        .map(|busy_ns| *busy_ns as f64 / 1e9)
        .collect();
    let lane_busy_fraction = lane_busy_seconds
        .iter()
        .map(|busy_seconds| {
            if output.wall_seconds > 0.0 {
                busy_seconds / output.wall_seconds
            } else {
                0.0
            }
        })
        .collect();
    let lane_backpressure_wait_seconds = output
        .report
        .lane_backpressure_wait_ns
        .iter()
        .map(|wait_ns| *wait_ns as f64 / 1e9)
        .collect();
    let epoch_handoff_ms = output
        .report
        .epoch_handoff_ns
        .iter()
        .map(|lane_handoffs| {
            lane_handoffs
                .iter()
                .map(|handoff_ns| *handoff_ns as f64 / 1e6)
                .collect()
        })
        .collect();
    let epoch_credits_ms = output
        .report
        .epoch_credits_ns
        .iter()
        .map(|credits_ns| *credits_ns as f64 / 1e6)
        .collect();
    let mut record = EngineRecord {
        bench: config.name.clone(),
        scenario: input.name.clone(),
        driver,
        repetition,
        order_index,
        lanes: run.lanes,
        validators: run.validator.threads(),
        validator_mode: run.validator.name(),
        oversubscribed: config.oversubscribed,
        pinned,
        pinning_reason,
        cpu_assignment,
        offered_rate,
        accepted,
        rejected,
        accepted_in_window: None,
        lane_payments: output.report.lane_payments,
        lane_busy_seconds,
        lane_busy_fraction,
        lane_backpressure_wait_seconds,
        epoch_handoff_ms,
        epoch_credits_ms,
        wall_seconds: output.wall_seconds,
        accepted_per_second: if output.wall_seconds > 0.0 {
            accepted as f64 / output.wall_seconds
        } else {
            0.0
        },
        throughput_kind: "finite_completion",
        settled_elapsed_seconds: (driver == DriverKind::Closed).then_some(output.execution_seconds),
        settled_throughput: (driver == DriverKind::Closed && output.execution_seconds > 0.0)
            .then_some(accepted as f64 / output.execution_seconds),
        submit_wait_ns_total: output.submit_wait_ns_total,
        latency_p50_ms: percentile_ms(&latencies, 0.50),
        latency_p95_ms: percentile_ms(&latencies, 0.95),
        latency_p99_ms: percentile_ms(&latencies, 0.99),
        latency_max_ms,
        warmup_seconds: None,
        measure_seconds: None,
        queue_final_depth: None,
        queue_max_depth: None,
        queue_slope: None,
        queue_slope_upper_95: None,
        pass_correctness: None,
        pass_p99: None,
        pass_final_queue: None,
        pass_queue_slope: None,
        backpressure_events: output.report.backpressure_events,
        closes: output.report.closes,
        closes_valid: output.report.closes_valid,
        closes_invalid: output.report.closes_invalid,
        max_validator_backlog: output.report.max_validator_backlog,
        cpu_seconds: output.cpu_seconds,
        peak_rss_bytes: watchdog.take_peak_rss(),
        decisions_match: correct && outcome_count_matches,
        correctness_error,
        balances_match: actual_balances_match,
        engine_valid: output.report.valid,
        faults: output.report.faults,
        valid,
        limit_reason,
        seed: scenario.seed,
        environment: environment.clone(),
    };
    if let Some(open) = output.open {
        let first_measured = open.first_measured;
        let measurement_end = open.measurement_end;
        let mut measured_latencies = outcomes
            .iter()
            .filter(|outcome| {
                outcome
                    .position
                    .is_some_and(|position| position >= first_measured)
                    && outcome.completed_at <= measurement_end
            })
            .filter_map(|outcome| outcome.latency_ns)
            .collect::<Vec<_>>();
        measured_latencies.sort_unstable();
        record.latency_max_ms = measured_latencies.last().map(|nanos| *nanos as f64 / 1e6);
        let p50 = censored_percentile_ms(&measured_latencies, open.offered_in_window, 0.50);
        let p95 = censored_percentile_ms(&measured_latencies, open.offered_in_window, 0.95);
        let p99 = censored_percentile_ms(&measured_latencies, open.offered_in_window, 0.99);
        let final_start =
            config.warmup_seconds + config.measure_seconds * (1.0 - config.final_window_fraction);
        let final_window = open
            .queue_samples
            .iter()
            .copied()
            .filter(|(time, _)| *time >= final_start)
            .collect::<Vec<_>>();
        let slope = slope_with_upper_bound(&final_window);
        let flags = evaluate_amendment1(
            correctness_valid,
            p99,
            open.queue_final_depth,
            open.offered_in_window,
            slope.map(|(_, upper)| upper),
            offered_rate.unwrap_or_default(),
            config,
        );
        record.accepted_in_window = Some(open.accepted_in_window);
        record.accepted_per_second = open.accepted_in_window as f64 / config.measure_seconds;
        record.throughput_kind = "open_loop";
        record.latency_p50_ms = p50;
        record.latency_p95_ms = p95;
        record.latency_p99_ms = p99;
        record.warmup_seconds = Some(config.warmup_seconds);
        record.measure_seconds = Some(config.measure_seconds);
        record.queue_final_depth = Some(open.queue_final_depth);
        record.queue_max_depth = Some(open.queue_max_depth);
        record.queue_slope = slope.map(|(estimate, _)| estimate);
        record.queue_slope_upper_95 = slope.map(|(_, upper)| upper);
        record.pass_correctness = Some(flags.pass_correctness);
        record.pass_p99 = Some(flags.pass_p99);
        record.pass_final_queue = Some(flags.pass_final_queue);
        record.pass_queue_slope = Some(flags.pass_queue_slope);
    }
    record
}

struct OpenMetrics {
    queue_samples: Vec<(f64, u64)>,
    queue_final_depth: u64,
    queue_max_depth: u64,
    first_measured: usize,
    offered_in_window: usize,
    accepted_in_window: u64,
    measurement_end: Instant,
}

struct DriverOutput {
    report: EngineReport,
    outcomes: Vec<TimedOutcome>,
    wall_seconds: f64,
    execution_seconds: f64,
    cpu_seconds: f64,
    submit_wait_ns_total: u64,
    expected_outcomes: usize,
    open: Option<OpenMetrics>,
    limit_reason: Option<&'static str>,
}

struct RunPointContext<'a> {
    config: &'a EngineBenchConfig,
    scenario: &'a Scenario,
    input: &'a PreparedScenario,
    run: &'a EngineRunConfig,
    driver: DriverKind,
    repetition: u32,
    order_index: usize,
    offered_rate: Option<f64>,
    profile_control: bool,
    environment: &'a Environment,
    watchdog: &'a Arc<Watchdog>,
}

fn run_point(context: RunPointContext<'_>) -> Result<EngineRecord, Box<dyn Error>> {
    let RunPointContext {
        config,
        scenario,
        input,
        run,
        driver,
        repetition,
        order_index,
        offered_rate,
        profile_control,
        environment,
        watchdog,
    } = context;
    let requests = prepare_requests(scenario, &input.payments, &input.decisions);
    let validators = run.validator.threads();
    let pinning = Pinning::new(run.lanes, validators, driver == DriverKind::Open);
    let measured = match driver {
        DriverKind::Closed => {
            let payments = input.payments.clone();
            let output = run_closed(
                scenario.clone(),
                run.clone(),
                config.queue_capacity,
                DriverRuntime {
                    pinning: pinning.clone(),
                    watchdog: Arc::clone(watchdog),
                    max_run: Duration::from_secs_f64(config.limits.max_run_seconds),
                    profile_control,
                },
                payments,
                requests,
            )
            .map_err(|error| format!("closed run failed: {error}"))?;
            let wall_seconds = output
                .first_submit
                .and_then(|first| {
                    output
                        .outcomes
                        .iter()
                        .map(|outcome| outcome.completed_at)
                        .max()
                        .map(|last| last.saturating_duration_since(first).as_secs_f64())
                })
                .unwrap_or_default();
            let execution_seconds = output.execution_seconds;
            let cpu_seconds = output.cpu_seconds;
            let submit_wait_ns_total = output.submit_wait_ns_total;
            DriverOutput {
                report: output.report,
                outcomes: output.outcomes,
                wall_seconds,
                execution_seconds,
                cpu_seconds,
                submit_wait_ns_total,
                expected_outcomes: output.expected_outcomes,
                open: None,
                limit_reason: output.limit_reason,
            }
        }
        DriverKind::Open => {
            let rate = offered_rate.ok_or("open-loop run has no offered rate")?;
            let scheduler_scenario = scenario.clone();
            let scheduler_run = run.clone();
            let scheduler_runtime = DriverRuntime {
                pinning: pinning.clone(),
                watchdog: Arc::clone(watchdog),
                max_run: Duration::from_secs_f64(config.limits.max_run_seconds),
                profile_control: false,
            };
            let scheduler_payments = &input.payments;
            let output = thread::scope(|scope| {
                scope
                    .spawn(move || {
                        run_open(
                            scheduler_scenario,
                            scheduler_run,
                            config,
                            scheduler_runtime,
                            scheduler_payments,
                            requests,
                            rate,
                        )
                    })
                    .join()
            })
            .map_err(|_| "open-loop scheduler thread panicked".to_string())?
            .map_err(|error| format!("open run failed: {error}"))?;
            let open = OpenMetrics {
                queue_samples: output.queue_samples,
                queue_final_depth: output.queue_final_depth,
                queue_max_depth: output.queue_max_depth,
                first_measured: output.first_measured,
                offered_in_window: output.offered_in_window,
                accepted_in_window: output.accepted_in_window,
                measurement_end: output.measurement_end,
            };
            let report = output.report;
            let execution_seconds = output.execution_seconds;
            let cpu_seconds = output.cpu_seconds;
            let submit_wait_ns_total = output.submit_wait_ns_total;
            let wall_seconds = output.wall_seconds;
            let expected_outcomes = output.offered_total;
            let outcomes = output.outcomes;
            DriverOutput {
                report,
                outcomes,
                wall_seconds,
                execution_seconds,
                cpu_seconds,
                submit_wait_ns_total,
                expected_outcomes,
                open: Some(open),
                limit_reason: output.limit_reason,
            }
        }
    };
    let processed = measured.expected_outcomes;
    let expected_balances = reference_balances(scenario, &input.payments, processed);
    Ok(build_record(
        RecordContext {
            config,
            scenario,
            input,
            run,
            driver,
            repetition,
            order_index,
            offered_rate,
            pinning: &pinning,
            expected_balances: &expected_balances,
            environment,
            watchdog: watchdog.as_ref(),
        },
        measured,
    ))
}

fn repetition_order(
    config: &EngineBenchConfig,
    order_rng: &mut ChaCha8Rng,
    warmup: bool,
) -> Vec<(usize, Option<f64>, usize)> {
    if config.shuffle_rates {
        let mut points = Vec::new();
        for (run_index, run) in config.runs.iter().enumerate() {
            if run.driver.unwrap_or(config.driver) == DriverKind::Open {
                points.extend(
                    config
                        .offered_rates
                        .iter()
                        .copied()
                        .map(|rate| (run_index, Some(rate))),
                );
            } else {
                points.push((run_index, None));
            }
        }
        points.shuffle(order_rng);
        points
            .into_iter()
            .enumerate()
            .map(|(order_index, (run_index, rate))| (run_index, rate, order_index))
            .collect()
    } else {
        let mut runs = (0..config.runs.len()).collect::<Vec<_>>();
        runs.shuffle(order_rng);
        let mut points = Vec::new();
        for (run_order_index, run_index) in runs.into_iter().enumerate() {
            let run = &config.runs[run_index];
            let order_index = if warmup { 0 } else { run_order_index };
            if run.driver.unwrap_or(config.driver) == DriverKind::Open {
                points.extend(
                    config
                        .offered_rates
                        .iter()
                        .copied()
                        .map(|rate| (run_index, Some(rate), order_index)),
                );
            } else {
                points.push((run_index, None, order_index));
            }
        }
        points
    }
}

pub fn run_bench(
    config: &EngineBenchConfig,
    config_path: &Path,
    output: &Path,
) -> Result<bool, Box<dyn Error>> {
    write_records_with_csv_exclusions::<EngineRecord>(
        output,
        "records",
        &[],
        &["epoch_handoff_ms", "epoch_credits_ms"],
    )?;
    let scenario = config.load_scenario(config_path)?;
    let watchdog = Arc::new(Watchdog::start(
        (config.limits.max_rss_gib * (1u64 << 30) as f64) as u64,
        Duration::from_millis(config.limits.rss_sample_interval_ms),
    ));
    let scenario_path = config_path
        .parent()
        .unwrap_or(Path::new("."))
        .join(&config.scenario);
    let input = prepare_scenario(&scenario, &scenario_path, config.seed_check)?;
    let environment = Environment::capture();
    if environment.build_profile != "release" {
        eprintln!(
            "warning: debug build; engine results are smoke checks, not performance measurements"
        );
    }
    let mut records = Vec::new();
    let mut valid = true;
    let mut order_rng = ChaCha8Rng::seed_from_u64(SHUFFLE_SEED);

    for warmup_index in 0..config.warmup {
        for (run_index, rate, order_index) in repetition_order(config, &mut order_rng, true) {
            let run = &config.runs[run_index];
            let driver = run.driver.unwrap_or(config.driver);
            let warmup = run_point(RunPointContext {
                config,
                scenario: &scenario,
                input: &input,
                run,
                driver,
                repetition: warmup_index,
                order_index,
                offered_rate: rate,
                profile_control: false,
                environment: &environment,
                watchdog: &watchdog,
            })?;
            if !warmup.valid {
                if warmup.limit_reason.is_some() || watchdog.over_limit() {
                    return Err(format!(
                        "warmup {warmup_index} hit limit: {}",
                        warmup
                            .limit_reason
                            .as_deref()
                            .unwrap_or("memory_or_swap_limit")
                    )
                    .into());
                }
                return Err(format!("warmup {warmup_index} was invalid").into());
            }
        }
    }

    for repetition in 0..config.repetitions {
        for (run_index, rate, order_index) in repetition_order(config, &mut order_rng, false) {
            let run = &config.runs[run_index];
            let driver = run.driver.unwrap_or(config.driver);
            let record = run_point(RunPointContext {
                config,
                scenario: &scenario,
                input: &input,
                run,
                driver,
                repetition,
                order_index,
                offered_rate: rate,
                profile_control: true,
                environment: &environment,
                watchdog: &watchdog,
            })?;
            eprintln!(
                "{} {} L={} V={} rep {}: valid={} accepted={}",
                record.bench,
                record.driver.as_str(),
                record.lanes,
                record.validators,
                record.repetition,
                record.valid,
                record.accepted
            );
            valid &= record.valid;
            records.push(record);
            write_records_with_csv_exclusions(
                output,
                "records",
                &records,
                &["epoch_handoff_ms", "epoch_credits_ms"],
            )?;
            if !valid || watchdog.over_limit() {
                break;
            }
        }
        if !valid || watchdog.over_limit() {
            break;
        }
    }
    write_records_with_csv_exclusions(
        output,
        "records",
        &records,
        &["epoch_handoff_ms", "epoch_credits_ms"],
    )?;
    std::fs::copy(config_path, output.join("bench.toml"))?;
    eprintln!("wrote {} records to {}", records.len(), output.display());
    Ok(valid && !records.is_empty())
}

impl DriverKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Open => "open",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_CONFIG: &str = r#"
name = "engine-test"
scenario = "../scenarios/engine-smoke.toml"
runs = [{ lanes = 1, validator = "deferred" }]
driver = "closed"
repetitions = 1
warmup = 0
seed_check = true
offered_rates = [2000.0]
warmup_seconds = 0.1
measure_seconds = 0.2
queue_sample_interval_ms = 10
p99_limit_ms = 10.0
final_window_fraction = 0.5
queue_slope_tolerance = 0.001
final_queue_limit = 0.01
"#;

    #[test]
    fn processor_budget_validation() {
        assert!(validate_processor_budget(4, 2, false).is_ok());
        assert!(validate_processor_budget(6, 1, false).is_err());
        assert!(validate_processor_budget(8, 0, false).is_err());
        assert!(validate_processor_budget(8, 0, true).is_ok());
    }

    #[test]
    fn cpu_assignment_mapping() {
        let assignments = cpu_assignments(2, 1);
        assert_eq!(assignments["driver"], 0);
        assert_eq!(assignments["settlement"], 1);
        assert_eq!(assignments["lane_0"], 2);
        assert_eq!(assignments["lane_1"], 3);
        assert_eq!(assignments["validator_0"], 4);

        let open = Pinning::new(2, 1, true);
        assert_eq!(open.planned["driver_scheduler"], assignments["driver"]);
        assert!(open.actual.lock().unwrap().contains_key("driver_scheduler"));
    }

    #[test]
    fn timed_sink_correlates_duplicate_ids_in_lane_order() {
        let starts = Arc::new(vec![Mutex::new(VecDeque::from([3, 4]))]);
        let (sender, receiver) = mpsc::channel();
        let mut sink = TimedSink {
            lane: 0,
            starts,
            sender,
        };
        sink.record(42, Decision::Accepted);
        sink.record(42, Decision::Accepted);
        let positions = receiver
            .try_iter()
            .map(|outcome| outcome.position.unwrap())
            .collect::<Vec<_>>();
        assert_eq!(positions, [3, 4]);
    }

    #[test]
    fn service_latency_uses_submit_start_when_outcome_precedes_submit_return() {
        let starts = Arc::new(vec![Mutex::new(VecDeque::from([0]))]);
        let start_times = Arc::new(Mutex::new(vec![None]));
        let (sender, receiver) = mpsc::channel();
        let mut sink = TimedSink {
            lane: 0,
            starts,
            sender,
        };
        sink.record(7, Decision::Accepted);
        let mut outcomes = receiver.try_iter().collect::<Vec<_>>();
        let outcome_at = outcomes[0].completed_at;
        let submit_started = outcome_at.checked_sub(Duration::from_millis(10)).unwrap();
        let submit_returned = outcome_at + Duration::from_millis(10);
        assert!(outcome_at < submit_returned);
        record_start_time(&start_times, 0, submit_started);
        assign_latencies(&mut outcomes, &start_times);
        assert!(outcomes[0].latency_ns.is_some_and(|latency| latency > 0));
    }

    #[test]
    fn closed_loop_latency_is_nonzero_for_accepted_small_run() {
        let config_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench/engine-smoke.toml");
        let config = EngineBenchConfig::load(&config_path).unwrap();
        let scenario = config.load_scenario(&config_path).unwrap();
        let scenario_path = config_path.parent().unwrap().join(&config.scenario);
        let input = prepare_scenario(&scenario, &scenario_path, config.seed_check).unwrap();
        let payment_count = 64;
        let payments = input.payments[..payment_count].to_vec();
        let decisions = input.decisions[..payment_count].to_vec();
        let requests = prepare_requests(&scenario, &payments, &decisions);
        let run = config
            .runs
            .iter()
            .find(|run| run.driver.unwrap_or(config.driver) == DriverKind::Closed)
            .unwrap()
            .clone();
        let mut pinning = Pinning::new(run.lanes, run.validator.threads(), false);
        pinning.enabled = false;
        let watchdog = Arc::new(Watchdog::start(
            (config.limits.max_rss_gib * (1u64 << 30) as f64) as u64,
            Duration::from_millis(config.limits.rss_sample_interval_ms),
        ));
        let output = run_closed(
            scenario,
            run,
            config.queue_capacity,
            DriverRuntime {
                pinning,
                watchdog,
                max_run: Duration::from_secs_f64(config.limits.max_run_seconds),
                profile_control: false,
            },
            payments,
            requests,
        )
        .unwrap();
        let accepted = output
            .outcomes
            .iter()
            .filter(|outcome| outcome.decision == Decision::Accepted)
            .collect::<Vec<_>>();
        assert!(!accepted.is_empty());
        assert!(accepted
            .iter()
            .all(|outcome| outcome.latency_ns.is_some_and(|latency| latency > 0)));
    }

    #[test]
    fn queue_sample_ignores_completions_after_the_cutoff() {
        let start = Instant::now();
        let end = start + Duration::from_secs(1);
        let completed_at = [
            start + Duration::from_millis(100),
            start + Duration::from_millis(400),
            end,
            end + Duration::from_millis(100),
        ];
        let outcomes = completed_at
            .into_iter()
            .enumerate()
            .map(|(id, completed_at)| TimedOutcome {
                id: id as u64,
                position: Some(id),
                decision: Decision::Accepted,
                completed_at,
                latency_ns: None,
            })
            .collect::<Vec<_>>();
        let mut sample_marks = Vec::new();
        record_queue_sample(&mut sample_marks, end, 5);

        let samples = queue_samples_from_outcomes(sample_marks, &outcomes, start);
        assert_eq!(samples, [(1.0, 2)]);
    }

    #[test]
    fn arrivals_due_includes_the_arrival_at_zero() {
        assert_eq!(arrivals_due(Duration::ZERO, 1_000.0, 10), 1);
    }

    #[test]
    fn arrivals_due_matches_exact_arrival_boundaries() {
        for rate in [1_000.0, 21_000.0, 52_000.0, 94_000.0] {
            for position in [1, 2, 10, 999] {
                let offset = scheduled_offset(position, rate);
                assert_eq!(
                    arrivals_due(offset, rate, 1_000),
                    position + 1,
                    "rate={rate}, position={position}"
                );
                assert_eq!(
                    arrivals_due(offset - Duration::from_nanos(1), rate, 1_000),
                    position,
                    "rate={rate}, position={position}"
                );
            }
        }
    }

    #[test]
    fn arrivals_due_is_capped_at_offered_total() {
        assert_eq!(arrivals_due(Duration::from_secs(1), 21_000.0, 17), 17);
        assert_eq!(arrivals_due(Duration::from_secs(1), 21_000.0, 0), 0);
    }

    #[test]
    fn arrivals_due_matches_brute_force_counts() {
        const OFFERED_TOTAL: usize = 100_000;
        for rate in [1_000.0, 21_000.0, 52_000.0, 94_000.0] {
            for milliseconds in 0..=250 {
                let elapsed = Duration::from_millis(milliseconds);
                let brute_force = (0..OFFERED_TOTAL)
                    .take_while(|position| scheduled_offset(*position, rate) <= elapsed)
                    .count();
                assert_eq!(
                    arrivals_due(elapsed, rate, OFFERED_TOTAL),
                    brute_force,
                    "rate={rate}, elapsed={elapsed:?}"
                );
            }
        }
    }

    #[test]
    fn amendment_one_evaluates_pass_and_fail_samples() {
        let config: EngineBenchConfig = toml::from_str(VALID_CONFIG).unwrap();
        let passing_slope = slope_with_upper_bound(&[(0.0, 0), (1.0, 0), (2.0, 0), (3.0, 0)]);
        let passing = evaluate_amendment1(
            true,
            Some(5.0),
            1,
            100,
            passing_slope.map(|(_, upper)| upper),
            2_000.0,
            &config,
        );
        assert!(passing.pass_correctness);
        assert!(passing.pass_p99);
        assert!(passing.pass_final_queue);
        assert!(passing.pass_queue_slope);

        let failing = evaluate_amendment1(false, Some(11.0), 2, 100, Some(3.0), 2_000.0, &config);
        assert!(!failing.pass_correctness);
        assert!(!failing.pass_p99);
        assert!(!failing.pass_final_queue);
        assert!(!failing.pass_queue_slope);
    }

    #[test]
    fn config_rejects_unknown_fields() {
        let source = format!("{VALID_CONFIG}\nunknown = true\n");
        let error = toml::from_str::<EngineBenchConfig>(&source).unwrap_err();
        assert!(error.to_string().contains("unknown field `unknown`"));
    }

    #[test]
    fn shuffle_rates_is_seeded_and_disabled_by_default() {
        let mut config: EngineBenchConfig = toml::from_str(VALID_CONFIG).unwrap();
        assert!(!config.shuffle_rates);
        config.driver = DriverKind::Open;
        config.offered_rates = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0];

        let mut order_rng = ChaCha8Rng::seed_from_u64(SHUFFLE_SEED);
        let ordered = repetition_order(&config, &mut order_rng, false);
        let ascending = config
            .offered_rates
            .iter()
            .copied()
            .map(Some)
            .collect::<Vec<_>>();
        assert_eq!(
            ordered.iter().map(|(_, rate, _)| *rate).collect::<Vec<_>>(),
            ascending
        );
        assert!(ordered.iter().all(|(_, _, order_index)| *order_index == 0));
        let mut order_rng = ChaCha8Rng::seed_from_u64(SHUFFLE_SEED);
        let warmup_ordered = repetition_order(&config, &mut order_rng, true);
        assert_eq!(
            warmup_ordered
                .iter()
                .map(|(_, rate, _)| *rate)
                .collect::<Vec<_>>(),
            ascending
        );
        assert!(warmup_ordered
            .iter()
            .all(|(_, _, order_index)| *order_index == 0));

        config.shuffle_rates = true;
        let mut order_rng = ChaCha8Rng::seed_from_u64(SHUFFLE_SEED);
        let shuffled = repetition_order(&config, &mut order_rng, false);
        assert_ne!(
            shuffled
                .iter()
                .map(|(_, rate, _)| *rate)
                .collect::<Vec<_>>(),
            ascending
        );
        assert_eq!(
            shuffled
                .iter()
                .map(|(_, _, order_index)| *order_index)
                .collect::<Vec<_>>(),
            (0..ascending.len()).collect::<Vec<_>>()
        );
        let mut order_rng = ChaCha8Rng::seed_from_u64(SHUFFLE_SEED);
        let shuffled_warmup = repetition_order(&config, &mut order_rng, true);
        assert_eq!(shuffled_warmup, shuffled);
    }

    #[test]
    fn pr9_engine_configs_and_scenarios_validate() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        for relative in [
            "bench/e2-scaling-repeated-pairs.toml",
            "bench/e2-scaling-uniform.toml",
            "bench/e3-engine.toml",
            "bench/e4-latency-L4.toml",
            "bench/e4-latency-L6.toml",
            "bench/e4r-latency-L4.toml",
            "bench/e4r-latency-L6.toml",
            "bench/e9-profile-L1.toml",
            "bench/e9-profile-L4.toml",
            "bench/e10-validators.toml",
            "bench/e5-hot-payer-10.toml",
            "bench/e5-hot-payer-25.toml",
            "bench/e5-hot-payer-50.toml",
        ] {
            let path = root.join(relative);
            let config = EngineBenchConfig::load(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            config
                .load_scenario(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        }
    }

    #[test]
    fn time_limit_stops_closed_run_and_records_invalidity() {
        let config_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench/engine-smoke.toml");
        let mut config = EngineBenchConfig::load(&config_path).unwrap();
        config.runs.truncate(1);
        config.warmup = 0;
        config.limits.max_run_seconds = 1e-12;
        config.validate().unwrap();

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let output = std::env::temp_dir().join(format!(
            "payments-engine-limit-{}-{nonce}",
            std::process::id()
        ));
        let valid = run_bench(&config, &config_path, &output).unwrap();
        assert!(!valid);

        let line = std::fs::read_to_string(output.join("records.jsonl")).unwrap();
        let record: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(record["valid"], false);
        assert_eq!(record["limit_reason"], "time_limit");
        let outcomes = record["accepted"].as_u64().unwrap() + record["rejected"].as_u64().unwrap();
        assert!(outcomes < 10_000);

        std::fs::remove_dir_all(output).unwrap();
    }

    #[test]
    fn warmup_limit_returns_error_without_measured_records() {
        let config_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench/engine-smoke.toml");
        let mut config = EngineBenchConfig::load(&config_path).unwrap();
        config.runs.truncate(1);
        config.warmup = 1;
        config.repetitions = 1;
        config.limits.max_run_seconds = 1e-12;
        config.validate().unwrap();

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let output = std::env::temp_dir().join(format!(
            "payments-engine-warmup-limit-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(
            output.join("records.jsonl"),
            "{\"bench\":\"stale\",\"valid\":true}\n",
        )
        .unwrap();
        std::fs::write(output.join("records.csv"), "bench,valid\nstale,true\n").unwrap();
        std::fs::write(output.join("bench.toml"), "preserve this config\n").unwrap();
        std::fs::write(output.join("keep.txt"), "preserve this file\n").unwrap();

        let error = run_bench(&config, &config_path, &output).unwrap_err();
        assert!(error.to_string().contains("time_limit"));
        assert_eq!(
            std::fs::read_to_string(output.join("records.jsonl")).unwrap(),
            ""
        );
        assert_eq!(
            std::fs::read_to_string(output.join("records.csv")).unwrap(),
            ""
        );
        assert_eq!(
            std::fs::read_to_string(output.join("bench.toml")).unwrap(),
            "preserve this config\n"
        );
        assert_eq!(
            std::fs::read_to_string(output.join("keep.txt")).unwrap(),
            "preserve this file\n"
        );
        std::fs::remove_dir_all(output).unwrap();
    }
}
