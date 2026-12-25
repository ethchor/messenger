//! A device that was away longer than the server keeps messages: the others
//! of its account let it back in.

use super::{
    directs::{directs, forget},
    disappearing::{pass, DAY, WEEK},
    pins::pins,
    rules::{at_once, last_notices, led_group, not_allowed, open},
    *,
};

const BACK: &str = "This device is back in this group. What was said while it was away isn't on it.";
const BACK_IN_CHAT: &str = "This device is back in this chat. What was said while it was away isn't on it.";

/// Whether a device can follow a chat, or fell behind and may count on the
/// others.
pub(crate) fn stands(client: &Client, chat: &str) -> &'static str {
    match client.conversation(chat) {
        Ok(c) if c.fell_behind && c.comes_back => "comes back",
        Ok(c) if c.fell_behind => "behind",
        Ok(c) if c.active => "in",
        Ok(_) => "ended",
        Err(_) => "unknown",
    }
}

/// How many changes a chat has been through.
pub(crate) fn epoch(client: &Client, chat: &str) -> u64 {
    client.chat_check(chat).unwrap().epoch
}

/// What a device keeps about asking to be let back in, and letting back in.
fn state(net: &Net, client: &str) -> serde_json::Value {
    let sql = "SELECT CAST(value AS TEXT) FROM meta WHERE key = 'back'";
    let json: String = net.db(client).query_row(sql, [], |r| r.get(0)).unwrap();
    serde_json::from_str(&json).unwrap()
}

/// The mailbox our devices leave each other notes in.
fn mailbox(net: &Net, client: &str) -> Vec<u8> {
    hex::decode(state(net, client)["mailbox"].as_str().unwrap()).unwrap()
}

/// The notes in it that the server still has.
fn notes(net: &Net, client: &str) -> Vec<Vec<u8>> {
    let server = Connection::open(&net.server_db).unwrap();
    let mut stmt = server.prepare("SELECT payload FROM messages WHERE mailbox = ?1 ORDER BY seq").unwrap();
    let rows = stmt.query_map([mailbox(net, client)], |r| r.get(0)).unwrap();
    rows.map(|payload| payload.unwrap()).collect()
}

/// The invitations to one of Alice's linked devices that the server still has,
/// the first one first.
fn invitations(net: &Net, name: &str) -> Vec<i64> {
    let server = Connection::open(&net.server_db).unwrap();
    let sql = "SELECT seq FROM messages WHERE mailbox = (SELECT intro_inbox FROM devices WHERE name = ?1) ORDER BY seq";
    let mut stmt = server.prepare(sql).unwrap();
    let rows = stmt.query_map([name], |r| r.get(0)).unwrap();
    rows.map(|seq| seq.unwrap()).collect()
}

/// Some of them can't be read when they get there, and nothing says that one
/// is missing.
fn spoil_invitations(net: &Net, name: &str, which: &[i64]) {
    let server = Connection::open(&net.server_db).unwrap();
    let sql = "UPDATE messages SET payload = X'00' WHERE mailbox = (SELECT intro_inbox FROM devices WHERE name = ?1) \
               AND seq = ?2";
    assert!(!which.is_empty() && which.iter().all(|seq| server.execute(sql, params![name, seq]).unwrap() == 1));
}

/// Its id among its person's devices.
fn own_id(client: &Client) -> String {
    client.devices().unwrap().into_iter().find(|d| d.this_device).unwrap().device_id
}

/// Alice with a phone and a laptop, a group with Bob and Carol, and a chat
/// with Bob. Everyone has read everything.
struct Two {
    phone: Client,
    laptop: Client,
    bob: Client,
    carol: Client,
    group: String,
    chat: String,
}

impl Two {
    fn new(net: &Net) -> Self {
        let ([phone, bob, carol], group) = net.group(["alice", "bob", "carol"]);
        let laptop = net.link(&phone, "alice-laptop", true);
        let chat = phone.start_direct_chat("bob").unwrap();
        let two = Self { phone, laptop, bob, carol, group, chat };
        settle(&two.everyone());
        two.bob.send_text(&two.group, "before", None).unwrap();
        two.bob.send_text(&two.chat, "just us", None).unwrap();
        settle(&two.everyone());
        two
    }

    fn everyone(&self) -> [&Client; 4] {
        [&self.phone, &self.laptop, &self.bob, &self.carol]
    }

    /// While the laptop is off, every chat it's in changes, and that's gone by
    /// the time it's back.
    fn laptop_away(&self, net: &Net) -> Client {
        let tablet = net.link(&self.phone, "alice-tablet", true);
        let others = [&self.phone, &tablet, &self.bob, &self.carol];
        settle(&others);
        self.bob.send_text(&self.group, "while you were out", None).unwrap();
        self.bob.send_text(&self.chat, "are you there?", None).unwrap();
        settle(&others);
        forget(net);
        tablet
    }
}

#[test]
fn our_other_devices_let_one_back_in() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    let tablet = two.laptop_away(&net);
    let notices = [system_lines(bob, group), system_lines(bob, chat), system_lines(phone, group)];

    settle(&[laptop]);
    for id in [group, chat] {
        assert_eq!(stands(laptop, id), "comes back");
        assert!(matches!(laptop.send_text(id, "?", None), Err(Error::FellBehind)));
        let told = "missed changes to this";
        assert!(last_notices(laptop, id, 1)[0].contains(told), "{:?}", last_notices(laptop, id, 1));
    }
    // It asked once, however often it looks.
    assert_eq!(notes(&net, "alice-laptop").len(), 1);

    let before = [epoch(phone, group), epoch(phone, chat)];
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    // It's in again, in each chat with one change, and only it is told.
    assert_eq!([epoch(bob, group), epoch(bob, chat)], before.map(|epoch| epoch + 1));
    for (id, back) in [(group, BACK), (chat, BACK_IN_CHAT)] {
        assert_eq!(stands(laptop, id), "in");
        assert_eq!(last_notices(laptop, id, 1), [back]);
        assert_eq!(epoch(laptop, id), epoch(bob, id));
    }
    assert_eq!(notices, [system_lines(bob, group), system_lines(bob, chat), system_lines(phone, group)]);

    // Both ways, on every device, and between our own devices too.
    laptop.send_text(group, "back again", None).unwrap();
    settle(&everyone);
    bob.send_text(group, "welcome back", None).unwrap();
    bob.send_text(chat, "there you are", None).unwrap();
    laptop.set_archived(chat, true).unwrap();
    settle(&everyone);
    assert_eq!(said(laptop, group), ["before", "back again", "welcome back"]);
    assert_eq!(said(laptop, chat), ["just us", "there you are"]);
    for client in [phone, &tablet, bob, carol] {
        assert_eq!(said(client, group), ["before", "while you were out", "back again", "welcome back"]);
    }
    assert!(phone.conversation(chat).unwrap().archived && tablet.conversation(chat).unwrap().archived);
    // That was all of it. (The tablet is new, and asks once as well whether
    // it's missing from any chat.)
    let after = [epoch(phone, group), epoch(phone, chat)];
    pass(&everyone, 8 * DAY);
    assert_eq!([epoch(phone, group), epoch(phone, chat)], after);
    assert_eq!(notes(&net, "alice-laptop").len(), 2);
}

