//! Sender-owned approval lanes with an epoch-boundary credit handoff.

#![forbid(unsafe_code)]

pub mod bajillion;

use payments_core::{
    ledger::{Decision, Reason},
    scenario::{Scenario, SpendRule},
    spend::BalanceBook,
    strategy::{AdmissionState, PreparedLaneAdmission},
    trace::Payment,
};
use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    marker::PhantomData,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
};

pub use bajillion::BajillionAuthorizer;

pub struct EngineConfig {
    pub lanes: usize,
    pub queue_capacity: usize,
    pub scenario: Scenario,
    pub on_thread_start: Option<Arc<dyn Fn(ThreadRole) + Send + Sync>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadRole {
    Lane(usize),
    Credits,
}

pub trait OutcomeSink: Send + 'static {
    fn record(&mut self, payment_id: u64, decision: Decision);
}

pub trait Authorizer: Send + Sync + 'static {
    type Request: Send + 'static;
    type SenderState: Default + Send + 'static;

    #[allow(clippy::type_complexity)]
    fn authorize(
        &self,
        request: &Self::Request,
        payment: &Payment,
        epoch: u64,
        sender: &mut Self::SenderState,
        admit: &mut dyn FnMut(&mut dyn FnMut() -> Result<(), Reason>) -> Decision,
    ) -> Decision;

    fn verification_count(&self, _request: &Self::Request, callback_calls: u64) -> u64 {
        callback_calls
    }

    fn roll_epoch(&self, sender: &mut Self::SenderState);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineReport {
    pub balances: Vec<u64>,
    pub verified: u64,
    pub acknowledged: u64,
    pub faults: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EngineError {
    NoLanes,
    SinkCount { lanes: usize, sinks: usize },
    InvalidScenario(String),
    OversuppliedScenario,
    ImmediateWithMultipleLanes,
    InvalidEpoch { expected: u64, actual: u64 },
    EpochOverflow,
    LaneUnavailable(usize),
    CreditsUnavailable,
    InvalidCredits,
    CreditsClosed,
    LaneMessageClosed(usize),
    LaneFailed(String),
    CreditsFailed(String),
    LanePanicked(usize),
    CreditsPanicked,
    BalanceInvariant,
}

impl fmt::Display for EngineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLanes => formatter.write_str("engine requires at least one lane"),
            Self::SinkCount { lanes, sinks } => {
                write!(
                    formatter,
                    "engine has {lanes} lanes but {sinks} outcome sinks"
                )
            }
            Self::InvalidScenario(error) => write!(formatter, "invalid scenario: {error}"),
            Self::OversuppliedScenario => {
                formatter.write_str("initial account balances exceed the engine's u64 supply bound")
            }
            Self::ImmediateWithMultipleLanes => {
                formatter.write_str("immediate spending is supported only with one lane")
            }
            Self::InvalidEpoch { expected, actual } => {
                write!(formatter, "expected epoch marker {expected}, got {actual}")
            }
            Self::EpochOverflow => formatter.write_str("engine epoch overflowed u64"),
            Self::LaneUnavailable(lane) => write!(formatter, "lane {lane} is unavailable"),
            Self::CreditsUnavailable => formatter.write_str("credits thread is unavailable"),
            Self::InvalidCredits => {
                formatter.write_str("credits thread received an invalid message")
            }
            Self::CreditsClosed => {
                formatter.write_str("credits thread closed before all lanes stopped")
            }
            Self::LaneMessageClosed(lane) => write!(formatter, "lane {lane} message queue closed"),
            Self::LaneFailed(error) => write!(formatter, "lane failed: {error}"),
            Self::CreditsFailed(error) => write!(formatter, "credits thread failed: {error}"),
            Self::LanePanicked(lane) => write!(formatter, "lane {lane} panicked"),
            Self::CreditsPanicked => formatter.write_str("credits thread panicked"),
            Self::BalanceInvariant => formatter.write_str("engine balance invariant failed"),
        }
    }
}

impl std::error::Error for EngineError {}

enum LaneMessage<R> {
    Submit { payment: Payment, request: R },
    EndEpoch(u64),
    Shutdown,
}

#[derive(Clone, Copy)]
struct Credit {
    account: usize,
    amount: u64,
}

#[derive(Clone, Copy)]
struct DeliveredCredit {
    account: usize,
    amount: u64,
    total_already_counted: bool,
}

struct CreditDelivery {
    epoch: u64,
    credits: Vec<DeliveredCredit>,
}

