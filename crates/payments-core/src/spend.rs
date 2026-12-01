use crate::scenario::SpendRule;
use std::collections::VecDeque;

pub struct BalanceBook {
    spendable: Vec<u64>,
    totals: Vec<u64>,
    spend_rule: SpendRule,
    locked_credits: VecDeque<(u64, Vec<(usize, u64)>)>,
}

pub(crate) struct Transfer {
    payer: usize,
    payee: usize,
    payer_spendable_after: u64,
    payer_total_after: u64,
    payee_spendable_after: Option<u64>,
    payee_total_after: Option<u64>,
    amount: u64,
}

pub(crate) enum TransferError {
    InsufficientFunds,
    PayeeOverflow,
}

impl BalanceBook {
    pub fn new(accounts: u32, initial_balance: u64, spend_rule: SpendRule) -> Self {
        let count = accounts as usize;
        Self {
            spendable: vec![initial_balance; count],
            totals: vec![initial_balance; count],
            spend_rule,
            locked_credits: VecDeque::new(),
        }
    }

    pub fn balances(&self) -> &[u64] {
        &self.totals
    }

    pub fn spendable(&self, account: usize) -> u64 {
        self.spendable[account]
    }

    pub(crate) fn advance_to_epoch(&mut self, epoch: Option<u64>) {
        let Some(epoch) = epoch else {
            return;
        };
        while self
            .locked_credits
            .front()
            .is_some_and(|(release_epoch, _)| *release_epoch <= epoch)
        {
            let (_, credits) = self.locked_credits.pop_front().expect("front was present");
            for (account, amount) in credits {
                self.spendable[account] = self.spendable[account]
                    .checked_add(amount)
                    .expect("released credits are included in the account total");
            }
        }
    }

    pub(crate) fn prepare_transfer(
        &self,
        payer: usize,
        payee: usize,
        amount: u64,
    ) -> Result<Transfer, TransferError> {
        self.prepare_transfer_with_payee_check(payer, payee, amount, true)
    }

    pub(crate) fn prepare_lane_transfer(
        &self,
        payer: usize,
        payee: usize,
        amount: u64,
        payee_is_local: bool,
    ) -> Result<Transfer, TransferError> {
        let check_payee_total = self.spend_rule == SpendRule::Immediate || payee_is_local;
        self.prepare_transfer_with_payee_check(payer, payee, amount, check_payee_total)
    }

    fn prepare_transfer_with_payee_check(
        &self,
        payer: usize,
        payee: usize,
        amount: u64,
        check_payee_total: bool,
    ) -> Result<Transfer, TransferError> {
        let payer_spendable_after = self.spendable[payer]
            .checked_sub(amount)
            .ok_or(TransferError::InsufficientFunds)?;
        let payee_total_after = if check_payee_total {
            Some(
                self.totals[payee]
                    .checked_add(amount)
                    .ok_or(TransferError::PayeeOverflow)?,
            )
        } else {
            None
        };
        let payee_spendable_after = match self.spend_rule {
            SpendRule::Immediate => Some(
                self.spendable[payee]
                    .checked_add(amount)
                    .ok_or(TransferError::PayeeOverflow)?,
            ),
            SpendRule::DeferredTwoEpochs => None,
        };
        let payer_total_after = self.totals[payer]
            .checked_sub(amount)
            .expect("spendable funds are included in the account total");
        Ok(Transfer {
            payer,
            payee,
            payer_spendable_after,
            payer_total_after,
            payee_spendable_after,
            payee_total_after,
            amount,
        })
    }

    pub(crate) fn commit_transfer(&mut self, transfer: Transfer, epoch: Option<u64>) {
        self.spendable[transfer.payer] = transfer.payer_spendable_after;
        self.totals[transfer.payer] = transfer.payer_total_after;
        self.totals[transfer.payee] = transfer.payee_total_after.expect("payee total was checked");
        if let Some(payee_spendable_after) = transfer.payee_spendable_after {
            self.spendable[transfer.payee] = payee_spendable_after;
            return;
        }

        let release_epoch = epoch
            .expect("deferred spend requires a valid epoch")
            .checked_add(2)
            .expect("scenario trace positions bound the epoch");
        if let Some((last_epoch, credits)) = self.locked_credits.back_mut() {
            if *last_epoch == release_epoch {
                credits.push((transfer.payee, transfer.amount));
                return;
            }
        }
        self.locked_credits
            .push_back((release_epoch, vec![(transfer.payee, transfer.amount)]));
    }

    pub(crate) fn commit_lane_transfer(
        &mut self,
        transfer: Transfer,
        epoch: Option<u64>,
        payee_is_local: bool,
    ) {
        if self.spend_rule == SpendRule::Immediate {
            self.commit_transfer(transfer, epoch);
            return;
        }

        self.spendable[transfer.payer] = transfer.payer_spendable_after;
        self.totals[transfer.payer] = transfer.payer_total_after;
        if payee_is_local {
            self.totals[transfer.payee] = transfer
                .payee_total_after
                .expect("local payee total was checked");
        }
    }

    pub fn release_deferred_credit(
        &mut self,
        account: usize,
        amount: u64,
        total_already_counted: bool,
    ) -> bool {
        let Some(spendable) = self.spendable[account].checked_add(amount) else {
            return false;
        };
        let total = if total_already_counted {
            self.totals[account]
        } else {
            let Some(total) = self.totals[account].checked_add(amount) else {
                return false;
            };
            total
        };
        self.spendable[account] = spendable;
        self.totals[account] = total;
        true
    }
}
