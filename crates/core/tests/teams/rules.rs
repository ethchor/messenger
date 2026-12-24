//! A group's rules: who leads it, and what's left to them.

use super::*;

const ADD: &str = "only admins can add people to this chat";
const REMOVE: &str = "only admins can take people out of this chat";
const EDIT: &str = "only admins can change this chat’s name, picture, pins and description";
const RULES: &str = "only admins can change this chat’s rules";

/// What a change of ours was refused with.
fn not_allowed<T: std::fmt::Debug>(result: messenger_core::Result<T>) -> String {
    match result.unwrap_err() {
        Error::NotAllowed(why) => why,
        other => panic!("{other:?}"),
    }
}

/// Runs `f` while nobody gets through to the server, so everything done in it
/// happens at the same time.
fn at_once(net: &Net, f: impl FnOnce()) {
    net.relay.down.store(true, Ordering::Relaxed);
    f();
    net.relay.down.store(false, Ordering::Relaxed);
}

/// The last notices in a group, without the marks around names.
fn last_notices(client: &Client, group: &str, count: usize) -> Vec<String> {
    let mut all = system_lines(client, group);
    all.split_off(all.len() - count)
}

/// A group in which only admins may add people and change how it looks. The
/// first of them leads it.
fn led_group<const N: usize>(net: &Net, names: [&str; N]) -> ([Client; N], String) {
    let (people, group) = net.group(names);
    for what in [Permission::Add, Permission::Edit] {
        people[0].set_permission(&group, what, true).unwrap();
    }
    settle(&people.each_ref());
    (people, group)
}

#[test]
fn a_group_is_led_by_its_admins() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    let everyone = [&alice, &laptop, &bob, &carol];
    settle(&everyone);
    // Until something is left to admins, everyone may do everything.
    let open = RulesView { may_lead: true, may_add: true, may_edit: true, ..Default::default() };
    for client in everyone {
        assert_eq!(client.chat_rules(&group).unwrap(), open);
    }

    // Whoever does that first leads the group from then on, on each of their
    // devices.
    alice.set_permission(&group, Permission::Add, true).unwrap();
    settle(&everyone);
    let admins = vec!["alice".to_string()];
    let led = RulesView { admins: admins.clone(), only_admins_add: true, may_edit: true, ..Default::default() };
    for client in [&alice, &laptop] {
        let leads = RulesView { may_lead: true, may_add: true, ..led.clone() };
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
    let open = RulesView { may_lead: true, may_add: true, may_edit: true, ..Default::default() };
    assert_eq!(alice.chat_rules(&chat).unwrap(), open);
    assert_eq!(refused(alice.set_admin(&chat, "bob", true)), "only groups have admins");
    assert_eq!(refused(alice.set_permission(&chat, Permission::Add, true)), "only groups have admins");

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
    let open = RulesView { may_lead: true, may_add: true, may_edit: true, ..Default::default() };
    assert_eq!(carol.chat_rules(&group).unwrap(), open);

    // Whoever comes back is one of everyone, and can lead it as anyone can.
    carol.add_members(&group, &["alice".into(), "bob".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(alice.chat_rules(&group).unwrap(), open);
    alice.set_permission(&group, Permission::Add, true).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(bob.chat_rules(&group).unwrap().admins, ["alice"]);

    // Stepping down is the same.
    alice.set_admin(&group, "alice", false).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(last_notices(&bob, &group, 2), ["alice stopped being an admin", no_admins]);
    assert_eq!(bob.chat_rules(&group).unwrap(), open);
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
