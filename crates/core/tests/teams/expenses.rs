//! Shared expenses (docs/EXPENSES.md).

use messenger_core::{
    split_expense, ExpenseList, ExpensePart, ExpenseSplit, ExpenseView, HistoryKind, NewExpense, PaymentState,
    PaymentView, SplitKind,
};

use super::*;

fn parts(parts: &[(&str, u64)]) -> Vec<ExpensePart> {
    parts.iter().map(|(name, amount)| ExpensePart { username: name.to_string(), amount: *amount }).collect()
}

/// An expense in rupees that one person paid, for some, split equally.
fn paid(what: &str, by: &str, amount: u64, for_whom: &[&str]) -> NewExpense {
    let split = ExpenseSplit {
        kind: SplitKind::Equal,
        parts: parts(&for_whom.iter().map(|name| (*name, 0)).collect::<Vec<_>>()),
    };
    NewExpense {
        what: what.into(),
        currency: "INR".into(),
        amount,
        paid: parts(&[(by, amount)]),
        split,
        day_ms: now_ms(),
        category: "food".into(),
        ..Default::default()
    }
}

/// Everyone's balances in a chat, by name.
fn balances(client: &Client, chat: &str) -> Vec<(String, i64)> {
    let mut all: Vec<_> = client.expenses(chat).unwrap().balances.into_iter().map(|b| (b.username, b.amount)).collect();
    all.sort();
    all
}

fn are(all: &[(&str, i64)]) -> Vec<(String, i64)> {
    all.iter().map(|(name, amount)| (name.to_string(), *amount)).collect()
}

fn plan(client: &Client, chat: &str) -> Vec<(String, String, u64)> {
    client.expenses(chat).unwrap().plan.into_iter().map(|t| (t.from, t.to, t.amount)).collect()
}

fn expense(client: &Client, chat: &str, id: &str) -> ExpenseView {
    message(client, chat, id).money.unwrap().expense.unwrap()
}

fn payment(client: &Client, chat: &str, id: &str) -> PaymentView {
    message(client, chat, id).money.unwrap().payment.unwrap()
}

/// The last message in a chat.
fn said(client: &Client, chat: &str) -> String {
    client.messages(chat, 50).unwrap().into_iter().rfind(|m| !m.system).unwrap().text
}

/// Everyone has the same balances, and nobody doubts them.
#[track_caller]
fn agree(clients: &[&Client], chat: &str, all: &[(&str, i64)]) {
    for client in clients {
        assert_eq!(balances(client, chat), are(all), "{}", client.account().unwrap().unwrap().username);
        let ExpenseList { doubts, may_lack, .. } = client.expenses(chat).unwrap();
        assert!(doubts.is_empty() && !may_lack, "{doubts:?} {may_lack}");
    }
}

#[test]
fn an_expense_says_who_owes_whom() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    let dinner = paid("Dinner", "alice", 120_000, &["alice", "bob", "maya"]);
    let id = alice.add_expense(&trip, &dinner).unwrap();
    // It counts at once, before the server has it.
    assert_eq!(balances(&alice, &trip), are(&[("alice", 80_000), ("bob", -40_000), ("maya", -40_000)]));
    settle(&all);
    agree(&all, &trip, &[("alice", 80_000), ("bob", -40_000), ("maya", -40_000)]);
    // An app without expenses shows the text.
    assert_eq!(message(&bob, &trip, &id).text, "💸 Dinner, INR 1,200.00, paid by alice, split 3 ways");
    let seen = expense(&bob, &trip, &id);
    assert_eq!((seen.mine, seen.is_in, seen.may_change, seen.deleted), (-40_000, true, true, false));
    assert_eq!((seen.category.as_str(), seen.added_by.as_str()), ("food", "alice"));

    bob.add_expense(&trip, &paid("Taxi", "bob", 30_000, &["alice", "bob"])).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 65_000), ("bob", -25_000), ("maya", -40_000)]);
    let due = [("maya".into(), "alice".into(), 40_000), ("bob".into(), "alice".into(), 25_000)];
    assert_eq!(plan(&maya, &trip), due);
    let totals = alice.expenses(&trip).unwrap().totals;
    assert_eq!((totals[0].spent, totals[0].mine), (150_000, 55_000));

    // Money that came back counts the other way.
    let mut refund = paid("Deposit back", "alice", 30_000, &["alice", "bob", "maya"]);
    refund.refund = true;
    maya.add_expense(&trip, &refund).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 45_000), ("bob", -15_000), ("maya", -30_000)]);
}

