//! Someone who lost their devices, used their recovery key on a new one, and
//! is added to their groups again. What they lost may be in anyone's hands.

use super::{
    rules::{last_notices, led_group, not_allowed},
    *,
};

const HINT: &str = "Once you’re sure it’s really them, add them again there: that takes the old devices out.";
const AGAIN: &str = "added dave again, with new keys. The devices dave had before are out.";

/// Dave with a phone and a laptop, and the recovery key.
fn dave(net: &Net) -> ([Client; 2], String) {
    let phone = net.open("dave");
    let key = phone.register("dave").unwrap().recovery_key;
    phone.set_push_target(super::phone()).unwrap();
    let laptop = net.link(&phone, "dave-laptop", false);
    ([phone, laptop], key)
}

/// Dave on a new phone.
fn dave_again(net: &Net, key: &str) -> Client {
    let phone = net.open("dave-new");
    phone.recover("dave", key).unwrap();
    phone
}

/// Everyone in a group as this device sees it, and who has other keys there
/// than in its 1:1 chat with them.
fn people(client: &Client, group: &str) -> Vec<(String, bool)> {
    client.members(group).unwrap().into_iter().map(|m| (m.username, m.other_keys)).collect()
}

fn named(people: &[(&str, bool)]) -> Vec<(String, bool)> {
    people.iter().map(|(name, new)| (name.to_string(), *new)).collect()
}

#[test]
fn what_someone_lost_is_out_once_they_are_added_again() {
    let net = Net::new();
    let (alice, carol) = (net.register("alice"), net.register("carol"));
    let ([lost, laptop], key) = dave(&net);
    alice.start_direct_chat("dave").unwrap();
    let group = alice.create_group("Climbing", &["carol".into(), "dave".into()], "").unwrap();
    let left = alice.create_group("Left", &["dave".into()], "").unwrap();
    let theirs = lost.create_group("Without alice", &["carol".into()], "").unwrap();
    settle(&[&alice, &carol, &lost, &laptop]);
    alice.leave_conversation(&left).unwrap();
    settle(&[&lost, &alice]);

    let dave = dave_again(&net, &key);
    // Until he writes, his friends can't know.
    assert_eq!(people(&alice, &group), named(&[("alice", false), ("carol", false), ("dave", false)]));
    let chat = dave.start_direct_chat("alice").unwrap();
    dave.send_text(&chat, "I lost my phone", None).unwrap();
    settle(&[&alice, &carol, &dave, &lost, &laptop]);
    let hint = format!("dave’s old devices are still in “Climbing”. {HINT}");
    let changed = "Your safety number with dave changed".to_string();
    assert_eq!(last_notices(&alice, &chat, 3), [changed, hint, "dave started this chat".to_string()]);
    assert_eq!(people(&alice, &group), named(&[("alice", false), ("carol", false), ("dave", true)]));
    // Carol has no chat with him to know it from, until he writes to her too.
    assert_eq!(people(&carol, &group), named(&[("carol", false), ("alice", false), ("dave", false)]));
    let with_carol = dave.start_direct_chat("carol").unwrap();
    settle(&[&dave, &carol]);
    let both = format!("dave’s old devices are still in “Without alice”, “Climbing”. {HINT}");
    assert_eq!(system_lines(&carol, &with_carol), [both, "dave started this chat".to_string()]);
    assert_eq!(people(&carol, &group), named(&[("carol", false), ("alice", false), ("dave", true)]));
    alice.send_text(&group, "Read by whoever has the old phone", None).unwrap();
    settle(&[&lost, &laptop]);
    assert_eq!((said(&lost, &group).len(), said(&laptop, &group).len()), (1, 1));

    // Nor is it woken for the group any more.
    let wakes = || -> i64 {
        let of_his = "SELECT COUNT(*) FROM wake_tokens WHERE username = 'dave' AND hex(conversation_id) = upper(?1)";
        net.db("alice").query_row(of_his, [&group], |r| r.get(0)).unwrap()
    };
    assert_eq!(wakes(), 1);
    alice.add_members(&group, &["dave".into()]).unwrap();
    assert_eq!(wakes(), 0);
    settle(&[&alice, &carol, &dave, &lost, &laptop]);
    for old in [&lost, &laptop] {
        assert!(!old.conversation(&group).unwrap().active);
        assert_eq!(last_notices(old, &group, 1), ["alice removed you"]);
    }
    assert_eq!(last_notices(&alice, &group, 1), [format!("You {AGAIN}")]);
    assert_eq!(last_notices(&carol, &group, 1), [format!("alice {AGAIN}")]);
    assert_eq!(last_notices(&dave, &group, 1), ["alice added you"]);
    assert_eq!(people(&alice, &group), named(&[("alice", false), ("carol", false), ("dave", false)]));

    alice.send_text(&group, "Only for dave", None).unwrap();
    dave.send_text(&group, "Thanks", None).unwrap();
    settle(&[&alice, &carol, &dave, &lost, &laptop]);
    assert_eq!(said(&dave, &group), ["Only for dave", "Thanks"]);
    assert_eq!(said(&carol, &group).last().unwrap(), "Thanks");
    assert_eq!((said(&lost, &group).len(), said(&laptop, &group).len()), (1, 1));

    // Once more changes nothing, and his next device just comes along.
    let epoch = alice.chat_check(&group).unwrap().epoch;
    alice.add_members(&group, &["dave".into()]).unwrap();
    settle(&[&alice, &carol, &dave]);
    assert_eq!(alice.chat_check(&group).unwrap().epoch, epoch);
    let tablet = net.link(&dave, "dave-tablet", false);
    settle(&[&dave, &tablet, &alice, &carol]);
    alice.send_text(&group, "Both of them", None).unwrap();
    settle(&[&alice, &dave, &tablet]);
    assert_eq!([&dave, &tablet].map(|d| said(d, &group).last().unwrap().clone()), ["Both of them", "Both of them"]);
    // A group of theirs that alice isn't in is for the others to see to.
    assert!(lost.conversation(&theirs).unwrap().active);
}

