//! Messages pinned to the top of a chat, and what a group is about.

use super::{
    disappearing::{holding, pass, timed, DAY, WEEK},
    rules::{at_once, last_notices, led_group, not_allowed, open, under, EDIT},
    *,
};

/// What's pinned as `client` sees it, the last one first: who wrote it, what
/// it says, and whether the message is there too.
pub(crate) fn pins(client: &Client, chat: &str) -> Vec<(String, String, bool)> {
    let pinned = client.pinned_messages(chat).unwrap();
    pinned.into_iter().map(|p| (p.sender, p.text, p.message.is_some())).collect()
}

/// Only what they say.
fn pinned(client: &Client, chat: &str) -> Vec<String> {
    pins(client, chat).into_iter().map(|(_, text, _)| text).collect()
}

/// How many changes a chat has been through.
fn epoch(client: &Client, chat: &str) -> u64 {
    client.chat_check(chat).unwrap().epoch
}

/// Adds someone new to a group.
fn add(net: &Net, by: &Client, group: &str, name: &str) -> Client {
    let new = net.register(name);
    by.add_members(group, &[name.into()]).unwrap();
    settle(&[by, &new]);
    new
}

#[test]
fn a_pinned_message_is_there_for_those_who_come_later() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    for client in everyone {
        assert!(client.pinned_messages(&group).unwrap().is_empty());
    }
    let plan = alice.send_text(&group, "The plan: *Goa* on Friday", None).unwrap();
    let lunch = bob.send_text(&group, "Lunch is at one", None).unwrap();
    settle(&everyone);
    // Nobody leads the group, so anyone may pin, and doesn't lead it for that.
    bob.pin_message(&group, &plan).unwrap();
    settle(&everyone);
    for (client, who) in [(&alice, "bob"), (&bob, "You"), (&carol, "bob")] {
        assert_eq!(pins(client, &group), [("alice".into(), "The plan: Goa on Friday".into(), true)]);
        assert_eq!(last_notices(client, &group, 1), [format!("{who} pinned a message")]);
        assert_eq!(client.chat_rules(&group).unwrap(), open());
        assert_eq!([&plan, &lunch].map(|id| message(client, &group, id).pinned), [true, false]);
        let first = client.pinned_messages(&group).unwrap().remove(0);
        assert_eq!((first.message_id.as_str(), first.disappears_at_ms, first.blocked), (plan.as_str(), None, false));
        assert!(first.message.unwrap().pinned);
    }
    carol.pin_message(&group, &lunch).unwrap();
    settle(&everyone);
    let changes = epoch(&alice, &group);
    // Again changes nothing.
    alice.pin_message(&group, &plan).unwrap();
    settle(&everyone);
    assert_eq!(epoch(&alice, &group), changes);
    assert_eq!(pinned(&alice, &group), ["Lunch is at one", "The plan: Goa on Friday"]);

    // Someone new can't read what was said before, but how it begins. So does
    // a new device that came without the messages.
    let dave = add(&net, &alice, &group, "dave");
    let mac = net.link(&bob, "bob-mac", false);
    let laptop = net.link(&bob, "bob-laptop", true);
    let everyone = [&alice, &bob, &carol, &dave, &mac, &laptop];
    settle(&everyone);
    for (client, is_here) in [(&dave, false), (&mac, false), (&laptop, true), (&bob, true)] {
        let both = [("bob", "Lunch is at one"), ("alice", "The plan: Goa on Friday")];
        assert_eq!(pins(client, &group), both.map(|(from, text)| (from.into(), text.into(), is_here)));
        let sent_at = |client: &Client| client.pinned_messages(&group).unwrap()[0].sent_at_ms;
        assert_eq!(sent_at(client), sent_at(&bob));
    }

    // Taking one down is nothing to announce. Dave may, too.
    let notices = system_lines(&alice, &group);
    dave.unpin_message(&group, &lunch).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(pinned(client, &group), ["The plan: Goa on Friday"]);
    }
    assert!(!message(&alice, &group, &lunch).pinned);
    assert_eq!(system_lines(&alice, &group), notices);

    // The pins are the chat's: clearing it here leaves them, as they'd be for
    // someone new. For whoever left there are none.
    alice.clear_conversation(&group).unwrap();
    assert_eq!(pins(&alice, &group), [("alice".into(), "The plan: Goa on Friday".into(), false)]);
    carol.leave_conversation(&group).unwrap();
    settle(&everyone);
    assert!(carol.pinned_messages(&group).unwrap().is_empty());
    assert_eq!(pinned(&bob, &group).len(), 1);
}