#[test]
fn every_way_to_split_and_what_is_refused() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    let mut e = paid("Tickets", "alice", 10_001, &["alice", "bob", "maya"]);
    // What's shown while it's written is what everyone gets.
    let shown = split_expense(e.amount, &e.split).unwrap();
    let id = alice.add_expense(&trip, &e).unwrap();
    settle(&all);
    assert_eq!(expense(&maya, &trip, &id).owed, shown);
    let split = |kind, of: &[(&str, u64)]| ExpenseSplit { kind, parts: parts(of) };
    for (kind, of, owed) in [
        (SplitKind::Exact, [("alice", 1), ("bob", 10_000), ("maya", 0)], vec![("alice", 1), ("bob", 10_000)]),
        (SplitKind::Shares, [("alice", 0), ("bob", 1), ("maya", 0)], vec![("bob", 10_001)]),
    ] {
        e.split = split(kind, &of);
        let id = alice.add_expense(&trip, &e).unwrap();
        settle(&all);
        let seen = expense(&bob, &trip, &id);
        assert_eq!((seen.owed, seen.split), (parts(&owed), e.split.clone()));
    }
    // Two people paid.
    e.paid = parts(&[("alice", 10_000), ("maya", 1)]);
    alice.add_expense(&trip, &e).unwrap();

    let off = |change: &dyn Fn(&mut NewExpense)| {
        let mut e = paid("Tickets", "alice", 10_000, &["alice", "bob"]);
        change(&mut e);
        refused(alice.add_expense(&trip, &e))
    };
    assert_eq!(off(&|e| e.what = "  ".into()), "say what it was for");
    assert_eq!(off(&|e| e.amount = 0), "that amount can’t be used");
    assert_eq!(off(&|e| e.currency = "rupees".into()), "a currency has three letters, such as INR");
    assert_eq!(off(&|e| e.paid = parts(&[("alice", 9_999)])), "what was paid doesn’t add up to the amount");
    assert_eq!(off(&|e| e.split = split(SplitKind::Exact, &[("bob", 1)])), "the parts don’t add up to the amount");
    assert_eq!(off(&|e| e.split = split(SplitKind::Equal, &[("eve", 0)])), "eve isn’t in this chat");
    // It isn't edited like a message.
    assert_eq!(refused(alice.edit_message(&trip, &id, "Dinner")), "change the expense itself, not its message");
}

#[test]
fn whoever_is_in_an_expense_can_change_it() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    let id = alice.add_expense(&trip, &paid("Hotel", "alice", 80_000, &["alice", "bob"])).unwrap();
    settle(&all);
    let now = paid("Hotel", "alice", 90_000, &["alice", "bob"]);
    let why = "only whoever added an expense, or is in it, can change it";
    assert_eq!(refused(maya.change_expense(&trip, &id, Some(&now))), why);
    bob.change_expense(&trip, &id, Some(&now)).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 45_000), ("bob", -45_000)]);
    assert!(said(&maya, &trip).starts_with("💸 Changed: Hotel, INR 900.00"));
    let line = maya.messages(&trip, 50).unwrap().into_iter().rfind(|m| m.money.is_some()).unwrap();
    assert!(line.money.unwrap().is_change);

    // At the same time, the last to reach the server says how it is.
    super::rules::at_once(&net, || {
        alice.change_expense(&trip, &id, None).unwrap();
        bob.change_expense(&trip, &id, Some(&paid("Hotel", "alice", 60_000, &["alice", "bob"]))).unwrap();
    });
    settle(&all);
    agree(&all, &trip, &[("alice", 30_000), ("bob", -30_000)]);

    alice.change_expense(&trip, &id, None).unwrap();
    settle(&all);
    agree(&all, &trip, &[]);
    assert!(expense(&maya, &trip, &id).deleted);
    bob.restore_expense(&trip, &id).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 30_000), ("bob", -30_000)]);
    let history: Vec<_> = expense(&maya, &trip, &id).history.into_iter().map(|h| (h.by, h.kind)).collect();
    let of = |by: &str, kind| (by.to_string(), kind);
    use HistoryKind::*;
    let expected = [
        of("alice", Added),
        of("bob", Changed),
        of("alice", Deleted),
        of("bob", BroughtBack),
        of("alice", Deleted),
        of("bob", BroughtBack),
    ];
    assert_eq!(history, expected);
}

