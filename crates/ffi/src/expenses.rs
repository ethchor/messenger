//! Shared expenses for the apps (docs/EXPENSES.md).

use messenger_core as core;

use crate::{MessengerClient, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SplitKind {
    Equal,
    Exact,
    Percent,
    Shares,
    Extra,
}

impl From<core::SplitKind> for SplitKind {
    fn from(k: core::SplitKind) -> Self {
        match k {
            core::SplitKind::Equal => Self::Equal,
            core::SplitKind::Exact => Self::Exact,
            core::SplitKind::Percent => Self::Percent,
            core::SplitKind::Shares => Self::Shares,
            core::SplitKind::Extra => Self::Extra,
        }
    }
}

impl From<SplitKind> for core::SplitKind {
    fn from(k: SplitKind) -> Self {
        match k {
            SplitKind::Equal => Self::Equal,
            SplitKind::Exact => Self::Exact,
            SplitKind::Percent => Self::Percent,
            SplitKind::Shares => Self::Shares,
            SplitKind::Extra => Self::Extra,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HistoryKind {
    Added,
    Changed,
    Deleted,
    BroughtBack,
}

impl From<core::HistoryKind> for HistoryKind {
    fn from(k: core::HistoryKind) -> Self {
        match k {
            core::HistoryKind::Added => Self::Added,
            core::HistoryKind::Changed => Self::Changed,
            core::HistoryKind::Deleted => Self::Deleted,
            core::HistoryKind::BroughtBack => Self::BroughtBack,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PaymentState {
    NotConfirmed,
    Arrived,
    NotArrived,
    TakenBack,
}

impl From<core::PaymentState> for PaymentState {
    fn from(k: core::PaymentState) -> Self {
        match k {
            core::PaymentState::NotConfirmed => Self::NotConfirmed,
            core::PaymentState::Arrived => Self::Arrived,
            core::PaymentState::NotArrived => Self::NotArrived,
            core::PaymentState::TakenBack => Self::TakenBack,
        }
    }
}

/// Someone in an expense, and an amount in the currency's smallest unit.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpensePart {
    pub username: String,
    pub amount: u64,
}

impl From<core::ExpensePart> for ExpensePart {
    fn from(v: core::ExpensePart) -> Self {
        Self { username: v.username, amount: v.amount }
    }
}

impl From<ExpensePart> for core::ExpensePart {
    fn from(v: ExpensePart) -> Self {
        Self { username: v.username, amount: v.amount }
    }
}

/// How an expense is split, and among whom. What the amounts are depends on the kind.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpenseSplit {
    pub kind: SplitKind,
    pub parts: Vec<ExpensePart>,
}

impl From<core::ExpenseSplit> for ExpenseSplit {
    fn from(v: core::ExpenseSplit) -> Self {
        Self { kind: v.kind.into(), parts: v.parts.into_iter().map(Into::into).collect() }
    }
}

impl From<ExpenseSplit> for core::ExpenseSplit {
    fn from(v: ExpenseSplit) -> Self {
        Self { kind: v.kind.into(), parts: v.parts.into_iter().map(Into::into).collect() }
    }
}

/// An expense as someone writes it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NewExpense {
    pub what: String,
    pub currency: String,
    pub amount: u64,
    pub paid: Vec<ExpensePart>,
    pub split: ExpenseSplit,
    pub day_ms: i64,
    pub refund: bool,
    pub category: String,
    pub note: String,
}

impl From<NewExpense> for core::NewExpense {
    fn from(v: NewExpense) -> Self {
        Self {
            what: v.what,
            currency: v.currency,
            amount: v.amount,
            paid: v.paid.into_iter().map(Into::into).collect(),
            split: v.split.into(),
            day_ms: v.day_ms,
            refund: v.refund,
            category: v.category,
            note: v.note,
        }
    }
}

/// One line of what happened to an expense.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpenseHistory {
    pub by: String,
    pub at_ms: i64,
    pub kind: HistoryKind,
    pub what: String,
    pub currency: String,
    pub amount: u64,
}

impl From<core::ExpenseHistory> for ExpenseHistory {
    fn from(v: core::ExpenseHistory) -> Self {
        Self { by: v.by, at_ms: v.at_ms, kind: v.kind.into(), what: v.what, currency: v.currency, amount: v.amount }
    }
}

/// An expense as it stands. `mine`: what we get back for it; below 0, what we owe.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpenseView {
    pub id: String,
    pub what: String,
    pub currency: String,
    pub amount: u64,
    pub paid: Vec<ExpensePart>,
    pub owed: Vec<ExpensePart>,
    pub mine: i64,
    pub is_in: bool,
    pub day_ms: i64,
    pub split: ExpenseSplit,
    pub refund: bool,
    pub category: String,
    pub note: String,
    pub added_by: String,
    pub deleted: bool,
    pub changed: bool,
    pub may_change: bool,
    pub history: Vec<ExpenseHistory>,
}

impl From<core::ExpenseView> for ExpenseView {
    fn from(v: core::ExpenseView) -> Self {
        Self {
            id: v.id,
            what: v.what,
            currency: v.currency,
            amount: v.amount,
            paid: v.paid.into_iter().map(Into::into).collect(),
            owed: v.owed.into_iter().map(Into::into).collect(),
            mine: v.mine,
            is_in: v.is_in,
            day_ms: v.day_ms,
            split: v.split.into(),
            refund: v.refund,
            category: v.category,
            note: v.note,
            added_by: v.added_by,
            deleted: v.deleted,
            changed: v.changed,
            may_change: v.may_change,
            history: v.history.into_iter().map(Into::into).collect(),
        }
    }
}

/// A payment from one person to another, and whether it arrived.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PaymentView {
    pub id: String,
    pub from: String,
    pub to: String,
    pub i_paid: bool,
    pub i_got: bool,
    pub currency: String,
    pub amount: u64,
    pub state: PaymentState,
    pub may_answer: bool,
    pub may_take_back: bool,
}

impl From<core::PaymentView> for PaymentView {
    fn from(v: core::PaymentView) -> Self {
        Self {
            id: v.id,
            from: v.from,
            to: v.to,
            i_paid: v.i_paid,
            i_got: v.i_got,
            currency: v.currency,
            amount: v.amount,
            state: v.state.into(),
            may_answer: v.may_answer,
            may_take_back: v.may_take_back,
        }
    }
}

/// What a message about money is: an expense, a change to one, or a payment.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MoneyView {
    pub is_change: bool,
    pub expense: Option<ExpenseView>,
    pub payment: Option<PaymentView>,
}