#[test]
fn a_pin_says_what_its_message_says_now() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = led_group(&net, ["alice", "bob", "carol"]);
    let laptop = net.link(&alice, "alice-laptop", true);
    settle(&[&alice, &laptop, &bob, &carol]);
    let first = bob.send_text(&group, "We meet at five", None).unwrap();
    let second = carol.send_text(&group, "Bring *shoes*", None).unwrap();
    settle(&[&alice, &laptop, &bob, &carol]);
    alice.pin_message(&group, &first).unwrap();
    alice.pin_message(&group, &second).unwrap();
    settle(&[&alice]);
    let dave = add(&net, &alice, &group, "dave");
    let everyone = [&alice, &laptop, &bob, &carol, &dave];
    settle(&everyone);
    assert_eq!(pinned(&dave, &group), ["Bring shoes", "We meet at five"]);

    // Bob edits it. He may not change the chat, so one of Alice's devices
    // brings the copy up to date. Only one: they take turns.
    let changes = epoch(&alice, &group);
    let notices = system_lines(&alice, &group);
    bob.edit_message(&group, &first, "We meet at six").unwrap();
    settle(&[&bob, &alice, &laptop, &carol]);
    for client in [&alice, &laptop, &bob, &carol] {
        assert_eq!(pinned(client, &group), ["Bring shoes", "We meet at six"]);
    }
    pass(&everyone, 20_000);
    assert_eq!(pinned(&dave, &group), ["Bring shoes", "We meet at six"]);
    assert_eq!(epoch(&alice, &group), changes + 1);

    // One that's deleted isn't shown from then on, and goes from the chat.
    bob.delete_message(&group, &first).unwrap();
    settle(&[&bob, &alice, &laptop, &carol]);
    for client in [&alice, &laptop, &bob, &carol] {
        assert_eq!(pinned(client, &group), ["Bring shoes"]);
        assert!(!message(client, &group, &first).pinned);
    }
    pass(&everyone, 20_000);
    assert_eq!(pinned(&dave, &group), ["Bring shoes"]);
    assert_eq!(epoch(&alice, &group), changes + 2);

    // An admin who edits or deletes one sees to its pin right away.
    let third = alice.send_text(&group, "At the pier", None).unwrap();
    settle(&everyone);
    alice.pin_message(&group, &third).unwrap();
    settle(&everyone);
    let changes = epoch(&alice, &group);
    alice.edit_message(&group, &third, "At the old pier").unwrap();
    settle(&[&alice]);
    assert_eq!(epoch(&alice, &group), changes + 1);
    alice.delete_message(&group, &second).unwrap();
    settle(&[&alice]);
    assert_eq!(epoch(&alice, &group), changes + 2);
    settle(&everyone);
    assert_eq!(pinned(&dave, &group), ["At the old pier"]);
    alice.delete_message(&group, &third).unwrap();
    settle(&everyone);
    assert!(dave.pinned_messages(&group).unwrap().is_empty());
    // And none of it is anything to announce, but that one was pinned.
    let new: Vec<_> = system_lines(&alice, &group).split_off(notices.len());
    assert_eq!(new, ["You pinned a message"]);
}