/// The first of our devices is one like the others.
#[test]
fn the_phone_comes_back_through_the_laptop() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    let dave = net.register("dave");
    carol.add_members(group, &["dave".into()]).unwrap();
    let mac = net.link(bob, "bob-mac", true);
    let others = [laptop, bob, &mac, carol, &dave];
    settle(&others);
    forget(&net);
    settle(&[phone]);
    // Our own devices' group is as it was, so they still hear each other.
    assert_eq!([stands(phone, group), stands(phone, chat)], ["comes back", "comes back"]);
    laptop.set_locked(chat, true).unwrap();
    let everyone = [phone, laptop, bob, &mac, carol, &dave];
    settle(&everyone);
    assert_eq!([stands(phone, group), stands(phone, chat)], ["in", "in"]);
    assert!(phone.conversation(chat).unwrap().locked);
    phone.send_text(group, "hello dave", None).unwrap();
    settle(&everyone);
    assert_eq!(said(&dave, group), ["hello dave"]);
}

/// Letting a device of ours back in isn't adding someone.
#[test]
fn a_device_comes_back_where_only_admins_add_people() {
    let net = Net::with_rules();
    let ([alice, bob], group) = led_group(&net, ["alice", "bob"]);
    let (laptop, mac) = (net.link(&alice, "alice-laptop", true), net.link(&bob, "bob-mac", true));
    settle(&[&alice, &laptop, &bob, &mac]);
    let changed_without = |away: &Client, title: &str| {
        alice.rename_group(&group, title).unwrap();
        let others = [&alice, &laptop, &bob, &mac].into_iter().filter(|c| !std::ptr::eq(*c, away));
        settle(&others.collect::<Vec<_>>());
        forget(&net);
    };
    // Bob leads nothing, and yet his phone lets his mac in again.
    changed_without(&mac, "Goa");
    settle(&[&mac]);
    assert_eq!(stands(&mac, &group), "comes back");
    settle(&[&bob, &mac, &alice]);
    assert_eq!((stands(&mac, &group), epoch(&mac, &group)), ("in", epoch(&alice, &group)));
    assert!(!mac.chat_rules(&group).unwrap().may_add);
    settle(&[&alice, &laptop, &bob, &mac]);

    // An admin's device comes back as an admin's.
    changed_without(&laptop, "Goa 2027");
    settle(&[&laptop]);
    settle(&[&alice, &laptop, &bob]);
    assert_eq!((stands(&laptop, &group), laptop.conversation(&group).unwrap().title), ("in", "Goa 2027".into()));
    laptop.set_admin(&group, "bob", true).unwrap();
    settle(&[&alice, &laptop, &bob]);
    assert_eq!(bob.chat_rules(&group).unwrap().admins, ["alice", "bob"]);
    assert_ne!(bob.chat_rules(&group).unwrap(), open());
}

#[test]
fn an_invitation_that_was_gone_comes_again() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, .. } = &two;
    let others = [phone, bob, carol];
    // One from us, one from someone else, and one that's still on its way.
    let ours = phone.create_group("Trip", &["carol".into()], "").unwrap();
    let theirs = carol.start_direct_chat("alice").unwrap();
    settle(&others);
    carol.send_text(&theirs, "hi", None).unwrap();
    settle(&others);
    forget(&net);
    pass(&others, 31 * DAY);
    let latest = bob.create_group("Party", &["alice".into()], "").unwrap();
    settle(&others);

    laptop.skip_time(31 * DAY);
    settle(&[laptop]);
    assert_eq!([stands(laptop, &ours), stands(laptop, &theirs), stands(laptop, &latest)], ["unknown", "unknown", "in"]);
    let before = epoch(phone, &latest);
    settle(&two.everyone());
    assert_eq!([stands(laptop, &ours), stands(laptop, &theirs)], ["in", "in"]);
    assert_eq!(laptop.conversation(&theirs).unwrap().title, "carol");
    assert_eq!(epoch(phone, &latest), before);
    laptop.send_text(&theirs, "hi carol", None).unwrap();
    settle(&two.everyone());
    assert_eq!(said(carol, &theirs), ["hi", "hi carol"]);
}

/// What it missed about the chats, and whom we blocked.
#[test]
fn a_device_that_was_away_hears_what_we_did_meanwhile() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    let dave = net.register("dave");
    let old = phone.create_group("Old", &["carol".into(), "dave".into()], "").unwrap();
    phone.set_blocked("dave", true).unwrap();
    settle(&[phone, laptop, bob, carol, &dave]);
    assert_eq!(laptop.blocked_users().unwrap(), ["dave"]);

    // It's off while the phone does all this, and that's gone.
    let tablet = net.link(phone, "alice-tablet", true);
    settle(&[phone, &tablet, bob, carol, &dave]);
    phone.set_locked(chat, true).unwrap();
    phone.set_archived(&old, true).unwrap();
    phone.mute_conversation(group, Some(MUTED_FOREVER)).unwrap();
    phone.set_vanish_mode(chat, true).unwrap();
    phone.set_blocked("dave", false).unwrap();
    phone.set_blocked("carol", true).unwrap();
    phone.set_status(Some(&status("🌴", "Away", None))).unwrap();
    settle(&[phone, &tablet, bob, carol, &dave]);
    forget(&net);

    // What it does itself before it's back counts as well, also where it says
    // something else.
    settle(&[laptop]);
    laptop.set_pinned(&old, true).unwrap();
    laptop.set_archived(group, true).unwrap();
    laptop.set_blocked("bob", true).unwrap();
    settle(&[laptop]);
    let everyone = [phone, laptop, &tablet, bob, carol, &dave];
    settle(&everyone);
    settle(&everyone);
    for client in [phone, laptop, &tablet] {
        assert_eq!(client.blocked_users().unwrap(), ["bob", "carol"]);
        let of = |id: &str| client.conversation(id).unwrap();
        assert!(of(chat).locked && of(chat).vanish_mode && !of(chat).archived);
        assert!(of(&old).pinned && !of(&old).archived);
        assert!(of(group).archived);
        assert_eq!(client.profile().unwrap().unwrap().status.map(|s| s.text), Some("Away".into()));
    }
}