enum CreditsMessage {
    Report {
        lane: usize,
        epoch: u64,
        credits: Vec<Credit>,
        terminal: bool,
    },
    Pickup {
        lane: usize,
        epoch: u64,
    },
}

struct LaneSummary {
    balances: Vec<u64>,
    debits: HashMap<usize, u128>,
    verified: u64,
    acknowledged: u64,
    faults: u64,
}

struct LaneContext<A: Authorizer> {
    lane: usize,
    lanes: usize,
    scenario: Scenario,
    authorizer: Arc<A>,
    credits_sender: Option<SyncSender<CreditsMessage>>,
    credits_receiver: Option<Receiver<CreditDelivery>>,
}

struct EpochCredits {
    reports: Vec<Option<Vec<Credit>>>,
    pickups: Vec<bool>,
    deliveries: Option<Vec<Vec<DeliveredCredit>>>,
    delivered: Vec<bool>,
}

impl EpochCredits {
    fn new(lanes: usize) -> Self {
        Self {
            reports: (0..lanes).map(|_| None).collect(),
            pickups: vec![false; lanes],
            deliveries: None,
            delivered: vec![false; lanes],
        }
    }
}

pub struct Engine<A: Authorizer> {
    senders: Vec<SyncSender<LaneMessage<A::Request>>>,
    joins: Vec<JoinHandle<Result<LaneSummary, EngineError>>>,
    credits_join: Option<JoinHandle<Result<Vec<u128>, EngineError>>>,
    scenario: Scenario,
    lanes: usize,
    next_epoch: Mutex<u64>,
    _authorizer: PhantomData<fn() -> A>,
}

impl<A: Authorizer> Engine<A> {
    pub fn new(
        config: EngineConfig,
        authorizer: A,
        sinks: Vec<Box<dyn OutcomeSink>>,
    ) -> Result<Self, EngineError> {
        if config.lanes == 0 {
            return Err(EngineError::NoLanes);
        }
        if sinks.len() != config.lanes {
            return Err(EngineError::SinkCount {
                lanes: config.lanes,
                sinks: sinks.len(),
            });
        }
        config
            .scenario
            .validate()
            .map_err(|error| EngineError::InvalidScenario(error.to_string()))?;
        let total_supply =
            u128::from(config.scenario.accounts) * u128::from(config.scenario.initial_balance);
        if total_supply > u128::from(u64::MAX) {
            return Err(EngineError::OversuppliedScenario);
        }
        if config.scenario.spend_rule == SpendRule::Immediate && config.lanes > 1 {
            return Err(EngineError::ImmediateWithMultipleLanes);
        }

        let authorizer = Arc::new(authorizer);
        let deferred = config.scenario.spend_rule == SpendRule::DeferredTwoEpochs;
        let mut credit_senders = None;
        let mut credit_receivers = Vec::new();
        let mut credits_join = None;

        if deferred {
            let (sender, receiver) = mpsc::sync_channel(config.queue_capacity);
            let mut delivery_senders = Vec::with_capacity(config.lanes);
            for _ in 0..config.lanes {
                let (delivery_sender, delivery_receiver) =
                    mpsc::sync_channel(config.queue_capacity);
                delivery_senders.push(delivery_sender);
                credit_receivers.push(delivery_receiver);
            }
            let lanes = config.lanes;
            let accounts = config.scenario.accounts as usize;
            let on_thread_start = config.on_thread_start.clone();
            credits_join = Some(thread::spawn(move || {
                if let Some(on_thread_start) = on_thread_start {
                    on_thread_start(ThreadRole::Credits);
                }
                credits_loop(receiver, delivery_senders, lanes, accounts)
            }));
            credit_senders = Some(sender);
        }

        let mut senders = Vec::with_capacity(config.lanes);
        let mut joins = Vec::with_capacity(config.lanes);
        for (lane, sink) in sinks.into_iter().enumerate() {
            let (sender, receiver) = mpsc::sync_channel(config.queue_capacity);
            senders.push(sender);
            let scenario = config.scenario.clone();
            let authorizer = Arc::clone(&authorizer);
            let credits_sender = credit_senders.as_ref().cloned();
            let credits_receiver = if deferred {
                Some(credit_receivers.remove(0))
            } else {
                None
            };
            let context = LaneContext {
                lane,
                lanes: config.lanes,
                scenario,
                authorizer,
                credits_sender,
                credits_receiver,
            };
            let on_thread_start = config.on_thread_start.clone();
            joins.push(thread::spawn(move || {
                if let Some(on_thread_start) = on_thread_start {
                    on_thread_start(ThreadRole::Lane(lane));
                }
                lane_loop(context, receiver, sink)
            }));
        }
        drop(credit_senders);

        Ok(Self {
            senders,
            joins,
            credits_join,
            scenario: config.scenario,
            lanes: config.lanes,
            next_epoch: Mutex::new(0),
            _authorizer: PhantomData,
        })
    }