#[test]
fn a_payment_counts_until_it_is_said_not_to_have_come() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    alice.add_expense(&trip, &paid("Dinner", "alice", 100_000, &["alice", "bob"])).unwrap();
    settle(&all);
    let id = bob.record_payment(&trip, "alice", true, "INR", 50_000).unwrap();
    settle(&all);
    agree(&all, &trip, &[]);
    assert_eq!(message(&maya, &trip, &id).text, "💸 bob paid alice INR 500.00");
    let seen = payment(&alice, &trip, &id);
    assert_eq!((seen.state, seen.may_answer, seen.may_take_back), (PaymentState::NotConfirmed, true, false));
    refused(maya.confirm_payment(&trip, &id, true));
    alice.confirm_payment(&trip, &id, false).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 50_000), ("bob", -50_000)]);
    alice.confirm_payment(&trip, &id, true).unwrap();
    settle(&all);
    agree(&all, &trip, &[]);
    assert_eq!(payment(&bob, &trip, &id).state, PaymentState::Arrived);
    bob.take_back_payment(&trip, &id).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 50_000), ("bob", -50_000)]);
    refused(alice.confirm_payment(&trip, &id, true));

    // Whoever got it can record it, and then it has arrived.
    let id = alice.record_payment(&trip, "bob", false, "INR", 20_000).unwrap();
    settle(&all);
    assert_eq!(payment(&bob, &trip, &id).state, PaymentState::Arrived);
    agree(&all, &trip, &[("alice", 30_000), ("bob", -30_000)]);
}

#[test]
fn someone_new_gets_the_balances() {
    let net = Net::new();
    let ([alice, bob], trip) = net.group(["alice", "bob"]);
    let [maya] = [net.register("maya")];
    let before = alice.add_expense(&trip, &paid("Dinner", "alice", 100_000, &["alice", "bob"])).unwrap();
    alice.share_upi(&trip, "alice@okbank").unwrap();
    settle(&[&alice, &bob]);
    alice.add_members(&trip, &["maya".to_string()]).unwrap();
    let all = [&alice, &bob, &maya];
    settle(&all);
    agree(&all, &trip, &[("alice", 50_000), ("bob", -50_000)]);
    maya.add_expense(&trip, &paid("Lunch", "maya", 30_000, &["alice", "bob", "maya"])).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 40_000), ("bob", -60_000), ("maya", 20_000)]);
    // What changes in an expense from before counts for her too.
    bob.change_expense(&trip, &before, Some(&paid("Dinner", "alice", 80_000, &["alice", "bob"]))).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 30_000), ("bob", -50_000), ("maya", 20_000)]);
    // Where Alice can be paid comes with her next expense.
    assert!(maya.expenses(&trip).unwrap().upi.is_empty());
    alice.add_expense(&trip, &paid("Tea", "alice", 300, &["alice", "bob", "maya"])).unwrap();
    settle(&all);
    assert_eq!(maya.expenses(&trip).unwrap().upi, [("alice".to_string(), "alice@okbank".to_string())]);
}

#[test]
fn a_linked_device_has_the_same_list() {
    let net = Net::new();
    let ([alice, bob], trip) = net.group(["alice", "bob"]);
    alice.add_expense(&trip, &paid("Dinner", "alice", 100_000, &["alice", "bob"])).unwrap();
    settle(&[&alice, &bob]);
    let laptop = net.link(&alice, "laptop", true);
    let all = [&alice, &bob, &laptop];
    settle(&all);
    agree(&all, &trip, &[("alice", 50_000), ("bob", -50_000)]);
    laptop.add_expense(&trip, &paid("Tea", "alice", 200, &["alice", "bob"])).unwrap();
    bob.record_payment(&trip, "alice", true, "INR", 100).unwrap();
    settle(&all);
    agree(&all, &trip, &[("alice", 50_000), ("bob", -50_000)]);
}