/// What was changed on the laptop itself counts, whenever that was: before it
/// fell behind but never told, while it couldn't tell, and after it asked the
/// others what they have.
#[test]
fn what_a_device_changed_itself_meanwhile_counts() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    let dave = net.register("dave");
    phone.set_blocked("dave", true).unwrap();
    settle(&[phone, laptop, bob, carol, &dave]);
    at_once(&net, || {
        laptop.set_archived(group, true).unwrap();
        laptop.set_blocked("carol", true).unwrap();
    });
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    laptop.set_locked(chat, true).unwrap();
    laptop.set_icon(chat, Some("bolt")).unwrap();

    // It's back in our devices' group, and has asked.
    settle(&[phone]);
    settle(&[laptop]);
    laptop.set_blocked("bob", true).unwrap();
    laptop.set_blocked("dave", false).unwrap();
    laptop.mute_conversation(group, Some(MUTED_FOREVER)).unwrap();
    let everyone = [phone, laptop, &tablet, bob, carol, &dave];
    settle(&everyone);
    settle(&everyone);
    for client in [phone, laptop, &tablet] {
        assert_eq!(client.blocked_users().unwrap(), ["bob", "carol"]);
        let (group, chat) = (client.conversation(group).unwrap(), client.conversation(chat).unwrap());
        assert!(group.archived && chat.locked);
        assert_eq!((group.muted_until_ms, chat.icon.as_deref()), (Some(MUTED_FOREVER), Some("bolt")));
    }
}

/// None of the others answers: after a week, what it has is as good as any.
#[test]
fn a_device_that_gets_no_answer_goes_by_what_it_has() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, chat, .. } = &two;
    phone.set_locked(chat, true).unwrap();
    settle(&two.everyone());
    let _tablet = two.laptop_away(&net);
    settle(&[laptop]);
    // The phone lets it in, and isn't on again.
    phone.sync(0).unwrap();
    settle(&[laptop, bob, carol]);
    assert_eq!(stands(laptop, chat), "in");
    for (day, knows) in [(6, false), (8, true)] {
        pass(&[laptop, bob, carol], if knows { 2 * DAY } else { 6 * DAY });
        let desk = net.link(laptop, &format!("alice-desk-{day}"), false);
        desk.skip_time(day * DAY);
        settle(&[laptop, &desk, bob, carol]);
        assert_eq!(desk.conversation(chat).unwrap().locked, knows, "day {day}");
    }
}

#[test]
fn nobody_lets_in_a_device_we_removed() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    // Removed while it was off. It asks all the same.
    let id = |name: &str| phone.devices().unwrap().into_iter().find(|d| d.name == name).unwrap().device_id;
    phone.remove_device(&id("alice-laptop")).unwrap();
    let others = [phone, &tablet, bob, carol];
    settle(&others);
    let before = epoch(phone, group);
    for _ in 0..3 {
        let _ = laptop.sync(0);
    }
    assert_eq!(notes(&net, "alice-laptop").len(), 1);
    pass(&others, DAY);
    assert_eq!(epoch(phone, group), before);
    assert_eq!(stands(laptop, group), "comes back");
}

/// Our devices' own group may not have heard yet that one was removed. The
/// server is told first.
#[test]
fn nobody_lets_in_a_device_the_server_doesnt_list() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    let server = Connection::open(&net.server_db).unwrap();
    assert_eq!(server.execute("DELETE FROM devices WHERE name = 'alice-laptop'", []).unwrap(), 1);
    for _ in 0..3 {
        let _ = laptop.sync(0);
    }
    assert_eq!(notes(&net, "alice-laptop").len(), 1);
    let before = epoch(phone, group);
    settle(&[phone, &tablet, bob, carol]);
    assert_eq!((stands(laptop, group), epoch(phone, group)), ("comes back", before));
}

#[test]
fn someone_with_one_device_asks_nobody() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    alice.rename_group(&group, "Goa").unwrap();
    settle(&[&alice, &bob]);
    forget(&net);
    settle(&[&carol]);
    assert_eq!(stands(&carol, &group), "behind");
    assert!(last_notices(&carol, &group, 1)[0].contains("missed changes to this group"));
    pass(&[&carol], 3 * DAY);
    let server = Connection::open(&net.server_db).unwrap();
    let posts: i64 = server.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap();
    assert_eq!(posts, 0);
}

/// On which of the next days it asks, with nobody there to hear it.
fn asks_on(net: &Net, client: &Client, name: &str, days: i64) -> Vec<i64> {
    let (mut asked, mut last) = (Vec::new(), 0);
    for day in 0..days {
        client.sync(0).unwrap();
        client.sync(0).unwrap();
        let said_at = state(net, name)["said_at_ms"].as_i64().unwrap();
        if said_at != last {
            asked.push(day);
        }
        last = said_at;
        client.skip_time(DAY + 1000);
    }
    asked
}

/// It asks again now and then, until another is on.
#[test]
fn a_device_asks_again_until_it_is_heard() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    assert_eq!(asks_on(&net, laptop, "alice-laptop", 60), [0, 1, 3, 7, 14, 21, 28, 35, 42, 49, 56]);
    // It holds on to what it could still be let in with, and nothing older.
    let made = state(&net, "alice-laptop")["made"].as_array().unwrap().clone();
    assert_eq!(
        made.iter().map(|made| made["keys"].is_null()).collect::<Vec<_>>(),
        [[true; 4].as_slice(), &[false; 7]].concat()
    );
    // The latest is all they need.
    let before = epoch(phone, group);
    let everyone = [phone, laptop, &tablet, bob, carol];
    for client in [phone, &tablet, bob, carol] {
        client.skip_time(60 * DAY);
    }
    settle(&everyone);
    assert_eq!((stands(laptop, group), epoch(phone, group)), ("in", before + 1));
}

/// It was linked, and then off for so long that every invitation is gone, the
/// one to our own devices' group as well.
#[test]
fn a_device_that_was_off_since_it_was_linked_comes_in() {
    for with_history in [true, false] {
        let net = Net::new();
        let two = Two::new(&net);
        let Two { phone, laptop, bob, carol, group, chat } = &two;
        let desk = net.link(phone, "alice-desk", with_history);
        settle(&two.everyone());
        forget(&net);
        pass(&two.everyone(), 31 * DAY);
        desk.skip_time(31 * DAY);
        // It can't know whether it's missing from any chat, and doesn't ask
        // about that for ever.
        assert_eq!(asks_on(&net, &desk, "alice-desk", 30), [0, 1, 3, 7, 14]);
        let out = if with_history { "ended" } else { "unknown" };
        assert_eq!([stands(&desk, group), stands(&desk, chat)], [out, out]);

        let everyone = [phone, laptop, &desk, bob, carol];
        for client in two.everyone() {
            client.skip_time(30 * DAY);
        }
        settle(&everyone);
        assert_eq!([stands(&desk, group), stands(&desk, chat)], ["in", "in"]);
        desk.set_locked(chat, true).unwrap();
        desk.send_text(group, "at last", None).unwrap();
        settle(&everyone);
        assert!(phone.conversation(chat).unwrap().locked);
        assert_eq!(said(bob, group).last().unwrap(), "at last");
    }
}