/// An older app puts the new phone beside the lost one. Adding them once more
/// puts that right.
#[test]
fn a_lost_phone_that_stayed_goes_when_they_are_added_once_more() {
    let net = Net::new();
    let (alice, bob, carol) = (net.register("alice"), net.register("bob"), net.register("carol"));
    let ([lost, laptop], key) = dave(&net);
    let group = alice.create_group("Climbing", &["bob".into(), "carol".into(), "dave".into()], "").unwrap();
    settle(&[&alice, &bob, &carol, &lost, &laptop]);
    // The new phone gets Bob's old place, before those of the lost ones.
    bob.leave_conversation(&group).unwrap();
    settle(&[&alice, &bob, &carol, &lost, &laptop]);
    let dave = dave_again(&net, &key);
    carol.inject_fault(Some("break-the-rules"));
    carol.add_members(&group, &["dave".into()]).unwrap();
    carol.inject_fault(None);
    dave.start_direct_chat("alice").unwrap();
    settle(&[&alice, &carol, &dave, &lost, &laptop]);
    let alone = |client: &Client| client.conversation(&group).unwrap().active;
    assert_eq!([&dave, &lost, &laptop].map(alone), [true; 3]);
    assert_eq!(people(&alice, &group), named(&[("alice", false), ("carol", false), ("dave", true)]));

    alice.add_members(&group, &["dave".into()]).unwrap();
    settle(&[&alice, &carol, &dave, &lost, &laptop]);
    assert_eq!([&dave, &lost, &laptop].map(alone), [true, false, false]);
    assert_eq!(people(&alice, &group), named(&[("alice", false), ("carol", false), ("dave", false)]));
}

/// Alice's phone goes off in the middle of adding Dave. By the time it's on
/// again he has lost his, and Carol has added him with his new keys: what
/// Alice's phone still has to do is about someone who's gone.
#[test]
fn an_old_add_brings_no_lost_phone_back() {
    let net = Net::new();
    let (alice, carol) = (net.register("alice"), net.register("carol"));
    let ([lost, laptop], key) = dave(&net);
    let new = carol.create_group("New to him", &["alice".into()], "").unwrap();
    let again = carol.create_group("Has his old phone", &["alice".into(), "dave".into()], "").unwrap();
    settle(&[&alice, &carol, &lost, &laptop]);

    // For the first time in one group,
    alice.inject_fault(Some("commit-created"));
    alice.add_members(&new, &["dave".into()]).unwrap();
    drop(alice);
    let second = net.open("dave-2");
    second.recover("dave", &key).unwrap();
    carol.add_members(&new, &["dave".into()]).unwrap();
    let alice = net.open("alice");
    settle(&[&alice, &carol, &second, &lost]);
    let is_in = |client: &Client, group: &str| client.conversation(group).is_ok_and(|c| c.active);
    assert_eq!((is_in(&second, &new), is_in(&lost, &new)), (true, false));

    // and again, but he has lost that one too meanwhile, in the other.
    alice.inject_fault(Some("commit-created"));
    alice.add_members(&again, &["dave".into()]).unwrap();
    drop(alice);
    let third = net.open("dave-3");
    third.recover("dave", &key).unwrap();
    carol.add_members(&again, &["dave".into()]).unwrap();
    let alice = net.open("alice");
    settle(&[&alice, &carol, &second, &third, &lost]);
    assert_eq!([&third, &second, &lost].map(|d| is_in(d, &again)), [true, false, false]);
    alice.send_text(&again, "Is it you?", None).unwrap();
    settle(&[&alice, &third, &carol]);
    assert_eq!(said(&third, &again), ["Is it you?"]);
}

