//! A group's rules: who leads it, and what's left to them.

use super::*;

const ADD: &str = "only admins can add people to this chat";
const REMOVE: &str = "only admins can take people out of this chat";
pub(crate) const EDIT: &str = "only admins can change this chat’s name, picture, pins and description";
pub(crate) const RULES: &str = "only admins can change this chat’s rules";
const POST: &str = "only admins can send messages in this chat";

/// What the rules say in a group that leaves nothing to admins.
pub(crate) fn open() -> RulesView {
    RulesView {
        may_lead: true,
        may_add: true,
        may_edit: true,
        may_post: true,
        may_mention_everyone: true,
        may_start_calls: true,
        ..Default::default()
    }
}

/// What a change of ours was refused with.
pub(crate) fn not_allowed<T: std::fmt::Debug>(result: messenger_core::Result<T>) -> String {
    match result.unwrap_err() {
        Error::NotAllowed(why) => why,
        other => panic!("{other:?}"),
    }
}

/// Runs `f` while nobody gets through to the server, so everything done in it
/// happens at the same time.
pub(crate) fn at_once(net: &Net, f: impl FnOnce()) {
    net.relay.down.store(true, Ordering::Relaxed);
    f();
    net.relay.down.store(false, Ordering::Relaxed);
}

/// The last notices in a group, without the marks around names.
pub(crate) fn last_notices(client: &Client, group: &str, count: usize) -> Vec<String> {
    let mut all = system_lines(client, group);
    all.split_off(all.len() - count)
}

/// A group in which only admins may add people and change how it looks. The
/// first of them leads it.
pub(crate) fn led_group<const N: usize>(net: &Net, names: [&str; N]) -> ([Client; N], String) {
    let (people, group) = net.group(names);
    for what in [Permission::Add, Permission::Edit] {
        people[0].set_permission(&group, what, true).unwrap();
    }
    settle(&people.each_ref());
    (people, group)
}

/// A group in which only its admin, the first of them, writes.
pub(crate) fn channel<const N: usize>(net: &Net, names: [&str; N]) -> ([Client; N], String) {
    let (people, group) = net.group(names);
    people[0].set_permission(&group, Permission::Post, true).unwrap();
    settle(&people.each_ref());
    (people, group)
}

/// Where someone is.
fn here() -> LocationFix {
    LocationFix {
        latitude: 12.9,
        longitude: 77.6,
        accuracy_m: 10.0,
        measured_at_ms: now_ms(),
        speed_mps: None,
        course_deg: None,
        battery_percent: None,
    }
}

/// What a thread shows, its first message included.
pub(crate) fn thread(client: &Client, group: &str, root: &str) -> Vec<String> {
    client.thread_messages(group, root, 100).unwrap().into_iter().map(|m| m.text).collect()
}

/// A reply in the thread under `root`.
pub(crate) fn under(root: &str) -> SendOptions<'_> {
    SendOptions::in_thread(root)
}

#[test]
fn a_group_is_led_by_its_admins() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    let everyone = [&alice, &laptop, &bob, &carol];
    settle(&everyone);
    // Until something is left to admins, everyone may do everything.
    for client in everyone {
        assert_eq!(client.chat_rules(&group).unwrap(), open());
    }

    // Whoever does that first leads the group from then on, on each of their
    // devices.
    alice.set_permission(&group, Permission::Add, true).unwrap();
    settle(&everyone);
    let admins = vec!["alice".to_string()];
    let led = RulesView { admins, only_admins_add: true, may_lead: false, may_add: false, ..open() };
    for client in [&alice, &laptop] {
        let leads = RulesView { may_lead: true, may_add: true, may_delete: true, ..led.clone() };
        assert_eq!(client.chat_rules(&group).unwrap(), leads);
    }
    for client in [&bob, &carol] {
        assert_eq!(client.chat_rules(&group).unwrap(), led);
        let members = client.members(&group).unwrap();
        assert_eq!(members.len(), 3);
        assert!(members.iter().all(|m| m.is_admin == (m.username == "alice")), "{members:?}");
    }
    assert_eq!(last_notices(&bob, &group, 2), ["alice became an admin", "alice let only admins add people"]);

    // What isn't allowed is refused before anything goes out.
    let dave = net.register("dave");
    assert_eq!(not_allowed(bob.add_members(&group, &["dave".into()])), ADD);
    assert_eq!(not_allowed(bob.remove_member(&group, "carol")), REMOVE);
    assert_eq!(not_allowed(bob.set_admin(&group, "bob", true)), RULES);
    assert_eq!(not_allowed(bob.set_permission(&group, Permission::Add, false)), RULES);
    bob.rename_group(&group, "Goa").unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(client.conversation(&group).unwrap().title, "Goa");
    }

    // An admin's laptop is as good as their phone.
    laptop.set_admin(&group, "bob", true).unwrap();
    laptop.set_permission(&group, Permission::Edit, true).unwrap();
    settle(&everyone);
    assert_eq!(not_allowed(carol.rename_group(&group, "Mine")), EDIT);
    assert_eq!(not_allowed(carol.set_group_look(&group, "blue", NewGroupPicture::Same)), EDIT);
    bob.set_group_look(&group, "blue", NewGroupPicture::Same).unwrap();
    bob.add_members(&group, &["dave".into()]).unwrap();
    let everyone = [&alice, &laptop, &bob, &carol, &dave];
    settle(&everyone);
    // Someone new knows the rules from the start, and so does a new device.
    let phone2 = net.link(&carol, "carol-laptop", true);
    settle(&[&alice, &laptop, &bob, &carol, &dave, &phone2]);
    for client in [&carol, &dave, &phone2] {
        let rules = client.chat_rules(&group).unwrap();
        assert_eq!(rules.admins, ["alice", "bob"]);
        assert!(!rules.may_lead && !rules.may_add && !rules.may_edit, "{rules:?}");
        assert_eq!(client.conversation(&group).unwrap().colour, "blue");
    }
    // They all still hear each other.
    for (n, client) in [&alice, &laptop, &bob, &carol, &dave, &phone2].into_iter().enumerate() {
        client.send_text(&group, &format!("hello {n}"), None).unwrap();
    }
    settle(&[&alice, &laptop, &bob, &carol, &dave, &phone2]);
    for client in [&alice, &laptop, &bob, &carol, &dave, &phone2] {
        let mut heard = said(client, &group);
        heard.sort();
        assert_eq!(heard, (0..6).map(|n| format!("hello {n}")).collect::<Vec<_>>());
    }
}