/// The others let it in, but one of the invitations is no good. It says which
/// places it asked for, so it needn't ask twice for the same.
#[test]
fn an_invitation_that_was_spoilt_is_sent_again_the_next_time() {
    // It was in the chat, or knows of it only from the others.
    for was_in_it in [true, false] {
        let net = Net::new();
        let two = Two::new(&net);
        let Two { phone, laptop, bob, carol, group, chat } = &two;
        let (other, name) = if was_in_it {
            (two.laptop_away(&net), "alice-laptop")
        } else {
            (net.link(phone, "alice-desk", true), "alice-desk")
        };
        let (away, others) = if was_in_it { (laptop, [phone, &other, bob, carol]) } else { (&other, two.everyone()) };
        settle(&others);
        forget(&net);
        pass(&others, 31 * DAY);
        away.skip_time(31 * DAY);
        settle(&[away]);
        settle(&others);
        let sent = invitations(&net, name);
        assert_eq!(sent.len(), 3, "our own group, and two chats");
        spoil_invitations(&net, name, &sent[2..]);
        settle(&[away]);
        let is_in = || [group, chat].iter().filter(|id| stands(away, id) == "in").count();
        assert_eq!(is_in(), 1);
        for client in others.into_iter().chain([away]) {
            client.skip_time(DAY + 1000);
        }
        settle(&[away]);
        settle(&others);
        settle(&[away]);
        assert_eq!(is_in(), 2);
    }
}

/// Its clock was three weeks ahead when it asked.
#[test]
fn a_device_whose_clock_was_wrong_is_heard_again() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    laptop.skip_time(21 * DAY);
    settle(&[laptop]);
    let others = [phone, &tablet, bob, carol];
    settle(&others);
    spoil_invitations(&net, "alice-laptop", &invitations(&net, "alice-laptop"));
    laptop.skip_time(-21 * DAY);
    settle(&[laptop]);
    assert_eq!((stands(laptop, group), notes(&net, "alice-laptop").len()), ("comes back", 2));
    settle(&others);
    settle(&[laptop]);
    assert_eq!(stands(laptop, group), "in");
}

/// Its invitation is on its way while it asks about something else.
#[test]
fn a_chat_that_just_started_is_left_alone() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    let theirs = carol.start_direct_chat("alice").unwrap();
    let before = epoch(carol, &theirs);
    let everyone = [phone, &tablet, laptop, bob, carol];
    settle(&everyone);
    settle(&everyone);
    assert_eq!([stands(laptop, group), stands(laptop, &theirs)], ["in", "in"]);
    assert_eq!(epoch(carol, &theirs), before);
}

/// It changed something itself, and never heard whether that got through. The
/// others have it at a place it doesn't know of, so they wait a little.
#[test]
fn a_device_comes_back_from_a_change_of_its_own() {
    let net = Net::new();
    let two = Two::new(&net);
    two.laptop.inject_fault(Some("commit-accepted"));
    assert!(two.laptop.rename_group(&two.group, "Goa").is_err() || two.laptop.sync(0).is_err());
    let Two { phone, laptop, bob, carol, group, .. } = two;
    drop(laptop);
    settle(&[&phone, &bob, &carol]);
    assert_eq!(phone.conversation(&group).unwrap().title, "Goa");
    let tablet = net.link(&phone, "alice-tablet", true);
    settle(&[&phone, &tablet, &bob, &carol]);
    forget(&net);
    let laptop = net.open("alice-laptop");
    settle(&[&laptop]);
    assert_eq!(stands(&laptop, &group), "comes back");
    let everyone = [&phone, &tablet, &bob, &carol, &laptop];
    settle(&everyone);
    pass(&everyone, DAY);
    assert_eq!((stands(&laptop, &group), laptop.conversation(&group).unwrap().title), ("in", "Goa".into()));
}

/// Two of our devices hear it at the same time.
#[test]
fn only_one_of_the_others_lets_it_in() {
    let net = Net::new();
    let two = Two::new(&net);
    let tablet = two.laptop_away(&net);
    let Two { phone, laptop, bob, carol, group, chat } = two;
    settle(&[&laptop]);
    let before = [epoch(&phone, &group), epoch(&phone, &chat)];
    // The phone is about to, and is held up.
    phone.inject_fault(Some("commit-created"));
    assert!(phone.sync(0).is_err());
    drop(phone);
    settle(&[&tablet, &bob, &carol]);
    let phone = net.open("alice");
    settle(&[&phone, &tablet, &laptop, &bob, &carol]);
    for (id, before) in [(&group, before[0]), (&chat, before[1])] {
        assert_eq!((stands(&laptop, id), epoch(&phone, id)), ("in", before + 1));
    }
}

/// Two of them at once, and a third that's on.
#[test]
fn two_devices_come_back_together() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    let tablet = net.link(phone, "alice-tablet", true);
    settle(&[phone, laptop, &tablet, bob, carol]);
    let mac = net.link(bob, "bob-mac", true);
    bob.rename_group(group, "Goa").unwrap();
    tablet.set_locked(chat, true).unwrap();
    tablet.set_blocked("carol", true).unwrap();
    net.link(&tablet, "alice-desk", true);
    settle(&[&tablet, bob, &mac, carol]);
    forget(&net);
    settle(&[phone, laptop]);
    // Neither can help the other.
    for client in [phone, laptop] {
        assert_eq!([stands(client, group), stands(client, chat)], ["comes back", "comes back"]);
    }
    let everyone = [phone, laptop, &tablet, bob, &mac, carol];
    settle(&everyone);
    for client in [phone, laptop] {
        assert_eq!([stands(client, group), stands(client, chat)], ["in", "in"]);
        // Each goes by what the tablet says, not by the other.
        assert!(client.conversation(chat).unwrap().locked);
        assert_eq!(client.blocked_users().unwrap(), ["carol"]);
    }
    phone.send_text(group, "we're back", None).unwrap();
    settle(&everyone);
    assert!(everyone.iter().all(|client| said(client, group).contains(&"we're back".to_string())));
}

/// The person can't wait and starts the chat again, just as another device
/// lets this one back into the old one.
#[test]
fn starting_again_wins_over_coming_back() {
    for let_in_first in [true, false] {
        let net = Net::new();
        let two = Two::new(&net);
        let Two { phone, laptop, bob, carol, chat, .. } = &two;
        let tablet = two.laptop_away(&net);
        settle(&[laptop]);
        if let_in_first {
            // The laptop doesn't look before it starts the chat over.
            let before = epoch(phone, chat);
            settle(&[phone, &tablet, bob]);
            assert_eq!(epoch(bob, chat), before + 1);
        }
        let fresh = laptop.start_over(chat).unwrap();
        let everyone = [phone, laptop, &tablet, bob, carol];
        settle(&everyone);
        settle(&everyone);
        laptop.send_text(&fresh, "here", None).unwrap();
        bob.send_text(&fresh, "there", None).unwrap();
        settle(&everyone);
        for client in [phone, laptop, &tablet, bob] {
            assert_eq!((stands(client, &fresh), directs(client)), ("in", vec![fresh.clone()]));
            assert_eq!(said(client, &fresh)[..1], ["just us"]);
            assert!(said(client, &fresh).ends_with(&["here".into(), "there".into()]), "{:?}", said(client, &fresh));
        }
    }
}

