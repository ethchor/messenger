//! Shared expenses (docs/EXPENSES.md): what people in a chat paid for each
//! other, and who owes whom.
//!
//! An expense is a message whose text says the same, which is what an app
//! without expenses shows. So are a change to one and a payment. Here they're
//! kept as events with their places in the chat, apart from the messages:
//! what happens to a message changes no balance. What counts goes by the
//! events alone, in the server's order, so every device comes to the same
//! balances (see [`Ledger::of`]). Nothing that decides it may ever change.
//!
//! Someone who joins can't read what was before. Whoever adds them sends the
//! balances along, and each message about money brings a check of its
//! sender's, so a list that lacks something is noticed.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
};

use messenger_protocol::{
    padding,
    v1::{
        content::Body, payment_answer::Answer, split::Kind as SplitCode, AskBalances, Balance, Balances, Content,
        Expense, ExpenseChange, ListCheck, MemberIdentity, Part, PayTo, Payment, PaymentAnswer, Person, Split, Text,
    },
    CONTENT_ID_LEN,
};
use openmls::prelude::MlsGroup;
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::{
    chats::check_can_send,
    client::{active_conversation, parse_id, queue_content, send_in, Client, Ctx},
    keys,
    mls::{self as group_ops, MemberInfo},
    rules::{self, Act},
    store::{self, conversation_kind, ConversationRow, Place},
    Error, Result,
};

/// Before what an expense's message says.
const SIGN: &str = "💸 ";
/// The longest name of an expense, and note on one, in characters.
pub const MAX_EXPENSE_WHAT: usize = 100;
const MAX_NOTE: usize = 500;
/// Most people in one.
pub const MAX_EXPENSE_PEOPLE: usize = 50;
/// 12 digits: 10,000 of them stay well inside 64 bits.
const MAX_AMOUNT: u64 = 999_999_999_999;
/// Most of them in a chat, as far as we add them.
const MAX_EXPENSES: usize = 10_000;
const MAX_UPI: usize = 100;
/// Time between asking for balances and asking again.
const ASK_AGAIN_MS: i64 = 60 * 60 * 1000;
/// Most of what happened lately in all chats.
const LATELY: usize = 50;

// ---- amounts ----

/// How many digits a currency has after the point.
pub fn currency_digits(currency: &str) -> u32 {
    match currency {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX" | "UYI" | "VND"
        | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// An amount as an expense's text has it: "INR 1,200.00".
pub fn money_text(currency: &str, amount: u64) -> String {
    let digits = currency_digits(currency);
    let unit = 10u64.pow(digits);
    let whole = (amount / unit).to_string();
    let mut out = format!("{currency} ");
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if digits > 0 {
        out += &format!(".{:0width$}", amount % unit, width = digits as usize);
    }
    out
}

/// An amount someone typed, such as "1,200.5", in the currency's smallest
/// unit. `None` if it isn't one, or is too large. The last point or comma is
/// the decimal one, unless three digits follow it that the currency hasn't.
pub fn parse_money(typed: &str, currency: &str) -> Option<u64> {
    let digits = currency_digits(currency) as usize;
    let typed: String = typed.chars().filter(|c| !c.is_whitespace() && *c != '\'').collect();
    if !typed.contains(|c: char| c.is_ascii_digit())
        || !typed.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return None;
    }
    let point = typed.rfind(['.', ',']).filter(|at| {
        let after = typed.len() - at - 1;
        after <= digits && !(after == 0 && digits == 0) && {
            // "1,234" in rupees has no decimals, and "1.234.567" neither.
            let sign = typed.as_bytes()[*at];
            typed.bytes().filter(|b| *b == sign).count() == 1
        }
    });
    let (whole, rest) = match point {
        Some(at) => (&typed[..at], &typed[at + 1..]),
        None => (typed.as_str(), ""),
    };
    // What's left between digits has to be thousands, or lakhs.
    let groups: Vec<&str> = whole.split(['.', ',']).collect();
    if groups.len() > 1 && (groups[0].is_empty() || groups[1..].iter().any(|g| !(2..=3).contains(&g.len()))) {
        return None;
    }
    if groups.len() > 1 && groups.last().is_some_and(|g| g.len() != 3) {
        return None;
    }
    let all = format!("{}{rest:0<digits$}", groups.concat());
    all.parse().ok().filter(|amount| *amount <= MAX_AMOUNT)
}

/// How an expense is split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitKind {
    #[default]
    Equal,
    /// Each part as given.
    Exact,
    /// In hundredths of a percent.
    Percent,
    Shares,
    /// Equal, with something on top for some.
    Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Uneven;

/// What each has to bear of an amount, in the order given. `None` if it
/// can't be split like that.
///
/// What's left over goes out one unit each. Who's first depends on the amount,
/// so it isn't always the same person.
fn parts_of(amount: u64, kind: SplitKind, values: &[u64]) -> Result<Vec<u64>, Uneven> {
    if values.is_empty() {
        return Err(Uneven);
    }
    let sum = values.iter().map(|v| u128::from(*v)).sum::<u128>();
    let by_weight = |amount: u64, weights: &[u64]| -> Result<Vec<u64>, Uneven> {
        let total = weights.iter().map(|w| u128::from(*w)).sum::<u128>();
        if total == 0 {
            return Err(Uneven);
        }
        let mut parts: Vec<u64> =
            weights.iter().map(|w| (u128::from(amount) * u128::from(*w) / total) as u64).collect();
        let mut left = amount - parts.iter().sum::<u64>();
        let some: Vec<usize> = (0..weights.len()).filter(|i| weights[*i] > 0).collect();
        let mut next = (amount / some.len() as u64 % some.len() as u64) as usize;
        while left > 0 {
            parts[some[next % some.len()]] += 1;
            next += 1;
            left -= 1;
        }
        Ok(parts)
    };
    match kind {
        SplitKind::Equal => by_weight(amount, &vec![1; values.len()]),
        SplitKind::Exact if sum == u128::from(amount) => Ok(values.to_vec()),
        SplitKind::Percent if sum == 10_000 => by_weight(amount, values),
        SplitKind::Shares => by_weight(amount, values),
        SplitKind::Extra if sum <= u128::from(amount) => {
            let equal = by_weight(amount - sum as u64, &vec![1; values.len()])?;
            Ok(equal.iter().zip(values).map(|(a, b)| a + b).collect())
        }
        _ => Err(Uneven),
    }
}

/// What each person has to bear, to show while an expense is being written.
/// It's what [`Client::add_expense`] makes of it. `None` if it doesn't add up.
pub fn split_expense(amount: u64, split: &ExpenseSplit) -> Option<Vec<ExpensePart>> {
    let mut parts = split.parts.clone();
    parts.sort_by(|a, b| a.username.cmp(&b.username));
    let values: Vec<u64> = parts.iter().map(|p| p.amount).collect();
    let amounts = parts_of(amount, split.kind, &values).ok()?;
    let of = |name: &str| parts.iter().position(|p| p.username == name).map(|i| amounts[i]);
    Some(
        split
            .parts
            .iter()
            .map(|p| ExpensePart { username: p.username.clone(), amount: of(&p.username).unwrap_or_default() })
            .collect(),
    )
}

// ---- what's well made ----

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_currency(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

fn adds_up(parts: &[Part], amount: u64) -> bool {
    let mut seen = HashSet::new();
    (1..=MAX_EXPENSE_PEOPLE).contains(&parts.len())
        && parts.iter().all(|p| {
            p.amount > 0 && p.person.as_ref().is_some_and(|who| is_person(who) && seen.insert(&who.account_id))
        })
        && parts.iter().map(|p| u128::from(p.amount)).sum::<u128>() == u128::from(amount)
}

fn is_person(who: &Person) -> bool {
    !who.account_id.is_empty() && !who.username.is_empty()
}

fn is_well_made(e: &Expense) -> bool {
    !e.what.is_empty()
        && e.what == line(&e.what)
        && e.what.chars().count() <= MAX_EXPENSE_WHAT
        && e.note.chars().count() <= MAX_NOTE
        && e.category.len() <= 32
        && is_currency(&e.currency)
        && (1..=MAX_AMOUNT).contains(&e.amount)
        && adds_up(&e.paid, e.amount)
        && adds_up(&e.owed, e.amount)
}

fn is_payment(p: &Payment) -> bool {
    let (Some(from), Some(to)) = (&p.from, &p.to) else { return false };
    is_person(from)
        && is_person(to)
        && from.account_id != to.account_id
        && is_currency(&p.currency)
        && (1..=MAX_AMOUNT).contains(&p.amount)
}

/// Something about money that a message says.
#[derive(Debug, Clone)]
enum Money {
    Expense(Expense),
    Change(Box<ExpenseChange>),
    Payment(Payment),
}

/// How the text of an expense begins, whatever else it says.
fn begins(e: &Expense) -> String {
    let refund = if e.refund { "Refund: " } else { "" };
    format!("{SIGN}{refund}{}, {}", e.what, money_text(&e.currency, e.amount))
}

fn written_out(e: &Expense) -> String {
    let who = match e.paid.as_slice() {
        [one] => name(one).to_string(),
        [one, two] => format!("{} and {}", name(one), name(two)),
        more => format!("{} people", more.len()),
    };
    let verb = if e.refund { "received" } else { "paid" };
    let split = match e.owed.as_slice() {
        [one] => format!("for {}", name(one)),
        more => format!("split {} ways", more.len()),
    };
    format!("{}, {verb} by {who}, {split}", begins(e))
}

fn name(part: &Part) -> &str {
    part.person.as_ref().map(|p| p.username.as_str()).unwrap_or_default()
}

/// How the text of a change begins. `verb`: what was done.
fn change_begins(verb: &str, change: &ExpenseChange) -> String {
    let e = change.now.as_ref().or(change.was.as_ref());
    e.map(|e| format!("{SIGN}{verb}: {}, {}", e.what, money_text(&e.currency, e.amount))).unwrap_or_default()
}

/// Whether a text says what a change does.
fn says(text: &str, change: &ExpenseChange) -> bool {
    let verbs: &[&str] = if change.now.is_some() { &["Changed", "Brought back"] } else { &["Deleted"] };
    verbs.iter().any(|verb| text.starts_with(&change_begins(verb, change)))
}

fn payment_text(p: &Payment) -> String {
    let who = |p: &Option<Person>| p.as_ref().map(|p| p.username.clone()).unwrap_or_default();
    format!("{SIGN}{} paid {} {}", who(&p.from), who(&p.to), money_text(&p.currency, p.amount))
}

/// What a message says about money, if it's well made and its text says the
/// same.
fn of_text(text: &Text) -> Option<Money> {
    if text.vanish || text.in_thread || text.forwarded {
        return None;
    }
    match (&text.expense, &text.expense_change, &text.payment) {
        (Some(e), None, None) if is_well_made(e) && text.text.starts_with(&begins(e)) => {
            Some(Money::Expense(e.clone()))
        }
        (None, Some(change), None) => {
            let fine = change.target.len() == CONTENT_ID_LEN
                && change.was.as_ref().is_some_and(is_well_made)
                && change.added_by.as_ref().is_some_and(is_person)
                && change.now.as_ref().is_none_or(is_well_made)
                && says(&text.text, change);
            fine.then(|| Money::Change(Box::new(change.clone())))
        }
        (None, None, Some(p)) if is_payment(p) && text.text == payment_text(p) => Some(Money::Payment(p.clone())),
        _ => None,
    }
}

/// Whether anyone may send this where only admins write: it's about
/// something that's there already.
pub(crate) fn is_open_to_all(text: &Text) -> bool {
    matches!(of_text(text), Some(Money::Change(_) | Money::Payment(_)))
}

/// Whether a message is about money. It can't be edited then.
pub(crate) fn is_one(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM expense_events WHERE conversation_id = ?1 AND content_id = ?2)")?
        .query_row(params![conversation_id, content_id], |r| r.get(0))?)
}