    pub fn submit(&self, payment: Payment, request: A::Request) -> Result<(), EngineError> {
        let lane = if payment.payer < self.scenario.accounts {
            payment.payer as usize % self.lanes
        } else {
            0
        };
        self.senders[lane]
            .send(LaneMessage::Submit { payment, request })
            .map_err(|_| EngineError::LaneUnavailable(lane))
    }

    pub fn end_epoch(&self, epoch: u64) -> Result<(), EngineError> {
        let mut next_epoch = self
            .next_epoch
            .lock()
            .map_err(|_| EngineError::EpochOverflow)?;
        if *next_epoch != epoch {
            return Err(EngineError::InvalidEpoch {
                expected: *next_epoch,
                actual: epoch,
            });
        }
        let next = epoch.checked_add(1).ok_or(EngineError::EpochOverflow)?;
        for (lane, sender) in self.senders.iter().enumerate() {
            sender
                .send(LaneMessage::EndEpoch(epoch))
                .map_err(|_| EngineError::LaneUnavailable(lane))?;
        }
        *next_epoch = next;
        Ok(())
    }

    pub fn shutdown(self) -> Result<EngineReport, EngineError> {
        let Self {
            senders,
            joins,
            credits_join,
            scenario,
            ..
        } = self;
        let mut failure = None;
        for (lane, sender) in senders.iter().enumerate() {
            if sender.send(LaneMessage::Shutdown).is_err() && failure.is_none() {
                failure = Some(EngineError::LaneUnavailable(lane));
            }
        }
        drop(senders);

        let mut lane_summaries = Vec::with_capacity(joins.len());
        for (lane, join) in joins.into_iter().enumerate() {
            match join.join() {
                Ok(Ok(summary)) => lane_summaries.push(summary),
                Ok(Err(error)) if failure.is_none() => failure = Some(error),
                Err(_) if failure.is_none() => failure = Some(EngineError::LanePanicked(lane)),
                _ => {}
            }
        }

        let credits = match credits_join {
            Some(join) => match join.join() {
                Ok(Ok(credits)) => Some(credits),
                Ok(Err(error)) => {
                    if failure.is_none() {
                        failure = Some(error);
                    }
                    None
                }
                Err(_) => {
                    if failure.is_none() {
                        failure = Some(EngineError::CreditsPanicked);
                    }
                    None
                }
            },
            None => None,
        };

        if let Some(error) = failure {
            return Err(error);
        }

        let verified = lane_summaries.iter().map(|summary| summary.verified).sum();
        let acknowledged = lane_summaries
            .iter()
            .map(|summary| summary.acknowledged)
            .sum();
        let faults = lane_summaries.iter().map(|summary| summary.faults).sum();
        let balances = if scenario.spend_rule == SpendRule::Immediate {
            lane_summaries
                .into_iter()
                .next()
                .ok_or(EngineError::BalanceInvariant)?
                .balances
        } else {
            let incoming = credits.ok_or(EngineError::CreditsUnavailable)?;
            let mut debits = vec![0_u128; scenario.accounts as usize];
            for summary in lane_summaries {
                for (account, amount) in summary.debits {
                    debits[account] = debits[account]
                        .checked_add(amount)
                        .ok_or(EngineError::BalanceInvariant)?;
                }
            }
            incoming
                .into_iter()
                .zip(debits)
                .map(|(incoming, debited)| {
                    let total = u128::from(scenario.initial_balance)
                        .checked_add(incoming)
                        .and_then(|total| total.checked_sub(debited))
                        .ok_or(EngineError::BalanceInvariant)?;
                    u64::try_from(total).map_err(|_| EngineError::BalanceInvariant)
                })
                .collect::<Result<Vec<_>, _>>()?
        };

        Ok(EngineReport {
            balances,
            verified,
            acknowledged,
            faults,
        })
    }
}