#[test]
fn a_change_on_its_way_reaches_a_new_pin_too() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let people = [&alice, &bob, &carol];
    // Alice pins what Bob is just editing or deleting, and either gets through
    // first.
    for (n, first) in [&alice, &bob, &alice, &bob].into_iter().enumerate() {
        let id = bob.send_text(&group, &format!("Room {n}"), None).unwrap();
        settle(&people);
        let deletes = n >= 2;
        at_once(&net, || {
            alice.pin_message(&group, &id).unwrap();
            match deletes {
                true => bob.delete_message(&group, &id).unwrap(),
                false => bob.edit_message(&group, &id, &format!("Room {n}, upstairs")).unwrap(),
            }
        });
        let then = if std::ptr::eq(first, &alice) { &bob } else { &alice };
        settle(&[first, then]);
        pass(&people, 10_000);
        let new = add(&net, &carol, &group, &format!("new{n}"));
        let expected: Vec<String> = (0..=n.min(1)).rev().map(|n| format!("Room {n}, upstairs")).collect();
        for client in [&alice, &bob, &carol, &new] {
            assert_eq!(pinned(client, &group), expected, "round {n}");
        }
        settle(&people);
    }
}

#[test]
fn a_device_that_missed_an_edit_leaves_the_pin_alone() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let [first, second] = ["one", "two"].map(|text| alice.send_text(&group, text, None).unwrap());
    settle(&[&alice, &bob, &carol]);
    alice.edit_message(&group, &first, "one, as it is now").unwrap();
    alice.pin_message(&group, &first).unwrap();
    alice.pin_message(&group, &second).unwrap();
    settle(&[&alice, &bob, &carol]);
    // Carol's device never got that edit, say because it was off too long.
    drop(carol);
    let old = "UPDATE messages SET text = 'one' WHERE content_id = ?1";
    assert_eq!(net.db("carol").execute(old, [hex::decode(&first).unwrap()]).unwrap(), 1);
    let carol = net.open("carol");
    let dave = add(&net, &alice, &group, "dave");

    // She's the first to hear of another edit, and of a message that's deleted.
    alice.edit_message(&group, &second, "two, as it is now").unwrap();
    alice.sync(0).unwrap();
    for _ in 0..3 {
        pass(&[&carol], 10_000);
    }
    let everyone = [&alice, &bob, &carol, &dave];
    settle(&everyone);
    let both = ["two, as it is now", "one, as it is now"];
    assert_eq!(pinned(&dave, &group), both);
    let third = bob.send_text(&group, "three", None).unwrap();
    settle(&everyone);
    bob.pin_message(&group, &third).unwrap();
    settle(&everyone);
    bob.delete_message(&group, &third).unwrap();
    bob.sync(0).unwrap();
    for _ in 0..3 {
        pass(&[&carol], 10_000);
    }
    settle(&everyone);
    assert_eq!(pinned(&dave, &group), both);
    // She sees what her device has.
    assert_eq!(pinned(&carol, &group), ["two, as it is now", "one"]);
}

#[test]
fn a_pin_goes_when_its_message_disappears() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let id = alice.send_text(&group, "the code is marmalade", None).unwrap();
    settle(&[&alice, &bob]);
    pass(&[&alice, &bob], DAY);
    bob.pin_message(&group, &id).unwrap();
    settle(&[&alice, &bob]);
    let carol = add(&net, &alice, &group, "carol");
    carol.skip_time(DAY);
    let everyone = [&alice, &bob, &carol];
    settle(&everyone);
    for client in everyone {
        let pin = client.pinned_messages(&group).unwrap().remove(0);
        let left = pin.disappears_at_ms.unwrap() - now_ms();
        assert!((left - WEEK).abs() < HOUR, "{left}");
        assert_eq!(pin.message.is_some(), !std::ptr::eq(client, &carol));
    }
    for name in ["alice", "bob", "carol"] {
        assert!(!holding(&net, name, "marmalade").is_empty(), "{name}");
    }

    // At its time nobody shows it any more, with or without a connection.
    at_once(&net, || {
        for client in everyone {
            client.skip_time(WEEK - DAY);
            client.let_messages_go().unwrap();
            assert!(client.pinned_messages(&group).unwrap().is_empty());
        }
    });
    // And then it goes from the chat, and from every device.
    pass(&everyone, 10_000);
    pass(&everyone, 0);
    for (client, name) in [(&alice, "alice"), (&bob, "bob"), (&carol, "carol")] {
        assert!(said(client, &group).is_empty());
        client.let_messages_go().unwrap();
        assert_eq!(holding(&net, name, "marmalade"), [""; 0], "{name}");
    }
    let dave = add(&net, &alice, &group, "dave");
    assert!(dave.pinned_messages(&group).unwrap().is_empty());
    assert!(refused(alice.pin_message(&group, &id)).contains("that message has disappeared"));
}