#[test]
fn clearing_deleting_and_blocking_change_no_balance() {
    let net = Net::new();
    let ([alice, bob], trip) = net.group(["alice", "bob"]);
    let id = alice.add_expense(&trip, &paid("Dinner", "alice", 100_000, &["alice", "bob"])).unwrap();
    settle(&[&alice, &bob]);
    bob.clear_conversation(&trip).unwrap();
    alice.delete_message(&trip, &id).unwrap();
    settle(&[&alice, &bob]);
    agree(&[&alice, &bob], &trip, &[("alice", 50_000), ("bob", -50_000)]);
    bob.set_blocked("alice", true).unwrap();
    alice.add_expense(&trip, &paid("Tea", "alice", 200, &["alice", "bob"])).unwrap();
    settle(&[&alice, &bob]);
    agree(&[&alice, &bob], &trip, &[("alice", 50_100), ("bob", -50_100)]);
}

#[test]
fn someone_who_left_can_pay_less_but_not_more() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    let id = alice.add_expense(&trip, &paid("Hotel", "alice", 90_000, &["alice", "bob", "maya"])).unwrap();
    settle(&all);
    maya.leave_conversation(&trip).unwrap();
    settle(&all);
    let more = paid("Hotel", "alice", 120_000, &["alice", "bob", "maya"]);
    assert_eq!(refused(alice.change_expense(&trip, &id, Some(&more))), "someone who left would owe more with that");
    let without = paid("Hotel", "alice", 90_000, &["alice", "bob"]);
    alice.change_expense(&trip, &id, Some(&without)).unwrap();
    settle(&all);
    agree(&[&alice, &bob], &trip, &[("alice", 45_000), ("bob", -45_000)]);
    assert_eq!(refused(alice.add_expense(&trip, &more)), "maya isn’t in this chat");
}

#[test]
fn someone_who_leaves_as_an_expense_goes_out_stays_out_of_it() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    super::rules::at_once(&net, || {
        alice.add_expense(&trip, &paid("Hotel", "alice", 90_000, &["alice", "bob", "maya"])).unwrap();
    });
    bob.remove_member(&trip, "maya").unwrap();
    settle(&all);
    agree(&[&alice, &bob], &trip, &[]);
}

#[test]
fn balances_in_all_chats_at_a_glance() {
    let net = Net::new();
    let ([alice, bob, maya], trip) = net.group(["alice", "bob", "maya"]);
    let all = [&alice, &bob, &maya];
    let direct = alice.start_direct_chat("bob").unwrap();
    settle(&all);
    alice.add_expense(&trip, &paid("Dinner", "alice", 90_000, &["alice", "bob", "maya"])).unwrap();
    bob.add_expense(&direct, &paid("Taxi", "bob", 20_000, &["alice", "bob"])).unwrap();
    settle(&all);
    let home = alice.expense_home().unwrap();
    let people: Vec<_> =
        home.people.iter().map(|p| (p.username.as_str(), p.amounts[0].amount, p.chats.len())).collect();
    assert_eq!(people, [("maya", 30_000, 1), ("bob", 20_000, 2)]);
    assert_eq!((home.owed_to_us[0].amount, home.we_owe.len()), (50_000, 0));
    assert_eq!(home.chats.len(), 2);
    assert_eq!(home.lately.len(), 2);
    // All that's between two people, with one tap.
    assert_eq!(bob.settle_with("alice", "INR").unwrap(), 2);
    settle(&all);
    agree(&all, &trip, &[("alice", 30_000), ("maya", -30_000)]);
    agree(&[&alice, &bob], &direct, &[]);
    alice.set_locked(&trip, true).unwrap();
    let home = alice.expense_home().unwrap();
    assert!(home.some_locked && home.people.is_empty());
}

#[test]
fn a_list_that_lacks_something_is_noticed_and_mended() {
    let net = Net::new();
    let ([alice, bob], trip) = net.group(["alice", "bob"]);
    alice.add_expense(&trip, &paid("Dinner", "alice", 100_000, &["alice", "bob"])).unwrap();
    settle(&[&alice, &bob]);
    let db = net.db("bob");
    // Bob's device lost one, and doesn't know.
    db.execute("DELETE FROM expense_events", []).unwrap();
    let tea = |amount| paid("Tea", "alice", amount, &["alice", "bob"]);
    alice.add_expense(&trip, &tea(200)).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(bob.expenses(&trip).unwrap().doubts, ["alice"]);
    // Asking for hers mends it.
    bob.ask_for_balances(&trip, "alice").unwrap();
    settle(&[&alice, &bob]);
    agree(&[&alice, &bob], &trip, &[("alice", 50_100), ("bob", -50_100)]);
    // One that knows it may lack some asks by itself.
    db.execute("DELETE FROM expense_events", []).unwrap();
    db.execute("DELETE FROM expense_lists", []).unwrap();
    alice.add_expense(&trip, &tea(200)).unwrap();
    settle(&[&alice, &bob]);
    agree(&[&alice, &bob], &trip, &[("alice", 50_200), ("bob", -50_200)]);
}