fn lane_loop<A: Authorizer>(
    context: LaneContext<A>,
    receiver: Receiver<LaneMessage<A::Request>>,
    mut sink: Box<dyn OutcomeSink>,
) -> Result<LaneSummary, EngineError> {
    let LaneContext {
        lane,
        lanes,
        scenario,
        authorizer,
        credits_sender,
        credits_receiver,
    } = context;
    let mut admission = AdmissionState::new(scenario.accounts);
    let mut balances = BalanceBook::new(
        scenario.accounts,
        scenario.initial_balance,
        scenario.spend_rule,
    );
    let mut sender_states = HashMap::<u32, A::SenderState>::new();
    let mut invalid_sender = A::SenderState::default();
    let mut epoch = 0_u64;
    let mut outbox = Vec::new();
    let mut debits = HashMap::<usize, u128>::new();
    let mut verified = 0_u64;
    let mut acknowledged = 0_u64;
    let mut faults = 0_u64;

    loop {
        let message = receiver
            .recv()
            .map_err(|_| EngineError::LaneMessageClosed(lane))?;
        match message {
            LaneMessage::Submit { payment, request } => {
                let sender = if payment.payer < scenario.accounts {
                    sender_states.entry(payment.payer).or_default()
                } else {
                    &mut invalid_sender
                };
                let mut prepared_admission: Option<PreparedLaneAdmission> = None;
                let mut checks = 0_u64;
                let decision = {
                    let mut admit = |authorization_check: &mut dyn FnMut()
                        -> Result<(), Reason>| {
                        let mut checked = || {
                            checks += 1;
                            authorization_check()
                        };
                        match admission.prepare_with_balance_book(
                            &payment,
                            &mut checked,
                            &mut balances,
                            (scenario.spend_rule == SpendRule::DeferredTwoEpochs).then_some(epoch),
                            payment.payee as usize % lanes == lane,
                        ) {
                            Ok(prepared) => {
                                prepared_admission = Some(prepared);
                                Decision::Accepted
                            }
                            Err(decision) => decision,
                        }
                    };
                    authorizer.authorize(&request, &payment, epoch, sender, &mut admit)
                };
                verified += authorizer.verification_count(&request, checks);

                if decision == Decision::Accepted {
                    let Some(prepared) = prepared_admission.take() else {
                        faults += 1;
                        sink.record(payment.id, Decision::Rejected(Reason::Malformed));
                        continue;
                    };
                    admission.commit_prepared_with_balance_book(prepared, &mut balances);
                    let payer = payment.payer as usize;
                    let debit = debits.entry(payer).or_default();
                    *debit = debit
                        .checked_add(u128::from(payment.amount))
                        .ok_or(EngineError::BalanceInvariant)?;
                    if scenario.spend_rule == SpendRule::DeferredTwoEpochs {
                        outbox.push(Credit {
                            account: payment.payee as usize,
                            amount: payment.amount,
                        });
                    }
                } else if prepared_admission.take().is_some() {
                    faults += 1;
                }
                if decision == Decision::Accepted {
                    acknowledged += 1;
                }
                sink.record(payment.id, decision);
            }
            LaneMessage::EndEpoch(marker) => {
                if marker != epoch {
                    return Err(EngineError::InvalidEpoch {
                        expected: epoch,
                        actual: marker,
                    });
                }
                if scenario.spend_rule == SpendRule::DeferredTwoEpochs {
                    credits_sender
                        .as_ref()
                        .ok_or(EngineError::CreditsUnavailable)?
                        .send(CreditsMessage::Report {
                            lane,
                            epoch,
                            credits: std::mem::take(&mut outbox),
                            terminal: false,
                        })
                        .map_err(|_| EngineError::CreditsUnavailable)?;
                }
                for state in sender_states.values_mut() {
                    authorizer.roll_epoch(state);
                }
                if epoch > 0 && scenario.spend_rule == SpendRule::DeferredTwoEpochs {
                    credits_sender
                        .as_ref()
                        .ok_or(EngineError::CreditsUnavailable)?
                        .send(CreditsMessage::Pickup {
                            lane,
                            epoch: epoch - 1,
                        })
                        .map_err(|_| EngineError::CreditsUnavailable)?;
                    let delivery = credits_receiver
                        .as_ref()
                        .ok_or(EngineError::CreditsUnavailable)?
                        .recv()
                        .map_err(|_| EngineError::CreditsUnavailable)?;
                    if delivery.epoch != epoch - 1 {
                        return Err(EngineError::InvalidCredits);
                    }
                    for credit in delivery.credits {
                        if credit.account % lanes != lane
                            || !balances.release_deferred_credit(
                                credit.account,
                                credit.amount,
                                credit.total_already_counted,
                            )
                        {
                            return Err(EngineError::BalanceInvariant);
                        }
                    }
                }
                epoch = epoch.checked_add(1).ok_or(EngineError::EpochOverflow)?;
            }
            LaneMessage::Shutdown => {
                if scenario.spend_rule == SpendRule::DeferredTwoEpochs {
                    credits_sender
                        .as_ref()
                        .ok_or(EngineError::CreditsUnavailable)?
                        .send(CreditsMessage::Report {
                            lane,
                            epoch,
                            credits: std::mem::take(&mut outbox),
                            terminal: true,
                        })
                        .map_err(|_| EngineError::CreditsUnavailable)?;
                }
                return Ok(LaneSummary {
                    balances: balances.balances().to_vec(),
                    debits,
                    verified,
                    acknowledged,
                    faults,
                });
            }
        }
    }
}