// ---- the list ----

const EXPENSE: i64 = 1;
const CHANGE: i64 = 2;
const PAYMENT: i64 = 3;
const ANSWER: i64 = 4;
const BALANCES: i64 = 5;

struct Event {
    content_id: Vec<u8>,
    kind: i64,
    account_id: Vec<u8>,
    username: String,
    body: Vec<u8>,
    absent: HashSet<Vec<u8>>,
    sent_at: i64,
    place: Option<Place>,
}

fn keep(
    conn: &Connection,
    chat: &[u8],
    (content_id, kind, sent_at): (&[u8], i64, i64),
    (account_id, username): (&[u8], &str),
    body: Vec<u8>,
    absent: &BTreeSet<Vec<u8>>,
    place: Option<Place>,
) -> Result<bool> {
    let changed = conn
        .prepare_cached(
            "INSERT OR IGNORE INTO expense_events \
             (conversation_id, content_id, kind, account_id, username, body, absent, sent_at, epoch, seq) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?
        .execute(params![
            chat,
            content_id,
            kind,
            account_id,
            username,
            body,
            in_hex(absent),
            sent_at,
            place.map(|(epoch, _)| epoch as i64),
            place.map(|(_, seq)| seq as i64)
        ])?;
    Ok(changed > 0)
}

fn in_hex(ids: &BTreeSet<Vec<u8>>) -> String {
    ids.iter().map(hex::encode).collect::<Vec<_>>().join(" ")
}

/// The events of a chat in the order they count. Ours have no place while
/// they wait to go out, and are last. One that never went out doesn't count.
fn events(conn: &Connection, chat: &[u8]) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare_cached(
        "SELECT content_id, kind, account_id, username, body, absent, sent_at, epoch, seq FROM expense_events e \
         WHERE conversation_id = ?1 AND (seq IS NOT NULL OR EXISTS (SELECT 1 FROM outbox o \
             WHERE o.conversation_id = e.conversation_id AND o.content_id = e.content_id)) \
         ORDER BY seq IS NULL, epoch, seq, kind, sent_at, content_id",
    )?;
    let rows = stmt.query_map(params![chat], |r| {
        let (epoch, seq): (Option<i64>, Option<i64>) = (r.get(7)?, r.get(8)?);
        Ok(Event {
            content_id: r.get(0)?,
            kind: r.get(1)?,
            account_id: r.get(2)?,
            username: r.get(3)?,
            body: r.get(4)?,
            absent: r.get::<_, String>(5)?.split_whitespace().filter_map(|id| hex::decode(id).ok()).collect(),
            sent_at: r.get(6)?,
            place: epoch.zip(seq).map(|(epoch, seq)| (epoch as u64, seq as u64)),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

type Net = BTreeMap<(Vec<u8>, String), i128>;

/// What an expense does to everyone's balance, `times` over.
fn count(net: &mut Net, e: &Expense, times: i128) {
    let times = if e.refund { -times } else { times };
    for (parts, sign) in [(&e.paid, times), (&e.owed, -times)] {
        for part in parts {
            let Some(who) = &part.person else { continue };
            *net.entry((who.account_id.clone(), e.currency.clone())).or_default() += sign * i128::from(part.amount);
        }
    }
}

fn count_payment(net: &mut Net, p: &Payment, times: i128) {
    for (who, sign) in [(&p.from, times), (&p.to, -times)] {
        let Some(who) = who else { continue };
        *net.entry((who.account_id.clone(), p.currency.clone())).or_default() += sign * i128::from(p.amount);
    }
}

/// An expense as it stands.
struct Kept {
    now: Expense,
    deleted: bool,
    changed: bool,
    added_by: Person,
    added_at: i64,
    history: Vec<ExpenseHistory>,
    /// Whether what we have of it is older than the balances we were given:
    /// a change goes by what it says it was, then.
    from_before: bool,
}

struct Paid {
    payment: Payment,
    answer: Answer,
    recorded_by: Person,
    at: i64,
    from_before: bool,
}

/// Whether a payment counts.
fn counts(answer: Answer) -> bool {
    !matches!(answer, Answer::NotArrived | Answer::TakenBack)
}

/// A chat's expenses, worked out from its events.
pub(crate) struct Ledger {
    net: Net,
    expenses: HashMap<Vec<u8>, Kept>,
    payments: HashMap<Vec<u8>, Paid>,
    /// Which expense a change is to.
    changes: HashMap<Vec<u8>, Vec<u8>>,
    /// Expenses and payments, the first ones first.
    order: Vec<Vec<u8>>,
    /// What happened, the first first: the message, who, when, and which
    /// expense or payment it's about.
    happened: Vec<(Vec<u8>, String, i64)>,
    names: HashMap<Vec<u8>, String>,
    /// Up to where someone's balances stand in for what's before.
    since: Option<Place>,
}

impl Ledger {
    pub(crate) fn if_any(conn: &Connection, chat: &[u8]) -> Result<Option<Self>> {
        let any: bool = conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM expense_events WHERE conversation_id = ?1)")?
            .query_row(params![chat], |r| r.get(0))?;
        if any {
            Self::of(conn, chat, None).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Goes through the chat's events, or those up to a place, which leaves
    /// out ours that have none yet.
    fn of(conn: &Connection, chat: &[u8], up_to: Option<Place>) -> Result<Self> {
        let mut all = events(conn, chat)?;
        if let Some(place) = up_to {
            all.retain(|e| e.place.is_some_and(|p| p <= place));
        }
        Ok(Self::from(all))
    }

    fn from(events: Vec<Event>) -> Self {
        let mut this = Self {
            net: Net::new(),
            expenses: HashMap::new(),
            payments: HashMap::new(),
            changes: HashMap::new(),
            order: Vec::new(),
            happened: Vec::new(),
            names: HashMap::new(),
            since: None,
        };
        for event in events {
            this.take(event);
        }
        this
    }

    fn call(&mut self, who: &Person, surely: bool) {
        if surely {
            self.names.insert(who.account_id.clone(), who.username.clone());
        } else {
            self.names.entry(who.account_id.clone()).or_insert_with(|| who.username.clone());
        }
    }

    fn call_all(&mut self, e: &Expense) {
        for who in e.paid.iter().chain(&e.owed).filter_map(|p| p.person.as_ref()) {
            self.call(who, false);
        }
    }

    fn take(&mut self, event: Event) {
        let by = Person { account_id: event.account_id.clone(), username: event.username.clone() };
        self.call(&by, true);
        let body = event.body.as_slice();
        let id = event.content_id.clone();
        match event.kind {
            EXPENSE => {
                let Ok(e) = Expense::decode(body) else { return };
                // Nobody can owe who isn't there to see it.
                if !event.absent.is_empty() {
                    return;
                }
                self.call_all(&e);
                count(&mut self.net, &e, 1);
                let first = ExpenseHistory::new(&by, event.sent_at, HistoryKind::Added, &e);
                self.expenses.insert(
                    id.clone(),
                    Kept {
                        now: e,
                        deleted: false,
                        changed: false,
                        added_by: by,
                        added_at: event.sent_at,
                        history: vec![first],
                        from_before: false,
                    },
                );
                self.order.push(id.clone());
                self.happened.push((id, event.username, event.sent_at));
            }
            CHANGE => {
                let Ok(change) = ExpenseChange::decode(body) else { return };
                self.change(event, change, by);
            }
            PAYMENT => {
                let Ok(payment) = Payment::decode(body) else { return };
                let (Some(from), Some(to)) = (&payment.from, &payment.to) else { return };
                if by.account_id != from.account_id && by.account_id != to.account_id {
                    return;
                }
                self.call(from, false);
                self.call(to, false);
                count_payment(&mut self.net, &payment, 1);
                // Whoever got it says so by recording it.
                let answer = if by.account_id == to.account_id { Answer::Arrived } else { Answer::None };
                self.payments.insert(
                    id.clone(),
                    Paid { payment, answer, recorded_by: by, at: event.sent_at, from_before: false },
                );
                self.order.push(id.clone());
                self.happened.push((id, event.username, event.sent_at));
            }
            ANSWER => {
                let Ok(answer) = PaymentAnswer::decode(body) else { return };
                self.answer(answer, &by, event.sent_at);
            }
            BALANCES => {
                let Ok(given) = Balances::decode(body) else { return };
                self.net.clear();
                for balance in &given.balances {
                    let Some(who) = &balance.person else { continue };
                    self.call(who, false);
                    let of = (who.account_id.clone(), balance.currency.clone());
                    *self.net.entry(of).or_default() += i128::from(balance.amount);
                }
                self.expenses.values_mut().for_each(|e| e.from_before = true);
                self.payments.values_mut().for_each(|p| p.from_before = true);
                self.since = event.place;
            }
            _ => {}
        }
    }

    fn change(&mut self, event: Event, change: ExpenseChange, by: Person) {
        let (Some(was), Some(added_by)) = (change.was, change.added_by) else { return };
        // What we have of it, if that's up to date.
        let known = self.expenses.get(&change.target).filter(|e| !e.from_before);
        // One we don't have, though we have everything: it never counted.
        if known.is_none() && self.since.is_none() {
            return;
        }
        let (before, deleted, added_by) = match known {
            Some(e) => (e.now.clone(), e.deleted, e.added_by.clone()),
            None => (was, false, added_by),
        };
        let is_in = |e: &Expense| {
            let mut all = e.paid.iter().chain(&e.owed);
            all.any(|p| p.person.as_ref().is_some_and(|who| who.account_id == by.account_id))
        };
        if by.account_id != added_by.account_id && !is_in(&before) {
            return;
        }
        if deleted && change.now.is_none() {
            return;
        }
        let mut turn = Net::new();
        if !deleted {
            count(&mut turn, &before, -1);
        }
        if let Some(now) = &change.now {
            count(&mut turn, now, 1);
        }
        // Nobody can be put in it who isn't there, or be worse off for having left.
        if turn.iter().any(|((who, _), by)| *by < 0 && event.absent.contains(who)) {
            return;
        }
        for (of, by) in turn {
            *self.net.entry(of).or_default() += by;
        }
        let what = match (&change.now, deleted) {
            (None, _) => HistoryKind::Deleted,
            (Some(_), true) => HistoryKind::BroughtBack,
            (Some(_), false) => HistoryKind::Changed,
        };
        let now = change.now.clone().unwrap_or_else(|| before.clone());
        self.call(&added_by, false);
        self.call_all(&now);
        let entry = ExpenseHistory::new(&by, event.sent_at, what, &now);
        if !self.expenses.contains_key(&change.target) {
            self.order.push(change.target.clone());
        }
        let kept = self.expenses.entry(change.target.clone()).or_insert_with(|| Kept {
            now: before,
            deleted: false,
            changed: false,
            added_at: event.sent_at,
            added_by,
            history: Vec::new(),
            from_before: false,
        });
        kept.now = now;
        kept.deleted = change.now.is_none();
        kept.changed = true;
        kept.from_before = false;
        kept.history.push(entry);
        self.changes.insert(event.content_id.clone(), change.target);
        self.happened.push((event.content_id, event.username, event.sent_at));
    }

    fn answer(&mut self, answer: PaymentAnswer, by: &Person, at: i64) {
        let said = answer.answer();
        let known = self.payments.get(&answer.target).filter(|p| !p.from_before);
        if known.is_none() && self.since.is_none() {
            return;
        }
        let (payment, before, recorded_by) = match known {
            Some(p) => (p.payment.clone(), p.answer, p.recorded_by.clone()),
            None => {
                let before = answer.before();
                let (Some(payment), Some(recorded_by)) = (answer.payment, answer.recorded_by) else { return };
                (payment, before, recorded_by)
            }
        };
        let to = payment.to.as_ref().map(|p| p.account_id.as_slice()).unwrap_or_default();
        let may = match said {
            Answer::Arrived | Answer::NotArrived => by.account_id == to,
            Answer::TakenBack => by.account_id == recorded_by.account_id,
            Answer::None => false,
        };
        if !may || before == Answer::TakenBack {
            return;
        }
        match (counts(before), counts(said)) {
            (true, false) => count_payment(&mut self.net, &payment, -1),
            (false, true) => count_payment(&mut self.net, &payment, 1),
            _ => {}
        }
        if !self.payments.contains_key(&answer.target) {
            self.order.push(answer.target.clone());
        }
        let kept = self.payments.entry(answer.target).or_insert_with(|| Paid {
            payment,
            answer: before,
            recorded_by,
            at,
            from_before: false,
        });
        kept.answer = said;
        kept.from_before = false;
    }

    /// Everyone's balances, to compare: a hash of those that aren't 0.
    fn hash(&self) -> Vec<u8> {
        let mut hash = Sha256::new();
        for ((who, currency), amount) in self.net.iter().filter(|(_, amount)| **amount != 0) {
            hash.update((who.len() as u32).to_be_bytes());
            hash.update(who);
            hash.update(currency.as_bytes());
            hash.update(amount.to_be_bytes());
        }
        hash.finalize()[..16].to_vec()
    }

    fn name(&self, account_id: &[u8]) -> String {
        self.names.get(account_id).cloned().unwrap_or_else(|| "someone".into())
    }

    fn balances(&self) -> Vec<Balance> {
        let of = |((who, currency), amount): (&(Vec<u8>, String), &i128)| Balance {
            person: Some(Person { account_id: who.clone(), username: self.name(who) }),
            currency: currency.clone(),
            amount: clamp(*amount),
        };
        self.net.iter().filter(|(_, amount)| **amount != 0).map(of).collect()
    }

    /// Who pays whom, to settle everything: those who cancel each other out
    /// first, then the largest debt to the largest credit.
    fn plan(&self) -> Vec<(Vec<u8>, Vec<u8>, String, u64)> {
        let mut by_currency: BTreeMap<&str, BTreeMap<&[u8], i128>> = BTreeMap::new();
        for ((who, currency), amount) in self.net.iter().filter(|(_, amount)| **amount != 0) {
            by_currency.entry(currency).or_default().insert(who, *amount);
        }
        let mut plan = Vec::new();
        for (currency, mut net) in by_currency {
            let mut pay = |net: &mut BTreeMap<&[u8], i128>, from: Vec<u8>, to: Vec<u8>| {
                let (Some(owes), Some(gets)) = (net.get(from.as_slice()), net.get(to.as_slice())) else { return };
                let amount = (-owes).min(*gets);
                for (who, by) in [(&from, amount), (&to, -amount)] {
                    if let Some(left) = net.get_mut(who.as_slice()) {
                        *left += by;
                    }
                }
                net.retain(|_, amount| *amount != 0);
                plan.push((from, to, currency.to_string(), u64::try_from(amount).unwrap_or(u64::MAX)));
            };
            let owing: Vec<(Vec<u8>, i128)> =
                net.iter().filter(|(_, a)| **a < 0).map(|(who, a)| (who.to_vec(), *a)).collect();
            for (from, owes) in owing {
                let equal = net.iter().find(|(_, gets)| **gets == -owes).map(|(who, _)| who.to_vec());
                if let Some(to) = equal {
                    pay(&mut net, from, to);
                }
            }
            loop {
                let from = net.iter().filter(|(_, a)| **a < 0).min_by_key(|(who, a)| (**a, **who));
                let to = net.iter().filter(|(_, a)| **a > 0).min_by_key(|(who, a)| (-**a, **who));
                let (Some((from, _)), Some((to, _))) = (from, to) else { break };
                let (from, to) = (from.to_vec(), to.to_vec());
                pay(&mut net, from, to);
            }
        }
        plan
    }

    fn transfers(&self, me: &[u8]) -> Vec<Transfer> {
        let of = |(from, to, currency, amount): (Vec<u8>, Vec<u8>, String, u64)| Transfer {
            i_pay: from == me,
            i_get: to == me,
            from: self.name(&from),
            to: self.name(&to),
            currency,
            amount,
        };
        self.plan().into_iter().map(of).collect()
    }

    /// What a message is, as it stands now.
    pub(crate) fn view(&self, content_id: &[u8], me: &[u8]) -> Option<MoneyView> {
        if let Some(target) = self.changes.get(content_id) {
            return Some(MoneyView { is_change: true, expense: self.expense(target, me), payment: None });
        }
        let expense = self.expense(content_id, me);
        let payment = self.payment(content_id, me);
        (expense.is_some() || payment.is_some()).then_some(MoneyView { is_change: false, expense, payment })
    }

    fn expense(&self, id: &[u8], me: &[u8]) -> Option<ExpenseView> {
        let kept = self.expenses.get(id)?;
        let e = &kept.now;
        let parts = |parts: &[Part]| -> Vec<ExpensePart> {
            let of = |p: &Part| {
                let who = p.person.as_ref().map(|who| self.name(&who.account_id)).unwrap_or_default();
                ExpensePart { username: who, amount: p.amount }
            };
            parts.iter().map(of).collect()
        };
        let mut mine = Net::new();
        count(&mut mine, e, 1);
        let is_in = e.paid.iter().chain(&e.owed).any(|p| p.person.as_ref().is_some_and(|who| who.account_id == me));
        let split = e.split.clone().unwrap_or_default();
        Some(ExpenseView {
            id: hex::encode(id),
            what: e.what.clone(),
            currency: e.currency.clone(),
            amount: e.amount,
            paid: parts(&e.paid),
            owed: parts(&e.owed),
            mine: mine.get(&(me.to_vec(), e.currency.clone())).copied().map_or(0, clamp),
            is_in,
            day_ms: e.day_ms,
            split: ExpenseSplit { kind: split.kind().into(), parts: parts(&split.parts) },
            refund: e.refund,
            category: e.category.clone(),
            note: e.note.clone(),
            added_by: self.name(&kept.added_by.account_id),
            deleted: kept.deleted,
            changed: kept.changed,
            may_change: is_in || kept.added_by.account_id == me,
            history: kept.history.clone(),
        })
    }

    fn payment(&self, id: &[u8], me: &[u8]) -> Option<PaymentView> {
        let kept = self.payments.get(id)?;
        let (from, to) = (kept.payment.from.as_ref()?, kept.payment.to.as_ref()?);
        let open = kept.answer != Answer::TakenBack;
        Some(PaymentView {
            id: hex::encode(id),
            from: self.name(&from.account_id),
            to: self.name(&to.account_id),
            i_paid: from.account_id == me,
            i_got: to.account_id == me,
            currency: kept.payment.currency.clone(),
            amount: kept.payment.amount,
            state: match kept.answer {
                Answer::None => PaymentState::NotConfirmed,
                Answer::Arrived => PaymentState::Arrived,
                Answer::NotArrived => PaymentState::NotArrived,
                Answer::TakenBack => PaymentState::TakenBack,
            },
            may_answer: open && to.account_id == me && kept.recorded_by.account_id != me,
            may_take_back: open && kept.recorded_by.account_id == me,
        })
    }

    fn entries(&self, me: &[u8]) -> Vec<ExpenseEntry> {
        let of = |id: &Vec<u8>| {
            let (by, at_ms) = match (self.expenses.get(id), self.payments.get(id)) {
                (Some(e), _) => (&e.added_by, e.added_at),
                (_, Some(p)) => (&p.recorded_by, p.at),
                _ => return None,
            };
            let money = MoneyView { is_change: false, expense: self.expense(id, me), payment: self.payment(id, me) };
            Some(ExpenseEntry { message_id: hex::encode(id), by: self.name(&by.account_id), at_ms, money })
        };
        self.order.iter().rev().filter_map(of).collect()
    }

    fn totals(&self, me: &[u8]) -> Vec<TotalView> {
        let mut totals: BTreeMap<&str, (i128, i128)> = BTreeMap::new();
        for e in self.expenses.values().filter(|e| !e.deleted).map(|e| &e.now) {
            let sign = if e.refund { -1 } else { 1 };
            let total = totals.entry(&e.currency).or_default();
            total.0 += sign * i128::from(e.amount);
            let mine = e.owed.iter().filter(|p| p.person.as_ref().is_some_and(|who| who.account_id == me));
            total.1 += sign * mine.map(|p| i128::from(p.amount)).sum::<i128>();
        }
        let of = |(currency, (spent, mine)): (&str, (i128, i128))| TotalView {
            currency: currency.into(),
            spent: clamp(spent),
            mine: clamp(mine),
        };
        totals.into_iter().map(of).collect()
    }

    /// What `me` gets, or owes, in each currency.
    fn mine(&self, me: &[u8]) -> Vec<MoneyAmount> {
        let of = |((_, currency), amount): (&(Vec<u8>, String), &i128)| MoneyAmount {
            currency: currency.clone(),
            amount: clamp(*amount),
        };
        self.net.iter().filter(|((who, _), amount)| who == me && **amount != 0).map(of).collect()
    }
}

fn clamp(amount: i128) -> i64 {
    amount.clamp(i128::from(i64::MIN + 1), i128::from(i64::MAX)) as i64
}

// ---- what a device knows of its own list ----

/// A chat made here: this device has everything from its start.
pub(crate) fn starts(conn: &Connection, chat: &[u8]) -> Result<()> {
    conn.execute("INSERT OR REPLACE INTO expense_lists (conversation_id, may_lack) VALUES (?1, 0)", params![chat])?;
    Ok(())
}

/// This device may have missed something in a chat, or just came into it.
pub(crate) fn may_lack(conn: &Connection, chat: &[u8]) -> Result<()> {
    conn.execute(
        "INSERT INTO expense_lists (conversation_id) VALUES (?1) \
         ON CONFLICT (conversation_id) DO UPDATE SET may_lack = 1, asked_at = NULL",
        params![chat],
    )?;
    Ok(())
}

struct Known {
    may_lack: bool,
    asked_at: Option<i64>,
    doubts: Vec<String>,
    asked_by: Option<String>,
}

fn known(conn: &Connection, chat: &[u8]) -> Result<Known> {
    let row = conn
        .prepare_cached("SELECT may_lack, asked_at, doubts, asked_by FROM expense_lists WHERE conversation_id = ?1")?
        .query_row(params![chat], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?)))
        .optional()?;
    Ok(match row {
        Some((may_lack, asked_at, doubts, asked_by)) => {
            Known { may_lack, asked_at, doubts: serde_json::from_str(&doubts).unwrap_or_default(), asked_by }
        }
        None => Known { may_lack: true, asked_at: None, doubts: Vec::new(), asked_by: None },
    })
}

fn know(conn: &Connection, chat: &[u8], known: &Known) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO expense_lists (conversation_id, may_lack, asked_at, doubts, asked_by) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![chat, known.may_lack, known.asked_at, serde_json::to_string(&known.doubts)?, known.asked_by],
    )?;
    Ok(())
}

/// How far this device has read a chat.
fn read_up_to(conv: &ConversationRow) -> Place {
    (conv.epoch, conv.cursor)
}

/// Compares someone's balances with ours, at the same place in the chat.
fn compare(ctx: &Ctx<'_>, conv: &ConversationRow, from: &MemberIdentity, check: &ListCheck) -> Result<()> {
    let place = (check.epoch, check.seq);
    let mut known = known(ctx.conn, &conv.id)?;
    let ours = Ledger::of(ctx.conn, &conv.id, Some(place))?;
    // Sealed before we came in, or in an epoch we haven't got to.
    let given_later = ours.since.is_none() && Ledger::of(ctx.conn, &conv.id, None)?.since.is_some();
    if given_later || place.0 > conv.epoch {
        return Ok(());
    }
    if ours.hash() == check.hash {
        known.may_lack = false;
        known.asked_at = None;
        known.doubts.retain(|name| *name != from.username);
        return know(ctx.conn, &conv.id, &known);
    }
    // Whoever knows that they may lack some is no measure.
    if check.unsure || from.account_id == ctx.account.account_id {
        return Ok(());
    }
    if known.may_lack {
        if known.asked_at.is_none_or(|at| store::now_ms() - at > ASK_AGAIN_MS) && conv.active {
            say(ctx, conv, Body::AskBalances(AskBalances { account_id: from.account_id.clone() }))?;
            known.asked_at = Some(store::now_ms());
        }
    } else if !known.doubts.contains(&from.username) {
        known.doubts.push(from.username.clone());
    }
    know(ctx.conn, &conv.id, &known)
}

fn say(ctx: &Ctx<'_>, conv: &ConversationRow, body: Body) -> Result<Vec<u8>> {
    let id = keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec();
    let content = Content { id: id.clone(), sent_at_ms: store::now_ms().max(0) as u64, body: Some(body) };
    queue_content(ctx, conv, &content, false)?;
    Ok(id)
}

/// Sends our balances to some of the chat. What they are is filled in when
/// it's sealed (see [`last_word`]).
fn tell(ctx: &Ctx<'_>, conv: &ConversationRow, for_accounts: Vec<Vec<u8>>) -> Result<()> {
    say(ctx, conv, Body::Balances(Balances { for_accounts, ..Balances::default() }))?;
    Ok(())
}

/// We let people into a chat: they can't read what was before.
pub(crate) fn tell_newcomers(ctx: &Ctx<'_>, conv: &ConversationRow, group: &MlsGroup, added: &[String]) -> Result<()> {
    if ctx.is_connector() || conv.kind != conversation_kind::GROUP {
        return Ok(());
    }
    if Ledger::if_any(ctx.conn, &conv.id)?.is_none() {
        return Ok(());
    }
    let people = group_ops::people(group).into_iter().filter(|m| added.contains(&m.identity.username));
    tell(ctx, conv, people.map(|m| m.identity.account_id).collect())
}

// ---- what comes in ----

/// Who a message is about that isn't in the chat, or has another name there.
fn absent(people: &[MemberInfo], money: &Money) -> BTreeSet<Vec<u8>> {
    let mut about: Vec<&Person> = Vec::new();
    let mut of =
        |e: &'_ Expense| -> Vec<Person> { e.paid.iter().chain(&e.owed).filter_map(|p| p.person.clone()).collect() };
    let all: Vec<Person> = match money {
        Money::Expense(e) => of(e),
        Money::Change(change) => change.was.iter().chain(&change.now).flat_map(&mut of).collect(),
        // One of the two sent it, and the other may have left.
        Money::Payment(_) => Vec::new(),
    };
    about.extend(&all);
    let here = |who: &Person| {
        let mut people = people.iter();
        people.any(|m| m.identity.account_id == who.account_id && m.identity.username == who.username)
    };
    about.into_iter().filter(|who| !here(who)).map(|who| who.account_id.clone()).collect()
}

fn keep_money(
    conn: &Connection,
    chat: &[u8],
    (content_id, sent_at): (&[u8], i64),
    by: (&[u8], &str),
    (money, absent): (&Money, &BTreeSet<Vec<u8>>),
    place: Option<Place>,
) -> Result<bool> {
    let (kind, body) = match money {
        Money::Expense(e) => (EXPENSE, e.encode_to_vec()),
        Money::Change(change) => (CHANGE, change.encode_to_vec()),
        Money::Payment(p) => (PAYMENT, p.encode_to_vec()),
    };
    keep(conn, chat, (content_id, kind, sent_at), by, body, absent, place)
}

/// Something came in. Keeps what it says about money, and returns whether it
/// said something.
pub(crate) fn heard(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    from: &MemberIdentity,
    content: &Content,
    seq: u64,
) -> Result<bool> {
    if ctx.is_connector() || !matches!(conv.kind, conversation_kind::DIRECT | conversation_kind::GROUP) {
        return Ok(false);
    }
    let by = (from.account_id.as_slice(), from.username.as_str());
    let place = Some((conv.epoch, seq));
    let sent_at = content.sent_at_ms.min(i64::MAX as u64) as i64;
    let nobody = BTreeSet::new();
    match &content.body {
        Some(Body::Text(text)) => {
            let Some(money) = of_text(text) else { return Ok(false) };
            if matches!(money, Money::Expense(_)) && !rules::of(ctx.conn, &conv.id)?.may_post(by.0) {
                return Ok(false);
            }
            let people = group_ops::people(&group_ops::load_group(ctx.provider, &conv.id)?);
            let absent = absent(&people, &money);
            if !keep_money(ctx.conn, &conv.id, (&content.id, sent_at), by, (&money, &absent), place)? {
                return Ok(false);
            }
            if let Some(check) = &text.list_check {
                compare(ctx, conv, from, check)?;
            }
            Ok(true)
        }
        Some(Body::PaymentAnswer(answer)) if answer.payment.as_ref().is_some_and(is_payment) => {
            keep(ctx.conn, &conv.id, (&content.id, ANSWER, sent_at), by, answer.encode_to_vec(), &nobody, place)
        }
        Some(Body::PayTo(to)) => {
            keep_upi(ctx.conn, conv, by.1, &to.upi)?;
            Ok(true)
        }
        Some(Body::AskBalances(ask)) => {
            let known = known(ctx.conn, &conv.id)?;
            let for_us = ask.account_id == ctx.account.account_id && by.0 != ctx.account.account_id;
            if !for_us || known.may_lack || !conv.active {
                return Ok(false);
            }
            // Someone with a new key may be someone else: that's for us to say.
            let new_key =
                conv.kind == conversation_kind::DIRECT && store::conversation_extras(ctx.conn, &conv.id)?.1.is_some();
            if new_key {
                know(ctx.conn, &conv.id, &Known { asked_by: Some(from.username.clone()), ..known })?;
            } else {
                tell(ctx, conv, vec![by.0.to_vec()])?;
            }
            Ok(true)
        }
        Some(Body::Balances(given)) => {
            let known = known(ctx.conn, &conv.id)?;
            let for_us = given.for_accounts.contains(&ctx.account.account_id) && by.0 != ctx.account.account_id;
            let place = (given.epoch, given.seq);
            if !for_us || !known.may_lack || place > (conv.epoch, seq) || given.balances.len() > 10_000 {
                return Ok(false);
            }
            let event = (content.id.as_slice(), BALANCES, sent_at);
            keep(ctx.conn, &conv.id, event, by, given.encode_to_vec(), &nobody, Some(place))?;
            know(ctx.conn, &conv.id, &Known { may_lack: false, asked_at: None, doubts: Vec::new(), ..known })?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Something of ours is about to be sealed: this is the moment that says who
/// is in the chat, and which balances go along. `None` if it can't go any more.
pub(crate) fn last_word<'a>(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    group: &MlsGroup,
    plaintext: Cow<'a, [u8]>,
) -> Result<Option<Cow<'a, [u8]>>> {
    let content = padding::unpad(&plaintext).ok().and_then(|bytes| Content::decode(bytes).ok());
    let Some(mut content) = content else { return Ok(Some(plaintext)) };
    let place = read_up_to(conv);
    match &mut content.body {
        Some(Body::Text(text)) => {
            let Some(money) = of_text(text) else { return Ok(Some(plaintext)) };
            let absent = absent(&group_ops::people(group), &money);
            if matches!(money, Money::Expense(_)) && !absent.is_empty() {
                return Ok(None);
            }
            ctx.conn.execute(
                "UPDATE expense_events SET absent = ?3 WHERE conversation_id = ?1 AND content_id = ?2",
                params![conv.id, content.id, in_hex(&absent)],
            )?;
            text.list_check = Some(ListCheck {
                epoch: place.0,
                seq: place.1,
                hash: Ledger::of(ctx.conn, &conv.id, Some(place))?.hash(),
                unsure: known(ctx.conn, &conv.id)?.may_lack,
            });
        }
        Some(Body::Balances(given)) => {
            (given.epoch, given.seq) = place;
            given.balances = Ledger::of(ctx.conn, &conv.id, Some(place))?.balances();
        }
        _ => return Ok(Some(plaintext)),
    }
    Ok(Some(Cow::Owned(padding::pad(&content.encode_to_vec()))))
}

// ---- what the apps show ----

/// Someone in an expense, and an amount: what they paid or bear, or what a
/// split says of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpensePart {
    pub username: String,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpenseSplit {
    pub kind: SplitKind,
    /// Who it's for. What the amounts are depends on the kind: nothing,
    /// amounts, hundredths of a percent, shares, or what's on top.
    pub parts: Vec<ExpensePart>,
}

/// An expense as someone writes it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewExpense {
    pub what: String,
    /// Three letters: "INR".
    pub currency: String,
    /// In the currency's smallest unit.
    pub amount: u64,
    pub paid: Vec<ExpensePart>,
    pub split: ExpenseSplit,
    pub day_ms: i64,
    pub refund: bool,
    pub category: String,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryKind {
    Added,
    Changed,
    Deleted,
    BroughtBack,
}

/// One line of what happened to an expense, with what it said from then on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpenseHistory {
    pub by: String,
    pub at_ms: i64,
    pub kind: HistoryKind,
    pub what: String,
    pub currency: String,
    pub amount: u64,
}

impl ExpenseHistory {
    fn new(by: &Person, at_ms: i64, kind: HistoryKind, e: &Expense) -> Self {
        let (what, currency) = (e.what.clone(), e.currency.clone());
        Self { by: by.username.clone(), at_ms, kind, what, currency, amount: e.amount }
    }
}

/// An expense as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpenseView {
    /// Its message's id.
    pub id: String,
    pub what: String,
    pub currency: String,
    pub amount: u64,
    pub paid: Vec<ExpensePart>,
    pub owed: Vec<ExpensePart>,
    /// What we get back for it; below 0, what we owe.
    pub mine: i64,
    /// We're in it.
    pub is_in: bool,
    pub day_ms: i64,
    pub split: ExpenseSplit,
    pub refund: bool,
    pub category: String,
    pub note: String,
    pub added_by: String,
    pub deleted: bool,
    pub changed: bool,
    /// We can change it, delete it and bring it back.
    pub may_change: bool,
    /// The first first.
    pub history: Vec<ExpenseHistory>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentState {
    /// It counts, but whoever got it hasn't said so.
    NotConfirmed,
    Arrived,
    /// Whoever should have got it says it didn't come. It doesn't count.
    NotArrived,
    TakenBack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentView {
    pub id: String,
    pub from: String,
    pub to: String,
    pub i_paid: bool,
    pub i_got: bool,
    pub currency: String,
    pub amount: u64,
    pub state: PaymentState,
    /// It's to us, for us to say whether it arrived.
    pub may_answer: bool,
    pub may_take_back: bool,
}

/// What a message is about: an expense, or a payment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoneyView {
    /// The message changed the expense; it's shown on a line of its own.
    pub is_change: bool,
    pub expense: Option<ExpenseView>,
    pub payment: Option<PaymentView>,
}

/// An amount we get; below 0, one we owe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoneyAmount {
    pub currency: String,
    pub amount: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceView {
    pub username: String,
    pub is_me: bool,
    pub currency: String,
    pub amount: i64,
}

/// A payment that would settle something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub from: String,
    pub to: String,
    pub i_pay: bool,
    pub i_get: bool,
    pub currency: String,
    pub amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotalView {
    pub currency: String,
    /// By everyone.
    pub spent: i64,
    /// Our share of it.
    pub mine: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpenseEntry {
    pub message_id: String,
    pub by: String,
    pub at_ms: i64,
    pub money: MoneyView,
}

/// A chat's expenses.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// Someone with a new key wants our balances. They get them once we say so.
    pub asked_by: Option<String>,
    /// Where people here can be paid: username and UPI ID.
    pub upi: Vec<(String, String)>,
}

/// One person, and what's between us in every chat we share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomePerson {
    pub username: String,
    pub amounts: Vec<MoneyAmount>,
    /// Which chats it comes from.
    pub chats: Vec<HomeChat>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeChat {
    pub conversation_id: String,
    /// The group's name, or the other person's username.
    pub title: String,
    pub is_group: bool,
    /// None: settled.
    pub amounts: Vec<MoneyAmount>,
}

/// Everything we get and owe, in all chats but the locked ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpenseHome {
    pub owed_to_us: Vec<MoneyAmount>,
    pub we_owe: Vec<MoneyAmount>,
    /// The most first.
    pub people: Vec<HomePerson>,
    /// The latest first.
    pub chats: Vec<HomeChat>,
    /// What happened last, the latest first: in which chat, and what.
    pub lately: Vec<(HomeChat, ExpenseEntry)>,
    /// There are expenses in a locked chat, which aren't in here.
    pub some_locked: bool,
}

impl From<SplitCode> for SplitKind {
    fn from(kind: SplitCode) -> Self {
        match kind {
            SplitCode::Equal => Self::Equal,
            SplitCode::Exact => Self::Exact,
            SplitCode::Percent => Self::Percent,
            SplitCode::Shares => Self::Shares,
            SplitCode::Extra => Self::Extra,
        }
    }
}

impl From<SplitKind> for SplitCode {
    fn from(kind: SplitKind) -> Self {
        match kind {
            SplitKind::Equal => Self::Equal,
            SplitKind::Exact => Self::Exact,
            SplitKind::Percent => Self::Percent,
            SplitKind::Shares => Self::Shares,
            SplitKind::Extra => Self::Extra,
        }
    }
}

fn add(amounts: &mut Vec<MoneyAmount>, currency: &str, amount: i64) {
    match amounts.iter_mut().find(|a| a.currency == currency) {
        Some(all) => all.amount = all.amount.saturating_add(amount),
        None => amounts.push(MoneyAmount { currency: currency.into(), amount }),
    }
}

// ---- doing it ----

fn refuse<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::InvalidInput(why.into()))
}

