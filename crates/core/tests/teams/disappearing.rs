//! Messages that disappear after a while.

use super::{
    rules::{at_once, channel, last_notices, not_allowed, open, thread, under, RULES},
    *,
};

pub(crate) const DAY: i64 = 24 * HOUR;
pub(crate) const WEEK: i64 = 7 * DAY;
const DAY_S: u32 = 24 * 60 * 60;
const WEEK_S: u32 = 7 * DAY_S;

/// Time passes for these devices, and then they look.
pub(crate) fn pass(clients: &[&Client], ms: i64) {
    for client in clients {
        client.skip_time(ms);
    }
    settle(clients);
}

/// A group whose messages disappear after a week, with nothing unread.
pub(crate) fn timed<const N: usize>(net: &Net, names: [&str; N]) -> ([Client; N], String) {
    let (people, group) = net.group(names);
    people[0].set_message_timer(&group, WEEK_S).unwrap();
    settle(&people.each_ref());
    read(&people.each_ref(), &group);
    (people, group)
}

/// How long from now a message goes, on a device whose clock is `ahead`, to
/// the hour: a busy computer takes a minute for some of these tests.
fn goes_in(client: &Client, chat: &str, id: &str, ahead: i64) -> Option<i64> {
    let at = message(client, chat, id).disappears_at_ms?;
    let left = at - now_ms() - ahead;
    Some((left + HOUR / 2).div_euclid(HOUR) * HOUR)
}

/// How many rows of a device's database are about a message, by table.
fn rows_about(net: &Net, name: &str, id: &str) -> Vec<(String, i64)> {
    let db = net.db(name);
    let mut stmt = db
        .prepare(
            "SELECT t.name, c.name FROM sqlite_master t, pragma_table_info(t.name) c \
             WHERE t.type = 'table' AND c.name IN ('content_id', 'target', 'reply_to', 'thread_root', 'thread')",
        )
        .unwrap();
    let columns = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    let mut rows = Vec::new();
    for (table, column) in columns.map(|c: rusqlite::Result<(String, String)>| c.unwrap()) {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1");
        let count = db.query_row(&sql, [hex::decode(id).unwrap()], |r| r.get(0)).unwrap();
        if count > 0 {
            rows.push((table, count));
        }
    }
    let sql = "SELECT COUNT(*) FROM settings WHERE item = ?1 AND length(value) > 0";
    let count = db.query_row(sql, [hex::decode(id).unwrap()], |r| r.get(0)).unwrap();
    rows.extend((count > 0).then(|| ("settings".to_string(), count)));
    rows
}