#[test]
fn only_groups_have_admins() {
    let net = Net::with_rules();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(alice.chat_rules(&chat).unwrap(), open());
    let only_groups = "that’s only for groups";
    assert_eq!(refused(alice.set_admin(&chat, "bob", true)), only_groups);
    assert_eq!(refused(alice.set_permission(&chat, Permission::Post, true)), only_groups);
    assert_eq!(refused(alice.set_quiet(&chat, true)), only_groups);
    assert_eq!(refused(alice.set_quiet_calls(&chat, true)), only_groups);

    let group = alice.create_group("Design", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(refused(alice.set_admin(&group, "carol", true)), "carol is not in this group");
    alice.leave_conversation(&group).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(alice.chat_rules(&group).unwrap(), RulesView::default(), "nothing is ours to change there any more");
    assert!(matches!(alice.set_admin(&group, "bob", true), Err(Error::NotAMember)));
}

#[test]
fn two_admins_at_once() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    alice.set_admin(&group, "bob", true).unwrap();
    settle(&everyone);
    assert_eq!(last_notices(&bob, &group, 2), ["alice became an admin", "alice made you an admin"]);

    // Different things: both get through.
    at_once(&net, || {
        alice.set_permission(&group, Permission::Add, true).unwrap();
        bob.set_permission(&group, Permission::Edit, true).unwrap();
    });
    settle(&everyone);
    for client in everyone {
        let rules = client.chat_rules(&group).unwrap();
        assert!(rules.only_admins_add && rules.only_admins_edit, "{rules:?}");
    }

    // Both think of the same thing: it's done once.
    let before = system_lines(&carol, &group).len();
    at_once(&net, || {
        for client in [&alice, &bob] {
            client.set_permission(&group, Permission::Edit, false).unwrap();
        }
    });
    settle(&everyone);
    assert_eq!(system_lines(&carol, &group).len(), before + 1);

    // Each puts the other out of it: whoever gets through first has done it,
    // and the other hears why it didn't work.
    at_once(&net, || {
        alice.set_admin(&group, "bob", false).unwrap();
        bob.set_admin(&group, "alice", false).unwrap();
        bob.rename_group(&group, "Bob’s").unwrap();
    });
    settle(&everyone);
    for client in everyone {
        assert_eq!(client.chat_rules(&group).unwrap().admins, ["alice"]);
        // Everyone may rename it, so that went through.
        assert_eq!(client.conversation(&group).unwrap().title, "Bob’s");
    }
    let told = |client: &Client| {
        system_lines(client, &group).into_iter().filter(|line| line.starts_with("That didn’t work")).collect::<Vec<_>>()
    };
    assert_eq!(told(&bob), [format!("That didn’t work: {RULES}")]);
    assert_eq!([told(&alice), told(&carol)], [[""; 0]; 2]);
}

/// Something that was allowed when it was asked for may not be any more once
/// it gets through.
#[test]
fn a_change_that_comes_too_late_is_dropped() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let _dave = net.register("dave");
    bob.sync(0).unwrap();
    at_once(&net, || {
        bob.rename_group(&group, "Bob’s").unwrap();
        bob.send_text(&group, "I renamed it", None).unwrap();
    });
    alice.set_permission(&group, Permission::Edit, true).unwrap();
    settle(&[&alice, &carol, &bob]);
    for client in [&alice, &bob, &carol] {
        assert_eq!(client.conversation(&group).unwrap().title, "Design");
        assert_eq!(said(client, &group), ["I renamed it"]);
    }
    assert_eq!(last_notices(&bob, &group, 1), [format!("That didn’t work: {EDIT}")]);
}

#[test]
fn a_group_goes_on_when_its_last_admin_goes() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = led_group(&net, ["alice", "bob", "carol"]);
    let no_admins = "There are no admins any more, so everyone may change this group";
    assert_eq!(alice.only_admin_in().unwrap(), std::slice::from_ref(&group));
    assert_eq!(bob.only_admin_in().unwrap(), [""; 0]);

    // One of two.
    alice.set_admin(&group, "bob", true).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(alice.only_admin_in().unwrap(), [""; 0]);
    alice.leave_conversation(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(bob.only_admin_in().unwrap(), std::slice::from_ref(&group));
    assert_eq!(last_notices(&carol, &group, 1), ["alice left"]);
    let rules = carol.chat_rules(&group).unwrap();
    assert_eq!((rules.admins, rules.may_add), (vec!["bob".to_string()], false));

    // The last one: nothing stays with admins, whoever sees them out.
    bob.leave_conversation(&group).unwrap();
    settle(&[&bob, &carol]);
    assert_eq!(last_notices(&carol, &group, 2), ["bob left", no_admins]);
    assert_eq!(carol.chat_rules(&group).unwrap(), open());

    // Whoever comes back is one of everyone, and can lead it as anyone can.
    carol.add_members(&group, &["alice".into(), "bob".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(alice.chat_rules(&group).unwrap(), open());
    alice.set_permission(&group, Permission::Add, true).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(bob.chat_rules(&group).unwrap().admins, ["alice"]);

    // Stepping down is the same.
    alice.set_admin(&group, "alice", false).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(last_notices(&bob, &group, 2), ["alice stopped being an admin", no_admins]);
    assert_eq!(bob.chat_rules(&group).unwrap(), open());
}

/// Deleting the account takes an admin out of their groups as leaving does.
#[test]
fn a_group_goes_on_when_its_last_admin_deletes_their_account() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = led_group(&net, ["alice", "bob", "carol"]);
    alice.delete_account().unwrap();
    settle(&[&bob, &carol]);
    for client in [&bob, &carol] {
        let rules = client.chat_rules(&group).unwrap();
        assert!(rules.admins.is_empty() && rules.may_add && rules.may_edit, "{rules:?}");
        assert_eq!(client.members(&group).unwrap().len(), 2);
    }
}

#[test]
fn an_admin_who_was_taken_out_comes_back_as_everyone_else() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = led_group(&net, ["alice", "bob", "carol"]);
    let laptop = net.link(&bob, "bob-laptop", true);
    let everyone = [&alice, &bob, &carol, &laptop];
    settle(&everyone);
    alice.set_admin(&group, "bob", true).unwrap();
    settle(&everyone);
    bob.remove_member(&group, "alice").unwrap();
    settle(&everyone);
    assert_eq!(alice.chat_rules(&group).unwrap(), RulesView::default());
    assert_eq!(laptop.members(&group).unwrap().len(), 2);
    laptop.add_members(&group, &["alice".into()]).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(client.chat_rules(&group).unwrap().admins, ["bob"]);
    }
    assert_eq!(not_allowed(alice.set_admin(&group, "alice", true)), RULES);
}