#[test]
fn a_pin_goes_with_the_first_copy_that_does() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let id = alice.send_text(&group, "the code is marmalade", None).unwrap();
    alice.sync(0).unwrap();
    // Bob's phone was off for two days, so his copy stays that much longer.
    pass(&[&alice, &bob], 2 * DAY);
    bob.pin_message(&group, &id).unwrap();
    settle(&[&alice, &bob]);
    let goes = |client: &Client| client.pinned_messages(&group).unwrap()[0].disappears_at_ms.unwrap();
    assert!((goes(&bob) - goes(&alice) - 2 * DAY).abs() < HOUR);
    pass(&[&alice, &bob], 5 * DAY);
    assert!(alice.pinned_messages(&group).unwrap().is_empty());
    pass(&[&alice, &bob], 10_000);
    assert!(bob.pinned_messages(&group).unwrap().is_empty());
    assert_eq!((said(&alice, &group).len(), said(&bob, &group).len()), (0, 1));
}

/// Nobody asked for what a device does by itself, so nothing is said when it
/// can't.
#[test]
fn a_device_that_may_not_tidy_up_any_more_keeps_quiet() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = timed(&net, ["alice", "bob", "carol"]);
    let id = alice.send_text(&group, "the code is marmalade", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    alice.pin_message(&group, &id).unwrap();
    settle(&[&alice, &bob, &carol]);
    // It's time on Bob's and Carol's devices, and each is about to see to the
    // pin. Just then that's left to admins, and hers says it's too early.
    for client in [&bob, &carol] {
        client.skip_time(WEEK + HOUR);
        client.let_messages_go().unwrap();
    }
    alice.set_permission(&group, Permission::Edit, true).unwrap();
    pass(&[&bob, &carol], 10_000);
    for client in [&bob, &carol] {
        let lines = system_lines(client, &group);
        assert_eq!(
            lines.last().unwrap(),
            "alice let only admins change the group’s name, picture, pins and description"
        );
    }
    settle(&[&alice]);
    assert_eq!(pinned(&alice, &group), ["the code is marmalade"]);
}

#[test]
fn someone_new_takes_out_a_pin_nobody_else_can() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let id = alice.send_text(&group, "the code is marmalade", None).unwrap();
    settle(&[&alice, &bob]);
    alice.pin_message(&group, &id).unwrap();
    settle(&[&alice, &bob]);
    let carol = add(&net, &alice, &group, "carol");
    // Those who had the message have left, and it was never on hers.
    for client in [&alice, &bob] {
        client.leave_conversation(&group).unwrap();
        settle(&[client, &carol]);
    }
    assert_eq!(pinned(&carol, &group), ["the code is marmalade"]);
    carol.skip_time(WEEK + HOUR);
    assert!(carol.pinned_messages(&group).unwrap().is_empty());
    // It goes with the next change to the chat.
    let dave = add(&net, &carol, &group, "dave");
    pass(&[&carol, &dave], 10_000);
    for name in ["carol", "dave"] {
        assert_eq!(holding(&net, name, "marmalade"), [""; 0], "{name}");
    }
}