/// The files in a device's folder that hold `word` somewhere. A few digits
/// turn up in times and ids too, so it has to be a longer word.
pub(crate) fn holding(net: &Net, name: &str, word: &str) -> Vec<String> {
    assert!(word.len() > 7 && word.chars().all(char::is_alphabetic));
    let mut found = Vec::new();
    let mut folders = vec![net.dir.path().join(name)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if std::fs::read(&path).unwrap().windows(word.len()).any(|bytes| bytes == word.as_bytes()) {
                found.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    found
}

#[test]
fn what_is_written_while_a_chat_has_a_timer_disappears() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let say = |text: &str| {
        let id = alice.send_text(&group, text, None).unwrap();
        settle(&everyone);
        id
    };
    let before = say("before");
    // Nobody leads the group, so anyone may set it, and doesn't lead it for
    // that.
    bob.set_message_timer(&group, WEEK_S).unwrap();
    settle(&everyone);
    for (client, who) in [(&alice, "bob"), (&bob, "You"), (&carol, "bob")] {
        assert_eq!(client.chat_rules(&group).unwrap(), RulesView { disappear_after_s: WEEK_S, ..open() });
        assert_eq!(client.conversation(&group).unwrap().disappear_after_s, WEEK_S);
        assert_eq!(last_notices(client, &group, 1), [format!("{who} set messages to disappear after 1 week")]);
    }
    // Another timer changes nothing about what's there already.
    let week = say("for a week");
    carol.set_message_timer(&group, DAY_S).unwrap();
    settle(&everyone);
    let day = say("for a day");
    alice.set_message_timer(&group, 0).unwrap();
    settle(&everyone);
    let after = say("after");
    let changes = ["You set messages to disappear after 1 day", "alice turned off disappearing messages"];
    assert_eq!(last_notices(&carol, &group, 2), changes);
    for client in everyone {
        let left = [&before, &week, &day, &after].map(|id| goes_in(client, &group, id, 0));
        assert_eq!(left, [None, Some(WEEK), Some(DAY), None]);
    }

    pass(&everyone, DAY - 5 * MINUTE);
    for client in everyone {
        assert_eq!(said(client, &group), ["before", "for a week", "for a day", "after"]);
        client.skip_time(5 * MINUTE);
        // The app hears which chat to load again, once, and doesn't wait for
        // that until someone writes.
        let start = std::time::Instant::now();
        assert_eq!(client.sync(20_000).unwrap().updated_conversations, std::slice::from_ref(&group));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(client.sync(0).unwrap().updated_conversations.is_empty());
        assert_eq!(said(client, &group), ["before", "for a week", "after"]);
    }
    let notices = system_lines(&bob, &group);
    pass(&everyone, WEEK);
    for client in everyone {
        assert_eq!(said(client, &group), ["before", "after"]);
    }
    assert_eq!(system_lines(&bob, &group), notices, "notices stay");
}

#[test]
fn who_leads_a_group_sets_its_timer() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = channel(&net, ["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    assert_eq!(not_allowed(bob.set_message_timer(&group, WEEK_S)), RULES);
    alice.set_message_timer(&group, WEEK_S).unwrap();
    settle(&everyone);
    assert_eq!(bob.chat_rules(&group).unwrap().disappear_after_s, WEEK_S);
    for after_s in [1, 59 * 60, 367 * DAY_S] {
        assert_eq!(refused(alice.set_message_timer(&group, after_s)), "messages can stay from an hour to a year");
    }

    // Whoever comes later is told before they write.
    let dave = net.register("dave");
    alice.add_members(&group, &["dave".into()]).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert_eq!(last_notices(&dave, &group, 2), ["alice added you", "Messages here disappear after 1 week"]);
    assert_eq!(last_notices(&bob, &group, 1), ["alice added dave"]);
    // Another device of someone's isn't new.
    let mac = net.link(&bob, "bob-mac", true);
    settle(&[&alice, &bob, &carol, &dave, &mac]);
    assert_eq!(system_lines(&mac, &group), system_lines(&bob, &group));

    // A changed app sets one so short that nobody would see a thing: an hour
    // it is.
    let op = r#"{"Rules":{"change":{"Timer":{"after_s":1,"instead_of":null}}}}"#;
    let chat = hex::decode(&group).unwrap();
    let insert = "INSERT INTO ops (conversation_id, op, state, created_at) VALUES (?1, ?2, 1, 0)";
    net.db("alice").execute(insert, params![chat, op]).unwrap();
    settle(&everyone);
    let id = alice.send_text(&group, "gone in a second", None).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(client.chat_rules(&group).unwrap().disappear_after_s, 60 * 60);
        assert_eq!(goes_in(client, &group, &id, 0), Some(HOUR));
    }
    alice.set_message_timer(&group, WEEK_S).unwrap();
    settle(&everyone);
    assert_eq!(bob.chat_rules(&group).unwrap().disappear_after_s, WEEK_S);
}

#[test]
fn the_shorter_of_two_timers_set_at_once_stays() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = timed(&net, ["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    for (hers, his, stays) in [
        (DAY_S, 4 * WEEK_S, DAY_S),
        // Off is the longest there is.
        (0, WEEK_S, WEEK_S),
        (4 * WEEK_S, 0, 4 * WEEK_S),
        (0, 0, 0),
    ] {
        for first in [&alice, &bob] {
            carol.set_message_timer(&group, 90 * DAY_S).unwrap();
            settle(&everyone);
            let both = [(&alice, hers), (&bob, his)];
            at_once(&net, || {
                both.iter().for_each(|(client, after_s)| client.set_message_timer(&group, *after_s).unwrap())
            });
            settle(&[first]);
            settle(&everyone);
            for client in everyone {
                assert_eq!(client.chat_rules(&group).unwrap().disappear_after_s, stays, "{hers} and {his}");
            }
        }
    }
    // What one person sets counts in the order they set it, sent or not.
    at_once(&net, || {
        for after_s in [DAY_S, 4 * WEEK_S, WEEK_S, 0, 4 * WEEK_S] {
            alice.set_message_timer(&group, after_s).unwrap();
        }
    });
    settle(&everyone);
    for client in everyone {
        assert_eq!(client.chat_rules(&group).unwrap().disappear_after_s, 4 * WEEK_S);
    }
}

#[test]
fn each_device_counts_from_when_it_got_a_message() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    settle(&[&alice, &bob, &mac]);
    // What hasn't gone out doesn't disappear either.
    net.relay.down.store(true, Ordering::Relaxed);
    let id = alice.send_text(&group, "Here I am", None).unwrap();
    alice.skip_time(2 * WEEK);
    assert!(alice.let_messages_go().unwrap().is_empty());
    assert_eq!(goes_in(&alice, &group, &id, 0), None);
    net.relay.down.store(false, Ordering::Relaxed);
    settle(&[&alice]);
    assert_eq!(goes_in(&alice, &group, &id, 2 * WEEK), Some(WEEK));
    // Bob's phone was off for five days, and her other device for a month.
    pass(&[&bob], 2 * WEEK + 5 * DAY);
    assert_eq!(goes_in(&bob, &group, &id, 2 * WEEK + 5 * DAY), Some(WEEK));
    pass(&[&alice], WEEK);
    assert!(said(&alice, &group).is_empty());
    assert_eq!(said(&bob, &group), ["Here I am"]);
    pass(&[&bob], WEEK);
    assert!(said(&bob, &group).is_empty());
    pass(&[&mac], 6 * WEEK);
    assert_eq!(said(&mac, &group), ["Here I am"]);
    assert_eq!(goes_in(&mac, &group, &id, 6 * WEEK), Some(WEEK));
    pass(&[&mac], WEEK);
    assert!(said(&mac, &group).is_empty());
}