#[test]
fn a_big_group_needs_more_than_one_admin() {
    let net = Net::with_rules();
    let names = ["alice", "bob", "carol", "dave", "erin"];
    let (people, group) = net.group(names);
    let [alice, bob, ..] = &people;
    let frank = net.register("frank");
    alice.set_permission(&group, Permission::Edit, true).unwrap();
    settle(&people.each_ref());
    let needs = |client: &Client| client.chat_rules(&group).unwrap().needs_another_admin;
    assert!(!needs(alice));
    alice.add_members(&group, &["frank".into()]).unwrap();
    settle(&people.each_ref());
    settle(&[alice, bob, &frank]);
    assert_eq!([needs(alice), needs(bob)], [true, false], "whoever can do something about it hears of it");
    alice.set_admin(&group, "bob", true).unwrap();
    settle(&[alice, bob, &frank]);
    assert!(!needs(alice));
}

/// Someone with a changed app can post what they like: it's as if it never
/// was, for everyone but them.
#[test]
fn a_changed_app_only_hurts_itself() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = led_group(&net, ["alice", "bob", "carol"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    let others = [&alice, &laptop, &carol];
    settle(&[&alice, &laptop, &bob, &carol]);
    let before = others.map(|client| system_lines(client, &group));
    bob.inject_fault(Some("break-the-rules"));
    bob.set_admin(&group, "bob", true).unwrap();
    settle(&[&alice, &laptop, &bob, &carol]);
    // On Bob's own phone he's one now.
    assert_eq!(bob.chat_rules(&group).unwrap().admins, ["alice", "bob"]);
    bob.remove_member(&group, "alice").unwrap();
    bob.send_text(&group, "I'm in charge", None).unwrap();
    settle(&[&alice, &laptop, &bob, &carol]);
    for (client, before) in others.into_iter().zip(before) {
        assert_eq!(client.chat_rules(&group).unwrap().admins, ["alice"]);
        assert_eq!(client.members(&group).unwrap().len(), 3);
        assert_eq!(system_lines(client, &group), before);
        assert_eq!(said(client, &group), [""; 0]);
    }
    // The others go on, and can put him out for it.
    carol.send_text(&group, "what is Bob up to?", None).unwrap();
    settle(&others);
    laptop.remove_member(&group, "bob").unwrap();
    settle(&others);
    for client in others {
        assert_eq!(said(client, &group), ["what is Bob up to?"]);
        assert_eq!(client.members(&group).unwrap().len(), 2);
        assert_eq!(last_notices(client, &group, 1).len(), 1);
    }
}

/// An app from before rules in a group: it says who has to update. Once
/// everyone has, each device tells its groups by itself.
#[test]
fn the_first_rules_need_everyones_app_updated() {
    let mut net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    let dave = net.register("dave");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &laptop, &bob, &carol, &dave]);
    drop(alice);
    net.knows_rules = true;

    // Alice's phone comes first. That's enough for it to show who's missing.
    let alice = net.open("alice");
    let update = |username: &str, is_me| MustUpdate { username: username.into(), is_me, connector: false };
    let missing = |client: &Client, chat: &str| client.chat_rules(chat).unwrap().must_update;
    assert_eq!(missing(&alice, &group), [update("alice", true), update("bob", false), update("carol", false)]);
    let add = |client: &Client| client.set_permission(&group, Permission::Add, true);
    assert_eq!(not_allowed(add(&alice)), "your other devices need the newest version of the app first");
    // Each device takes a moment of its own to say so, 2 seconds for each one
    // in the group, and another if someone else was first. It doesn't count
    // itself as missing, so it takes two to tell that everyone has.
    let hear = |clients: &[&Client], what: &[(&Client, &str, &[MustUpdate])]| {
        for _ in 0..60 {
            clients.iter().for_each(|c| c.skip_time(1_000));
            settle(clients);
            if what.iter().all(|(client, chat, what)| missing(client, chat) == *what) {
                return;
            }
        }
        panic!("{:?}", what.iter().map(|(client, chat, _)| missing(client, chat)).collect::<Vec<_>>());
    };

    drop((laptop, bob));
    let (laptop, bob) = (net.open("alice-laptop"), net.open("bob"));
    let only_carol = [update("carol", false)];
    hear(&[&alice, &laptop, &bob, &carol], &[(&alice, &group, &only_carol), (&bob, &group, &only_carol)]);
    assert_eq!(not_allowed(add(&alice)), "carol needs the newest version of the app first, on every device");
    // An app from before rules goes on as ever.
    carol.rename_group(&group, "Goa").unwrap();
    carol.send_text(&group, "hello", None).unwrap();
    settle(&[&alice, &laptop, &bob, &carol]);
    assert_eq!(said(&laptop, &group), ["hello"]);

    drop(carol);
    let carol = net.open("carol");
    // Their 1:1 chat hears it too. Each says it once.
    let everywhere: [(&Client, &str, &[MustUpdate]); 4] =
        [(&alice, &group, &[]), (&bob, &group, &[]), (&alice, &chat, &[]), (&bob, &chat, &[])];
    hear(&[&alice, &laptop, &bob, &carol], &everywhere);
    let commits = |name: &str| {
        let epoch = "SELECT epoch FROM conversations WHERE id = ?1";
        let id = |chat: &str| hex::decode(chat).unwrap();
        let conn = net.db(name);
        [&group, &chat].map(|chat| conn.query_row(epoch, [id(chat)], |r| r.get::<_, i64>(0)).unwrap())
    };
    let before = commits("alice");
    for client in [&alice, &laptop, &bob, &carol] {
        client.skip_time(24 * HOUR);
    }
    settle(&[&alice, &laptop, &bob, &carol]);
    assert_eq!(commits("alice"), before);

    add(&alice).unwrap();
    settle(&[&alice, &laptop, &bob, &carol]);
    for client in [&alice, &laptop, &bob, &carol] {
        assert_eq!(client.chat_rules(&group).unwrap().admins, ["alice"]);
        assert_eq!(client.conversation(&group).unwrap().title, "Goa");
    }

    // Dave's app is still from before. With the update he leaves new keys
    // with the server, so he can come in from then on.
    let ask = || alice.add_members(&group, &["dave".into()]);
    assert_eq!(not_allowed(ask()), "dave needs the newest version of the app first");
    drop(dave);
    let dave = net.open("dave");
    dave.sync(0).unwrap();
    ask().unwrap();
    settle(&[&alice, &laptop, &bob, &carol, &dave]);
    assert_eq!(dave.chat_rules(&group).unwrap().admins, ["alice"]);
}

