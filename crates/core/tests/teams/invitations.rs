//! Invitations: from whoever they say they're from, or not at all, and nobody
//! can keep someone from getting any.

use super::*;

/// Someone with a changed app, who puts `whose` name and account into
/// everything it writes.
fn passing_for(net: &Net, dir: &str, whose: &str) -> Client {
    net.register(dir);
    let read = |key: &str| -> Vec<u8> {
        net.db(whose).query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).unwrap()
    };
    for key in ["account_id", "username"] {
        net.db(dir).execute("UPDATE meta SET value = ?2 WHERE key = ?1", params![key, read(key)]).unwrap();
    }
    net.open(dir)
}

fn chats(client: &Client) -> Vec<String> {
    client.conversations().unwrap().into_iter().map(|c| c.title).collect()
}

fn texts(client: &Client, chat: &str) -> Vec<String> {
    client.messages(chat, 100).unwrap().into_iter().filter(|m| !m.system).map(|m| m.text).collect()
}

/// How often `username` was looked up since the last time we asked.
fn lookups(net: &Net, username: &str) -> usize {
    std::mem::take(&mut *net.relay.looked_up.lock().unwrap()).iter().filter(|name| *name == username).count()
}

#[test]
fn nobody_invites_us_as_someone_else() {
    let net = Net::new();
    let (alice, bob, carol) = (net.register("alice"), net.register("bob"), net.register("carol"));
    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "It's me", None).unwrap();
    settle(&[&alice, &bob]);

    let mallory = passing_for(&net, "mallory", "bob");
    let forged = mallory.start_direct_chat("alice").unwrap();
    mallory.send_text(&forged, "I have a new number", None).unwrap();
    let group = mallory.create_group("Family", &["alice".into(), "carol".into()], "").unwrap();
    mallory.send_text(&group, "All of you", None).unwrap();
    // Carol doesn't know bob yet.
    mallory.start_direct_chat("carol").unwrap();
    settle(&[&alice, &bob, &carol, &mallory]);
    assert_eq!((chats(&alice), chats(&carol)), (vec!["bob".to_string()], Vec::new()));
    let with_bob = alice.conversations().unwrap().remove(0);
    assert_eq!((with_bob.id.as_str(), with_bob.active, with_bob.safety_changed_ms), (chat.as_str(), true, None));
    assert_eq!(texts(&alice, &chat), ["It's me"]);
    assert!(!system_lines(&alice, &chat).iter().any(|line| line.contains("safety number")));

    // What alice writes reaches bob, and nobody else.
    alice.send_text(&chat, "Here you go", None).unwrap();
    settle(&[&alice, &bob, &mallory]);
    assert_eq!(texts(&bob, &chat), ["It's me", "Here you go"]);
    assert_eq!(texts(&mallory, &forged), ["I have a new number"]);
    // His own invitations are as good as ever.
    let first = bob.start_direct_chat("carol").unwrap();
    let group = bob.create_group("Trip", &["alice".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    assert!(carol.conversation(&first).is_ok());
    assert!([&alice, &carol].iter().all(|client| client.conversation(&group).unwrap().active));
}

/// Whoever we look up, the server knows we did.
#[test]
fn only_someone_new_is_looked_up() {
    let net = Net::new();
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    lookups(&net, "bob");
    bob.start_direct_chat("alice").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(lookups(&net, "bob"), 1);

    let group = bob.create_group("Trip", &["alice".into()], "").unwrap();
    settle(&[&alice, &bob]);
    let mac = net.link(&alice, "alice-mac", true);
    settle(&[&alice, &bob, &mac]);
    assert!([&alice, &mac].iter().all(|client| client.conversation(&group).unwrap().active));
    assert_eq!(lookups(&net, "bob"), 0);
}

#[test]
fn an_invitation_waits_until_the_server_can_say_who_its_from() {
    let net = Net::new();
    let (alice, bob, carol) = (net.register("alice"), net.register("bob"), net.register("carol"));
    let with_carol = carol.start_direct_chat("alice").unwrap();
    settle(&[&alice, &carol]);
    let with_bob = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&with_bob, "Hello?", None).unwrap();
    let group = carol.create_group("Trip", &["alice".into()], "").unwrap();

    // Everything else goes on meanwhile.
    net.relay.no_directory.store(true, Ordering::Relaxed);
    settle(&[&alice]);
    carol.send_text(&with_carol, "Seen the news?", None).unwrap();
    settle(&[&carol, &alice]);
    assert_eq!(texts(&alice, &with_carol), ["Seen the news?"]);
    assert_eq!(chats(&alice), ["carol"]);

    net.relay.no_directory.store(false, Ordering::Relaxed);
    settle(&[&alice]);
    assert_eq!(chats(&alice), ["carol"], "it doesn't ask again right away");
    alice.skip_time(15_000);
    settle(&[&alice]);
    assert_eq!(texts(&alice, &with_bob), ["Hello?"]);
    assert!(alice.conversation(&group).unwrap().active);
}