/// Another of our devices may hear only now that one had fallen behind, which
/// is fine again.
#[test]
fn a_device_that_is_fine_loses_nothing_by_a_new_place() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    let (notices, before) = (system_lines(laptop, group), epoch(phone, group));

    let id = hex::decode(group).unwrap();
    let sql = "SELECT op FROM ops WHERE conversation_id = ?1 AND op LIKE '{\"LetBack\"%'";
    let op: String = net.db("alice").query_row(sql, [&id], |r| r.get(0)).unwrap();
    let mut op: serde_json::Value = serde_json::from_str(&op).unwrap();
    op["LetBack"]["place"] = state(&net, "alice-laptop")["made"][0]["place"].clone();
    net.db("alice-tablet")
        .execute(
            "INSERT INTO ops (conversation_id, op, state, created_at) VALUES (?1, ?2, 1, 0)",
            params![id, op.to_string()],
        )
        .unwrap();
    bob.send_text(group, "one", None).unwrap();
    tablet.sync(0).unwrap();
    settle(&[bob]);
    bob.send_text(group, "two", None).unwrap();
    settle(&everyone);
    assert_eq!(epoch(laptop, group), before + 1);
    assert_eq!(system_lines(laptop, group), notices);
    assert!(said(laptop, group).ends_with(&["one".into(), "two".into()]), "{:?}", said(laptop, group));
    laptop.send_text(group, "three", None).unwrap();
    settle(&everyone);
    assert!(everyone.iter().all(|client| said(client, group).last().unwrap() == "three"));
}

#[test]
fn a_note_counts_once() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    let before = epoch(phone, group);
    // Whoever has it, the server too, sends it again.
    let again = PostMessage {
        client_msg_id: vec![9; 16],
        kind: MessageKind::Application,
        prev_commit_seq: None,
        payload: notes(&net, "alice-laptop").remove(0),
        wake: Vec::new(),
        ring: false,
    };
    let inbox = messenger_protocol::b64::encode(mailbox(&net, "alice-laptop"));
    let url = format!("{}/v1/mailboxes/{inbox}/messages", net.url);
    let posted = ureq::post(url).header("content-type", "application/json").send(serde_json::to_vec(&again).unwrap());
    assert_eq!(posted.unwrap().status(), 200);
    settle(&everyone);
    assert_eq!(notes(&net, "alice-laptop").len(), 2);
    assert_eq!((epoch(phone, group), epoch(laptop, group)), (before, before));
}

/// Someone else gave the laptop a new place meanwhile, which it can't know:
/// the phone waits a little for that invitation to get there.
#[test]
fn a_device_whose_person_was_taken_out_and_added_again_comes_back() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let others = [phone, bob, carol];
    bob.remove_member(group, "alice").unwrap();
    settle(&others);
    carol.add_members(group, &["alice".into()]).unwrap();
    settle(&others);
    forget(&net);
    settle(&[laptop]);
    assert_eq!(stands(laptop, group), "comes back");
    let before = epoch(phone, group);
    settle(&two.everyone());
    assert_eq!((stands(laptop, group), epoch(phone, group)), ("comes back", before));
    pass(&two.everyone(), DAY);
    assert_eq!((stands(laptop, group), epoch(phone, group)), ("in", before + 1));
    laptop.send_text(group, "me too", None).unwrap();
    settle(&two.everyone());
    assert_eq!(said(bob, group).last().unwrap(), "me too");
}

/// An app from before chat rules can't be in a chat that has some.
#[test]
fn a_device_left_out_for_its_old_app_comes_in_once_updated() {
    let net = Net::with_rules();
    let ([alice, bob], group) = led_group(&net, ["alice", "bob"]);
    let laptop = net.open("alice-laptop");
    laptop.play_knowing_rules(false);
    let code = laptop.begin_link("Laptop").unwrap();
    alice.approve_link(&code, true).unwrap();
    assert!(laptop.finish_link().unwrap());
    let everyone = [&alice, &laptop, &bob];
    settle(&everyone);
    pass(&everyone, DAY);
    assert_eq!(notes(&net, "alice-laptop").len(), 1);
    assert_eq!(stands(&laptop, &group), "ended");
    assert!(stands(&alice, &group) == "in" && alice.chat_rules(&group).unwrap().must_update.is_empty());

    laptop.play_knowing_rules(true);
    settle(&everyone);
    assert_eq!(stands(&laptop, &group), "in");
    laptop.rename_group(&group, "Goa").unwrap();
    settle(&everyone);
    assert_eq!(bob.conversation(&group).unwrap().title, "Goa");
}

/// Whom it can wake, and what people say about themselves, is as good as if it
/// had been there all along.
#[test]
fn a_device_that_is_back_knows_the_others_again() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    bob.set_about("Bobby", "", "").unwrap();
    let dave = net.register("dave");
    phone.add_members(group, &["dave".into()]).unwrap();
    settle(&[phone, laptop, bob, carol, &dave]);
    net.woken();
    laptop.send_text(group, "hello", None).unwrap();
    assert_eq!(net.woken(), [["alice", "bob", "carol", "dave"]]);
    phone.remove_member(group, "dave").unwrap();
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    // The others say so again only when they're next on: what it had stays,
    // but for Dave's, who has gone meanwhile.
    settle(&[phone]);
    laptop.sync(0).unwrap();
    assert_eq!(stands(laptop, group), "in");
    net.woken();
    laptop.send_text(group, "it's me", None).unwrap();
    assert_eq!(net.woken(), [["alice", "bob", "carol"]]);
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    assert_eq!(shown(laptop, "bob"), "Bobby");

    // And a safety number that isn't the one it knew is noticed.
    assert_eq!(laptop.conversation(chat).unwrap().safety_changed_ms, None);
    let mac = net.link(bob, "bob-mac", true);
    let others = [phone, &tablet, bob, &mac, carol];
    settle(&others);
    forget(&net);
    settle(&[laptop]);
    net.db("alice-laptop")
        .execute("UPDATE conversations SET peer_key = X'0102' WHERE id = ?1", [hex::decode(chat).unwrap()])
        .unwrap();
    settle(&[phone, laptop]);
    assert_eq!(stands(laptop, chat), "in");
    assert!(laptop.conversation(chat).unwrap().safety_changed_ms.is_some());
    assert!(system_lines(laptop, chat).contains(&"Your safety number with Bobby changed".to_string()));
}

/// The device that approves a new one has fallen behind itself.
#[test]
fn a_new_device_gets_in_where_the_one_that_approved_it_is_let_back() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    // Everything changes while the laptop is off, also who our devices are.
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    let desk = net.link(laptop, "alice-desk", true);
    settle(&[laptop, &desk]);
    for id in [group, chat] {
        assert_eq!((stands(laptop, id), stands(&desk, id)), ("comes back", "ended"));
    }
    let everyone = [phone, laptop, &tablet, &desk, bob, carol];
    settle(&everyone);
    settle(&everyone);
    for client in [laptop, &desk] {
        assert_eq!([stands(client, group), stands(client, chat)], ["in", "in"]);
    }
    desk.set_locked(chat, true).unwrap();
    desk.send_text(group, "from my desk", None).unwrap();
    settle(&everyone);
    for client in [phone, laptop, &tablet, &desk] {
        assert!(client.conversation(chat).unwrap().locked);
        assert_eq!(said(client, group).last().unwrap(), "from my desk");
    }
}

