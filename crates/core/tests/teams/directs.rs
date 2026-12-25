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
