//! 1:1 chats with the same person, of which one goes on.

use super::{disappearing::DAY, *};

/// The server keeps nothing of what was sent until now.
pub(crate) fn forget(net: &Net) {
    messenger_server::forget_messages_before(&net.server_db, i64::MAX).unwrap();
}

/// The 1:1 chats it shows.
pub(crate) fn directs(client: &Client) -> Vec<String> {
    let chats = client.conversations().unwrap().into_iter();
    chats.filter(|c| c.kind == ConversationKind::Direct).map(|c| c.id).collect()
}

/// Alice, and Bob, who fell behind in their chat: the server kept nothing of
/// how her laptop came into it.
fn left_behind(net: &Net) -> (Client, Client, Client, String) {
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "Hi Bob", None).unwrap();
    settle(&[&alice, &bob]);
    let laptop = net.link(&alice, "alice-laptop", true);
    settle(&[&alice, &laptop]);
    (alice, laptop, bob, chat)
}

/// Bob hasn't opened the app since he signed up. What Alice wrote is gone by
/// the time he does, and so is her invitation. Then he writes to her.
#[test]
fn someone_who_never_heard_of_our_chat_can_start_one() {
    // The ids are random, and which is smaller mustn't matter here.
    for round in 0..6 {
        let net = Net::new();
        let (alice, bob) = (net.register("alice"), net.register("bob"));
        let hers = alice.start_direct_chat("bob").unwrap();
        alice.send_text(&hers, "Hi Bob", None).unwrap();
        settle(&[&alice]);
        forget(&net);
        for client in [&alice, &bob] {
            client.skip_time(40 * DAY);
        }
        settle(&[&bob]);
        assert!(directs(&bob).is_empty());
        let his = bob.start_direct_chat("alice").unwrap();
        bob.send_text(&his, "Hello Alice", None).unwrap();
        settle(&[&alice, &bob]);
        alice.send_text(&hers, "There you are", None).unwrap();
        settle(&[&alice, &bob]);
        assert_eq!([directs(&alice), directs(&bob)], [[his.clone()], [his.clone()]], "{round}");
        assert_eq!(said(&bob, &his), ["Hello Alice", "There you are"]);
        assert_eq!(said(&alice, &his), ["Hi Bob", "Hello Alice", "There you are"]);
    }
}

/// Bob had to start the chat again twice, and Alice's laptop only hears of the
/// second time. The chat it has looks fine to it, but nobody else is in it.
#[test]
fn a_device_that_missed_a_restart_takes_the_newest_chat() {
    // This goes on until the chat it has is the one with the smaller id.
    loop {
        let net = Net::new();
        let (alice, laptop, bob, chat) = left_behind(&net);
        let everyone = [&alice, &laptop, &bob];
        let mut current = chat.clone();
        for round in ["first", "second"] {
            forget(&net);
            for client in everyone {
                client.skip_time(40 * DAY);
            }
            settle(&[&bob]);
            current = bob.start_over(&current).unwrap();
            bob.send_text(&current, round, None).unwrap();
            settle(&[&bob, &alice]);
            if round == "first" {
                // Something changes, so that Bob falls behind again.
                net.link(&alice, "alice-tablet", true);
                settle(&[&alice]);
            }
        }
        settle(&[&laptop]);
        laptop.send_text(&current, "Here too", None).unwrap();
        settle(&everyone);
        for client in everyone {
            assert_eq!(directs(client), [current.clone()]);
            assert_eq!(said(client, &current).last().unwrap(), "Here too");
        }
        if chat < current {
            return;
        }
    }
}

/// Alice deleted the chat while Bob's phone was off. He starts it again, and
/// she sees that, but nothing of what she deleted.
#[test]
fn a_chat_that_was_deleted_starts_again_empty() {
    let net = Net::new();
    let (alice, laptop, bob, chat) = left_behind(&net);
    alice.delete_conversation(&chat).unwrap();
    settle(&[&alice, &laptop]);
    forget(&net);
    settle(&[&bob]);
    let fresh = bob.start_over(&chat).unwrap();
    bob.send_text(&fresh, "Hello?", None).unwrap();
    settle(&[&alice, &laptop, &bob]);
    assert_eq!([directs(&alice), directs(&laptop)], [[fresh.clone()], [fresh.clone()]]);
    assert_eq!(said(&alice, &fresh), ["Hello?"]);
    alice.send_text(&fresh, "Hi", None).unwrap();
    settle(&[&alice, &laptop, &bob]);
    assert_eq!(said(&bob, &fresh), ["Hi Bob", "Hello?", "Hi"]);
}

/// A chat that goes on as another is the same chat to us: locked, muted, and
/// with the icon and colour it had.
#[test]
fn a_chat_that_starts_again_looks_the_same() {
    let net = Net::new();
    let (alice, laptop, bob, chat) = left_behind(&net);
    alice.set_locked(&chat, true).unwrap();
    alice.mute_conversation(&chat, Some(MUTED_FOREVER)).unwrap();
    alice.set_icon(&chat, Some("bolt")).unwrap();
    alice.set_card_colour(&chat, Some("lilac")).unwrap();
    settle(&[&alice, &laptop]);
    forget(&net);
    settle(&[&bob]);
    let fresh = bob.start_over(&chat).unwrap();
    settle(&[&bob]);
    for client in [&alice, &laptop] {
        // From the moment it's there.
        client.sync(0).unwrap();
        let c = client.conversation(&fresh).unwrap();
        assert_eq!((c.locked, c.muted_until_ms), (true, Some(MUTED_FOREVER)));
        assert_eq!((c.icon.as_deref(), c.card_colour.as_deref()), (Some("bolt"), Some("lilac")));
    }
}