#[test]
fn expenses_go_along_when_a_chat_carries_on_in_another() {
    let net = Net::new();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let both = [&alice, &bob];
    let first = alice.start_direct_chat("bob").unwrap();
    settle(&both);
    let id = alice.add_expense(&first, &paid("Dinner", "alice", 100_000, &["alice", "bob"])).unwrap();
    settle(&both);
    bob.leave_conversation(&first).unwrap();
    settle(&both);
    let second = alice.start_direct_chat("bob").unwrap();
    settle(&both);
    assert_ne!(first, second);
    bob.change_expense(&second, &id, Some(&paid("Dinner", "alice", 80_000, &["alice", "bob"]))).unwrap();
    settle(&both);
    bob.record_payment(&second, "alice", true, "INR", 10_000).unwrap();
    settle(&both);
    agree(&both, &second, &[("alice", 30_000), ("bob", -30_000)]);
}

#[test]
fn only_admins_add_where_only_they_write_but_everyone_pays() {
    let net = Net::with_rules();
    let ([alice, bob], group) = super::rules::channel(&net, ["alice", "bob"]);
    let both = [&alice, &bob];
    let dinner = paid("Dinner", "alice", 100_000, &["alice", "bob"]);
    assert!(bob.add_expense(&group, &dinner).is_err());
    alice.add_expense(&group, &dinner).unwrap();
    settle(&both);
    bob.record_payment(&group, "alice", true, "INR", 50_000).unwrap();
    settle(&both);
    agree(&both, &group, &[]);
}

/// Everyone does what they please, some of it at the same time and some while
/// others are away. In the end they have the same balances, and those add up
/// to nothing.
#[test]
fn everyone_comes_to_the_same_balances() {
    for game in 1..=6u64 {
        let net = Net::new();
        let names = ["alice", "bob", "carol", "dave"];
        let (people, group) = net.group(names);
        let mut throw = game.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut roll = |sides: usize| {
            throw ^= throw >> 12;
            throw ^= throw << 25;
            throw ^= throw >> 27;
            (throw.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % sides
        };
        let mut done = 0;
        for _ in 0..12 {
            super::rules::at_once(&net, || {
                for _ in 0..roll(4) + 1 {
                    let who = roll(4);
                    let client = &people[who];
                    let e = paid("Thing", names[roll(4)], 1 + roll(100_000) as u64, &names[..roll(4) + 1]);
                    let entries = client.expenses(&group).unwrap().entries;
                    let one = (!entries.is_empty()).then(|| entries[roll(entries.len())].message_id.clone());
                    let went = match (roll(7), one) {
                        (0, Some(id)) => client.change_expense(&group, &id, Some(&e)),
                        (1, Some(id)) => client.change_expense(&group, &id, None),
                        (2, Some(id)) => client.restore_expense(&group, &id),
                        (3, Some(id)) => client.confirm_payment(&group, &id, roll(2) == 0),
                        (4, Some(id)) => client.take_back_payment(&group, &id),
                        (5, _) => client
                            .record_payment(&group, names[(who + 1) % 4], roll(2) == 0, "INR", 1 + roll(9_999) as u64)
                            .map(|_| ()),
                        _ => client.add_expense(&group, &e).map(|_| ()),
                    };
                    done += usize::from(went.is_ok());
                }
            });
            for _ in 0..roll(4) {
                people[roll(4)].sync(0).unwrap();
            }
        }
        settle(&people.each_ref());
        assert!(done > 10, "game {game}: {done}");
        let all = balances(&people[0], &group);
        let these: Vec<(&str, i64)> = all.iter().map(|(name, amount)| (name.as_str(), *amount)).collect();
        agree(&people.each_ref(), &group, &these);
        assert_eq!(all.iter().map(|(_, amount)| amount).sum::<i64>(), 0, "game {game}");
    }
}