impl From<core::MoneyView> for MoneyView {
    fn from(v: core::MoneyView) -> Self {
        Self { is_change: v.is_change, expense: v.expense.map(Into::into), payment: v.payment.map(Into::into) }
    }
}

/// An amount we get; below 0, one we owe.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MoneyAmount {
    pub currency: String,
    pub amount: i64,
}

impl From<core::MoneyAmount> for MoneyAmount {
    fn from(v: core::MoneyAmount) -> Self {
        Self { currency: v.currency, amount: v.amount }
    }
}

/// What someone gets in a chat; below 0, what they owe.
#[derive(Debug, Clone, uniffi::Record)]
pub struct BalanceView {
    pub username: String,
    pub is_me: bool,
    pub currency: String,
    pub amount: i64,
}

impl From<core::BalanceView> for BalanceView {
    fn from(v: core::BalanceView) -> Self {
        Self { username: v.username, is_me: v.is_me, currency: v.currency, amount: v.amount }
    }
}

/// A payment that would settle something.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Transfer {
    pub from: String,
    pub to: String,
    pub i_pay: bool,
    pub i_get: bool,
    pub currency: String,
    pub amount: u64,
}

impl From<core::Transfer> for Transfer {
    fn from(v: core::Transfer) -> Self {
        Self { from: v.from, to: v.to, i_pay: v.i_pay, i_get: v.i_get, currency: v.currency, amount: v.amount }
    }
}