#[test]
fn messages_disappear_without_a_connection_too() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    alice.send_text(&group, "soon gone", None).unwrap();
    settle(&[&alice, &bob]);
    net.relay.down.store(true, Ordering::Relaxed);
    bob.skip_time(WEEK);
    assert!(bob.sync(0).is_err());
    assert!(said(&bob, &group).is_empty());
    // That sync could tell nobody.
    assert_eq!(bob.let_messages_go().unwrap(), std::slice::from_ref(&group));
    assert!(bob.let_messages_go().unwrap().is_empty());

    // Its time comes while the app is closed: it's gone when it opens.
    drop(alice);
    net.db("alice").execute("UPDATE disappearing SET at_ms = ?1", [now_ms() - 1]).unwrap();
    let alice = net.open("alice");
    assert!(said(&alice, &group).is_empty());
    let last = "You set messages to disappear after 1 week";
    assert_eq!(alice.conversation(&group).unwrap().last_message.as_deref(), Some(last));
}

#[test]
fn a_message_goes_with_all_there_is_about_it() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &mac];
    settle(&everyone);
    read(&everyone, &group);
    let text = alice.send_text(&group, "A zebrafish *soup*, @bob?", None).unwrap();
    let answer = bob.send_text(&group, "Which zebrafish?", None).unwrap();
    let poll = alice.send_poll(&group, "One zebrafish or two?", &answers(&["one", "two"]), false, &under(&text));
    let poll = poll.unwrap();
    let page = NewPreview {
        url: "https://zebrafish.example/".into(),
        title: "All about zebrafish".into(),
        description: String::new(),
        picture: None,
    };
    for client in everyone {
        client.set_link_previews(true).unwrap();
    }
    let link = alice.send_with_preview(&group, &page.url, &SendOptions::default(), Some(page.clone())).unwrap();
    let photo = a_file(&net, "zebrafish.jpg", AttachmentKind::Photo);
    let photo = alice.send_media(&group, "My zebrafish", vec![photo], &SendOptions::default()).unwrap();
    alice.send_pending().unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        client.download_attachment(&group, &photo, 0).unwrap();
        client.react(&group, &text, Some("🐟")).unwrap();
        client.vote(&group, &poll, &[1]).unwrap();
        client.set_draft(&group, Some(&text), "No zebrafish for me", None).unwrap();
    }
    bob.save_message(&group, &text, Some(now_ms() + DAY)).unwrap();
    alice.edit_message(&group, &text, "A zebrafish *salad*, @bob?").unwrap();
    settle(&everyone);
    alice.mark_read(&group).unwrap();
    let shown: Vec<String> = mac.take_notifications(10).unwrap().into_iter().map(|n| n.message_id).collect();
    assert_eq!(shown.len(), 3, "not the first one: bob has answered that on his phone");
    assert_eq!(mac.still_unread(&shown).unwrap().len(), 3);
    assert_eq!(saved(&mac), ["A zebrafish *salad*, @bob?"]);
    assert!(rows_about(&net, "bob-mac", &text).contains(&("settings".to_string(), 1)));
    assert_eq!(look(&mac, &[]).show.len(), 1);
    assert!(found(&mac, "zebrafish").len() > 3);
    for (client, name) in [(&alice, "alice"), (&bob, "bob"), (&mac, "bob-mac")] {
        assert_eq!(message(client, &group, &text).reactions.len(), 1);
        assert!(message(client, &group, &link).preview.is_some());
        assert_eq!(files(&net, name, "").len(), 1, "the photo");
        assert!(!holding(&net, name, "zebrafish").is_empty());
    }

    pass(&everyone, WEEK);
    for (client, name) in [(&alice, "alice"), (&bob, "bob"), (&mac, "bob-mac")] {
        assert!(said(client, &group).is_empty());
        assert_eq!(counts(client, &group), (0, 0, 0));
        assert!(found(client, "zebrafish").is_empty());
        for id in [&text, &answer, &poll, &link, &photo] {
            assert_eq!(rows_about(&net, name, id), [("disappearing".to_string(), 1)], "only that it went");
        }
        assert!(files(&net, name, "").is_empty());
        // Nor is it left in what the database calls free.
        assert!(holding(&net, name, "zebrafish").is_empty(), "{:?}", holding(&net, name, "zebrafish"));
    }
    assert!(mac.still_unread(&shown).unwrap().is_empty());
    assert!(notified(&bob).is_empty());
    assert!(saved(&mac).is_empty() && saved(&bob).is_empty());
    assert!(look(&mac, &[]).show.is_empty());
    // Its id isn't kept for ever.
    pass(&everyone, 60 * DAY);
    for name in ["alice", "bob", "bob-mac"] {
        assert!(rows_about(&net, name, &text).is_empty());
    }
}