/// An expense as it goes out, from what someone wrote. `people` are who can
/// be in it, by name.
fn made(new: &NewExpense, people: &HashMap<String, Vec<u8>>) -> Result<Expense> {
    let what = line(&new.what);
    if what.is_empty() {
        return refuse("say what it was for");
    }
    if what.chars().count() > MAX_EXPENSE_WHAT {
        return refuse(format!("what it was can be at most {MAX_EXPENSE_WHAT} characters"));
    }
    if new.note.chars().count() > MAX_NOTE {
        return refuse(format!("a note can be at most {MAX_NOTE} characters"));
    }
    if !is_currency(&new.currency) {
        return refuse("a currency has three letters, such as INR");
    }
    if !(1..=MAX_AMOUNT).contains(&new.amount) {
        return refuse("that amount can’t be used");
    }
    let to_parts = |parts: &[ExpensePart], keep_empty: bool| -> Result<Vec<Part>> {
        let mut out = Vec::new();
        for part in parts.iter().filter(|p| keep_empty || p.amount > 0) {
            let Some(account_id) = people.get(&part.username) else {
                return refuse(format!("{} isn’t in this chat", part.username));
            };
            let person = Some(Person { account_id: account_id.clone(), username: part.username.clone() });
            if out.iter().any(|p: &Part| p.person == person) {
                return refuse(format!("{} is in it twice", part.username));
            }
            out.push(Part { person, amount: part.amount });
        }
        Ok(out)
    };
    let split = Split { kind: SplitCode::from(new.split.kind).into(), parts: to_parts(&new.split.parts, true)? };
    let Some(owed) = split_expense(new.amount, &new.split) else {
        return refuse("the parts don’t add up to the amount");
    };
    let made = Expense {
        what,
        currency: new.currency.clone(),
        amount: new.amount,
        paid: to_parts(&new.paid, false)?,
        owed: to_parts(&owed, false)?,
        day_ms: new.day_ms,
        split: Some(split),
        refund: new.refund,
        category: new.category.clone(),
        note: new.note.trim().to_string(),
    };
    if made.paid.len() > MAX_EXPENSE_PEOPLE || made.owed.len() > MAX_EXPENSE_PEOPLE {
        return refuse(format!("an expense can have at most {MAX_EXPENSE_PEOPLE} people"));
    }
    if !adds_up(&made.paid, made.amount) {
        return refuse("what was paid doesn’t add up to the amount");
    }
    if !is_well_made(&made) {
        return refuse("this expense can’t be added");
    }
    Ok(made)
}