/// None of our other devices is left, so nobody lets it back in.
#[test]
fn the_only_device_left_doesnt_wait_for_the_others() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, .. } = &two;
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    assert_eq!(stands(laptop, group), "comes back");
    for device in laptop.devices().unwrap().into_iter().filter(|d| !d.this_device) {
        laptop.remove_device(&device.device_id).unwrap();
    }
    assert_eq!(stands(laptop, group), "behind");
    drop(tablet);

    // The next one we link starts afresh with it.
    let desk = net.link(laptop, "alice-desk", true);
    let theirs = bob.start_direct_chat("carol").unwrap();
    let ours = laptop.start_direct_chat("carol").unwrap();
    settle(&[laptop, &desk, bob, carol]);
    assert_eq!((stands(&desk, &ours), stands(&desk, &theirs)), ("in", "unknown"));
    desk.set_locked(&ours, true).unwrap();
    settle(&[&desk, laptop]);
    assert!(laptop.conversation(&ours).unwrap().locked);
    let _ = phone;
}

/// The others signed out while the laptop was off, which only the server can
/// tell it.
#[test]
fn a_device_whose_others_have_signed_out_is_on_its_own() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    let tablet = two.laptop_away(&net);
    phone.remove_from_device().unwrap();
    settle(&[&tablet, bob, carol]);
    tablet.remove_from_device().unwrap();
    settle(&[bob, carol]);
    forget(&net);
    settle(&[laptop]);
    assert_eq!([stands(laptop, group), stands(laptop, chat)], ["behind", "behind"]);
    assert!(notes(&net, "alice-laptop").is_empty());

    // What anyone does who has one device.
    let fresh = laptop.start_over(chat).unwrap();
    laptop.send_text(&fresh, "it's just me now", None).unwrap();
    settle(&[laptop, bob]);
    assert_eq!(said(bob, &fresh).last().unwrap(), "it's just me now");
    let desk = net.link(laptop, "alice-desk", true);
    settle(&[laptop, &desk, bob]);
    desk.set_locked(&fresh, true).unwrap();
    settle(&[&desk, laptop]);
    assert!(laptop.conversation(&fresh).unwrap().locked);
}

/// The same, but the next one was linked before the others were removed.
#[test]
fn two_devices_that_are_left_go_on_together() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { laptop, carol, .. } = &two;
    let _tablet = two.laptop_away(&net);
    settle(&[laptop]);
    let desk = net.link(laptop, "alice-desk", true);
    settle(&[laptop, &desk]);
    let ours = laptop.start_direct_chat("carol").unwrap();
    settle(&[laptop, &desk, carol]);
    // Our devices' own group is the others', so nothing is told yet.
    assert_eq!(stands(&desk, &ours), "in");
    desk.set_locked(&ours, true).unwrap();
    settle(&[&desk, laptop]);
    assert!(!laptop.conversation(&ours).unwrap().locked);

    for name in ["alice-phone", "alice-tablet"] {
        let devices = laptop.devices().unwrap();
        let going = devices.iter().find(|d| d.name == name || (name == "alice-phone" && d.name.is_empty()));
        laptop.remove_device(&going.unwrap().device_id).unwrap();
    }
    settle(&[laptop, &desk]);
    settle(&[laptop, &desk]);
    assert!(laptop.conversation(&ours).unwrap().locked);
    laptop.set_archived(&ours, true).unwrap();
    settle(&[laptop, &desk]);
    assert!(desk.conversation(&ours).unwrap().archived);
}

/// Whoever removes a device may not be able to take it out of every chat.
#[test]
fn a_removed_device_is_taken_out_of_every_chat() {
    for comes_back in [true, false] {
        let net = Net::new();
        let two = Two::new(&net);
        let Two { phone, laptop, bob, carol, group, chat } = &two;
        let tablet = net.link(phone, "alice-tablet", true);
        settle(&[phone, laptop, &tablet, bob, carol]);
        // The laptop misses a change to the group, and only to that.
        carol.rename_group(group, "Goa").unwrap();
        settle(&[phone, &tablet, bob, carol]);
        forget(&net);
        settle(&[laptop]);
        assert_eq!([stands(laptop, group), stands(laptop, chat)], ["comes back", "in"]);
        let id = laptop.devices().unwrap().into_iter().find(|d| d.name == "alice-tablet").unwrap().device_id;
        laptop.remove_device(&id).unwrap();
        // However often it looks before the others are on.
        for _ in 0..3 {
            settle(&[laptop]);
        }
        // The tablet itself never learns that it's gone from a chat.
        let has_tablet = |id: &str| -> bool {
            let before = said(&tablet, id).len();
            bob.send_text(id, "psst", None).unwrap();
            settle(&[bob]);
            let _ = tablet.sync(0);
            said(&tablet, id).len() > before
        };
        settle(&[phone, bob, carol]);
        assert!(!has_tablet(chat));
        if comes_back {
            settle(&[laptop, phone, bob, carol]);
        } else {
            // It's off for good: another of ours sees to it a little later.
            assert!(has_tablet(group));
            pass(&[phone, bob, carol], 20 * MINUTE);
        }
        assert!(!has_tablet(group));
    }
}

/// Someone asked to leave a chat and then was away.
#[test]
fn a_leave_asked_for_goes_on_once_the_device_is_back() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    at_once(&net, || laptop.leave_conversation(group).unwrap());
    let tablet = two.laptop_away(&net);
    // However often it looks before the others are on.
    for _ in 0..4 {
        settle(&[laptop]);
    }
    assert_eq!(stands(laptop, chat), "comes back");
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    settle(&everyone);
    for client in [phone, laptop, &tablet] {
        assert_eq!([stands(client, group), stands(client, chat)], ["ended", "in"]);
    }
    assert_eq!(last_notices(bob, group, 1), ["alice left"]);
}

/// Deleting a chat is leaving it, with all our devices. This one can do that
/// only once it's back in it.
#[test]
fn a_chat_deleted_while_behind_is_left_once_the_device_is_back() {
    for the_others_left in [false, true] {
        let net = Net::new();
        let two = Two::new(&net);
        let Two { phone, laptop, bob, carol, group, chat } = &two;
        let tablet = two.laptop_away(&net);
        settle(&[laptop]);
        for id in [group, chat] {
            laptop.delete_conversation(id).unwrap();
            assert!(laptop.messages(id, 50).unwrap().is_empty());
        }
        assert!(laptop.conversations().unwrap().is_empty());
        if the_others_left {
            // Then nobody can let it in, and it doesn't ask for ever.
            phone.leave_conversation(group).unwrap();
            phone.leave_conversation(chat).unwrap();
            settle(&[phone, &tablet, bob, carol]);
            settle(&[phone, laptop]);
            settle(&[phone, laptop]);
            assert!(asks_on(&net, laptop, "alice-laptop", 60).last().is_none_or(|day| *day <= 14));
        }
        let everyone = [phone, laptop, &tablet, bob, carol];
        settle(&everyone);
        settle(&everyone);
        assert!(laptop.conversations().unwrap().is_empty());
        for client in [phone, &tablet] {
            assert_eq!([stands(client, group), stands(client, chat)], ["ended", "ended"]);
        }
        assert_eq!(last_notices(bob, group, 1), ["alice left"]);
        if !the_others_left {
            assert_eq!([stands(laptop, group), stands(laptop, chat)], ["unknown", "unknown"]);
        }
    }
}

