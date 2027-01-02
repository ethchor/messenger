# Architecture

## Pieces

```mermaid
flowchart TB
    subgraph device["On each device"]
        direction TB
        apple["iPhone and Mac app<br/>SwiftUI"] --> ffi
        android["Android app<br/>Jetpack Compose"] --> ffi
        ffi["messenger-ffi<br/>UniFFI bindings<br/>for Swift and Kotlin"] --> core
        cli["messenger-cli<br/>for development, tests<br/>and Claude"] --> core
        core["messenger-core<br/>OpenMLS on libcrux<br/>SQLite store, outbox, sync<br/>read models"]
    end
    core <-->|"HTTPS and JSON,<br/>signed requests"| server["messenger-server<br/>accounts and key packages<br/>ordered mailboxes<br/>encrypted files"]
    server -->|"a wake-up<br/>with no content"| push["Apple's or Google's push service,<br/>or a UnifiedPush app's"]
    push -.->|"wakes the app"| device
```

[The README](../README.md#how-it-fits-together) has diagrams of the main flows: sending, ordering, adding someone, crash safety, files and notifications.

The core owns all client state, including what the screens show (chat list, timelines). The apps render read models from the core and keep no state of their own, so iPhone, Mac and Android behave the same.

## Identity

- An account is a random 128-bit id, a username, and an Ed25519 account key. Each device has its own device key, signed by the account key (a certificate), and is the account's MLS member in every chat; the account's first device signs with the account key itself. There are no passwords: authenticated calls are signed by a device key, with a timestamp window and a replay cache.
- Signing up takes an invite code unless the server is started with `--sign-up open`. Whoever runs the server makes the first codes (`messenger-server invite`); anyone signed up can make more, ten waiting at a time. A code works once, for a week. The server keeps only its SHA-256 and deletes it once it's used, so it doesn't keep who invited whom. A sign-up checks the username before the code, so an app retrying a sign-up whose answer it lost learns its account exists, and recovers it, rather than that its code was used.
- At sign-up the app generates a 64-character recovery key and registers an Ed25519 key derived from it. The recovery key can later move the account to a new device. Contacts then see a new safety number. The chats come back if there's a [chat backup](#chat-backup).
- The devices someone had before stay in their groups until a member adds them again. That one commit takes out every device with the old account key and brings in the new one, so a lost phone stops reading along, and the group says so. Whoever they write to first gets a note in the 1:1 chat naming the groups that still have the old devices. Nobody is swapped without being asked for: whose key is whose is what the server says, so a person should be sure first.
- A lost recovery key can be replaced from Settings. The request is signed by the device key, and by the new recovery key to prove the device holds it. The old key stops working at once.
- Each MLS credential carries `{account_id, username}`, and a linked device's carries its device id and certificate. Key packages are checked on upload: the leaf key must be the registered device key, and the credential must name the account. They are checked again by whoever adds the person, and every member's certificate is checked on joining. They also expire, after twelve weeks: the server gives out the newest first and never an expired one, and counts only those from the last two weeks, so devices send new ones in time. A device joining a chat doesn't check those dates for the people already in it, since a chat outlives them.
- **Who an invitation is from.** Anyone can post one to someone's intro inbox, and write any name into it. So a device takes it only if the server has the inviter's account and key under that name, as when we invite them (`inviters.rs`). It doesn't ask about our own devices, which our account key vouches for, nor about someone we have a 1:1 chat with under the same key, since asking tells the server whom we asked about. While the server can't be asked, invitations wait and everything else goes on. One from keys that have been replaced since, as on a lost phone, isn't taken. In a 1:1 chat, everyone in it who isn't us has to be that one person. The server itself could still name a key of its own; comparing safety numbers rules that out.

## Linked devices

[LINKED-DEVICES.md](LINKED-DEVICES.md) has the design. In short: an account has up to five devices, each a member of every chat, so a message reaches all of them. A new device shows a QR code with a one-time X-Wing key; a device the person already has approves it with Face ID or a fingerprint and leaves it a sealed bundle (account key, the device's certificate, settings, the list of chats, and with history the key to an encrypted archive of them), which the server keeps at most 10 minutes. The archive is sealed and opened in memory, never written out in the clear. An account's devices also share a private MLS group of their own, never shown as a chat, that carries pins, archive, mute, locks, blocks and read marks between them. Since it tells a device what to do, a device joins it, and listens there, only if the account key vouches for every device in it: anyone can make a group that says it's yours. Reset identity replaces the account key and signs out every other device.

## Claude on a computer

[TEAMS.md](TEAMS.md) has the design, under "Claude's apps reading Messenger", and [CONNECT-CLAUDE.md](CONNECT-CLAUDE.md) how to use it. In short: `messenger mcp` is a program that Claude Desktop or Claude Code starts and talks to over its input and output. It's a **connector**: a member of the chats its person picked for it, and of nothing else, whose key the account key vouches for.

- It isn't one of the account's devices: it isn't registered with the server, signs no requests, never has the account key, and isn't in the group of the person's own devices. Its device id is a hash of its key, so everyone can tell it's a connector, and it can't pass for a phone. Others take only messages and reactions from it.
- What it may do is a setting all the person's devices share (`CONNECTOR`, `CONNECTOR_CHAT`). Each of them keeps it to that: brings it into the chats on its list, takes it out of all others, and tells it what it may do through a mailbox that only they and it can find. The connector keeps itself to it as well, and drops what isn't on the list.
- Only one program may have its database open at a time, and every Claude app starts its own, so they take turns with a lock on the folder (`lock.rs`).
- The tools and the protocol are apart from the program (`connector_tools.rs` in the core, `mcp.rs` in `messenger-protocol`), so the server's connector can use them too.

## Vanish mode

In a 1:1 chat either person can turn on vanish mode, as on Instagram: messages sent in it are deleted on both sides once they've been seen and the chat is closed, and everything sent in it goes when it's turned off. A screenshot of the chat is announced to the other person, and on Android screenshots are blocked while it's on. It's an MLS message like any other, so the server doesn't know it's on.

## Conversations are MLS groups

Every conversation is an MLS group, and a 1:1 chat is a two-member group. Settings:

- Ciphersuite `0x004D`: X-Wing (ML-KEM-768 + X25519), ChaCha20-Poly1305, SHA-256, Ed25519, via OpenMLS on libcrux.
- Commits and messages are always encrypted (`PURE_CIPHERTEXT`), so the server can't see who joins or leaves.
- No past-epoch secrets are kept (see ordering below), which gives the best forward secrecy MLS allows.
- Content is protobuf (`proto/messenger/v1`), framed and padded with Padmé before MLS encrypts it.
- Group kind and title live in a private-use group context extension, agreed on through the key schedule.

## Mailboxes and ordering

Each epoch of a group has its own mailbox: a 32-byte id derived from the MLS exporter. Only members can compute it, and it changes with every commit. That alone doesn't keep the server from telling which mailboxes belong to one group, though: as MLS prescribes, a message still names its group's id and epoch in the clear, so a server that looks inside the posts can follow a group from one mailbox to the next. The id is random and says nothing else. Hiding it is on the list in [HANDOFF.md](HANDOFF.md). Invitations (Welcomes) go to the invitee's intro inbox, and don't name the group.

The server orders messages with one rule: **a post is accepted only if its `prev_commit_seq` names the latest commit already in that mailbox.** So:

- At most one commit wins each epoch. A member whose commit loses gets `409`, discards it, catches up, and retries the add or remove in the next epoch.
- Nothing is accepted from a member who hasn't seen the latest commit. A late application message is refused, then re-encrypted in the new epoch and sent again. No member ever needs old epoch keys.
- An invalid commit is skipped by every honest member. Later posts name it in `prev_commit_seq`, so the group moves on.

Invitations are outside this rule. Anyone can post to an intro inbox, since posts aren't signed, so a commit left there mustn't keep the invitations after it out. A server from before that was so still wants it named, and the app does that with the number in the `409`.

Posts are idempotent per client message id, so a retry after a lost response returns the original sequence number.

Every member reads the same mailbox in the same order, so messages are shown in server order `(epoch, seq)`. Everyone sees the same timeline, and unsent messages sit at the end.

## Chat rules

A group can have admins, and leave things to them: adding people, changing how it looks, writing in it, calling on everyone, starting calls. It can also be quiet, so that a message wakes only the people it's for. [TEAMS.md](TEAMS.md) has the design. The core has it, switched off (`rules::READY`) until the app keeps to every rule there will be.

- **Where they are.** In a second private-use group context extension (`ChatRules`, `0xF5A1`), so everyone in the chat has the same ones, and whoever comes in gets them with the invitation. A chat has none until someone sets the first.
- **Who enforces them.** The server can't: it doesn't know them. Every member holds every commit against them before applying it (`judge.rs`), and skips one they don't allow, as it skips an invalid one. To everyone else a changed app's commit never happened.
- **Everyone has to come to the same answer,** or the chat falls into two that don't hear each other. So the check goes by the chat and the commit alone, compares what's written rather than what this version reads in it, and never changes once it's in use. Its answers are kept in `crates/core/tests/judged.json`.
- **Messages** change nothing about the chat, so nobody has to agree on them, and each app keeps to the rules by itself. A message is held against them when it's written, when it's sealed (a rule may have come in between), and by everyone who gets it, who passes over what a changed app sends all the same. It can only be opened in the epoch it was sealed in, so they all go by the same rules.
- **Changing something** (`rules.rs`). What's asked for is kept as an op and made on the chat as it stands when its turn comes, by the one function that makes commits (`mls::commit`). It puts the result to the same check before anything is posted.
- **Messages that disappear** (`disappearing.rs`). The timer is one of the rules, so a message goes by the one it was sealed with. Each device notes when its copy goes, counted from when it arrived or went out, and deletes what's due as the app opens and at every sync, with everything kept about it. The database overwrites what's deleted (`secure_delete`), and its log file is emptied right after; for a pin's copy, at the next sync.
- **Pins and a group's description** (`pins.rs`) are among the rules, so whoever comes in gets them with the invitation. A pin has a copy of how its message begins, for those who don't have it; the others see the message. What waits to be pinned is only the message's id: the copy is made when its turn comes, from what the message says by then. Once a message is edited, deleted or gone, a device that may puts its pin right.
- **Older apps.** A leaf says which extensions its app knows. An updated app tells each of its chats once, at a moment of its own within 2 s for each device in the chat, and leaves new key packages with the server. Until every device in a chat has, it can't have rules, and `chat_rules` says who's missing.

## Chat backup

For someone who lost their only device, or reinstalled the app, and has the recovery key and nothing else. It's off until it's turned on: with a switch next to the recovery key at sign-up (on unless it's switched off there), or in Settings.

- **What's in it.** The archive a newly linked device gets (`sync.rs`), compressed. Messages that disappear, vanish mode and deleted chats aren't in it. Photos and files are in it as thumbnails, keys and server ids, so those the server has deleted by then (30 days) don't come back.
- **Who can open it.** Whoever has the recovery key, and so nobody can without it, the server included. Each backup is a file encrypted with a key of its own, like an attachment. That key, the file's id and its hash are sealed (AES-256-GCM, bound to the account id) with a **backup key**: HKDF from the recovery key, under a label of its own. The device keeps the backup key in its encrypted database, so it can back up without asking for the recovery key, which can't be worked out from it.
- **What that costs.** Without a backup, a recovery key in the wrong hands lets someone take the account, but shows them nothing that was said. With one, it shows them the old messages too. The apps say so where it's turned on. MLS's forward secrecy doesn't cover what's in a backup, as it doesn't cover a phone's own database.
- **When.** About once a day while the app is used, if anything changed (`backup.rs`, from `send_pending`). After a failure it tries again an hour later.
- **On the server.** One per account, which doesn't age out. The next one takes its place, and the old file goes at once. It also goes when it's turned off, with the account, and when the recovery key is replaced: the old key would still open it. The device then makes a new one. The server refuses a backup made for a recovery key that isn't the account's any more.
- **One device makes them.** Another device of the account is refused, unless someone turns backups on there. It first adds what's in the backup that's there to its own chats, so nothing in it is lost, and then takes over. The first device notices at its next backup, and stops.
- **A device that hasn't seen the recovery key**, because it was linked, or signed up before there were backups, has to be told it once.
- **Coming back.** Recovering the account fetches the backup, and tries again every minute while the app is open if that fails. Until it has worked, no new backup is made: an empty phone would replace the one that's needed. If it can't be opened at all, backups go off and the app says so.
- **Carrying on.** A restored chat has its messages, but this device isn't in it: its keys were never in the backup, and couldn't be used again if they were. A 1:1 chat has a button that starts a new chat with the same person, into which the old one folds on both sides. That isn't done for every chat at once, because each person would hear of it. A group carries on, history included, once someone in it adds the person again.
- An older server doesn't say `backups` in `GET /v1/server`, and the apps don't offer them.

## Leaving, and removing an account

- Leaving posts an MLS Remove proposal for ourselves; a member can't commit their own removal. The next member to see it commits it, and everyone shows "alice left". Until then the chat shows as leaving and takes no new messages from us. A 1:1 chat ends when either person leaves.
- **Delete account** leaves every chat, then deletes the account on the server: its key packages, its intro inbox, the files it sent, the chat backup, and the username, which becomes free. **Remove from this device** leaves every chat and withdraws the device's key packages, but keeps the account for the recovery key.
- **On the web:** the server's `/delete-account` page does the same without the app, from the username and the recovery key. The browser derives the recovery key pair as the core does and signs the request with it (`POST /v1/accounts/delete`, a label of its own, the time within five minutes); the key itself goes nowhere. The chats don't see a leave then: to the others the person just stops answering.
- Both then erase the local database. The server side goes first, so if the server can't be reached nothing changes; if the app stops halfway, the wipe finishes on the next start.
- **Panic wipe** only erases the local database, at once: nothing is sent, so it works with no connection, and neither the server nor contacts notice. The recovery key brings the account back, and what's in the [chat backup](#chat-backup) if there is one. The deleted database was encrypted (see On the device), and the platform's file encryption covers what the flash storage keeps of deleted files.

## One chat per person

A 1:1 chat that ended and is started again carries on: the old chat's messages fold into the new one, below what it has. Starting a chat first fetches any invitation already waiting, so a chat someone has just started with us is joined rather than doubled. If we've just ended or deleted the old one, and the other person's devices don't know yet, we needn't wait for them: the new chat says that it replaces that one. What was in a chat we delete goes from this device at once; the others still have it.

Two people can still end up with two chats. Someone who didn't open the app for longer than the server keeps an invitation never hears of the chat you started with them, and starts one of their own. Or you both start one at the same moment, before either has seen the other's (or two devices of one person do). Every device then keeps the newer one, since whoever made that had none they could use. Each chat says when it was made. If the two were made within a day of each other, clocks don't settle it: the one with the smaller group id stays. So all agree without asking anyone. A chat a device can't follow any more is never the one it keeps. The other is merged into the one that stays:

- What's in the dropped chat moves into the kept one, below what it has, and so does whatever arrives in it later, so a message sent just before someone's phone went quiet still shows. Its own notes ("bob started this chat") don't.
- If it was locked, muted, archived or pinned, so is the kept one, from the start, and its card has the same icon and colour. One you deleted is the exception: nothing of it comes back.
- Our messages still waiting to go out there are moved to the kept chat and encrypted for its group instead; ones the server has already taken are folded in once they're back.
- Each device leaves the dropped chat, which ends like any 1:1 chat someone leaves, and then goes. Until then it's out of the list, and anything the apps do with its id goes to the kept chat, so a chat open on screen while it's merged carries on.

If the other person has a new account key, the ids don't decide. They lost their phone, say, used the recovery key on a new one, and write from there. Only a chat made with their new key reaches the new phone, so that one is kept, with a note that the safety number changed. The old chat folds into it and ends here at once, since the lost phone is still in it, in whoever's hands. What was waiting to go out there shows as not sent, rather than going to a new key unasked.

## Away longer than the server keeps messages

The server keeps messages 30 days (a setting), whether they've been read or not. A device away longer can come back to find some gone. Each fetch says so: a mailbox whose messages after the cursor were deleted is reported as `missed`, even with nothing left in it, with the newest sequence number, so the device moves past the gap rather than asking again.

- A mailbox is one epoch, ended by a commit. If only messages were lost, the chat notes "Some messages sent while this device was away were lost" and carries on.
- If the epoch's commit was among them, the device can't follow the chat any more: it has fallen behind. The chat says so, takes no new messages, and isn't fetched any more; what was waiting to go out fails.
- If the account has another device, that one lets this one back in, as below.
- With no other device, or without waiting for one, a 1:1 chat starts again: a new chat with the same person whose group metadata names the one it replaces. The other side's devices keep the new chat and fold the old one into it, whichever is newer, and the old messages carry on in the new chat on both sides.
- In a group, someone removes the person and adds them again. Joining a group we were in before, and were taken out of, left or fell behind in, starts afresh: the old group state is dropped, and the chat keeps its messages ("alice added you again").

**Coming back** (`back.rs`). A device that fell behind asks the others of its account. So does one that may not know of all its chats: invitations were gone, or messages in some chat were, or it was just linked (and maybe off ever since), or its app was too old for a chat with rules.

- **Asking.** It leaves a note in a mailbox that only our devices can find and read, as the id and the key come from the account key they share. The note says which chats it follows, which it can't any more, and the place it had in each (a hash of its leaf's key), and brings a key package. The device signs it. It asks at once, a day later, on the third day and the seventh, and then every week. When it only guesses, it stops after two weeks, or once one of ours has answered.
- **Letting it in.** Whichever of our devices reads that, once it has caught up, goes through our chats, our devices' own group first. It adds the device where that's missing. Where it fell behind, one commit takes out its old leaf and adds the new one, so nobody else sees a notice. The device itself says "This device is back in this chat. What was said while it was away isn't on it."
- **Who's let in.** Only a device that's in our devices' own group and that the server lists too. So one we removed isn't, and the server alone can't bring one back. A place the note doesn't name was given to it by someone else meanwhile, who took us out of a group and added us again, say. That invitation may still be on its way, so it's let in there only if it asks again later.
- **What we did meanwhile.** It asks the others for our settings, whom we blocked, what we do with each chat (locked, muted, archived, pinned) and how far each was read. What was changed on it while it couldn't tell goes first, and isn't undone by the answer.
- **A chat deleted on it** before it's back goes from its list at once. It's left once the device is back in it, as leaving takes all our devices out. If nobody has let it in after two weeks, it stops asking: most likely the others have left that chat too.
- **What it can't get back** is what was said in between, and what was edited or deleted then: those messages stay on it as they were.
- **A device that was removed** may have been let into a chat at that very moment, or whoever removed it went offline halfway. So when one goes out of our devices' group, each of the others looks 10 to 20 minutes later whether it's out of every chat.

**Invitations that wait** (`inviters.rs`). A device that was off reads its invitations before the chats' own news. If someone took it out of a chat and added it again meanwhile, it still believes it's in there. So an invitation to a later state of a chat than ours is kept until the chat has been read that far, and then taken.

## Receipts and typing

Read receipts and typing indicators are application messages, encrypted like any other. Receivers keep typing state in memory only, and it expires after 6 seconds. A typing message that loses a race with a commit is dropped rather than re-sent. Each setting works both ways: with read receipts off, we neither send them nor show other people's.

A device also says which messages reached it (`Delivered`), under the same setting: once it has caught up, with one message for all that's new in a chat, and in no group of more than 50 people, where everyone would hear it from everyone. It isn't a kind of `Receipt`, as apps from before it take every receipt for one of reading. The sender's devices note who each message went to as it's encrypted, so **Info** on a message lists those people and not whoever joined later (`info.rs`). Someone who hasn't said a message arrived may have it all the same: their receipts are off, or their app is older.

## Threads and reactions

- A reply in a thread is a text message that names the thread's first message, with a flag saying it belongs in the thread. A client that doesn't know threads shows it as an ordinary reply. Replying to a reply goes under the same first message, so threads never nest.
- Threads keep their replies out of the chat. The message they hang off shows how many replies there are, how many are new, and who wrote the latest ones; opening the thread reads them and sends their read receipts. Opening the chat alone doesn't.
- A reply can show in the chat too, which is asked for each time. It's one message in two places: the chat says it's from a thread and a tap opens that. It counts, notifies and wakes like any message in the chat, and reading it in either place reads it in both. Apps from before that keep it in the thread only.
- In a group, a reply in a thread is for the people following it: whoever wrote the first message, has replied, or was mentioned in it. Only they count it as unread, get a notification and are woken by it. In a 1:1 chat both people follow every thread.
- A reaction is one emoji of any kind, flags, skin tones and joined sequences included, at most 64 bytes. Clients drop reactions that are words. The apps' picker offers Unicode's emoji up to version 15.0, which iOS 17 and Android 14 can draw, and remembers the ones used lately and a skin tone, on the device only.

## Polls

- A poll is a text message that carries a question and 2 to 10 answers. Its text is the poll written out, which is what older apps show; a device shows a poll only when the two say the same (`polls.rs`).
- A vote is a message of its own, with the places of the answers someone chose. Each person's latest counts, from whichever of their devices, and one without answers takes their vote back. Whoever made the poll can close it, and what comes after doesn't count. "Latest" and "after" go by the server's order, which is the same for everyone: each device keeps the votes with their place in it, and counts them when it shows the poll. Your own shows at once, and counts nowhere if it never gets out.
- Votes say who cast them, since every message in the chat proves its sender. They wake nobody and don't move the chat up in the list. Someone you blocked doesn't count for you, so your result can differ from others'. Claude can read a poll and can't vote.
- A poll can't be edited, as the votes would then be for something else. Deleting it takes the votes along.

## Mentions, and what's unread

- A message carries who it mentions and where in its text each "@name" sits. The core finds them when a message is sent and checks them when it arrives: one that doesn't read as the name of someone in the chat is left out. It hands the apps the text in pieces, so they only draw. `@everyone` is one too.
- In a group, what's *for us* is a mention of us, `@everyone`, one of our keywords, a reply to our message, or a reply in a thread we follow. A group notifies for every message or only for those, as we choose for each.
- Every message knows whether it's unread, and a chat's count is how many are. A read mark to our other devices says how far we read (an epoch, and a number in that epoch's mailbox); one that's ahead of what a device has waits until it catches up.
- Choices like these are settings (`settings.rs`): a kind, what it's about, a value and when it was changed. The last change wins, so our devices agree in whatever order they hear of them.

## Profiles

What people say about themselves (a picture, a name, pronouns, what they do, a status, where their clock is) travels as a message in every chat they're in, again when someone joins, and never to the server.

- Our own profile is a setting like the ones above, one for each part, so our devices keep one between them. Whichever changes something tells the chats.
- Of the others we keep the newest profile of each, by username, with the account key that vouched for the device it came from (`people`). From someone we have a 1:1 chat with, only their own key counts.
- A name takes the place of the username on screen and nowhere else. `names.rs` decides what shows, and adds the username where a name could be somebody else's. A notice in a chat ("maya added sam") keeps the usernames, marked, so it reads with whatever they're called now.
- A photo is an encrypted file like any other. Those go after 30 days on the server, so a device of ours puts it up again every two weeks.

## Formatting

- A message goes as it was typed, marks and all: `*bold*`, `_italic_`, `~struck out~`, `` `code` ``, lines of code between ` ``` ` lines, `> ` for a quote, and `- ` or `1. ` for a list, as in WhatsApp and Slack. Each device works out how it looks when it shows it (`formatting.rs`): the core takes the text apart into blocks and pieces, and the apps draw those, so every device shows the same. Older apps show the marks.
- What could be something else stays as typed: `2*3*4`, `snake_case`, `¯\_(ツ)_/¯`. Links and people's names are left whole. A name in code is part of the code, and notifies nobody.
- Copying and editing give the text as it was typed. The chat list, notifications and the message over a reply show it without its marks.
- While words are selected in a message being typed, "+" becomes "Aa", which puts the marks around them or takes them away. The Mac's Format menu does the same (⌘B, ⌘I, ⇧⌘X, ⇧⌘C), and so do those keys on an iPad.

## Links

- Links aren't sent as anything special: each device finds them in the text it shows (`links.rs`). They open in the site's own app, or in the browser. Reading a message fetches nothing, unless its preview is missing (below). Holding a link, in the text or as its card, shows the whole address and what can be done with it.
- Only `http` and `https`, and `https` where the text doesn't say. An address written without either counts when its ending is a common one ("youtube.com", "wa.me/…"), so file names and "ok.in" don't.
- A link opens the address you can read. Text with characters that hide or turn around what's written has no links, and neither does a site's name that mixes in letters from another alphabet, or anything that looks like an email address or a sign-in inside an address.
- Before a link opens, the apps ask (`opening.rs`). They show the whole address with its site in bold, say that it could be unsafe, and what's odd about it: a name that looks like a bank's or another known one's, unusual letters, another address inside it, an app to download, a short link, no encryption. That's worked out on the device from the address alone, so it can't find every bad link, and nothing in the apps calls one safe. Someone can choose not to be asked about a site again. That stays on their device, and doesn't count for an address with something odd about it.
- **Previews** are off until someone turns them on (Privacy, Link previews). Then the device of whoever writes a link reads its page and puts the title, a few words and a small picture in the message, encrypted like the rest (`previews.rs`). The site sees that device's internet address, even if the message is never sent. Reading a message with a preview contacts nobody. Those who leave previews off send none and see none.
- **A missing preview**, as whoever wrote the message has them off, is made by the device that reads it (`Client::read_link_of`, `keep_preview`), if they're on there, and stays on that device. Only for the well-known sites in `sites.rs`: any other could be the sender's own, and would tell them when the message is read and from where. The reader keeps to those sites' addresses through every redirect and for the picture too (`Web::known_sites`). Some of their short addresses count who opens them, and when, for whoever made them (`amzn.to`, say, which Bitly runs): those aren't followed. From an address the reader keeps only what says which page it is, not what else the sender put after its `?`. A message that vanishes gets none.
- The reader (`pages.rs`) goes only to `https` addresses on the public internet, never to the network the device is on, and says neither who asks nor which app. Some sites it doesn't ask at all: meetings, those that only answer people who are signed in, and those that turn it away. Their links show what the address itself tells ("Group invite").
- Popular sites have their own icon ([SITE-ICONS.md](SITE-ICONS.md)). Only the site's own addresses get it: `youtube.com.example.org` is a globe and its whole name.

## Files

Photos, videos, voice notes and other files travel outside MLS, as encrypted blobs on the server; the message that carries them holds what's needed to fetch and open them.

- **Format.** The sender pads the file with Padmé, splits it into 64 KiB chunks and seals each with ChaCha20-Poly1305 under a fresh random key per file. Each nonce is the chunk's number plus a flag on the last chunk, so chunks can't be reordered, dropped or cut short without failing to open. The SHA-256 of the whole encrypted file is checked before anything is decrypted.
- **Sending.** The app hands the core a file it prepared. The core moves it into its own folder and shows the message at once, as sending. In the background it encrypts the file, asks the server for an upload id with a signed request naming the size and digest, uploads, and only then sends the message, carrying the blob id, key, digest, size, type, name, dimensions or length, a small thumbnail (at most 8 KiB) and a voice note's waveform. A file the server refuses (too big, or the day's quota is used up) fails its message; network errors leave it for the next try.
- **Receiving.** Thumbnails and waveforms arrive inside the message, so they show before the file does. Fetching needs only the blob id, without signing in: the 256-bit id is the capability, and the server doesn't learn which account fetched it. A file that doesn't match its digest, or has expired, shows as unavailable.
- **On the server.** Files are kept as long as messages (30 days by default) and are then deleted, whether fetched or not; only a [chat backup](#chat-backup) stays. An upload has an hour to arrive after its id is given out. Each account can send files of up to 100 MB, and 2 GB a day; both are settings. Deleting a message for everyone deletes it and its files on every device, but its blob stays on the server, unreadable without the key, until it expires.
- **What the apps strip.** Photos are re-encoded before they go, at most 2048 px on the long side, as JPEG with no EXIF, so neither where nor when they were taken nor the camera leaves the phone; GIFs go as they are. Videos are re-encoded at 720p (H.264 with AAC) without their metadata: on iPhone and Mac by AVFoundation's export, on Android by Media3, after which the app blanks the MP4's `udta`, `meta` and `uuid` boxes and zeroes its creation times. Documents and voice messages go as they are.
- **Taking and picking them.** The + opens a card where the keyboard would be, with photos, the camera, files and the location. The camera and the newest photos and videos open in the same card, which also opens over the chats. A photo is cut to what the card showed; a video can be two minutes long. For the photos Messenger asks once to see them. It only shows them, and reads one when it's picked. Whoever says no uses the phone's own picker, which asks for nothing. (Apple's picker can sit in a card too, but it takes over the sheet it's in; Android has one like it only on newer phones.)
- **Fetching in the apps.** Photos and voice messages are fetched as soon as they arrive, a few at a time; videos and other files wait for a tap. A file that's still on its way while its message is deleted, or the device erased, is thrown away rather than kept.
- **Sharing out.** A file opened in another app, shared or saved is linked under the name it was sent with, in a temporary folder. The apps clear those links when they start and when the account leaves the device, since a link would keep a file readable after the core erased it.

## Messages that wait

- **Later.** The server can't hold a message for us: it's sealed for the chat as it is at that moment. So our own devices do, as one of their settings (`later.rs`): the message, its time, and the id it'll have. Everything that depends on the moment (who's mentioned, vanish mode) is worked out when it goes.
- **Who sends it.** The device it was written on, at its time; then each of the others, 20 s apart, if it hasn't come in by then. A device only sends once it has caught up. If two send it anyway, it has one id, so everyone keeps the first one, and the device that was second takes the first one's place in the chat for its own.
- **What it was written for.** In a 1:1 chat it names the other person's account key. If that has changed, the message waits for its writer to say so.
- **Late.** An hour after its time it no longer goes by itself. A device says so only once it has caught up, since another may have sent it.
- A fetch that waits for news ends in time for the next one, so an app that's open sends to the second.
- **Drafts** (`drafts.rs`) stay on their device. The step that sends a message also clears the draft that said it, so an app that's stopped right then can't offer it again.
- **Without a sound** is a mark in the message. Its post names nobody to wake, and a device that gets it doesn't notify.

## Saved messages and reminders

- **Saved** (`saved.rs`) is a setting our own devices share: which message, in which chat, and when to remind us. What it says isn't in there, so each device lists the ones whose message it has, as it reads now. One that's deleted leaves the list everywhere. Clearing a chat takes its messages off that device's list only, since the others still have them.
- **Reminders** (`reminders.rs`) are worked out by each device for itself: of saved messages, and of messages of ours that wait and couldn't go. The apps have one call for all of it, `reminders_to_show`, made after each sync and each change. An app says which ones it has, on the screen or with the system, and hears which to add or replace, which to take back, and when to ask again.
- **Not every device wakes up.** An Android phone does, at the time, and shows the notification then. An iPhone's app can't, so it gives the system what's to be shown ahead of time. The system shows that whatever happened since, unless the app has run and taken it back.
- **Once on each device.** What rang there, or was given to the system, is noted with a hash of its words. So one that was swiped away doesn't come back, and one that's still to come is replaced when its message is edited. A device that was just linked doesn't ring for what was before its time.

## Search

Messages are found on the device, through an index in the encrypted database: the words of each message and of its files' names, and what it has in it (a photo, video, voice note, file, link or poll). The server has no part in it.

- **What a word is** gets decided in the core (`search.rs`), for what's written and what's typed alike: small letters without accents, both kinds of Japanese kana as one, and each Chinese or Japanese character and each Korean syllable by itself, since those are written without spaces between words. The index only cuts at the spaces the core puts there, so what's marked in a result is what was found.
- **What's typed** fits words and the starts of words, and all of it has to be in the message. "Quotes" ask for the same words in a row; `from:`, `in:`, `has:`, `before:` and `after:` narrow it down. The apps' chips ask for one kind (photos, links, files or polls), with words or without. The latest message comes first.
- **Nothing is missed, and nothing stays behind.** Triggers in the database note every message that comes or changes, and the index catches up when someone searches, or after a sync once 500 are waiting. A message that's edited, deleted or cleared leaves the index in that same step, and its words are wiped from the index's own pages too.
- **What it doesn't find:** notices, vanish messages, and what's in a locked chat, unless you search inside that chat while it's open.
- The same index lists a chat's photos, files and links (`shared`), and `messages_around` opens a chat at a message from long ago.

## On the device

The core's database (messages, keys, MLS group state, everything) is SQLCipher, opened with a raw 256-bit key, so there's no password to stretch and opening is quick. The apps make the key once, from the platform's random source:

- On iPhone and Mac it's a Keychain item, on this device only (never in a backup or on another device) and readable once the device has been unlocked after starting, so background syncs can open the database. If the Keychain can't be read, the app says so; it never makes a new key, which would lock the database.
- On Android it's sealed (AES-GCM) by a key in the Android Keystore that never leaves it, in the phone's secure hardware where it has some, and the sealed key sits next to the database, out of backups.

A database from an earlier version is encrypted in place the first time the app opens it with a key: copied whole into an encrypted one (`sqlcipher_export`, keeping the schema version) that then replaces it in one rename, so stopping halfway leaves the old file whole for next time. The CLI and the tests open without a key, as plain SQLite. SQLCipher uses Apple's CommonCrypto on Apple platforms and OpenSSL, built in, everywhere else.

## Crash safety

OpenMLS writes group state through a storage provider. The core builds that provider on the connection of an open SQLite transaction, so group state, outbox rows, messages and cursors commit together or not at all. A commit moves through three durable steps:

1. **Created.** The pending commit and its outbox row are saved, with any Welcomes waiting behind it.
2. **Accepted.** The server has given it a sequence number. Waiting Welcomes are released.
3. **Merged.** The client has read the commit back in order and merged it. Only now does it move to the next epoch's mailbox.

A client killed between any two steps resumes from disk. `cargo test` covers this in process, and `scripts/kill-test.sh` covers it with real processes exiting abruptly.

## Shown first, sent right after

One trip to the server takes from a third of a second to a whole one, and what people do has to show at once. So the apps tell the core that they send by themselves (`leave_sending(true)`). Whatever only has to be queued, such as a message, a reaction, vanish mode or something done to a call, then comes back as soon as it's saved here. And a sync only takes in, so that what's new shows before anyone is told that it came. After either, the app shows what there is and calls `send_queued()`, one round at a time, until it returns false; true means that something it shows has gone. If that fails, it tries again after a while, and after the next sync or a restart. `catch_up()` sends and fetches, for what others may have done meanwhile. What needs the server's answer first (a new chat, new members, a group's name) still waits for it. The CLI and the connector don't ask for this, and every call returns once it's sent.

Several chats' messages go at once, those of one chat one after the other. What starts, answers or ends a call goes before everything else, then what people did, then who's typing and what was read, and last what nobody waits for.

Whatever runs without the screens and then stops, such as a job after a push, has to call `send_queued()` itself before it ends.

When the phone changes networks, whatever was open over the last one only times out. The apps notice, call `network_changed()`, which makes the core start over with new connections, and begin a new round of syncing and sending beside the one that hangs. A round that does come back late is still shown: what it brought, no other says again.

## Location sharing

- A position is an MLS application message in the chat it's shared with: latitude, longitude, accuracy, time of the fix, and optionally speed, direction and battery. The server relays it like any message and learns nothing about where anyone is.
- Sharing only starts on the device of the person being located, and runs for a set time or until they stop. "Stop" is a message too: receivers forget the position at once, as they do when the time runs out or someone leaves the chat.
- Receivers keep only the latest position per person and conversation. There's no history, and positions never appear in the chat. An update that hasn't gone out yet is replaced by a newer one, so a phone coming back online sends only where it is now.
- With the app open, phones send a position when they've moved, plus a heartbeat every 30 s while still, so people can see the position is current. With the app closed they switch to Wi-Fi and cell positions (GPS mostly off), send at most every 30 s while moving, and send a heartbeat every 5 minutes. A Mac sends whenever macOS refreshes its Wi-Fi position, about every 5 minutes while it stays put.
- On iPhone, background sharing uses Core Location's background updates. With "Always" access, iOS may pause them while the phone stands still, and a significant move resumes them. Without it they aren't allowed to pause, since nothing would resume them. On Android, a foreground service with a visible notification and a Stop button keeps sharing going.
- Maps: Apple Maps on iPhone and Mac; MapLibre with OpenStreetMap tiles (OpenFreeMap) on Android. Map tiles are fetched from the map provider, which can see which area is being viewed, though not whose position is shown there. Self-hosted tiles would remove that.

## Reports

- A server can name an account that takes reports (`reports_to` in `GET /v1/server`). **Report** in the apps then sends it an ordinary encrypted message, in a 1:1 chat with whoever reports: whom it's about, one of six reasons, what they add, and, if it started from a message and they leave that on, that message's text. Photos and files never go along, and neither does anything else from the chat.
- So it proves nothing: the text is what the reporter's app says was written. To the server it's a message like any other, and whoever is reported isn't told.

## Notifications

- A push carries nothing. It only wakes the device: the app fetches from its mailboxes, decrypts, and writes the notification itself, so names and text never leave the device. Each message gets one notification, and none once it has been read; one that's showing goes when its message is read on another of our devices, or deleted.
- Who can wake whom: registering a push target gets an account a random wake token from the server. Members share their token inside each chat as an MLS message (again whenever someone joins), and send the others' tokens along with each text message, each person's once and as many as the server takes (500, which it says in `GET /v1/server`; past that, the people the message is for are kept first); the server wakes the accounts whose tokens a message names. A reply in a group thread names only the people following the thread. Receipts, typing and location updates name nobody, so they never wake anyone. An invitation to a new chat wakes the person invited.
- The server spaces pushes to one device at least 2 s apart, folding a burst into one push, and stops at 300 an hour. Undelivered wake-ups replace each other, so a phone that was off gets a few, not a pile. Google holds such pushes back past 20 of one topic (one more every 3 minutes), so they take turns with four topics, as many as it keeps for a phone. Targets the push service reports gone are deleted.
- A post can ask to ring, for calls ([CALLS.md](CALLS.md)): the push then goes out at once and expires after 45 s, at most 10 a minute to one account, past which it's an ordinary push. A device can register a second target only for rings (an iPhone's VoIP token). The core uses the first when it starts a call; no app registers the second yet.
- Android: UnifiedPush. A distributor keeps one connection open for all apps and gives Messenger a Web Push endpoint. That's an app for it (ntfy, for one), or Google Play services, through UnifiedPush's embedded distributor: it asks the Play services on the phone for an endpoint of their own, with nothing but the server's VAPID key, so there's no Google library, account or key in the app. An installed app comes before Google, and Settings has the choice. Nothing registers before the person has said yes on a page that names Google; a yes from before Google was an option doesn't count for it. Nor does anything register while Android blocks the app's notifications: the yes stands, and the app registers the next time it's opened with them allowed. Only "Not now" and the switch in Settings are a no. Leaving the page with Back isn't, so it's there again next time. The server encrypts each push to the device's key (RFC 8291) and signs it with VAPID (RFC 8292). Endpoints have to be https on public addresses, so nobody can point the server at its own network.
- iPhone and Mac: Apple's push service, when the server has an APNs key and the app is signed for push; both take a paid Apple developer account. The alert says only "New message", and the app replaces it with the real notification once it has synced. Without push, the Mac shows notifications while Messenger runs (also with its window closed), and the iPhone while Messenger is open or sharing its location, and whenever iOS lets it refresh in the background.
- Settings can hide names and messages, or turn notifications off, which takes the device's push target and wake token off the server.

## What the server learns

| It sees | It doesn't see |
|---|---|
| usernames, account ids, device and recovery public keys | message content, edits, reactions |
| key packages (public) | who is in which group (unless notifications are on, below), and group names |
| ciphertext sizes (Padmé-padded), timing, and the IP addresses of connections | the exact length of anything |
| the random id of the group each message is for, if it looks inside ([Mailboxes and ordering](#mailboxes-and-ordering)) | which mailboxes belong together, but for that |
| how many messages each mailbox holds | which account reads or posts to a mailbox, unless linked by IP and timing |
| which username an address looks up: to start a chat with them or add them, and when someone we have no 1:1 chat with invites us | which chat that's for |
| which account uploaded a file, when, and its padded size | what the file is, which chat it went to, and which account fetched it |
| that an account has a chat backup, how big it is, when it was made and by which device | what's in it, or how many chats |
| how many devices each account has, when each was added and was last active | what's in the sealed bundle and history archive that link a device |
| that a program without an account looks one up and reads some mailboxes, when Claude is connected on a computer | that it's Claude's, what it may see, or what it reads |
| the hash of each invite code waiting to be used, and whose it is | who invited whom, once a code is used: it's deleted |

Fetches are batched over one connection, so the server can link the mailboxes a device polls together. An OHTTP relay and per-mailbox fetching are planned, and so is Privacy Pass, so the server can rate-limit without identifying anyone.

Receipts, typing indicators and shared locations are encrypted, but their timing still shows the server when a mailbox is active; location sharing in particular sends regular updates while it's on.

Files are fetched by id alone, but whoever fetches one does so from an IP address, usually soon after it was sent. Timing and addresses can link a file's sender to the people who fetched it, as they can for messages.

With notifications on, the server also learns which accounts each message wakes, and so who is in a chat with whom, much as Signal's server knows the recipients of every message. The push service (Apple's, Google's or a UnifiedPush app's) sees when a device gets a push and whether it's for a call, but not who it's from. Turning notifications off takes both away.

### Rate limits

The calls anyone can make without signing in are rate-limited per client address: signing up and recovering (10 at once, then one every 6 minutes), looking people up (60 at once, then one every 2 s), claiming key packages (60 at once, then one a minute) collecting a link bundle (60 at once, then one a second), and joining a call or asking whether it's still going (60 at once, then one every 2 s). Over the limit, the server answers 429 with `Retry-After`, and the apps say to wait a minute. Signed calls answer to an account instead, file uploads have their own quota, and an account can open rooms for calls 10 at once and then one every 3 minutes, so at most 30 an hour.

- The limits are kept in memory only. Each client is counted by its address (an IPv6 address by its /64), hashed under a key made when the server starts, so no address is stored, logged or kept across restarts.
- Behind the Cloudflare Tunnel or Caddy every connection comes from the proxy, so the server takes the client's address from `CF-Connecting-IP`, or else the last `X-Forwarded-For` entry. It believes those only on a connection from a loopback or private address, so nobody connecting directly can pose as someone else.
- Each device's one-time key packages go out at most 6 at once and then 2 an hour, whoever asks. Past that, a claim gets the device's last-resort package, which isn't used up. So nobody can run someone's key packages out faster than their device tops them up (to 20, when it finds fewer than 8 from the last two weeks, checking every six hours), and they stay reachable throughout.

## Known gaps

- Someone who reports a message can make it up: nothing ties the text to whoever wrote it. A server can vouch for that without reading along ("message franking", as Facebook Messenger does); ours doesn't.
- Photos, videos and files that have been fetched sit decrypted in the app's own folder, protected by the platform's file encryption (iOS Data Protection, Android's file-based encryption) but not by the database key.
- A malicious member can stall a group by posting garbage commits. Removing them needs a commit they can race. This is acceptable for friends; harder for open groups.
- In a group, only whoever adds a device checks that its account key vouches for it. Someone in the group with a changed app could bring in a device that says it's somebody else there, and write as them. Your device checks who invited you to a group, but not the others in it: looking them up would tell the server who they are. On your own devices it can't pass for you: only what your account key vouches for counts as yours. In chats with rules every member checks every device ([Chat rules](#chat-rules)).
- The same goes for a connector: the program changes nothing about a chat, but someone who took over the computer it runs on could use its keys to add or remove people there. In chats with rules the others skip that.
- The server could show different members different orders (a fork): they'd end up in different epochs with different keys and stop hearing each other. Chat info shows "This chat right now": the epoch and a 10-digit code from its MLS epoch authenticator (SHA-256 under a label), the same for everyone who saw the same history. Comparing it, at the same epoch, catches a fork; nothing compares it automatically yet.