#[test]
fn edits_and_deletes_dont_change_a_messages_time() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let everyone = [&alice, &bob];
    let [first, second] = ["first", "second"].map(|text| alice.send_text(&group, text, None).unwrap());
    settle(&everyone);
    pass(&everyone, 5 * DAY);
    alice.edit_message(&group, &first, "changed").unwrap();
    alice.delete_message(&group, &second).unwrap();
    settle(&everyone);
    for client in everyone {
        for id in [&first, &second] {
            assert_eq!(goes_in(client, &group, id, 5 * DAY), Some(2 * DAY));
        }
        assert!(message(client, &group, &second).deleted && !message(client, &group, &second).disappeared);
    }
    // What's said about it after it went comes to nothing. Bob's went first.
    bob.skip_time(2 * DAY);
    bob.sync(0).unwrap();
    assert!(said(&bob, &group).is_empty());
    alice.edit_message(&group, &first, "changed again").unwrap();
    alice.react(&group, &first, Some("👍")).unwrap();
    settle(&everyone);
    alice.delete_message(&group, &first).unwrap();
    settle(&everyone);
    assert!(said(&bob, &group).is_empty());
    assert_eq!(rows_about(&net, "bob", &first), [("disappearing".to_string(), 1)]);
    // The screen may show it for a moment longer.
    let gone = "that message has disappeared";
    assert_eq!(refused(bob.react(&group, &first, Some("👍"))), gone);
    assert_eq!(refused(bob.save_message(&group, &first, None)), gone);
    assert_eq!(refused(bob.reply_in_thread(&group, &first, "Hello?")), gone);
    alice.skip_time(2 * DAY);
    alice.sync(0).unwrap();
    assert_eq!(refused(alice.edit_message(&group, &first, "And again")), gone);
    alice.delete_message(&group, &first).unwrap();
}