/// Our phone was updated just now, and hasn't told the group yet when we use
/// what's new.
#[test]
fn the_first_rules_can_be_set_right_after_an_update() {
    let mut net = Net::with_rules();
    let bob = net.register("bob");
    net.knows_rules = false;
    let alice = net.register("alice");
    let group = alice.create_group("Design", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    drop(alice);
    net.knows_rules = true;
    let alice = net.open("alice");
    alice.set_permission(&group, Permission::Add, true).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(bob.chat_rules(&group).unwrap().admins, ["alice"]);
}

#[test]
fn someone_leaves_while_a_group_gets_its_first_rules() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    at_once(&net, || alice.set_permission(&group, Permission::Add, true).unwrap());
    // Alice's phone doesn't know of either when it's back.
    carol.rename_group(&group, "Goa").unwrap();
    bob.leave_conversation(&group).unwrap();
    bob.sync(0).unwrap();
    settle(&[&alice, &bob, &carol]);
    for client in [&alice, &carol] {
        assert_eq!(client.chat_rules(&group).unwrap().admins, ["alice"]);
        assert_eq!(client.members(&group).unwrap().len(), 2);
        assert_eq!(client.conversation(&group).unwrap().title, "Goa");
    }
}

/// The first rules need everyone in the group to know them, someone on their
/// way out too, so they're seen out before.
#[test]
fn the_first_rules_let_someone_go_first() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    bob.leave_conversation(&group).unwrap();
    alice.inject_fault(Some("commit-created"));
    alice.sync(0).unwrap_err();
    drop(alice);
    // As if others had kept changing the group until Alice's phone gave up
    // on seeing him out.
    net.db("alice").execute_batch("DELETE FROM outbox; UPDATE ops SET state = 3").unwrap();
    let alice = net.open("alice");
    at_once(&net, || alice.set_permission(&group, Permission::Add, true).unwrap());
    alice.sync(0).unwrap();
    settle(&[&alice, &bob, &carol]);
    let new = ["bob left", "alice became an admin", "alice let only admins add people"];
    assert_eq!(last_notices(&carol, &group, 3), new);
}