/// Alice, her laptop and Bob, with a chat in which Bob has a photo too.
fn with_a_photo(net: &Net) -> ([Client; 3], String) {
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let laptop = net.link(&alice, "alice-laptop", true);
    let everyone = [alice, laptop, bob];
    let [alice, laptop, bob] = &everyone;
    settle(&[alice, laptop, bob]);
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "Hi Bob", None).unwrap();
    settle(&[alice, laptop, bob]);
    let lake = a_file(net, "lake.jpg", AttachmentKind::Photo);
    let photo = bob.send_media(&chat, "Look", vec![lake], &SendOptions::default()).unwrap();
    bob.send_pending().unwrap();
    settle(&[alice, laptop, bob]);
    alice.download_attachment(&chat, &photo, 0).unwrap();
    assert_eq!(files(net, "alice", "").len(), 1);
    (everyone, chat)
}

/// Alice deletes the chat while Bob's phone is off, and then has something to
/// tell him after all. She needn't wait until his phone knows.
#[test]
fn a_chat_that_was_just_deleted_can_be_started_again() {
    // Which id is smaller mustn't matter.
    for round in 0..4 {
        let net = Net::new();
        let (everyone, chat) = with_a_photo(&net);
        let [alice, laptop, bob] = &everyone;
        let everyone = [alice, laptop, bob];

        alice.delete_conversation(&chat).unwrap();
        // What was in it is gone at once, not when Bob's phone comes on.
        let here: u32 = net.db("alice").query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap();
        assert_eq!((here, files(&net, "alice", "")), (0, Vec::new()));
        settle(&[alice, laptop]);
        let again = alice.start_direct_chat("bob").unwrap();
        assert_ne!(again, chat);
        alice.send_text(&again, "One more thing", None).unwrap();
        settle(&[alice, laptop]);
        settle(&everyone);
        settle(&everyone);
        assert_eq!(said(alice, &again), ["One more thing"], "{round}");
        for client in [laptop, bob] {
            assert_eq!(said(client, &again), ["Hi Bob", "Look", "One more thing"], "{round}");
        }
        bob.send_text(&again, "Yes?", None).unwrap();
        settle(&everyone);
        for client in everyone {
            assert_eq!(directs(client), std::slice::from_ref(&again));
            assert_eq!(said(client, &again).last().unwrap(), "Yes?");
            assert!(!system_lines(client, &again).iter().any(|line| line.contains("left")));
        }
    }
}

/// The same for one she ended without deleting it: that carries on.
#[test]
fn a_chat_that_was_just_ended_can_be_started_again() {
    let net = Net::new();
    let (everyone, chat) = with_a_photo(&net);
    let [alice, laptop, bob] = &everyone;
    let everyone = [alice, laptop, bob];
    alice.leave_conversation(&chat).unwrap();
    // Without a connection nothing changes.
    let offline = |client: &Client, start: &dyn Fn(&Client) -> messenger_core::Result<String>| {
        net.relay.down.store(true, Ordering::Relaxed);
        let result = start(client);
        net.relay.down.store(false, Ordering::Relaxed);
        assert!(matches!(result, Err(Error::Server { status: 502, .. })), "{result:?}");
    };
    offline(alice, &|alice| alice.start_direct_chat("bob"));
    assert!(alice.conversation(&chat).unwrap().leaving);

    let again = alice.start_direct_chat("bob").unwrap();
    assert_ne!(again, chat);
    alice.send_text(&again, "One more thing", None).unwrap();
    settle(&everyone);
    settle(&everyone);
    for client in everyone {
        assert_eq!(directs(client), std::slice::from_ref(&again));
        assert_eq!(said(client, &again), ["Hi Bob", "Look", "One more thing"]);
    }

    // Nor does it when one that Bob fell behind in is to be started again.
    let net = Net::new();
    let (_alice, _laptop, bob, chat) = left_behind(&net);
    forget(&net);
    settle(&[&bob]);
    net.relay.down.store(true, Ordering::Relaxed);
    assert!(matches!(bob.start_over(&chat), Err(Error::Server { status: 502, .. })));
    net.relay.down.store(false, Ordering::Relaxed);
    let shown = bob.conversation(&chat).unwrap();
    assert!(shown.active && shown.fell_behind);
    // And a second tap doesn't start a second one.
    let tapped =
        std::thread::scope(|s| [(); 2].map(|()| s.spawn(|| bob.start_over(&chat))).map(|tap| tap.join().unwrap()));
    assert_eq!(tapped.iter().filter(|started| started.is_ok()).count(), 1, "{tapped:?}");
    assert_eq!(directs(&bob).len(), 1);
}