#[test]
fn a_chat_has_ten_pins_at_most() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let ids: Vec<String> = (1..=13).map(|n| alice.send_text(&group, &format!("number {n}"), None).unwrap()).collect();
    settle(&[&alice, &bob]);
    for id in &ids[..9] {
        alice.pin_message(&group, id).unwrap();
    }
    settle(&[&alice, &bob]);
    // Both take the last place.
    at_once(&net, || {
        alice.pin_message(&group, &ids[9]).unwrap();
        bob.pin_message(&group, &ids[10]).unwrap();
    });
    settle(&[&alice, &bob]);
    let full = "10 messages are pinned already, the most a chat can have";
    for client in [&alice, &bob] {
        let numbers: Vec<String> = (1..=10).rev().map(|n| format!("number {n}")).collect();
        assert_eq!(pinned(client, &group), numbers);
        assert_eq!(not_allowed(client.pin_message(&group, &ids[11])), full);
    }
    assert_eq!(last_notices(&bob, &group, 1), [format!("That didn’t work: {full}")]);
    // One that goes makes room.
    alice.delete_message(&group, &ids[3]).unwrap();
    alice.pin_message(&group, &ids[11]).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(pinned(&bob, &group)[..2], ["number 12", "number 10"]);
    bob.unpin_message(&group, &ids[0]).unwrap();
    settle(&[&alice, &bob]);
    bob.pin_message(&group, &ids[12]).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(pinned(&alice, &group).len(), 10);
}

#[test]
fn only_what_someone_said_can_be_pinned() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let root = alice.send_text(&group, "Where to?", None).unwrap();
    let deleted = alice.send_text(&group, "nowhere", None).unwrap();
    alice.delete_message(&group, &deleted).unwrap();
    settle(&[&alice, &bob]);
    let notice = alice.messages(&group, 50).unwrap().into_iter().find(|m| m.system).unwrap().id;
    let why = |id: &str| refused(alice.pin_message(&group, id));
    assert_eq!(why(&notice), "only what someone said can be pinned");
    assert_eq!(why(&deleted), "that message was deleted");
    assert_eq!(why(&"ab".repeat(16)), "no such message");
    at_once(&net, || {
        let waiting = alice.send_text(&group, "on its way", None).unwrap();
        assert_eq!(why(&waiting), "that message hasn't been sent yet");
    });

    // Files say what they are, a poll what it asks, and a long text how it
    // begins.
    let photo = a_file(&net, "sea.jpg", AttachmentKind::Photo);
    let photo = alice.send_media(&group, "", vec![photo], &SendOptions::default()).unwrap();
    alice.send_pending().unwrap();
    // Characters that don't show aren't shown to anyone by its copy either.
    let odd = alice.send_text(&group, "all\u{202e} fine\u{e0041}", None).unwrap();
    let options = answers(&["Goa", "Gokarna"]);
    let poll = bob.send_poll(&group, "Which one?", &options, false, &SendOptions::default()).unwrap();
    let long = alice.send_text(&group, &"on and on ".repeat(100), None).unwrap();
    let reply = bob.send(&group, "Goa then", &under(&root)).unwrap();
    settle(&[&alice, &bob]);
    for id in [&photo, &poll, &long, &reply, &odd] {
        bob.pin_message(&group, id).unwrap();
    }
    settle(&[&alice, &bob]);
    let carol = add(&net, &alice, &group, "carol");
    assert_eq!(pinned(&carol, &group)[0], "all fine");
    alice.unpin_message(&group, &odd).unwrap();
    settle(&[&alice, &bob, &carol]);
    let theirs = pinned(&alice, &group);
    assert_eq!((&*theirs[0], &*theirs[2], &*theirs[3]), ("Goa then", "📊 Which one?", "Photo"));
    assert_eq!(theirs[1], "on and on ".repeat(100).trim_end());
    // It's in every change to the chat from here on, so it's kept short.
    let size = "SELECT length(rules) FROM chat_rules WHERE conversation_id = ?1";
    let size: i64 = net.db("carol").query_row(size, [hex::decode(&group).unwrap()], |r| r.get(0)).unwrap();
    assert!((500..1000).contains(&size), "{size}");
    let hers = pinned(&carol, &group);
    assert_eq!((&*hers[0], &*hers[3]), ("Goa then", "Photo"));
    assert!(hers[1].ends_with("on and…") && hers[1].len() <= 500, "{}", hers[1]);
    // Written out, as an older app shows it.
    assert!(hers[2].starts_with("📊 Which one?") && hers[2].contains("Gokarna"), "{}", hers[2]);
    let in_thread = alice.pinned_messages(&group).unwrap().remove(0).message.unwrap();
    assert_eq!(in_thread.thread_root.as_ref(), Some(&root));

    // Nothing of vanish mode is kept.
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.set_vanish_mode(&chat, true).unwrap();
    let secret = alice.send_text(&chat, "psst", None).unwrap();
    settle(&[&alice, &bob]);
    let why = refused(bob.pin_message(&chat, &secret));
    assert_eq!(why, "in vanish mode nothing is kept, so a message can't be pinned");
}