fn keep_upi(conn: &Connection, conv: &ConversationRow, username: &str, upi: &str) -> Result<()> {
    if upi.is_empty() {
        conn.execute("DELETE FROM pay_to WHERE conversation_id = ?1 AND username = ?2", params![conv.id, username])?;
    } else if is_upi(upi) {
        conn.execute(
            "INSERT OR REPLACE INTO pay_to (conversation_id, username, upi, epoch) VALUES (?1, ?2, ?3, ?4)",
            params![conv.id, username, upi, conv.epoch as i64],
        )?;
    }
    Ok(())
}

/// "name@bank".
fn is_upi(upi: &str) -> bool {
    let fine = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b));
    upi.len() <= MAX_UPI && upi.split_once('@').is_some_and(|(name, bank)| fine(name) && fine(bank))
}

/// What a chat's expenses need to be worked with.
struct Doing<'a, 'b> {
    ctx: &'a Ctx<'b>,
    conv: ConversationRow,
    people: HashMap<String, Vec<u8>>,
    ledger: Ledger,
}

impl Doing<'_, '_> {
    fn me(&self) -> Person {
        let me = self.ctx.account;
        Person { account_id: me.account_id.clone(), username: me.username.clone() }
    }

    fn send(&self, text: String, money: Money) -> Result<Vec<u8>> {
        let ctx = self.ctx;
        let id = keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec();
        let mut message = Text { text, ..Text::default() };
        match &money {
            Money::Expense(e) => message.expense = Some(e.clone()),
            Money::Change(change) => message.expense_change = Some(change.as_ref().clone()),
            Money::Payment(p) => message.payment = Some(p.clone()),
        }
        if of_text(&message).is_none() {
            return refuse("this can’t be sent as an expense");
        }
        let people = group_ops::people(&group_ops::load_group(ctx.provider, &self.conv.id)?);
        let me = (ctx.account.account_id.as_slice(), ctx.account.username.as_str());
        let absent = absent(&people, &money);
        keep_money(ctx.conn, &self.conv.id, (&id, store::now_ms()), me, (&money, &absent), None)?;
        send_in(ctx, &self.conv, &id, message)?;
        // One that everyone would pass over doesn't go out.
        match Ledger::of(ctx.conn, &self.conv.id, None)?.view(&id, me.0) {
            Some(_) => Ok(id),
            None => refuse("someone who left would owe more with that"),
        }
    }