#[test]
fn a_threads_first_message_leaves_its_place() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = timed(&net, ["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let root = alice.send_text(&group, "Where to?", None).unwrap();
    settle(&everyone);
    pass(&everyone, 3 * DAY);
    let reply = bob.reply_in_thread(&group, &root, "Goa").unwrap();
    let quote = carol.send_text(&group, "The beach!", Some(&root)).unwrap();
    settle(&everyone);
    pass(&everyone, 4 * DAY);
    for client in everyone {
        // The first message went, and the thread under it goes on.
        let place = message(client, &group, &root);
        assert!(place.disappeared && place.deleted && !place.deleted_by_admin, "{place:?}");
        assert_eq!((place.text.as_str(), place.sender.as_str(), place.disappears_at_ms), ("", "alice", None));
        assert_eq!(place.thread.unwrap().reply_count, 1);
        assert_eq!(thread(client, &group, &root), ["", "Goa"]);
        // It's quoted as what it is now.
        let quoted = message(client, &group, &quote).reply_to.unwrap();
        assert_eq!((quoted.sender.as_str(), quoted.text.as_str()), ("alice", "Message disappeared"));
    }
    assert_eq!(refused(bob.react(&group, &root, Some("👍"))), "that message has disappeared");
    assert_eq!(refused(alice.edit_message(&group, &root, "Where to now?")), "that message has disappeared");
    alice.delete_message(&group, &root).unwrap();
    assert!(message(&alice, &group, &root).disappeared);
    // Someone can still write in it, and then it stays as long as that.
    let last = carol.reply_in_thread(&group, &root, "Or Hampi").unwrap();
    settle(&everyone);
    pass(&everyone, 3 * DAY);
    for client in everyone {
        assert_eq!(thread(client, &group, &root), ["", "Or Hampi"]);
        assert_eq!(rows_about(&net, "bob", &reply), [("disappearing".to_string(), 1)]);
        client.set_draft(&group, Some(&root), "I was about to say", None).unwrap();
    }
    pass(&everyone, 4 * DAY);
    for (client, name) in [(&alice, "alice"), (&bob, "bob"), (&carol, "carol")] {
        assert!(said(client, &group).is_empty());
        let gone = "that message has disappeared";
        assert_eq!(refused(client.thread_messages(&group, &root, 10)), gone);
        assert_eq!(refused(client.messages_around(&group, &root, 5, 5)), gone);
        for id in [&root, &last] {
            assert_eq!(rows_about(&net, name, id), [("disappearing".to_string(), 1)]);
        }
    }
}

#[test]
fn a_late_reply_finds_its_place() {
    let net = Net::with_rules();
    for announces in [false, true] {
        let names = ["alice", "bob", "carol"].map(|name| format!("{name}{announces}"));
        let ([alice, bob, carol], group) = timed(&net, names.each_ref().map(|name| name.as_str()));
        let everyone = [&alice, &bob, &carol];
        if announces {
            alice.set_permission(&group, Permission::Post, true).unwrap();
        }
        settle(&everyone);
        let root = alice.send_text(&group, "The plan", None).unwrap();
        settle(&[&alice, &bob]);
        // Carol's phone was off for a while, so hers stays longer.
        pass(&[&carol], 5 * DAY);
        pass(&everyone, WEEK - DAY);
        pass(&[&alice, &bob], DAY);
        assert!(said(&bob, &group).is_empty());
        let reply = carol.reply_in_thread(&group, &root, "I'm in").unwrap();
        settle(&everyone);
        for client in [&alice, &bob] {
            let place = message(client, &group, &root);
            assert!(place.disappeared, "{place:?}");
            assert_eq!((place.sender.as_str(), place.thread.unwrap().reply_count), ("", 1));
            assert_eq!(said(client, &group), [""], "the reply is in its thread, not in the chat");
            assert_eq!(thread(client, &group, &root), ["", "I'm in"]);
        }
        assert_eq!(thread(&carol, &group, &root), ["The plan", "I'm in"]);
        // That's all the others hear of it from then on.
        let last = alice.conversation(&group).unwrap();
        assert_eq!((last.last_message.as_deref(), last.last_sender), (Some("I'm in"), Some(names[2].clone())));
        // Hers goes as well, and at last the reply does.
        pass(&[&carol], DAY);
        assert_eq!(thread(&carol, &group, &root), ["", "I'm in"]);
        pass(&everyone, WEEK);
        for (client, name) in everyone.into_iter().zip(&names) {
            assert!(said(client, &group).is_empty());
            for id in [&root, &reply] {
                assert_eq!(rows_about(&net, name, id), [("disappearing".to_string(), 1)]);
            }
        }
    }
}

#[test]
fn what_a_place_stands_for_can_still_be_there_elsewhere() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = timed(&net, ["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    alice.set_admin(&group, "alice", true).unwrap();
    settle(&everyone);
    let root = bob.send_text(&group, "The plan", None).unwrap();
    settle(&[&bob, &alice]);
    pass(&[&alice, &bob], 3 * DAY);
    // Carol gets it only now, so hers stays for longer.
    carol.skip_time(3 * DAY);
    settle(&[&carol]);
    alice.reply_in_thread(&group, &root, "I like it").unwrap();
    settle(&everyone);
    pass(&everyone, 4 * DAY);
    let looks = |client: &Client| {
        let place = message(client, &group, &root);
        (place.text, place.deleted, place.disappeared, place.edited, place.reactions.len())
    };
    let place = (String::new(), true, true, false, 0);
    assert_eq!([looks(&alice), looks(&bob)], [place.clone(), place.clone()]);
    assert_eq!(looks(&carol).0, "The plan");
    // She may say something about it, which is nothing to the others.
    carol.react(&group, &root, Some("👍")).unwrap();
    carol.mark_read(&group).unwrap();
    settle(&everyone);
    assert_eq!([looks(&alice), looks(&bob)], [place.clone(), place.clone()]);
    assert_eq!(looks(&carol).4, 1);
    // And it can still be deleted for her, by whoever may.
    alice.set_admin(&group, "carol", true).unwrap();
    settle(&everyone);
    carol.delete_message(&group, &root).unwrap();
    settle(&everyone);
    assert_eq!([looks(&alice), looks(&bob)], [place.clone(), place.clone()]);
    assert_eq!(looks(&carol), (String::new(), true, false, false, 0));
    pass(&everyone, WEEK);
    for (client, name) in [(&alice, "alice"), (&bob, "bob"), (&carol, "carol")] {
        assert!(said(client, &group).is_empty());
        assert_eq!(rows_about(&net, name, &root), [("disappearing".to_string(), 1)]);
    }

    // What someone we blocked answers leaves no place behind.
    let root = bob.send_text(&group, "Another plan", None).unwrap();
    settle(&[&bob, &alice]);
    pass(&[&alice], WEEK);
    pass(&[&carol], 0);
    alice.set_blocked("carol", true).unwrap();
    carol.reply_in_thread(&group, &root, "Let me see").unwrap();
    settle(&everyone);
    assert!(said(&alice, &group).is_empty());
    assert_eq!(thread(&bob, &group, &root), ["Another plan", "Let me see"]);
}

#[test]
fn a_message_that_waits_may_find_its_thread_gone() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let everyone = [&alice, &bob];
    let root = bob.send_text(&group, "How did it go?", None).unwrap();
    settle(&everyone);
    let how = SendOptions { at_ms: Some(now_ms() + 8 * DAY), ..under(&root) };
    alice.send(&group, "It went well", &how).unwrap();
    let how = SendOptions { at_ms: Some(now_ms() + 8 * DAY + MINUTE), reply_to: Some(&root), ..Default::default() };
    alice.send(&group, "As I said", &how).unwrap();
    settle(&everyone);
    pass(&everyone, 8 * DAY + MINUTE);
    pass(&everyone, 1000);
    for client in everyone {
        assert_eq!(said(client, &group), ["", "As I said"]);
        assert_eq!(thread(client, &group, &root), ["", "It went well"]);
        let answer = client.messages(&group, 10).unwrap().pop().unwrap();
        assert_eq!(answer.reply_to.unwrap().text, "Message disappeared");
    }
    // It counts from when it went out, not from when it was written.
    let id = alice.thread_messages(&group, &root, 10).unwrap().pop().unwrap().id;
    assert_eq!(goes_in(&bob, &group, &id, 8 * DAY + MINUTE + 1000), Some(WEEK));
}

#[test]
fn a_message_goes_by_the_timer_it_was_sealed_with() {
    let net = Net::with_rules();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    // Alice writes as Bob sets the timer: whichever comes first, everyone
    // has hers for the same time.
    for (after_s, stays) in [(WEEK_S, Some(WEEK)), (0, None)] {
        let mut id = String::new();
        at_once(&net, || {
            id = alice.send_text(&group, "At the same time", None).unwrap();
            bob.set_message_timer(&group, after_s).unwrap();
        });
        bob.sync(0).unwrap();
        settle(&everyone);
        for client in everyone {
            assert_eq!(client.chat_rules(&group).unwrap().disappear_after_s, after_s);
            assert_eq!(goes_in(client, &group, &id, 0), stays);
        }
    }
}

#[test]
fn a_new_device_lets_go_when_the_others_do() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let everyone = [&alice, &bob];
    let [gone, root] = ["This one goes", "What about lunch?"].map(|text| bob.send_text(&group, text, None).unwrap());
    settle(&everyone);
    pass(&everyone, 5 * DAY);
    let reply = alice.reply_in_thread(&group, &root, "Yes!").unwrap();
    settle(&everyone);
    pass(&everyone, 2 * DAY);
    let today = bob.send_text(&group, "Today's", None).unwrap();
    settle(&everyone);
    // One of ours goes out before the other device is in the group, but after
    // it was handed what's in there.
    let ahead = 7 * DAY;
    let mac = net.open("alice-mac");
    mac.skip_time(ahead + DAY);
    let code = mac.begin_link("alice-mac").unwrap();
    let mut late = String::new();
    at_once(&net, || late = alice.send_text(&group, "Just now", None).unwrap());
    alice.approve_link(&code, true).unwrap();
    assert!(mac.finish_link().unwrap());
    settle(&[&alice, &bob, &mac]);
    assert_eq!(said(&mac, &group), ["", "Today's", "Just now"]);
    assert_eq!(thread(&mac, &group, &root), ["", "Yes!"]);
    assert!(message(&mac, &group, &root).disappeared);
    assert_eq!(goes_in(&mac, &group, &reply, ahead), Some(5 * DAY));
    assert_eq!(goes_in(&mac, &group, &today, ahead), Some(WEEK));
    assert_eq!(goes_in(&alice, &group, &late, ahead), Some(WEEK));
    assert_eq!(goes_in(&mac, &group, &late, ahead + DAY), Some(WEEK));
    assert_eq!(rows_about(&net, "alice-mac", &gone), [("disappearing".to_string(), 1)]);
    bob.set_message_timer(&group, 0).unwrap();
    settle(&everyone);
    bob.send_text(&group, "This one stays", None).unwrap();
    settle(&everyone);

    // An app from before all this wouldn't let go of them, so it doesn't get
    // them, nor anything about them.
    let old = net.open("alice-old");
    old.play_knowing_rules(false);
    let code = old.begin_link("alice-old").unwrap();
    alice.approve_link(&code, true).unwrap();
    assert!(old.finish_link().unwrap());
    assert_eq!(said(&old, &group), ["This one stays"]);
    for id in [&gone, &root, &reply, &today, &late] {
        assert!(rows_about(&net, "alice-old", id).is_empty());
    }
}