/// Where only admins write, the others read, react, vote and answer in
/// threads.
#[test]
fn only_admins_write_in_an_announcement_channel() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    let everyone = [&alice, &laptop, &bob, &carol];
    settle(&everyone);
    let earlier = bob.send_text(&group, "from before", None).unwrap();
    settle(&everyone);
    alice.set_permission(&group, Permission::Post, true).unwrap();
    settle(&everyone);
    let news = ["alice became an admin", "alice let only admins send messages and start calls"];
    assert_eq!(last_notices(&bob, &group, 2), news);
    let rules = bob.chat_rules(&group).unwrap();
    let left = (rules.only_admins_post, rules.only_admins_start_calls, rules.only_admins_add);
    assert_eq!(left, (true, true, false));
    assert_eq!((rules.may_post, rules.may_start_calls, rules.may_delete, rules.may_edit), (false, false, false, true));
    assert!(!rules.hears_nobody);

    // Nothing of a member's gets as far as the chat, whatever it is.
    let photo = |name: &str| a_file(&net, name, AttachmentKind::Photo);
    let days: Vec<String> = ["Fri", "Sat"].map(str::to_string).into();
    let refused_all = |member: &Client| {
        assert_eq!(not_allowed(member.send_text(&group, "hello", None)), POST);
        assert_eq!(not_allowed(member.send_text(&group, "hello", Some(&earlier))), POST);
        assert_eq!(not_allowed(member.send_poll(&group, "When?", &days, false, &Default::default())), POST);
        assert_eq!(not_allowed(member.send_media(&group, "look", vec![photo("a.jpg")], &Default::default())), POST);
        assert_eq!(not_allowed(member.send(&group, "later", &at(now_ms() + HOUR))), POST);
        assert_eq!(not_allowed(member.start_sharing_location(&group, None)), POST);
        let also = SendOptions { also_in_chat: true, ..under(&earlier) };
        assert_eq!(not_allowed(member.send(&group, "both", &also)), POST);
    };
    refused_all(&bob);
    refused_all(&carol);
    assert!(!bob.conversation(&group).unwrap().may_post);
    assert!(alice.conversation(&group).unwrap().may_post);

    // An admin writes from any of their devices.
    let news = alice.send_text(&group, "Party on Friday", None).unwrap();
    let poll = laptop.send_poll(&group, "Bring cake?", &days, false, &Default::default()).unwrap();
    settle(&everyone);
    let cake = "📊 Bring cake?\n1. Fri\n2. Sat";
    for client in everyone {
        assert_eq!(said(client, &group), ["from before", "Party on Friday", cake]);
    }
    // And the others answer.
    bob.react(&group, &news, Some("🎉")).unwrap();
    carol.vote(&group, &poll, &[0]).unwrap();
    bob.send(&group, "Can't wait", &under(&news)).unwrap();
    carol.send_media(&group, "my outfit", vec![photo("b.jpg")], &under(&news)).unwrap();
    carol.send_pending().unwrap();
    // What they wrote before is still theirs to change.
    bob.edit_message(&group, &earlier, "from way before").unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(said(client, &group), ["from way before", "Party on Friday", cake]);
        assert_eq!(thread(client, &group, &news), ["Party on Friday", "Can't wait", "my outfit"]);
        assert_eq!(message(client, &group, &news).reactions[0].emoji, "🎉");
        assert_eq!(message(client, &group, &poll).poll.unwrap().voters, 1);
    }
    bob.delete_message(&group, &earlier).unwrap();
    settle(&everyone);
    assert!(message(&carol, &group, &earlier).deleted);

    // Someone new reads along, on each device.
    let dave = net.register("dave");
    bob.add_members(&group, &["dave".into()]).unwrap();
    let everyone = [&alice, &laptop, &bob, &carol, &dave];
    settle(&everyone);
    assert_eq!(not_allowed(dave.send_text(&group, "hello", None)), POST);
    let new = laptop.send_text(&group, "Welcome Dave", None).unwrap();
    settle(&everyone);
    dave.send(&group, "Thanks", &under(&new)).unwrap();
    // A thread that began before Dave came is one he has nothing to hang
    // replies on, so he doesn't see them.
    bob.send(&group, "what shall we bring?", &under(&news)).unwrap();
    settle(&everyone);
    assert_eq!(said(&dave, &group), ["Welcome Dave"]);
    assert_eq!(thread(&bob, &group, &new), ["Welcome Dave", "Thanks"]);
    assert_eq!(thread(&bob, &group, &news).last().unwrap(), "what shall we bring?");

    // Open to everyone again: calls too.
    alice.set_permission(&group, Permission::Post, false).unwrap();
    settle(&everyone);
    assert_eq!(last_notices(&dave, &group, 1), ["alice let everyone send messages and start calls"]);
    dave.send_text(&group, "hello", None).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(said(client, &group).last().unwrap(), "hello");
        assert!(client.conversation(&group).unwrap().may_post);
    }
}

/// An admin can say apart who starts calls, before and after.
#[test]
fn calls_can_be_left_to_admins_by_themselves() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let calls = |client: &Client| {
        let rules = client.chat_rules(&group).unwrap();
        (rules.only_admins_start_calls, rules.may_start_calls, rules.quiet_calls)
    };
    alice.set_permission(&group, Permission::StartCalls, true).unwrap();
    settle(&everyone);
    assert_eq!(last_notices(&bob, &group, 1), ["alice let only admins start calls"]);
    assert_eq!((calls(&alice), calls(&bob)), ((true, true, false), (true, false, false)));
    bob.send_text(&group, "hi", None).unwrap();

    alice.set_permission(&group, Permission::Post, true).unwrap();
    alice.set_permission(&group, Permission::StartCalls, false).unwrap();
    settle(&everyone);
    assert_eq!(calls(&bob), (false, true, false));
    // The same again changes nothing, for calls neither.
    let before = system_lines(&bob, &group);
    alice.set_permission(&group, Permission::Post, true).unwrap();
    settle(&everyone);
    assert_eq!(calls(&bob), (false, true, false));
    assert_eq!(system_lines(&bob, &group), before);

    alice.set_quiet_calls(&group, true).unwrap();
    settle(&everyone);
    assert_eq!(calls(&bob), (false, true, true));
    assert_eq!(last_notices(&bob, &group, 1), ["alice turned off ringing for calls"]);
    alice.set_quiet_calls(&group, false).unwrap();
    settle(&everyone);
    assert_eq!(calls(&bob), (false, true, false));
    assert_eq!(last_notices(&bob, &group, 1), ["alice turned ringing for calls back on"]);
}

/// A changed app can send what it likes to an announcement channel: nobody
/// sees it there.
#[test]
fn a_changed_app_gets_nothing_into_an_announcement_channel() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let others = [&alice, &carol];
    let everyone = [&alice, &bob, &carol];
    let carols = carol.send_text(&group, "mine", None).unwrap();
    alice.set_permission(&group, Permission::Post, true).unwrap();
    alice.set_permission(&group, Permission::MentionEveryone, true).unwrap();
    let news = alice.send_text(&group, "Party on Friday", None).unwrap();
    settle(&everyone);
    carol.react(&group, &news, Some("🎉")).unwrap();
    settle(&everyone);
    read(&everyone, &group);

    bob.inject_fault(Some("break-the-rules"));
    bob.send_text(&group, "it's off", None).unwrap();
    bob.send_text(&group, "it's off, I said", Some(&news)).unwrap();
    bob.send_poll(&group, "Who's sad?", &["Me".into(), "You".into()], false, &Default::default()).unwrap();
    bob.send_media(&group, "sad", vec![a_file(&net, "sad.jpg", AttachmentKind::Photo)], &Default::default()).unwrap();
    bob.send_pending().unwrap();
    bob.start_sharing_location(&group, None).unwrap();
    bob.update_location(here()).unwrap();
    // What it deletes of others stays, with all that belongs to it.
    bob.delete_message(&group, &news).unwrap();
    bob.delete_message(&group, &carols).unwrap();
    settle(&everyone);
    for client in others {
        assert_eq!(said(client, &group), ["mine", "Party on Friday"]);
        assert_eq!(message(client, &group, &news).reactions.len(), 1);
        assert!(client.shared_locations().unwrap().is_empty());
        assert_eq!(notified(client), [""; 0]);
        assert_eq!(counts(client, &group), (0, 0, 0));
    }

    // In a thread it's one of many; there, it can't call on everyone, or get
    // into the chat with it.
    let also = SendOptions { also_in_chat: true, ..under(&news) };
    let reply = bob.send(&group, "@everyone it's off", &also).unwrap();
    settle(&everyone);
    for client in others {
        assert_eq!(said(client, &group), ["mine", "Party on Friday"]);
        assert_eq!(thread(client, &group, &news), ["Party on Friday", "@everyone it's off"]);
        assert_eq!(mentioned(client, &group, &reply), [""; 0]);
        assert!(!message(client, &group, &reply).also_in_chat);
    }
    // Nor by changing what it says.
    bob.edit_message(&group, &reply, "@everyone it's still off").unwrap();
    settle(&everyone);
    for client in others {
        assert_eq!(thread(client, &group, &news)[1], "@everyone it's still off");
        assert_eq!(mentioned(client, &group, &reply), [""; 0]);
    }
}