#[test]
fn who_may_change_a_group_pins_in_it() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let id = bob.send_text(&group, "Mine", None).unwrap();
    settle(&everyone);
    // Bob pins it and says what the group is about just as that's left to
    // admins.
    at_once(&net, || {
        alice.set_permission(&group, Permission::Edit, true).unwrap();
        bob.pin_message(&group, &id).unwrap();
        bob.set_description(&group, "Bob’s group").unwrap();
    });
    settle(&everyone);
    let late = format!("That didn’t work: {EDIT}");
    assert_eq!(last_notices(&bob, &group, 2), [late.clone(), late]);
    assert_eq!(not_allowed(bob.pin_message(&group, &id)), EDIT);
    assert_eq!(not_allowed(bob.set_description(&group, "Bob’s group")), EDIT);
    alice.pin_message(&group, &id).unwrap();
    settle(&everyone);
    assert_eq!(not_allowed(bob.unpin_message(&group, &id)), EDIT);

    // A changed app gets nowhere with it, but for itself.
    bob.inject_fault(Some("break-the-rules"));
    bob.unpin_message(&group, &id).unwrap();
    bob.sync(0).unwrap();
    for client in [&alice, &carol] {
        client.sync(0).unwrap();
        assert_eq!(pinned(client, &group), ["Mine"]);
        assert_eq!(client.chat_rules(&group).unwrap().description, "");
    }
}

#[test]
fn a_pin_of_someone_we_blocked_says_nothing_of_them() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let before = bob.send_text(&group, "from before", None).unwrap();
    settle(&everyone);
    alice.set_blocked("bob", true).unwrap();
    let after = bob.send_text(&group, "from after", None).unwrap();
    settle(&everyone);
    for id in [&before, &after] {
        carol.pin_message(&group, id).unwrap();
        settle(&everyone);
    }
    let theirs = alice.pinned_messages(&group).unwrap();
    assert_eq!(theirs.len(), 2);
    for pin in theirs {
        assert!(pin.blocked && pin.message.is_none(), "{pin:?}");
        assert_eq!((pin.sender.as_str(), pin.text.as_str()), ("", ""));
    }
    assert_eq!(pinned(&carol, &group), ["from after", "from before"]);
    alice.set_blocked("bob", false).unwrap();
    let both = [("bob".into(), "from after".into(), false), ("bob".into(), "from before".into(), true)];
    assert_eq!(pins(&alice, &group), both);
}