/// What a chat spent in a currency, and our share.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TotalView {
    pub currency: String,
    pub spent: i64,
    pub mine: i64,
}

impl From<core::TotalView> for TotalView {
    fn from(v: core::TotalView) -> Self {
        Self { currency: v.currency, spent: v.spent, mine: v.mine }
    }
}

/// An expense or a payment in a chat's list.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpenseEntry {
    pub message_id: String,
    pub by: String,
    pub at_ms: i64,
    pub money: MoneyView,
}

impl From<core::ExpenseEntry> for ExpenseEntry {
    fn from(v: core::ExpenseEntry) -> Self {
        Self { message_id: v.message_id, by: v.by, at_ms: v.at_ms, money: v.money.into() }
    }
}

/// A chat with expenses, and what we get or owe in it. No amounts: settled.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HomeChat {
    pub conversation_id: String,
    pub title: String,
    pub is_group: bool,
    pub amounts: Vec<MoneyAmount>,
}

impl From<core::HomeChat> for HomeChat {
    fn from(v: core::HomeChat) -> Self {
        Self {
            conversation_id: v.conversation_id,
            title: v.title,
            is_group: v.is_group,
            amounts: v.amounts.into_iter().map(Into::into).collect(),
        }
    }
}

/// What's between us and someone in every chat.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HomePerson {
    pub username: String,
    pub amounts: Vec<MoneyAmount>,
    pub chats: Vec<HomeChat>,
}

impl From<core::HomePerson> for HomePerson {
    fn from(v: core::HomePerson) -> Self {
        Self {
            username: v.username,
            amounts: v.amounts.into_iter().map(Into::into).collect(),
            chats: v.chats.into_iter().map(Into::into).collect(),
        }
    }
}

/// Where someone can be paid.
#[derive(Debug, Clone, uniffi::Record)]
pub struct UpiAddress {
    pub username: String,
    pub upi: String,
}

/// A chat's expenses.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpenseList {
    pub balances: Vec<BalanceView>,
    /// The payments that settle all of it.
    pub plan: Vec<Transfer>,
    /// Expenses and payments, the latest first.
    pub entries: Vec<ExpenseEntry>,
    pub totals: Vec<TotalView>,
    /// Some may be missing here; the balances were asked for.
    pub may_lack: bool,
    /// Whose balances differ from ours.
    pub doubts: Vec<String>,
    /// Someone with a new key wants our balances.
    pub asked_by: Option<String>,
    pub upi: Vec<UpiAddress>,
}

/// Something that happened lately, and in which chat.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HomeEntry {
    pub chat: HomeChat,
    pub entry: ExpenseEntry,
}

/// Everything we get and owe, in all chats but the locked ones.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ExpenseHome {
    pub owed_to_us: Vec<MoneyAmount>,
    pub we_owe: Vec<MoneyAmount>,
    /// The most first.
    pub people: Vec<HomePerson>,
    /// The latest first.
    pub chats: Vec<HomeChat>,
    pub lately: Vec<HomeEntry>,
    /// There are expenses in a locked chat, which aren't in here.
    pub some_locked: bool,
}

/// How many digits a currency has after the point.
#[uniffi::export]
pub fn currency_digits(currency: String) -> u32 {
    core::currency_digits(&currency)
}

/// An amount someone typed, in the currency's smallest unit. None if it isn't one.
#[uniffi::export]
pub fn parse_money(typed: String, currency: String) -> Option<u64> {
    core::parse_money(&typed, &currency)
}

/// What each has to bear, while an expense is being written. None if it
/// doesn't add up.
#[uniffi::export]
pub fn split_expense(amount: u64, split: ExpenseSplit) -> Option<Vec<ExpensePart>> {
    Some(core::split_expense(amount, &split.into())?.into_iter().map(Into::into).collect())
}