/// What was written while the rule was on its way goes no further than the
/// device it was written on, which says so.
#[test]
fn a_message_held_up_by_a_new_rule_says_so() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let first = alice.send_text(&group, "Party on Friday", None).unwrap();
    settle(&everyone);
    bob.start_sharing_location(&group, None).unwrap();
    bob.update_location(here()).unwrap();
    carol.start_sharing_location(&group, None).unwrap();
    settle(&everyone);
    assert_eq!(alice.shared_locations().unwrap().len(), 1);

    let also = SendOptions { also_in_chat: true, ..under(&first) };
    let mut sent = Vec::new();
    at_once(&net, || {
        for text in ["one", "two"] {
            sent.push(bob.send_text(&group, text, None).unwrap());
        }
        sent.push(bob.send(&group, "in the thread", &under(&first)).unwrap());
        sent.push(bob.send(&group, "in both", &also).unwrap());
        bob.react(&group, &first, Some("🎉")).unwrap();
        bob.set_typing(&group, true).unwrap();
        assert_eq!(carol.update_location(here()).unwrap(), 1);
    });
    alice.set_permission(&group, Permission::Post, true).unwrap();
    settle(&everyone);

    let states: Vec<_> = sent.iter().map(|id| message(&bob, &group, id).status).collect();
    use MessageStatus::{Failed, Sent};
    assert_eq!(states, [Failed, Failed, Sent, Sent]);
    let told: Vec<String> = system_lines(&bob, &group);
    let not_sent = "Not sent: only admins can send messages now";
    assert_eq!(told.iter().filter(|line| *line == not_sent).count(), 1, "{told:?}");
    for client in [&alice, &carol] {
        assert_eq!(said(client, &group), ["Party on Friday"]);
        assert_eq!(message(client, &group, &first).reactions.len(), 1);
    }
    for client in everyone {
        assert_eq!(thread(client, &group, &first), ["Party on Friday", "in the thread", "in both"]);
        assert!(!message(client, &group, &sent[3]).also_in_chat);
        // Only admins share where they are from now on: nobody here.
        assert!(client.shared_locations().unwrap().is_empty());
        assert!(client.location_shares().unwrap().is_empty());
    }
    assert_eq!(said(&bob, &group), ["Party on Friday", "one", "two"]);
}

/// Copies of a message reach all the chats they're for, or none.
#[test]
fn a_message_is_forwarded_to_all_chats_or_none() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = channel(&net, ["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let chat = bob.start_direct_chat("carol").unwrap();
    settle(&everyone);
    let id =
        bob.send_media(&chat, "look", vec![a_file(&net, "a.jpg", AttachmentKind::Photo)], &Default::default()).unwrap();
    bob.send_pending().unwrap();
    settle(&everyone);
    assert_eq!(not_allowed(bob.forward_message(&chat, &id, &[chat.clone(), group.clone()])), POST);
    settle(&everyone);
    assert_eq!(said(&bob, &chat), ["look"]);
    // An admin's goes to both, and a member's out of the group.
    let news = alice.send_text(&group, "Party on Friday", None).unwrap();
    let direct = alice.start_direct_chat("carol").unwrap();
    settle(&everyone);
    alice.forward_message(&group, &news, &[direct.clone(), group.clone()]).unwrap();
    bob.forward_message(&group, &news, std::slice::from_ref(&chat)).unwrap();
    settle(&everyone);
    assert_eq!(said(&carol, &direct), ["Party on Friday"]);
    assert_eq!(said(&carol, &group), ["Party on Friday", "Party on Friday"]);
    assert_eq!(said(&carol, &chat), ["look", "Party on Friday"]);
}

/// A message put aside for later, in a group that has become an announcement
/// channel by then.
#[test]
fn a_message_that_waits_goes_by_the_rules_of_its_time() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let first = alice.send_text(&group, "Party on Friday", None).unwrap();
    settle(&everyone);
    let soon = now_ms() + HOUR;
    let waits = bob.send(&group, "hooray", &at(soon)).unwrap();
    let reply = SendOptions { at_ms: Some(soon + 1), ..under(&first) };
    bob.send(&group, "in the thread", &reply).unwrap();
    settle(&everyone);
    alice.set_permission(&group, Permission::Post, true).unwrap();
    settle(&everyone);
    let held = ("hooray".to_string(), Some(LaterProblem::OnlyAdmins));
    assert_eq!(waiting(&bob, &group), [held.clone(), ("in the thread".to_string(), None)]);
    let later = bob.later_messages(Some(&group)).unwrap();
    assert_eq!([later[0].can_send, later[1].can_send], [false, true]);
    assert!(bob.conversation(&group).unwrap().later_stuck);
    assert_eq!(not_allowed(bob.send_later_now(&waits)), POST);

    // At its time the reply goes, and the other doesn't.
    bob.skip_time(HOUR + MINUTE);
    settle(&everyone);
    assert_eq!(waiting(&bob, &group), [held]);
    assert_eq!(said(&alice, &group), ["Party on Friday"]);
    assert_eq!(thread(&alice, &group, &first), ["Party on Friday", "in the thread"]);
    let told = rings(&bob).show;
    assert_eq!(told.iter().map(|r| r.kind).collect::<Vec<_>>(), [ReminderKind::NotSent]);

    // Open again within the hour, it goes by itself.
    alice.set_permission(&group, Permission::Post, false).unwrap();
    settle(&everyone);
    assert_eq!(waiting(&bob, &group), []);
    assert_eq!(said(&alice, &group), ["Party on Friday", "hooray"]);
}