    fn pay(&self, other: &str, i_paid: bool, currency: &str, amount: u64) -> Result<Vec<u8>> {
        let gone = || self.ledger.names.iter().find(|(_, name)| *name == other).map(|(id, _)| id.clone());
        let Some(account_id) = self.people.get(other).cloned().or_else(gone) else {
            return refuse(format!("{other} isn’t in this chat"));
        };
        let other = Person { account_id, username: other.to_string() };
        let (from, to) = if i_paid { (self.me(), other) } else { (other, self.me()) };
        let payment = Payment { from: Some(from), to: Some(to), currency: currency.into(), amount };
        if !is_payment(&payment) {
            return refuse("that payment can’t be recorded");
        }
        self.send(payment_text(&payment), Money::Payment(payment))
    }
}

impl Client {
    fn with_expenses<T>(&self, conversation_id: &str, f: impl FnOnce(&Doing<'_, '_>) -> Result<T>) -> Result<T> {
        let id = self.chat_id(conversation_id)?;
        let done = self.with_tx(|ctx| {
            let conv = active_conversation(ctx.conn, &id)?;
            check_can_send(ctx.conn, &conv)?;
            if ctx.is_connector() || !matches!(conv.kind, conversation_kind::DIRECT | conversation_kind::GROUP) {
                return refuse("there are no expenses here");
            }
            if store::is_vanish(ctx.conn, &conv.id)? {
                return refuse("in vanish mode nothing is kept, so there are no expenses");
            }
            let group = group_ops::load_group(ctx.provider, &conv.id)?;
            let people =
                group_ops::people(&group).into_iter().map(|m| (m.identity.username, m.identity.account_id)).collect();
            let ledger = Ledger::of(ctx.conn, &conv.id, None)?;
            f(&Doing { ctx, conv, people, ledger })
        })?;
        self.send_unless_left();
        Ok(done)
    }