#[test]
fn either_person_sets_the_timer_of_a_direct_chat() {
    let net = Net::with_rules();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    for (who, after_s, words) in [
        (&bob, WEEK_S, "set messages to disappear after 1 week"),
        (&mac, DAY_S, "set messages to disappear after 1 day"),
        (&alice, 0, "turned off disappearing messages"),
        (&alice, WEEK_S, "set messages to disappear after 1 week"),
    ] {
        who.set_message_timer(&chat, after_s).unwrap();
        settle(&everyone);
        for client in everyone {
            assert_eq!(client.chat_rules(&chat).unwrap(), RulesView { disappear_after_s: after_s, ..open() });
            let ours = std::ptr::eq(client, &bob) == std::ptr::eq(who, &bob);
            let name = if std::ptr::eq(who, &bob) { "bob" } else { "alice" };
            let by = if ours { "You" } else { name };
            assert_eq!(last_notices(client, &chat, 1), [format!("{by} {words}")]);
        }
    }
    bob.send_text(&chat, "See you", None).unwrap();
    settle(&everyone);
    pass(&everyone, WEEK);
    for client in everyone {
        assert!(said(client, &chat).is_empty());
    }

    // An app that has to be updated first is named.
    let net = Net::new();
    let [carol, dave] = ["carol", "dave"].map(|name| net.register(name));
    let chat = carol.start_direct_chat("dave").unwrap();
    settle(&[&carol, &dave]);
    carol.play_knowing_rules(true);
    settle(&[&carol, &dave]);
    let why = "dave needs the newest version of the app first, on every device";
    assert_eq!(not_allowed(carol.set_message_timer(&chat, WEEK_S)), why);
    assert_eq!(carol.chat_rules(&chat).unwrap().must_update[0].username, "dave");
}