/// A quiet group wakes, and notifies, only those a message is for.
#[test]
fn a_quiet_group_wakes_only_those_a_message_is_for() {
    let net = Net::with_rules();
    let ([alice, bob, carol, dave], group) = net.group(["alice", "bob", "carol", "dave"]);
    let everyone = [&alice, &bob, &carol, &dave];
    // Anyone may say so where nobody leads.
    bob.set_quiet(&group, true).unwrap();
    settle(&everyone);
    let quiet = "bob made this group quiet: a message notifies only the people it’s for";
    assert_eq!(last_notices(&dave, &group, 1), [quiet]);
    let rules = alice.chat_rules(&group).unwrap();
    assert_eq!(rules, RulesView { quiet: true, ..open() });
    read(&everyone, &group);
    net.woken();

    let woken = |send: &dyn Fn() -> String| {
        let id = send();
        settle(&everyone);
        let woken = net.woken();
        let told: Vec<&str> = everyone
            .into_iter()
            .zip(["alice", "bob", "carol", "dave"])
            .filter_map(|(client, name)| (!notified(client).is_empty()).then_some(name))
            .collect();
        (id, woken.concat(), told)
    };
    let nobody: ([&str; 0], [&str; 0]) = ([], []);
    let (first, tokens, told) = woken(&|| alice.send_text(&group, "Lunch at one", None).unwrap());
    assert_eq!((tokens.as_slice(), told.as_slice()), (&[][..], &nobody.1[..]));
    // It's there for everyone all the same, without a number on the icon.
    assert_eq!(counts(&bob, &group), (1, 0, 0));
    // The people it names.
    let (_, tokens, told) = woken(&|| alice.send_text(&group, "@bob are you in?", None).unwrap());
    assert_eq!((tokens, told), (vec!["bob".to_string()], vec!["bob"]));
    assert_eq!(counts(&bob, &group), (2, 1, 1));
    // Whoever it answers.
    let (_, tokens, told) = woken(&|| bob.send_text(&group, "I am", Some(&first)).unwrap());
    assert_eq!((tokens, told), (vec!["alice".to_string()], vec!["alice"]));
    // Those in its thread, in the chat too or not.
    let (_, tokens, told) = woken(&|| carol.send(&group, "me too", &under(&first)).unwrap());
    assert_eq!((tokens, told), (vec!["alice".to_string()], vec!["alice"]));
    let also = SendOptions { also_in_chat: true, ..under(&first) };
    let (_, tokens, told) = woken(&|| bob.send(&group, "good", &also).unwrap());
    assert_eq!((tokens, told), (vec!["alice".to_string(), "carol".to_string()], vec!["alice", "carol"]));
    // And everyone.
    let (_, tokens, told) = woken(&|| dave.send_text(&group, "@everyone it's at two", None).unwrap());
    assert_eq!(tokens, ["alice", "bob", "carol"]);
    assert_eq!(told, ["alice", "bob", "carol"]);

    // Somebody who wants all of it says so. It wakes nobody, so that comes
    // when their phone next looks.
    assert_eq!(carol.conversation(&group).unwrap().level, FOR_US);
    carol.set_notification_level(&group, EVERYTHING).unwrap();
    let (_, tokens, told) = woken(&|| alice.send_text(&group, "See you", None).unwrap());
    assert_eq!((tokens.is_empty(), told), (true, vec!["carol"]));
    carol.set_notification_level(&group, FOR_US).unwrap();
    let (.., told) = woken(&|| alice.send_text(&group, "Bye", None).unwrap());
    assert_eq!(told, nobody.1);

    // No longer quiet: as it was before, for those who picked nothing.
    alice.set_quiet(&group, false).unwrap();
    settle(&everyone);
    assert_eq!(last_notices(&dave, &group, 1), ["alice let messages notify everyone again"]);
    let (_, tokens, told) = woken(&|| dave.send_text(&group, "Dinner?", None).unwrap());
    assert_eq!(tokens, ["alice", "bob", "carol"]);
    assert_eq!(told, ["alice", "bob"], "Carol asked for less herself");
}

/// Our other devices aren't named with what we send to a quiet group: the
/// server would learn from that whose it is.
#[test]
fn a_quiet_group_wakes_none_of_our_own_devices() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    laptop.set_push_target(phone()).unwrap();
    let everyone = [&alice, &laptop, &bob];
    settle(&everyone);
    net.woken();
    alice.send_text(&group, "hello", None).unwrap();
    assert_eq!(net.woken().concat(), ["alice", "bob"]);
    alice.set_quiet(&group, true).unwrap();
    settle(&everyone);
    net.woken();
    alice.send_text(&group, "@bob hello", None).unwrap();
    assert_eq!(net.woken().concat(), ["bob"]);
}