    /// Adds an expense to a chat. Returns its message's id.
    pub fn add_expense(&self, conversation_id: &str, new: &NewExpense) -> Result<String> {
        let id = self.with_expenses(conversation_id, |chat| {
            rules::check(chat.ctx, &chat.conv.id, Act::Post)?;
            if chat.ledger.expenses.len() >= MAX_EXPENSES {
                return refuse(format!("a chat can have at most {MAX_EXPENSES} expenses"));
            }
            let e = made(new, &chat.people)?;
            let id = chat.send(written_out(&e), Money::Expense(e))?;
            // Whoever joined since hasn't got it.
            let shared = our_upi(chat.ctx, &chat.conv.id)?;
            if let Some((upi, _)) = shared.filter(|(_, epoch)| *epoch < chat.conv.epoch) {
                say(chat.ctx, &chat.conv, Body::PayTo(PayTo { upi: upi.clone() }))?;
                keep_upi(chat.ctx.conn, &chat.conv, &chat.ctx.account.username, &upi)?;
            }
            Ok(id)
        })?;
        Ok(hex::encode(id))
    }

    /// Changes an expense: `None` deletes it, and what it was brings it back.
    pub fn change_expense(&self, conversation_id: &str, expense_id: &str, now: Option<&NewExpense>) -> Result<()> {
        let target = parse_id(expense_id)?;
        self.with_expenses(conversation_id, |chat| {
            let Some(kept) = chat.ledger.expenses.get(&target) else { return refuse("that isn’t an expense") };
            if now.is_none() && kept.deleted {
                return Ok(());
            }
            // Someone who left can stay in it.
            let mut people = chat.people.clone();
            for who in kept.now.paid.iter().chain(&kept.now.owed).filter_map(|p| p.person.clone()) {
                people.entry(chat.ledger.name(&who.account_id)).or_insert(who.account_id);
            }
            let now = now.map(|new| made(new, &people)).transpose()?;
            let change = ExpenseChange {
                target: target.clone(),
                was: Some(kept.now.clone()),
                added_by: Some(kept.added_by.clone()),
                now,
            };
            if !chat.ledger.expense(&target, &chat.ctx.account.account_id).is_some_and(|e| e.may_change) {
                return refuse("only whoever added an expense, or is in it, can change it");
            }
            let verb = if change.now.is_some() { "Changed" } else { "Deleted" };
            let mut text = change_begins(verb, &change);
            if let Some(now) = &change.now {
                text += written_out(now).strip_prefix(&begins(now)).unwrap_or_default();
            }
            chat.send(text, Money::Change(Box::new(change))).map(|_| ())
        })
    }