#[test]
fn the_timer_goes_along_when_a_direct_chat_starts_again() {
    let net = Net::with_rules();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let everyone = [&alice, &bob];
    let timer = |client: &Client, chat: &str| client.conversation(chat).unwrap().disappear_after_s;
    let mut chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    alice.set_message_timer(&chat, WEEK_S).unwrap();
    settle(&everyone);
    let old = alice.send_text(&chat, "from before", None).unwrap();
    settle(&everyone);
    // Bob leaves it, and one of them starts it again.
    for (starts, chats) in [(&bob, 2), (&alice, 3)] {
        bob.leave_conversation(&chat).unwrap();
        settle(&everyone);
        let other = if std::ptr::eq(starts, &bob) { "alice" } else { "bob" };
        let next = starts.start_direct_chat(other).unwrap();
        assert_ne!(next, chat);
        chat = next;
        assert_eq!(timer(starts, &chat), WEEK_S, "from the first word");
        pass(&everyone, 10_000);
        for client in everyone {
            assert_eq!(timer(client, &chat), WEEK_S);
            // It was done once, though both of them would have.
            let lines = system_lines(client, &chat);
            let set = lines.iter().filter(|l| l.contains("disappear after")).count();
            assert_eq!(set, chats, "{lines:?}");
        }
    }
    // What was said before keeps its time.
    assert_eq!(goes_in(&bob, &chat, &old, 20_000), Some(WEEK));

    // Bob falls behind, and starts it over with the timer he knows. It has
    // been set to a shorter one since, which alice's devices bring along.
    let mac = net.link(&alice, "alice-mac", true);
    settle(&[&alice, &mac]);
    alice.set_message_timer(&chat, DAY_S).unwrap();
    settle(&[&alice, &mac]);
    messenger_server::forget_messages_before(&net.server_db, i64::MAX).unwrap();
    settle(&[&bob]);
    assert!(bob.conversation(&chat).unwrap().fell_behind);
    chat = bob.start_over(&chat).unwrap();
    assert_eq!(timer(&bob, &chat), WEEK_S);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    pass(&everyone, 10_000);
    for client in everyone {
        assert_eq!(client.current_conversation_id(&chat).unwrap(), chat);
        assert_eq!(timer(client, &chat), DAY_S);
        assert!(client.messages(&chat, 50).unwrap().iter().any(|m| m.id == old && m.disappears_at_ms.is_some()));
    }

    // Bob deletes it, so he knows nothing of it when he writes again.
    bob.delete_conversation(&chat).unwrap();
    settle(&everyone);
    chat = bob.start_direct_chat("alice").unwrap();
    assert_eq!(timer(&bob, &chat), 0);
    settle(&everyone);
    pass(&everyone, 10_000);
    for client in everyone {
        assert_eq!(timer(client, &chat), DAY_S);
    }
}

#[test]
fn a_direct_chat_that_starts_again_without_its_timer_says_so() {
    let net = Net::with_rules();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let mut chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.set_message_timer(&chat, WEEK_S).unwrap();
    // One of bob's devices has an app from before all this. It stays out of
    // that chat, but comes into a new one, which can't have a timer then.
    let old = net.open("bob-old");
    old.play_knowing_rules(false);
    let code = old.begin_link("bob-old").unwrap();
    bob.approve_link(&code, false).unwrap();
    assert!(old.finish_link().unwrap());
    let everyone = [&alice, &bob, &old];
    settle(&everyone);
    assert!(old.conversations().unwrap().is_empty());
    alice.leave_conversation(&chat).unwrap();
    settle(&everyone);
    chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    pass(&everyone, 10_000);
    for (client, who) in [(&alice, "bob needs"), (&bob, "your other devices need")] {
        assert_eq!(client.conversation(&chat).unwrap().disappear_after_s, 0);
        let why = format!("Messages don’t disappear here any more: {who} the newest version of the app first");
        assert_eq!(last_notices(client, &chat, 1), [why]);
    }
}