#[test]
fn everyone_can_be_left_to_admins() {
    let net = Net::with_rules();
    let names = ["alice", "bob", "carol", "dave", "erin", "frank", "grace"];
    let (people, group) = net.group(names);
    let [alice, bob, carol, ..] = &people;
    let everyone = people.each_ref();
    assert_eq!(bob.everyone_to_ask_about(&group, "@everyone hi").unwrap(), Some(6));
    alice.set_permission(&group, Permission::MentionEveryone, true).unwrap();
    settle(&everyone);
    assert_eq!(last_notices(bob, &group, 1), ["alice let only admins mention everyone"]);
    let may = |client: &Client| client.chat_rules(&group).unwrap().may_mention_everyone;
    assert_eq!([may(alice), may(bob)], [true, false]);
    // From the others it's a word like any other, so there's nothing to ask.
    assert_eq!(bob.everyone_to_ask_about(&group, "@everyone hi").unwrap(), None);
    assert_eq!(alice.everyone_to_ask_about(&group, "@everyone hi").unwrap(), Some(6));
    let word = bob.send_text(&group, "@everyone and @carol, hi", None).unwrap();
    let call = alice.send_text(&group, "@everyone hi", None).unwrap();
    settle(&everyone);
    assert_eq!(mentioned(carol, &group, &word), ["carol"]);
    assert_eq!(mentioned(bob, &group, &word), ["carol"]);
    assert_eq!(mentioned(bob, &group, &call), ["everyone"]);
    assert_eq!(counts(&people[3], &group), (2, 1, 2));
}

/// An admin can take down what anyone wrote, for everyone.
#[test]
fn an_admin_can_delete_what_others_wrote() {
    let net = Net::with_rules();
    let ([alice, bob, carol, dave], group) = net.group(["alice", "bob", "carol", "dave"]);
    let laptop = net.link(&bob, "bob-laptop", true);
    let everyone = [&alice, &bob, &carol, &dave, &laptop];
    settle(&everyone);
    let only_yours = "you can only delete your own messages";
    let id = bob.send_text(&group, "rude words", None).unwrap();
    settle(&everyone);
    // Nobody can while nobody leads.
    assert_eq!(refused(alice.delete_message(&group, &id)), only_yours);
    alice.set_admin(&group, "carol", true).unwrap();
    settle(&everyone);

    // With its picture, what we saved of it, and what answers it.
    let photo = bob
        .send_media(&group, "rude", vec![a_file(&net, "rude.jpg", AttachmentKind::Photo)], &Default::default())
        .unwrap();
    bob.send_pending().unwrap();
    settle(&everyone);
    dave.save_message(&group, &id, None).unwrap();
    dave.react(&group, &id, Some("😡")).unwrap();
    let answer = dave.send_text(&group, "Hey!", Some(&id)).unwrap();
    dave.set_blocked("carol", true).unwrap();
    settle(&everyone);
    assert_eq!(found(&dave, "rude").len(), 2);
    assert_eq!(refused(dave.delete_message(&group, &id)), only_yours);
    carol.delete_message(&group, &id).unwrap();
    carol.delete_message(&group, &photo).unwrap();
    settle(&everyone);
    // For Dave as well, who has blocked Carol: it's about the group.
    for client in everyone {
        for id in [&id, &photo] {
            let gone = message(client, &group, id);
            assert!(gone.deleted && gone.deleted_by_admin, "{gone:?}");
            assert!(gone.text.is_empty() && gone.reactions.is_empty() && gone.attachments.is_empty(), "{gone:?}");
        }
        assert_eq!(message(client, &group, &answer).reply_to.unwrap().text, "Message deleted");
        assert_eq!(found(client, "rude"), [""; 0]);
    }
    assert_eq!(saved(&dave), [""; 0]);
    // Deleted once is enough, whoever asks again.
    carol.delete_message(&group, &id).unwrap();
    bob.delete_message(&group, &id).unwrap();
    settle(&everyone);
    assert!(message(&alice, &group, &id).deleted_by_admin);

    // One's own is one's own, for an admin too.
    let own = alice.send_text(&group, "typo", None).unwrap();
    alice.delete_message(&group, &own).unwrap();
    settle(&everyone);
    let gone = message(&bob, &group, &own);
    assert!(gone.deleted && !gone.deleted_by_admin);
}

/// Someone stops being an admin before what they deleted got through.
#[test]
fn an_admins_delete_can_come_too_late() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    alice.set_admin(&group, "bob", true).unwrap();
    let id = carol.send_text(&group, "hello", None).unwrap();
    settle(&everyone);
    let own = bob.send_text(&group, "typo", None).unwrap();
    settle(&everyone);
    at_once(&net, || {
        bob.delete_message(&group, &id).unwrap();
        bob.delete_message(&group, &own).unwrap();
    });
    alice.set_admin(&group, "bob", false).unwrap();
    settle(&everyone);
    for client in [&alice, &carol] {
        assert_eq!(message(client, &group, &id).text, "hello");
        assert!(message(client, &group, &own).deleted);
    }
    let told = "A message you deleted is still there for the others: only admins can delete those";
    assert_eq!(last_notices(&bob, &group, 1), [told]);
}

/// With every admin of an announcement channel blocked there's nothing to
/// read in it, and that's said.
#[test]
fn a_channel_whose_admins_are_all_blocked_says_so() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = channel(&net, ["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    alice.set_admin(&group, "bob", true).unwrap();
    settle(&everyone);
    let hears_nobody = |client: &Client| client.chat_rules(&group).unwrap().hears_nobody;
    carol.set_blocked("alice", true).unwrap();
    assert!(!hears_nobody(&carol));
    carol.set_blocked("bob", true).unwrap();
    bob.set_blocked("alice", true).unwrap();
    assert!(hears_nobody(&carol));
    assert!(!hears_nobody(&bob), "Bob hears himself");
    alice.send_text(&group, "hello", None).unwrap();
    settle(&everyone);
    assert_eq!(said(&carol, &group), [""; 0]);
}

/// A draft in a group we may no longer write in waits out of sight.
#[test]
fn a_draft_waits_until_we_may_write_again() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    bob.set_draft(&group, None, "I think", None).unwrap();
    let draft = || bob.conversation(&group).unwrap().draft;
    assert_eq!(draft().as_deref(), Some("I think"));
    alice.set_permission(&group, Permission::Post, true).unwrap();
    settle(&everyone);
    assert_eq!(draft(), None);
    alice.set_permission(&group, Permission::Post, false).unwrap();
    settle(&everyone);
    assert_eq!(draft().as_deref(), Some("I think"));
}