    /// Brings a deleted expense back as it was.
    pub fn restore_expense(&self, conversation_id: &str, expense_id: &str) -> Result<()> {
        let target = parse_id(expense_id)?;
        self.with_expenses(conversation_id, |chat| {
            let Some(kept) = chat.ledger.expenses.get(&target).filter(|e| e.deleted) else {
                return refuse("that expense isn’t deleted");
            };
            let change = ExpenseChange {
                target,
                was: Some(kept.now.clone()),
                added_by: Some(kept.added_by.clone()),
                now: Some(kept.now.clone()),
            };
            chat.send(change_begins("Brought back", &change), Money::Change(Box::new(change))).map(|_| ())
        })
    }

    /// Records that we paid someone back, or that they paid us.
    pub fn record_payment(
        &self,
        conversation_id: &str,
        other: &str,
        i_paid: bool,
        currency: &str,
        amount: u64,
    ) -> Result<String> {
        self.with_expenses(conversation_id, |chat| chat.pay(other, i_paid, currency, amount)).map(hex::encode)
    }

    /// Records the payments that settle what's between us and someone in one
    /// currency, in every chat that isn't locked. Returns how many.
    pub fn settle_with(&self, other: &str, currency: &str) -> Result<u32> {
        let home = self.expense_home()?;
        let chats = home.people.into_iter().find(|p| p.username == other).map(|p| p.chats).unwrap_or_default();
        let mut settled = 0;
        for chat in chats {
            for due in chat.amounts.iter().filter(|a| a.currency == currency) {
                self.record_payment(&chat.conversation_id, other, due.amount < 0, currency, due.amount.unsigned_abs())?;
                settled += 1;
            }
        }
        Ok(settled)
    }

    /// Says whether a payment to us arrived.
    pub fn confirm_payment(&self, conversation_id: &str, payment_id: &str, arrived: bool) -> Result<()> {
        self.answer(conversation_id, payment_id, if arrived { Answer::Arrived } else { Answer::NotArrived })
    }

    /// Takes back a payment we recorded. That's final.
    pub fn take_back_payment(&self, conversation_id: &str, payment_id: &str) -> Result<()> {
        self.answer(conversation_id, payment_id, Answer::TakenBack)
    }

    fn answer(&self, conversation_id: &str, payment_id: &str, answer: Answer) -> Result<()> {
        let target = parse_id(payment_id)?;
        self.with_expenses(conversation_id, |chat| {
            let (ctx, me) = (chat.ctx, chat.me());
            let Some(kept) = chat.ledger.payments.get(&target) else { return refuse("that isn’t a payment") };
            let shown = chat.ledger.payment(&target, &me.account_id);
            let may = shown.is_some_and(|p| if answer == Answer::TakenBack { p.may_take_back } else { p.may_answer });
            if !may {
                return refuse("that payment can’t be answered like that");
            }
            let said = PaymentAnswer {
                target,
                answer: answer.into(),
                payment: Some(kept.payment.clone()),
                recorded_by: Some(kept.recorded_by.clone()),
                before: kept.answer.into(),
            };
            let id = say(ctx, &chat.conv, Body::PaymentAnswer(said.clone()))?;
            let event = (id.as_slice(), ANSWER, store::now_ms());
            let by = (me.account_id.as_slice(), me.username.as_str());
            keep(ctx.conn, &chat.conv.id, event, by, said.encode_to_vec(), &BTreeSet::new(), None)?;
            Ok(())
        })
    }

    /// Says in a chat where we can be paid ("maya@bank"), or takes that back.
    pub fn share_upi(&self, conversation_id: &str, upi: &str) -> Result<()> {
        let upi = upi.trim();
        if !upi.is_empty() && !is_upi(upi) {
            return refuse("a UPI ID looks like name@bank");
        }
        self.with_expenses(conversation_id, |chat| {
            keep_upi(chat.ctx.conn, &chat.conv, &chat.ctx.account.username, upi)?;
            say(chat.ctx, &chat.conv, Body::PayTo(PayTo { upi: upi.into() })).map(|_| ())
        })
    }

    /// A UPI ID we shared in some chat: to offer it again.
    pub fn last_upi(&self) -> Result<Option<String>> {
        let state = self.lock()?;
        let Some(account) = &state.account else { return Ok(None) };
        let found = state.conn.query_row(
            "SELECT upi FROM pay_to WHERE username = ?1 LIMIT 1",
            params![account.username],
            |r| r.get(0),
        );
        Ok(found.optional()?)
    }