#[uniffi::export]
impl MessengerClient {
    /// Adds an expense to a chat. Returns its message's id.
    pub fn add_expense(&self, conversation_id: String, expense: NewExpense) -> Result<String> {
        Ok(self.inner.add_expense(&conversation_id, &expense.into())?)
    }

    /// Says what an expense is from now on. None deletes it.
    pub fn change_expense(&self, conversation_id: String, expense_id: String, now: Option<NewExpense>) -> Result<()> {
        Ok(self.inner.change_expense(&conversation_id, &expense_id, now.map(Into::into).as_ref())?)
    }

    pub fn restore_expense(&self, conversation_id: String, expense_id: String) -> Result<()> {
        Ok(self.inner.restore_expense(&conversation_id, &expense_id)?)
    }

    /// Records that we paid someone back, or that they paid us.
    pub fn record_payment(
        &self,
        conversation_id: String,
        other: String,
        i_paid: bool,
        currency: String,
        amount: u64,
    ) -> Result<String> {
        Ok(self.inner.record_payment(&conversation_id, &other, i_paid, &currency, amount)?)
    }

    /// Records what settles everything between us and someone in a currency.
    /// Returns in how many chats.
    pub fn settle_with(&self, other: String, currency: String) -> Result<u32> {
        Ok(self.inner.settle_with(&other, &currency)?)
    }

    /// Says whether a payment to us arrived.
    pub fn confirm_payment(&self, conversation_id: String, payment_id: String, arrived: bool) -> Result<()> {
        Ok(self.inner.confirm_payment(&conversation_id, &payment_id, arrived)?)
    }

    pub fn take_back_payment(&self, conversation_id: String, payment_id: String) -> Result<()> {
        Ok(self.inner.take_back_payment(&conversation_id, &payment_id)?)
    }

    /// Says in a chat where we can be paid. Empty takes it back.
    pub fn share_upi(&self, conversation_id: String, upi: String) -> Result<()> {
        Ok(self.inner.share_upi(&conversation_id, &upi)?)
    }

    pub fn last_upi(&self) -> Result<Option<String>> {
        Ok(self.inner.last_upi()?)
    }

    /// Sends our balances to whoever asked for them with a new key.
    pub fn send_balances(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.send_balances(&conversation_id)?)
    }

    /// Takes someone's balances in place of ours.
    pub fn ask_for_balances(&self, conversation_id: String, username: String) -> Result<()> {
        Ok(self.inner.ask_for_balances(&conversation_id, &username)?)
    }

    pub fn expenses(&self, conversation_id: String) -> Result<ExpenseList> {
        let list = self.inner.expenses(&conversation_id)?;
        Ok(ExpenseList {
            balances: list.balances.into_iter().map(Into::into).collect(),
            plan: list.plan.into_iter().map(Into::into).collect(),
            entries: list.entries.into_iter().map(Into::into).collect(),
            totals: list.totals.into_iter().map(Into::into).collect(),
            may_lack: list.may_lack,
            doubts: list.doubts,
            asked_by: list.asked_by,
            upi: list.upi.into_iter().map(|(username, upi)| UpiAddress { username, upi }).collect(),
        })
    }

    /// The expenses of all chats together, without the locked ones.
    pub fn expense_home(&self) -> Result<ExpenseHome> {
        let home = self.inner.expense_home()?;
        Ok(ExpenseHome {
            owed_to_us: home.owed_to_us.into_iter().map(Into::into).collect(),
            we_owe: home.we_owe.into_iter().map(Into::into).collect(),
            people: home.people.into_iter().map(Into::into).collect(),
            chats: home.chats.into_iter().map(Into::into).collect(),
            lately: home
                .lately
                .into_iter()
                .map(|(chat, entry)| HomeEntry { chat: chat.into(), entry: entry.into() })
                .collect(),
            some_locked: home.some_locked,
        })
    }
}