fn credits_loop(
    receiver: Receiver<CreditsMessage>,
    delivery_senders: Vec<SyncSender<CreditDelivery>>,
    lanes: usize,
    accounts: usize,
) -> Result<Vec<u128>, EngineError> {
    let mut incoming = vec![0_u128; accounts];
    let mut epochs = BTreeMap::<u64, EpochCredits>::new();
    let mut closed_lanes = vec![false; lanes];
    let mut closed_count = 0;

    while closed_count < lanes {
        match receiver.recv().map_err(|_| EngineError::CreditsClosed)? {
            CreditsMessage::Report {
                lane,
                epoch,
                credits,
                terminal,
            } => {
                if lane >= lanes || (terminal && closed_lanes[lane]) {
                    return Err(EngineError::InvalidCredits);
                }
                for credit in &credits {
                    if credit.account >= accounts {
                        return Err(EngineError::InvalidCredits);
                    }
                    incoming[credit.account] = incoming[credit.account]
                        .checked_add(u128::from(credit.amount))
                        .ok_or(EngineError::BalanceInvariant)?;
                }
                if terminal {
                    closed_lanes[lane] = true;
                    closed_count += 1;
                } else {
                    let state = epochs
                        .entry(epoch)
                        .or_insert_with(|| EpochCredits::new(lanes));
                    if state.reports[lane].replace(credits).is_some() {
                        return Err(EngineError::InvalidCredits);
                    }
                }
            }
            CreditsMessage::Pickup { lane, epoch } => {
                if lane >= lanes {
                    return Err(EngineError::InvalidCredits);
                }
                let state = epochs
                    .entry(epoch)
                    .or_insert_with(|| EpochCredits::new(lanes));
                if std::mem::replace(&mut state.pickups[lane], true) {
                    return Err(EngineError::InvalidCredits);
                }
            }
        }

        let mut ready = Vec::new();
        for (epoch, state) in &mut epochs {
            if state.deliveries.is_none() && state.reports.iter().all(Option::is_some) {
                let mut grouped = (0..lanes)
                    .map(|_| BTreeMap::<(usize, bool), u128>::new())
                    .collect::<Vec<_>>();
                for (source_lane, report) in state.reports.iter().enumerate() {
                    for credit in report.as_ref().ok_or(EngineError::InvalidCredits)? {
                        let destination = credit.account % lanes;
                        let total_already_counted = source_lane == destination;
                        let total = grouped[destination]
                            .entry((credit.account, total_already_counted))
                            .or_default();
                        *total = total
                            .checked_add(u128::from(credit.amount))
                            .ok_or(EngineError::BalanceInvariant)?;
                    }
                }
                let mut deliveries = Vec::with_capacity(lanes);
                for credits in grouped {
                    let mut result = Vec::with_capacity(credits.len());
                    for ((account, total_already_counted), amount) in credits {
                        result.push(DeliveredCredit {
                            account,
                            amount: u64::try_from(amount)
                                .map_err(|_| EngineError::BalanceInvariant)?,
                            total_already_counted,
                        });
                    }
                    deliveries.push(result);
                }
                state.deliveries = Some(deliveries);
            }
            if let Some(deliveries) = &state.deliveries {
                for (lane, credits) in deliveries.iter().enumerate() {
                    if state.pickups[lane] && !state.delivered[lane] {
                        state.delivered[lane] = true;
                        ready.push((
                            lane,
                            CreditDelivery {
                                epoch: *epoch,
                                credits: credits.clone(),
                            },
                        ));
                    }
                }
            }
        }
        for (lane, delivery) in ready {
            delivery_senders[lane]
                .send(delivery)
                .map_err(|_| EngineError::CreditsUnavailable)?;
        }
        epochs.retain(|_, state| {
            state.deliveries.is_none() || state.delivered.iter().any(|delivered| !delivered)
        });
    }

    Ok(incoming)
}

#[cfg(test)]
mod tests;