#[test]
fn a_direct_chat_has_pins_too_and_keeps_them() {
    let net = Net::with_rules();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let mut chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let [first, second, third] =
        ["the first", "the second", "the third"].map(|text| alice.send_text(&chat, text, None).unwrap());
    settle(&[&alice, &bob]);
    bob.pin_message(&chat, &first).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(last_notices(&alice, &chat, 1), ["bob pinned a message"]);
    assert_eq!(refused(alice.set_description(&chat, "Us")), "that’s only for groups");

    // Bob falls behind, and starts it over. What's pinned by then comes along
    // from Alice's devices, each of which would do it, and so does what one of
    // them was just pinning.
    let mac = net.link(&alice, "alice-mac", true);
    settle(&[&alice, &mac]);
    alice.pin_message(&chat, &second).unwrap();
    settle(&[&alice, &mac]);
    messenger_server::forget_messages_before(&net.server_db, i64::MAX).unwrap();
    settle(&[&bob]);
    assert!(bob.conversation(&chat).unwrap().fell_behind);
    at_once(&net, || alice.pin_message(&chat, &third).unwrap());
    chat = bob.start_over(&chat).unwrap();
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    pass(&everyone, 10_000);
    pass(&everyone, 10_000);
    for client in everyone {
        assert_eq!(client.current_conversation_id(&chat).unwrap(), chat);
        assert_eq!(pinned(client, &chat), ["the third", "the second", "the first"]);
        let lines = system_lines(client, &chat);
        let said = lines.iter().filter(|l| l.contains("pinned 2 messages") || l.contains("pinned 3 messages"));
        assert_eq!(said.count(), 1, "{lines:?}");
    }

    // Whoever leaves a chat may have deleted what it said, so its pins don't
    // come back with it, whether or not Alice's devices have seen that.
    for they_know in [false, true] {
        let again = alice.send_text(&chat, "to look at", None).unwrap();
        alice.pin_message(&chat, &again).unwrap();
        settle(&everyone);
        assert_eq!(pinned(&bob, &chat)[0], "to look at");
        bob.delete_conversation(&chat).unwrap();
        settle(&everyone[if they_know { 0 } else { 2 }..]);
        chat = bob.start_direct_chat("alice").unwrap();
        settle(&everyone);
        pass(&everyone, 10_000);
        for client in everyone {
            assert!(client.pinned_messages(&chat).unwrap().is_empty());
        }
        assert!(said(&alice, &chat).contains(&"the first".to_string()));
        assert_eq!(said(&bob, &chat), Vec::<String>::new());
    }
}

#[test]
fn pins_of_two_direct_chats_come_together() {
    let net = Net::with_rules();
    for n in 0..2 {
        // Both start one before they see the other's.
        let names = ["alice", "bob"].map(|name| format!("{name}{n}"));
        let [alice, bob] = names.each_ref().map(|name| net.register(name));
        let mac = net.link(&bob, &format!("bob-mac{n}"), true);
        settle(&[&bob, &mac]);
        alice.inject_fault(Some("commit-created"));
        let a = alice.start_direct_chat(&names[1]).unwrap();
        drop(alice);
        let b = bob.start_direct_chat(&names[0]).unwrap();
        settle(&[&bob, &mac]);
        // Bob and his Mac talk and pin in theirs before Alice is back.
        let his = bob.send_text(&b, "his", None).unwrap();
        settle(&[&bob, &mac]);
        mac.pin_message(&b, &his).unwrap();
        settle(&[&mac, &bob]);
        let alice = net.open(&names[0]);
        let everyone = [&alice, &bob, &mac];
        for _ in 0..3 {
            pass(&everyone, 10_000);
        }
        let chat = alice.current_conversation_id(&a).unwrap();
        for client in everyone {
            assert_eq!(client.current_conversation_id(&b).unwrap(), chat);
            assert_eq!(pinned(client, &chat), ["his"]);
        }
    }
}