/// Two friends hear of it and both add him.
#[test]
fn two_who_add_someone_again_at_once_do_it_once() {
    let net = Net::new();
    let (alice, carol) = (net.register("alice"), net.register("carol"));
    let ([lost, laptop], key) = dave(&net);
    let group = alice.create_group("Climbing", &["carol".into(), "dave".into()], "").unwrap();
    settle(&[&alice, &carol, &lost, &laptop]);
    let dave = dave_again(&net, &key);
    carol.inject_fault(Some("commit-created"));
    carol.add_members(&group, &["dave".into()]).unwrap();
    drop(carol);
    alice.add_members(&group, &["dave".into()]).unwrap();
    let carol = net.open("carol");
    settle(&[&alice, &carol, &dave, &lost, &laptop]);
    assert_eq!(last_notices(&carol, &group, 1), [format!("alice {AGAIN}")]);
    assert_eq!(system_lines(&alice, &group).iter().filter(|line| line.contains(AGAIN)).count(), 1);
    dave.send_text(&group, "Once is enough", None).unwrap();
    settle(&[&dave, &alice, &carol]);
    for friend in [&alice, &carol] {
        assert_eq!(said(friend, &group), ["Once is enough"]);
        assert_eq!(people(friend, &group).iter().filter(|(name, _)| name == "dave").count(), 1);
    }
}

/// In a chat that admins lead it's for them to do, and whoever comes back
/// with new keys is no admin any more.
#[test]
fn only_admins_let_someone_in_with_new_keys() {
    let net = Net::with_rules();
    let ([alice, bob], group) = &net.group(["alice", "bob"]);
    // Adding people is for everyone here.
    alice.set_permission(group, Permission::Edit, true).unwrap();
    let ([lost, laptop], key) = dave(&net);
    alice.add_members(group, &["dave".into()]).unwrap();
    settle(&[alice, bob, &lost, &laptop]);
    alice.set_admin(group, "dave", true).unwrap();
    settle(&[alice, bob, &lost, &laptop]);

    // With an app from before rules he can't come in yet, and what he lost
    // doesn't count as one of his devices that's in already.
    let dave = net.open("dave-new");
    dave.play_knowing_rules(false);
    dave.recover("dave", &key).unwrap();
    let why = not_allowed(alice.add_members(group, &["dave".into()]));
    assert_eq!(why, "dave needs the newest version of the app first");
    dave.play_knowing_rules(true);
    for friend in ["alice", "bob"] {
        dave.start_direct_chat(friend).unwrap();
    }
    settle(&[alice, bob, &dave, &lost, &laptop]);
    assert!(lost.conversation(group).unwrap().active);
    let why = not_allowed(bob.add_members(group, &["dave".into()]));
    assert_eq!(why, "dave has new keys, so only admins can add them again");

    alice.add_members(group, &["dave".into()]).unwrap();
    settle(&[alice, bob, &dave, &lost, &laptop]);
    assert_eq!(last_notices(bob, group, 2), [format!("alice {AGAIN}"), "alice removed dave as an admin".to_string()]);
    let leads = |client: &Client| client.chat_rules(group).unwrap().may_lead;
    assert_eq!((leads(alice), leads(&dave)), (true, false));
    assert!(!lost.conversation(group).unwrap().active && !laptop.conversation(group).unwrap().active);
    dave.send_text(group, "Back", None).unwrap();
    settle(&[&dave, bob]);
    assert_eq!(said(bob, group), ["Back"]);
}

/// Bob has no say in the group Alice leads, and has put one of his own right
/// before Dave writes to him.
#[test]
fn the_hint_names_only_groups_that_are_ours_to_change() {
    let net = Net::with_rules();
    let (people_in_it, led) = led_group(&net, ["alice", "bob"]);
    let [alice, bob] = &people_in_it;
    let ([lost, _laptop], key) = dave(&net);
    alice.add_members(&led, &["dave".into()]).unwrap();
    bob.start_direct_chat("dave").unwrap();
    let ours = bob.create_group("Ours", &["dave".into()], "").unwrap();
    let also = bob.create_group("Also ours", &["dave".into()], "").unwrap();
    settle(&[alice, bob, &lost]);
    let dave = dave_again(&net, &key);
    bob.add_members(&also, &["dave".into()]).unwrap();
    // Until he writes, their 1:1 chat is what's from before.
    assert_eq!(people(bob, &also), named(&[("bob", false), ("dave", true)]));
    assert_eq!(people(bob, &ours), named(&[("bob", false), ("dave", false)]));
    let chat = dave.start_direct_chat("bob").unwrap();
    settle(&[&dave, bob]);
    let hint = format!("dave’s old devices are still in “Ours”. {HINT}");
    assert_eq!(last_notices(bob, &chat, 2), [hint, "dave started this chat".to_string()]);
    assert_eq!(people(bob, &also), named(&[("bob", false), ("dave", false)]));
    assert_eq!(people(bob, &ours), named(&[("bob", false), ("dave", true)]));
}