/// They invited us, and then lost their phone or closed their account.
#[test]
fn an_invitation_from_keys_that_are_gone_is_passed_over() {
    let net = Net::new();
    let (alice, dave, carol) = (net.register("alice"), net.register("dave"), net.register("carol"));
    let old_phone = net.open("bob");
    let recovery_key = old_phone.register("bob").unwrap().recovery_key;
    old_phone.start_direct_chat("alice").unwrap();
    dave.start_direct_chat("alice").unwrap();
    carol.start_direct_chat("alice").unwrap();
    dave.delete_account().unwrap();
    let new_phone = net.open("bob-again");
    new_phone.recover("bob", &recovery_key).unwrap();
    settle(&[&alice]);
    assert_eq!(chats(&alice), ["carol"]);

    let chat = new_phone.start_direct_chat("alice").unwrap();
    new_phone.send_text(&chat, "On my new phone", None).unwrap();
    settle(&[&new_phone, &alice]);
    assert_eq!(texts(&alice, &chat), ["On my new phone"]);
    assert_eq!(alice.conversation(&chat).unwrap().safety_changed_ms, None);
}

/// Posts aren't signed, and anyone can see where someone's invitations go.
#[test]
fn nobody_can_keep_invitations_from_someone() {
    let net = Net::new();
    let (alice, bob, carol) = (net.register("alice"), net.register("bob"), net.register("carol"));
    let inbox: Vec<u8> =
        net.db("alice").query_row("SELECT value FROM meta WHERE key = 'intro_inbox'", [], |r| r.get(0)).unwrap();
    let commit = PostMessage {
        client_msg_id: vec![3; 16],
        kind: MessageKind::Commit,
        prev_commit_seq: None,
        payload: b"in the way".to_vec(),
        wake: Vec::new(),
        ring: false,
    };
    let url = format!("{}/v1/mailboxes/{}/messages", net.url, messenger_protocol::b64::encode(&inbox));
    let posted = ureq::post(url).header("content-type", "application/json").send(serde_json::to_vec(&commit).unwrap());
    assert_eq!(posted.unwrap().status(), 200);
    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "Hi", None).unwrap();
    settle(&[&bob, &alice]);
    assert_eq!(texts(&alice, &chat), ["Hi"]);

    // On a server from before that was looked at, it names the one in the
    // way, and the next. While they keep coming, the invitation waits.
    *net.relay.in_the_way.lock().unwrap() = vec![4, 5];
    let chat = carol.start_direct_chat("alice").unwrap();
    assert!(!carol.waiting_to_send().unwrap());
    alice.sync(0).unwrap();
    assert!(alice.conversation(&chat).unwrap().active);
    *net.relay.in_the_way.lock().unwrap() = (6..1000).collect();
    let group = carol.create_group("Trip", &["alice".into()], "").unwrap();
    assert!(carol.waiting_to_send().unwrap());
    settle(&[&alice]);
    assert!(alice.conversation(&group).is_err());
    net.relay.in_the_way.lock().unwrap().clear();
    settle(&[&carol, &alice]);
    assert!(!carol.waiting_to_send().unwrap());
    assert!(alice.conversation(&group).unwrap().active);
}