#[test]
fn the_shorter_timer_stays_when_two_direct_chats_become_one() {
    let net = Net::with_rules();
    let timers = [
        (WEEK_S, DAY_S, DAY_S),
        (WEEK_S, DAY_S, DAY_S),
        (DAY_S, WEEK_S, DAY_S),
        (DAY_S, WEEK_S, DAY_S),
        (0, WEEK_S, WEEK_S),
        (WEEK_S, 0, WEEK_S),
        (0, 0, 0),
    ];
    for (n, (hers, his, stays)) in timers.into_iter().enumerate() {
        // Both start one before they see the other's.
        let names = ["alice", "bob"].map(|name| format!("{name}{n}"));
        let [alice, bob] = names.each_ref().map(|name| net.register(name));
        alice.inject_fault(Some("commit-created"));
        let a = alice.start_direct_chat(&names[1]).unwrap();
        drop(alice);
        let b = bob.start_direct_chat(&names[0]).unwrap();
        let alice = net.open(&names[0]);
        at_once(&net, || {
            for (client, chat, after_s) in [(&alice, &a, hers), (&bob, &b, his)] {
                if after_s != 0 {
                    client.set_message_timer(chat, after_s).unwrap();
                }
            }
        });
        // Whoever is back first gets everything done before the other is.
        let everyone = if n % 2 == 0 { [&alice, &bob] } else { [&bob, &alice] };
        for _ in 0..3 {
            pass(&everyone[..1], 10_000);
        }
        for _ in 0..3 {
            pass(&everyone, 10_000);
        }
        for (client, chat) in [(&alice, &a), (&bob, &b)] {
            let kept = client.current_conversation_id(chat).unwrap();
            assert_eq!(kept, a.clone().min(b.clone()));
            let after_s = client.conversation(&kept).unwrap().disappear_after_s;
            assert_eq!(after_s, stays, "{hers} and {his}: {:?}", system_lines(client, &kept));
        }
    }
}

#[test]
fn a_vanish_message_goes_by_whichever_comes_first() {
    let net = Net::with_rules();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let everyone = [&alice, &bob];
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    alice.set_message_timer(&chat, DAY_S).unwrap();
    alice.set_vanish_mode(&chat, true).unwrap();
    settle(&everyone);
    let [seen, unseen] = ["seen", "unseen"].map(|text| {
        let id = alice.send_text(&chat, text, None).unwrap();
        settle(&everyone);
        if text == "seen" {
            bob.mark_read(&chat).unwrap();
            settle(&everyone);
            for client in everyone {
                client.close_conversation(&chat).unwrap();
            }
        }
        id
    });
    for (client, name) in [(&alice, "alice"), (&bob, "bob")] {
        assert_eq!(said(client, &chat), ["unseen"]);
        assert!(rows_about(&net, name, &seen).is_empty());
        assert_eq!(goes_in(client, &chat, &unseen, 0), Some(DAY));
    }
    pass(&everyone, DAY);
    for client in everyone {
        assert!(said(client, &chat).is_empty());
    }

    // The place of a thread's first message goes with the last reply, also
    // when that has vanished.
    alice.set_vanish_mode(&chat, false).unwrap();
    let root = alice.send_text(&chat, "Are you there?", None).unwrap();
    settle(&everyone);
    pass(&everyone, DAY - HOUR);
    alice.set_vanish_mode(&chat, true).unwrap();
    settle(&everyone);
    bob.reply_in_thread(&chat, &root, "Yes").unwrap();
    settle(&everyone);
    pass(&everyone, HOUR);
    assert_eq!(thread(&alice, &chat, &root), ["", "Yes"]);
    alice.mark_thread_read(&chat, &root).unwrap();
    alice.close_conversation(&chat).unwrap();
    assert_eq!(alice.let_messages_go().unwrap(), std::slice::from_ref(&chat));
    assert!(said(&alice, &chat).is_empty() && alice.let_messages_go().unwrap().is_empty());
}

#[test]
fn a_message_two_of_our_devices_sent_goes_on_both() {
    let net = Net::with_rules();
    let ([alice, bob], group) = timed(&net, ["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let id = alice.send(&group, "Good morning", &at(now_ms() + HOUR)).unwrap();
    settle(&everyone);
    // The Mac has no connection at first. Alice's phone sends it, and a day
    // later the Mac does too: it goes a week after it first went out.
    at_once(&net, || mac.send_later_now(&id).unwrap());
    assert_eq!(goes_in(&mac, &group, &id, 0), None);
    alice.send_later_now(&id).unwrap();
    settle(&[&alice, &bob]);
    pass(&everyone, DAY);
    for (client, from) in [(&alice, 0), (&mac, DAY), (&bob, 0)] {
        assert_eq!(goes_in(client, &group, &id, from), Some(WEEK));
    }
    // One that couldn't be sent from the Mac at all goes from there too.
    let failed = alice.send(&group, "Good night", &at(now_ms() + 2 * DAY)).unwrap();
    settle(&everyone);
    at_once(&net, || mac.send_later_now(&failed).unwrap());
    let raw = hex::decode(&failed).unwrap();
    let db = net.db("alice-mac");
    assert_eq!(db.execute("DELETE FROM outbox WHERE content_id = ?1", [&raw]).unwrap(), 1);
    db.execute("UPDATE messages SET status = 2 WHERE content_id = ?1", [&raw]).unwrap();
    drop(db);
    alice.send_later_now(&failed).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(goes_in(client, &group, &failed, DAY), Some(WEEK));
    }
    pass(&everyone, WEEK);
    for client in everyone {
        assert!(said(client, &group).is_empty() && !client.waiting_to_send().unwrap());
    }
}