#[test]
fn someone_with_new_keys_gets_nothing_that_was_pinned() {
    for claims_to_carry_on in [false, true] {
        let net = Net::with_rules();
        let alice = net.register("alice");
        let bob = net.open("bob");
        let recovery = bob.register("bob").unwrap().recovery_key;
        let old = alice.start_direct_chat("bob").unwrap();
        settle(&[&alice, &bob]);
        let id = alice.send_text(&old, "the code is marmalade", None).unwrap();
        settle(&[&alice, &bob]);
        alice.pin_message(&old, &id).unwrap();
        settle(&[&alice, &bob]);
        // Bob loses his phone, or someone says so.
        drop(bob);
        let mut new = net.open("bob-new");
        new.recover("bob", &recovery).unwrap();
        let chat = if claims_to_carry_on {
            // As his old phone would, had it only been off for too long.
            drop(new);
            let row = "INSERT INTO conversations (id, kind, title, peer_username, mailbox, epoch, created_at, \
                       updated_at, fell_behind) VALUES (?1, 1, 'alice', 'alice', x'00', 1, 0, 0, 1)";
            net.db("bob-new").execute(row, [hex::decode(&old).unwrap()]).unwrap();
            new = net.open("bob-new");
            new.start_over(&old).unwrap()
        } else {
            new.start_direct_chat("alice").unwrap()
        };
        settle(&[&new, &alice]);
        for _ in 0..3 {
            pass(&[&alice, &new], 10_000);
        }
        assert!(said(&alice, &chat).contains(&"the code is marmalade".to_string()));
        assert!(system_lines(&alice, &chat).contains(&"Your safety number with bob changed".to_string()));
        for client in [&alice, &new] {
            assert!(client.pinned_messages(&chat).unwrap().is_empty());
        }
        assert_eq!(holding(&net, "bob-new", "marmalade"), [""; 0]);
    }
}

#[test]
fn a_group_says_what_it_is_about() {
    let net = Net::with_rules();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let about = |client: &Client| client.chat_rules(&group).unwrap().description;
    assert_eq!(about(&alice), "");
    let text = "*Tides* and boats. The table is on https://tides.example/goa";
    bob.set_description(&group, &format!("  {text}\u{202e}\n")).unwrap();
    settle(&[&alice, &bob]);
    let carol = add(&net, &alice, &group, "carol");
    let everyone = [&alice, &bob, &carol];
    settle(&everyone);
    for client in everyone {
        assert_eq!(about(client), text);
        let rules = client.chat_rules(&group).unwrap();
        let runs: Vec<_> = rules.description_blocks.into_iter().flat_map(|b| b.runs).collect();
        assert!(runs[0].bold && runs[0].text == "Tides", "{runs:?}");
        assert_eq!(runs.last().unwrap().link.as_deref(), Some("https://tides.example/goa"));
        assert!(rules.admins.is_empty());
    }
    assert!(system_lines(&alice, &group).contains(&"bob changed the description".to_string()));

    // Just text needs no parts, and as much as fits is as typed.
    let long = "é".repeat(2000);
    assert_eq!(
        refused(alice.set_description(&group, &format!("{long}e"))),
        "a description can have 2000 characters at most"
    );
    alice.set_description(&group, &long).unwrap();
    settle(&everyone);
    let rules = carol.chat_rules(&group).unwrap();
    assert_eq!((rules.description, rules.description_blocks.len()), (long, 0));
    alice.set_description(&group, " \n ").unwrap();
    settle(&everyone);
    assert_eq!(about(&carol), "");
    assert_eq!(last_notices(&bob, &group, 1), ["alice removed the description"]);
    // The same again is no news.
    let changes = epoch(&alice, &group);
    bob.set_description(&group, "").unwrap();
    settle(&everyone);
    assert_eq!(epoch(&alice, &group), changes);

    // Two people at once: the later one counts, and what else was changed
    // stays.
    let id = alice.send_text(&group, "Low tide at six", None).unwrap();
    settle(&everyone);
    at_once(&net, || {
        alice.set_description(&group, "Tides").unwrap();
        bob.set_description(&group, "Boats").unwrap();
        carol.pin_message(&group, &id).unwrap();
    });
    settle(&everyone);
    for client in everyone {
        assert_eq!(about(client), "Boats");
        assert_eq!(pinned(client, &group), ["Low tide at six"]);
    }
    bob.leave_conversation(&group).unwrap();
    settle(&everyone);
    assert_eq!((about(&bob), about(&alice)), (String::new(), "Boats".into()));
}