/// Nor does she have to wait for any of that to write to Bob again.
#[test]
fn a_chat_deleted_while_behind_can_be_started_again() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, chat, .. } = &two;
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    laptop.delete_conversation(chat).unwrap();
    settle(&[laptop]);
    let again = laptop.start_direct_chat("bob").unwrap();
    laptop.send_text(&again, "One more thing", None).unwrap();
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    settle(&everyone);
    for client in [phone, laptop, &tablet, bob] {
        assert_eq!(directs(client), std::slice::from_ref(&again));
        assert_eq!(said(client, &again).last().unwrap(), "One more thing");
    }
    assert_eq!(said(laptop, &again).len(), 1);
}

/// Bob starts the chat again before the laptop is back in it.
#[test]
fn a_chat_the_other_person_starts_again_takes_the_old_one_along() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, chat, .. } = &two;
    let tablet = net.link(phone, "alice-tablet", true);
    settle(&[phone, &tablet, carol]);
    forget(&net);
    settle(&[laptop, bob]);
    assert_eq!([stands(laptop, chat), stands(bob, chat)], ["comes back", "behind"]);
    let fresh = bob.start_over(chat).unwrap();
    bob.send_text(&fresh, "again", None).unwrap();
    settle(&[laptop, bob]);
    assert_eq!((stands(laptop, &fresh), said(laptop, &fresh)), ("in", vec!["just us".into(), "again".into()]));
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    pass(&everyone, 2 * DAY);
    laptop.send_text(&fresh, "yes", None).unwrap();
    settle(&everyone);
    for client in [phone, laptop, &tablet, bob] {
        assert_eq!(directs(client), std::slice::from_ref(&fresh));
        assert_eq!(said(client, &fresh)[..1], ["just us"]);
        assert!(said(client, &fresh).ends_with(&["again".into(), "yes".into()]));
    }
}

/// The chat was started again twice while the laptop was off, so it never
/// heard of the one in between. The old one can't take the live one's place.
#[test]
fn a_chat_that_was_started_again_twice_goes_on() {
    // Which chat stays mustn't hang on the ids, which are random: this goes on
    // until the old chat has the smaller one.
    loop {
        let net = Net::new();
        let two = Two::new(&net);
        let Two { phone, laptop, bob, carol, chat, .. } = &two;
        let mut current = chat.clone();
        for round in ["first", "second"] {
            let tablet = net.link(phone, &format!("alice-{round}"), true);
            settle(&[phone, &tablet, carol]);
            forget(&net);
            settle(&[bob]);
            current = bob.start_over(&current).unwrap();
            bob.send_text(&current, round, None).unwrap();
            settle(&[phone, &tablet, bob, carol]);
            phone.remove_device(&own_id(&tablet)).unwrap();
            settle(&[phone, bob, carol]);
        }
        forget(&net);
        let everyone = two.everyone();
        settle(&[laptop]);
        assert_eq!(stands(laptop, chat), "comes back");
        settle(&everyone);
        pass(&everyone, 2 * DAY);
        laptop.send_text(&current, "I'm here", None).unwrap();
        settle(&everyone);
        for client in [phone, laptop, bob] {
            assert_eq!(directs(client), [current.clone()]);
            assert_eq!(said(client, &current)[..1], ["just us"]);
            assert!(said(client, &current).ends_with(&["I'm here".into()]));
        }
        if *chat < current {
            return;
        }
    }
}

/// What's pinned, what a group is about, who may do what and how long
/// messages stay changed while the laptop was off.
#[test]
fn a_device_that_is_back_goes_by_the_chats_rules_of_now() {
    let net = Net::with_rules();
    let ([phone, bob, carol], group) = led_group(&net, ["alice", "bob", "carol"]);
    let laptop = net.link(&phone, "alice-laptop", true);
    settle(&[&phone, &laptop, &bob, &carol]);
    let plan = bob.send_text(&group, "The plan", None).unwrap();
    let old = bob.send_text(&group, "Old news", None).unwrap();
    settle(&[&phone, &laptop, &bob, &carol]);
    phone.pin_message(&group, &old).unwrap();
    settle(&[&phone, &laptop, &bob, &carol]);
    assert_eq!(pins(&laptop, &group), [("bob".into(), "Old news".into(), true)]);

    let new = bob.send_text(&group, "The new plan", None).unwrap();
    settle(&[&phone, &bob, &carol]);
    phone.unpin_message(&group, &old).unwrap();
    phone.pin_message(&group, &plan).unwrap();
    phone.pin_message(&group, &new).unwrap();
    phone.set_description(&group, "Goa in *May*").unwrap();
    phone.set_permission(&group, Permission::Post, true).unwrap();
    phone.set_admin(&group, "bob", true).unwrap();
    phone.set_message_timer(&group, (WEEK / 1000) as u32).unwrap();
    settle(&[&phone, &bob, &carol]);
    forget(&net);
    settle(&[&laptop]);
    assert_eq!(stands(&laptop, &group), "comes back");
    let everyone = [&phone, &laptop, &bob, &carol];
    settle(&everyone);

    let rules = |client: &Client| client.chat_rules(&group).unwrap();
    assert_eq!((rules(&laptop), stands(&laptop, &group)), (rules(&phone), "in"));
    assert_eq!(rules(&laptop).description, "Goa in *May*");
    // It has the one message itself, of the other how it begins.
    let both = |here| [("bob".into(), "The new plan".into(), here), ("bob".into(), "The plan".into(), true)];
    assert_eq!(pins(&laptop, &group), both(false));
    assert_eq!(pins(&phone, &group), both(true));
    let shown = |id| message(&laptop, &group, id);
    assert_eq!([&plan, &old].map(|id| shown(id).pinned), [true, false]);
    not_allowed(carol.send_text(&group, "hello?", None));
    // From here on, messages disappear for it as well. The ones from before
    // had no timer.
    let last = laptop.send_text(&group, "See you there", None).unwrap();
    settle(&everyone);
    assert!(shown(&last).disappears_at_ms.is_some() && shown(&plan).disappears_at_ms.is_none());
    pass(&everyone, WEEK + DAY);
    for (client, left) in
        [(&laptop, vec!["The plan", "Old news"]), (&bob, vec!["The plan", "Old news", "The new plan"])]
    {
        assert_eq!(said(client, &group), left);
    }
}