    /// Sends our balances to whoever asked for them with a new key.
    pub fn send_balances(&self, conversation_id: &str) -> Result<()> {
        self.with_expenses(conversation_id, |chat| {
            let known = known(chat.ctx.conn, &chat.conv.id)?;
            let to = known.asked_by.as_ref().and_then(|name| chat.people.get(name)).cloned();
            if let Some(to) = to {
                tell(chat.ctx, &chat.conv, vec![to])?;
            }
            know(chat.ctx.conn, &chat.conv.id, &Known { asked_by: None, ..known })
        })
    }

    /// Takes someone's balances instead of ours, as ours may be wrong. They
    /// come once one of their devices is on.
    pub fn ask_for_balances(&self, conversation_id: &str, username: &str) -> Result<()> {
        self.with_expenses(conversation_id, |chat| {
            let Some(account_id) = chat.people.get(username) else { return refuse(format!("{username} isn’t here")) };
            say(chat.ctx, &chat.conv, Body::AskBalances(AskBalances { account_id: account_id.clone() }))?;
            let known = known(chat.ctx.conn, &chat.conv.id)?;
            let asked_at = Some(store::now_ms());
            know(chat.ctx.conn, &chat.conv.id, &Known { may_lack: true, asked_at, ..known })
        })
    }

    /// A chat's expenses: who owes whom, and everything that was added.
    pub fn expenses(&self, conversation_id: &str) -> Result<ExpenseList> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let conn = &state.conn;
        let ledger = Ledger::of(conn, &id, None)?;
        let known = known(conn, &id)?;
        let balance = |((who, currency), amount): (&(Vec<u8>, String), &i128)| BalanceView {
            username: ledger.name(who),
            is_me: *who == me,
            currency: currency.clone(),
            amount: clamp(*amount),
        };
        let mut stmt =
            conn.prepare_cached("SELECT username, upi FROM pay_to WHERE conversation_id = ?1 ORDER BY username")?;
        let upi = stmt.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(ExpenseList {
            balances: ledger.net.iter().filter(|(_, amount)| **amount != 0).map(balance).collect(),
            plan: ledger.transfers(&me),
            entries: ledger.entries(&me),
            totals: ledger.totals(&me),
            may_lack: known.may_lack && known.asked_at.is_some(),
            doubts: known.doubts,
            asked_by: known.asked_by,
            upi,
        })
    }

    /// The expenses of all chats together, without the locked ones.
    pub fn expense_home(&self) -> Result<ExpenseHome> {
        let all = self.conversations()?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut home = ExpenseHome::default();
        let mut people: BTreeMap<String, HomePerson> = BTreeMap::new();
        for chat in all {
            let id = parse_id(&chat.id)?;
            let Some(ledger) = Ledger::if_any(&state.conn, &id)? else { continue };
            if chat.locked {
                home.some_locked = true;
                continue;
            }
            let of = |amounts| HomeChat {
                conversation_id: chat.id.clone(),
                title: chat.title.clone(),
                is_group: chat.kind == crate::ConversationKind::Group,
                amounts,
            };
            let mut between: BTreeMap<String, Vec<MoneyAmount>> = BTreeMap::new();
            for due in ledger.transfers(&me).into_iter().filter(|t| t.i_pay || t.i_get) {
                let amount = i64::try_from(due.amount).unwrap_or(i64::MAX);
                let (other, amount) = if due.i_pay { (due.to, -amount) } else { (due.from, amount) };
                add(between.entry(other).or_default(), &due.currency, amount);
            }
            for (username, amounts) in between {
                let person = people.entry(username.clone()).or_insert_with(|| HomePerson {
                    username,
                    amounts: Vec::new(),
                    chats: Vec::new(),
                });
                for a in &amounts {
                    add(&mut person.amounts, &a.currency, a.amount);
                }
                person.chats.push(of(amounts));
            }
            let entries = ledger.entries(&me);
            home.lately.extend(entries.into_iter().take(LATELY).map(|entry| (of(Vec::new()), entry)));
            home.chats.push(of(ledger.mine(&me)));
        }
        home.lately.sort_by_key(|(_, entry)| -entry.at_ms);
        home.lately.truncate(LATELY);
        home.people = people.into_values().collect();
        for person in &mut home.people {
            person.amounts.retain(|a| a.amount != 0);
            for a in &person.amounts {
                let side = if a.amount > 0 { &mut home.owed_to_us } else { &mut home.we_owe };
                add(side, &a.currency, a.amount.saturating_abs());
            }
        }
        let most = |p: &HomePerson| p.amounts.iter().map(|a| a.amount.saturating_abs()).max().unwrap_or(0);
        home.people.sort_by_key(|p| -most(p));
        Ok(home)
    }
}

/// Where we said we can be paid, in a chat, and in which epoch.
fn our_upi(ctx: &Ctx<'_>, chat: &[u8]) -> Result<Option<(String, u64)>> {
    Ok(ctx
        .conn
        .query_row(
            "SELECT upi, epoch FROM pay_to WHERE conversation_id = ?1 AND username = ?2",
            params![chat, ctx.account.username],
            |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str) -> Person {
        Person { account_id: name.as_bytes().to_vec(), username: name.into() }
    }

    fn ledger(net: &[(&str, i128)]) -> Ledger {
        let mut ledger = Ledger::from(Vec::new());
        for (who, amount) in net {
            ledger.call(&person(who), true);
            ledger.net.insert((who.as_bytes().to_vec(), "INR".into()), *amount);
        }
        ledger
    }

    fn pays(ledger: &Ledger) -> Vec<(String, String, u64)> {
        ledger.transfers(b"").into_iter().map(|t| (t.from, t.to, t.amount)).collect()
    }

    #[test]
    fn amounts_as_people_type_them() {
        for (typed, currency, amount) in [
            ("1200", "INR", Some(120_000)),
            ("1,200.5", "INR", Some(120_050)),
            ("1.200,50", "EUR", Some(120_050)),
            ("1,20,000", "INR", Some(12_000_000)),
            ("12,5", "EUR", Some(1_250)),
            ("1,234", "INR", Some(123_400)),
            ("0.05", "INR", Some(5)),
            (".5", "INR", Some(50)),
            ("5.", "INR", Some(500)),
            ("1200", "JPY", Some(1_200)),
            ("1,200", "JPY", Some(1_200)),
            ("1.250", "KWD", Some(1_250)),
            ("1.2.3", "INR", None),
            ("12a", "INR", None),
            ("-5", "INR", None),
            ("", "INR", None),
            (".", "INR", None),
            ("99999999999999", "INR", None),
        ] {
            assert_eq!(parse_money(typed, currency), amount, "{typed} {currency}");
        }
        assert_eq!(money_text("INR", 123_456_705), "INR 1,234,567.05");
        assert_eq!(money_text("JPY", 999), "JPY 999");
        assert_eq!(money_text("KWD", 1_250), "KWD 1.250");
    }

    #[test]
    fn every_split_adds_up() {
        for amount in [1, 2, 99, 100, 1_001, 99_999, MAX_AMOUNT] {
            for values in [vec![1, 1, 1], vec![3, 0, 4], vec![5_000, 2_500, 2_500], vec![1; 50]] {
                for kind in [SplitKind::Equal, SplitKind::Shares, SplitKind::Percent, SplitKind::Extra] {
                    if let Ok(parts) = parts_of(amount, kind, &values) {
                        assert_eq!(parts.iter().sum::<u64>(), amount, "{amount} {kind:?} {values:?}");
                    }
                }
            }
        }
        assert_eq!(parts_of(100, SplitKind::Extra, &[10, 0]), Ok(vec![55, 45]));
        assert_eq!(parts_of(100, SplitKind::Shares, &[2, 1, 1]), Ok(vec![50, 25, 25]));
        assert_eq!(parts_of(100, SplitKind::Exact, &[60, 41]), Err(Uneven));
        assert_eq!(parts_of(100, SplitKind::Percent, &[5_000, 4_999]), Err(Uneven));
        assert_eq!(parts_of(100, SplitKind::Shares, &[0, 0]), Err(Uneven));
        assert_eq!(parts_of(100, SplitKind::Equal, &[]), Err(Uneven));
        // Whoever has nothing to bear doesn't get what's left over either.
        assert_eq!(parts_of(101, SplitKind::Shares, &[1, 0, 1]).unwrap()[1], 0);
    }

    #[test]
    fn a_plan_settles_everything() {
        // Those who cancel each other out are done with in one payment.
        let plan = pays(&ledger(&[("a", -500), ("b", -300), ("c", 500), ("d", 300)]));
        let of = |a: &str, b: &str, n| (a.to_string(), b.to_string(), n);
        assert_eq!(plan, [of("a", "c", 500), of("b", "d", 300)]);
        let plan = pays(&ledger(&[("a", -700), ("b", 400), ("c", 300)]));
        assert_eq!(plan, [of("a", "b", 400), of("a", "c", 300)]);
        assert!(pays(&ledger(&[])).is_empty());
    }
}