/// What was read on the phone meanwhile isn't unread on the laptop for ever.
#[test]
fn a_device_that_is_back_knows_what_was_read() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    for client in [phone, laptop] {
        read(&[client], group);
        read(&[client], chat);
    }
    settle(&two.everyone());
    let with_carol = carol.start_direct_chat("alice").unwrap();
    for (client, id) in [(bob, group), (bob, chat), (carol, &with_carol)] {
        client.send_text(id, "one", None).unwrap();
        client.send_text(id, "two", None).unwrap();
    }
    settle(&two.everyone());
    let unread = |client: &Client| [group, chat, &with_carol].map(|id| client.conversation(id).unwrap().unread);
    assert_eq!((unread(phone), unread(laptop)), ([2, 2, 2], [2, 2, 2]));

    // The phone reads the group, and all of the chat with Carol but for what
    // she says next. Nobody reads what Bob wrote.
    read(&[phone], group);
    read(&[phone], &with_carol);
    let tablet = two.laptop_away(&net);
    carol.send_text(&with_carol, "three", None).unwrap();
    settle(&[phone, &tablet, bob, carol]);
    forget(&net);
    settle(&[laptop]);
    assert_eq!(unread(laptop), [2, 2, 2]);
    // The phone lets it in, and tells it how far each was read when it asks.
    settle(&[phone]);
    laptop.sync(0).unwrap();
    assert_eq!((stands(laptop, chat), unread(laptop)), ("in", [2, 2, 2]));
    settle(&[phone, laptop, &tablet, bob, carol]);
    assert_eq!((unread(phone), unread(laptop)), ([1, 3, 1], [0, 2, 0]));

    // A chat that's put aside as unread stays so.
    phone.mark_unread(group).unwrap();
    settle(&[phone, &tablet, bob, carol]);
    let another = net.link(phone, "alice-another", true);
    settle(&[phone, &tablet, &another, bob, carol]);
    forget(&net);
    settle(&[laptop]);
    settle(&[phone, laptop, &tablet, &another, bob, carol]);
    assert!(laptop.conversation(group).unwrap().marked_unread);
    bob.send_text(group, "four", None).unwrap();
    settle(&[phone, laptop, &tablet, &another, bob, carol]);
    assert_eq!((unread(laptop)[0], laptop.conversation(group).unwrap().badge), (1, 1));
}

/// Bob had to start the chat again, and nobody has read what he wrote before
/// that. It's in the new chat, and where it was in the old one says nothing.
#[test]
fn what_was_unread_before_a_restart_stays_unread() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    for client in [phone, laptop] {
        read(&[client], chat);
    }
    bob.send_text(chat, "one", None).unwrap();
    settle(&two.everyone());
    let tablet = net.link(phone, "alice-tablet", true);
    settle(&[phone, laptop, &tablet, carol]);
    forget(&net);
    settle(&[bob]);
    let fresh = bob.start_over(chat).unwrap();
    bob.send_text(&fresh, "two", None).unwrap();
    let everyone = [phone, laptop, &tablet, bob, carol];
    settle(&everyone);
    let unread = |client: &Client| client.conversation(&fresh).unwrap().unread;
    assert_eq!([unread(phone), unread(laptop)], [2, 2]);
    // The laptop misses something the phone told it, and asks for all of it.
    phone.set_archived(group, true).unwrap();
    settle(&[phone]);
    forget(&net);
    settle(&everyone);
    settle(&everyone);
    assert!(laptop.conversation(group).unwrap().archived);
    assert_eq!([unread(phone), unread(laptop)], [2, 2]);
}

/// The person turned vanish mode off again meanwhile.
#[test]
fn a_device_that_is_back_knows_whether_messages_vanish() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, chat, .. } = &two;
    phone.set_vanish_mode(chat, true).unwrap();
    settle(&two.everyone());
    assert!(laptop.conversation(chat).unwrap().vanish_mode);
    phone.set_vanish_mode(chat, false).unwrap();
    let tablet = two.laptop_away(&net);
    settle(&[laptop]);
    settle(&[phone, laptop, &tablet, bob, carol]);
    assert_eq!((stands(laptop, chat), laptop.conversation(chat).unwrap().vanish_mode), ("in", false));
}

/// Only messages were gone, among them what our other devices told it.
#[test]
fn a_device_that_missed_only_messages_asks_what_it_missed() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    phone.set_locked(chat, true).unwrap();
    phone.set_blocked("carol", true).unwrap();
    phone.mute_conversation(group, Some(MUTED_FOREVER)).unwrap();
    settle(&[phone, bob, carol]);
    forget(&net);
    settle(&[laptop]);
    assert!(!laptop.conversation(chat).unwrap().locked);
    laptop.set_pinned(group, true).unwrap();
    let before = [epoch(phone, group), epoch(phone, chat)];
    settle(&two.everyone());
    assert_eq!((stands(laptop, chat), [epoch(laptop, group), epoch(laptop, chat)]), ("in", before));
    for client in [phone, laptop] {
        assert!(client.conversation(chat).unwrap().locked);
        assert_eq!(client.blocked_users().unwrap(), ["carol"]);
        let group = client.conversation(group).unwrap();
        assert_eq!((group.pinned, group.muted_until_ms), (true, None));
    }
}

/// A device without our earlier messages still knows which chats are locked.
#[test]
fn a_device_linked_without_history_knows_what_we_do_with_chats() {
    let net = Net::new();
    let two = Two::new(&net);
    let Two { phone, laptop, bob, carol, group, chat } = &two;
    phone.set_locked(chat, true).unwrap();
    phone.set_archived(group, true).unwrap();
    phone.set_blocked("carol", true).unwrap();
    settle(&two.everyone());
    let desk = net.link(phone, "alice-desk", false);
    settle(&[phone, &desk, laptop, bob, carol]);
    assert!(desk.conversation(chat).unwrap().locked && desk.conversation(group).unwrap().archived);
    assert_eq!(desk.blocked_users().unwrap(), ["carol"]);
}

/// What happened in a chat while a phone was off is read before an invitation
/// to it, however much that is.
#[test]
fn someone_taken_out_and_added_again_while_off_is_in() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    for count in [0, 1, 230] {
        for n in 0..count {
            alice.send_text(&group, &format!("{n} of {count}"), None).unwrap();
        }
        alice.rename_group(&group, &format!("After {count}")).unwrap();
        settle(&[&alice, &bob]);
        alice.remove_member(&group, "carol").unwrap();
        settle(&[&alice, &bob]);
        bob.add_members(&group, &["carol".into()]).unwrap();
        settle(&[&alice, &bob]);
        bob.send_text(&group, "there she is", None).unwrap();
        settle(&[&alice, &bob]);
        settle(&[&carol]);
        assert_eq!(stands(&carol, &group), "in");
        assert_eq!(last_notices(&carol, &group, 2), ["alice removed you", "bob added you again"]);
        assert_eq!(said(&carol, &group).last().unwrap(), "there she is");
        let missed = carol.messages(&group, 500).unwrap();
        assert_eq!(missed.iter().filter(|m| m.text.ends_with(&format!("of {count}"))).count(), count);
        carol.send_text(&group, "here I am", None).unwrap();
        settle(&[&carol, &alice, &bob]);
        assert_eq!(said(&alice, &group).last().unwrap(), "here I am");
    }
}
