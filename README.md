# Messenger

An end-to-end encrypted messenger for a small circle: you, your partner, your friends, and later a work space. Every conversation is an MLS group (RFC 9420) on the X-Wing hybrid post-quantum ciphersuite. The server only relays ciphertext between mailboxes it can't link together.

The apps are called **Qchat**. The code, the ids and Claude's connector say `messenger`.

One Rust core runs on every platform. Native apps sit on top of it: SwiftUI for iPhone and Mac (iOS 17, macOS 14), Jetpack Compose for Android (8.0 and later), and a command-line client for development, tests, and [letting Claude into the chats you pick](docs/CONNECT-CLAUDE.md).

- [What works](#what-works)
- [How it fits together](#how-it-fits-together): the pieces, the code, identity, sending, ordering, adding people, crash safety, files, notifications, location, what the server learns, the API
- [Run it](#run-it): the server, tests, the CLI, the apps, notifications, generated code
- [CI and releases](#ci-and-releases)
- [More](#more)

## What works

This is Phase 0 plus the v0.1 apps. Working today:

- signing up with an invite code (whoever runs the server makes the first ones; anyone signed up can make more), a recovery key, recovery onto a new device, and replacing a lost recovery key;
- an encrypted chat backup that only the recovery key opens, so chats come back after losing the phone or reinstalling;
- one account on up to five devices: a new phone, Mac or tablet shows a QR code, one you have approves it, and the chats and their history come across; Settings lists and removes them, and Reset identity signs out every other device;
- 1:1 and group chats, with replies, threads, reactions with any emoji, edits and delete-for-everyone;
- bold, italic, lists, quotes and code in messages, typed as in WhatsApp;
- polls, where everyone sees who chose what;
- links that ask before they open, with a warning about odd ones; and, once turned on, previews with a title and a picture, videos included;
- adding and removing members, leaving a group or ending a 1:1 chat, with concurrent changes resolved by the server's ordering rule;
- one chat per person: a 1:1 chat that was ended and started again carries on with its history, and two people starting one with each other at the same moment end up in one;
- forwarding, group names, colours and pictures (a drawn avatar, an icon or emoji, or a photo), and profile photos as well as drawn stickers or initials;
- if you like, a name to show instead of your username, your pronouns, what you do, a status that goes by itself, and your local time;
- a device away longer than the server keeps messages (30 days) is let back into its chats by your other devices, by themselves. Without another device, a 1:1 chat it can't follow any more starts again with its history, and in a group someone adds you again. Messages that were lost are noted;
- vanish mode in 1:1 chats, as on Instagram: swipe up at the end of a chat; messages go once seen and the chat is closed, everything sent in it goes when it's turned off, and screenshots are announced;
- per-chat actions on each device: mark read or unread, pin (up to 5), archive, mute (8 hours, a week, always), lock behind Face ID or fingerprint, block, clear and delete; none of it leaves the device, but for the icon a pinned chat can be given, which the person's other devices get too;
- read receipts and typing indicators, each of which can be turned off (both ways), and **Info** on a message: when it was sent, who has it and who read it. A call's note in the chat opens who called, when, for how long and who joined;
- calls between two people or in a group, with voice or video, turning the camera on and off as you go, and going on in a small window over other apps; end-to-end encrypted, with a code to compare. They need a media server, and ring only while the app is running;
- live location sharing with a map, for an hour, the day, or until stopped; end-to-end encrypted like messages;
- photos, videos, voice messages and files, encrypted end to end and kept on the server, or in a bucket such as Cloudflare R2, as blobs nobody but the chat can read; photos and videos lose where, when and on what they were taken before they go;
- notifications from pushes that carry nothing readable: through Google Play services or a UnifiedPush app on Android, Apple's push service on iPhone and Mac with a paid developer account, and local notifications while the app runs;
- drawn avatars (30 animals), inks, chat paper (including two that move and answer a touch), colourful illustrations and helper cards;
- deleting the account, or removing it from a device;
- panic wipe: triple-tap “Chats” (⌥⇧⌘⌫ on the Mac) to erase the device at once, with no network;
- app lock with Face ID, Touch ID, fingerprint or the device passcode; hiding the app in the app switcher; blocking screenshots on Android and screen capture on the Mac;
- safety numbers with QR codes, and a code for everyone in a chat to compare that would show if the server gave them different histories;
- rate limits on everything that needs no sign-in, so nobody can sign up in bulk, run through usernames or use up someone's key packages;
- the database on each device encrypted with SQLCipher, under a key that stays in the Keychain or is sealed by the Android Keystore; one from an earlier version is encrypted in place;
- crash recovery at every step of a commit.

Not done yet, in roughly this order:

- Message text in notifications on an iPhone where Messenger isn't running: the notification extension has to open the database through an App Group, with the key shared through the Keychain. Until then such a push shows "New message".
- Calls: ringing while the app is closed, the phone's own call screen, and trying them on real phones.
- Key transparency, Privacy Pass rate limiting, an OHTTP relay, and an external audit.

## How it fits together

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) has every rule in full; this is the map.

### The pieces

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

The core owns all client state, including what the screens show: the chat list, timelines, threads, where people are. The apps render those read models and keep no state of their own, so iPhone, Mac and Android behave the same. They call the core on background threads.

### The code

```mermaid
flowchart TB
    proto["proto/messenger/v1<br/>content.proto"] --> protocol["messenger-protocol<br/>API types, signing payloads,<br/>content protobufs, Padmé"]
    protocol --> core["messenger-core"]
    protocol --> server["messenger-server"]
    server -.->|"in end-to-end tests"| core
    core --> ffi["messenger-ffi"]
    core --> cli["messenger-cli"]
    ffi --> swift["Swift bindings<br/>apple/Messenger/Core/Generated"]
    ffi --> kotlin["Kotlin bindings<br/>android/core"]
```

| | |
|---|---|
| `crates/protocol` | Wire formats: HTTP API types, signing payloads, content protobufs, Padmé padding |
| `crates/core` | Client core: MLS (OpenMLS + libcrux), SQLite store, outbox, sync, read models, files, location, push, crash recovery |
| `crates/ffi` | UniFFI bindings, the only API the apps see |
| `crates/server` | Mailbox server: accounts, key package directory, ordered mailboxes, encrypted files, push |
| `crates/cli` | Command-line client for development and tests, and the connector Claude's apps run (`messenger mcp`) |
| `apple/` | Xcode project: one SwiftUI app for iPhone and Mac (`Messenger/Core` for the bindings and platform services, `Messenger/Views` for the screens), plus a notification extension |
| `android/` | Gradle project: the Compose app (`app`) and the core as an Android library (`core`) |
| `proto/` | Versioned formats that travel inside MLS |
| `design/` | Sources for the avatars, illustrations, chat paper and app icon, as SVG |
| `scripts/` | Bindings, artwork, emoji and icon generators, Rust builds for Xcode and Gradle, the kill test, the Mac disk image, CI's error annotations |
| `docs/` | Architecture, how to deploy and test, and where the work stands |

### Identity

- An account is a random 128-bit id, a username, and an Ed25519 account key; each of its devices (up to five) has a device key of its own, signed by the account key. There are no passwords: requests are signed by a device key, with a timestamp window and a replay cache. Safety numbers come from account keys, so adding a device changes nothing for contacts.
- Signing up takes an invite code unless the server lets anyone in. At sign-up the app makes a 64-character recovery key, which can later move the account to a new device. Contacts then see a new safety number. With chat backup on, the chats come back too ([how](docs/ARCHITECTURE.md#chat-backup)). A lost recovery key can be replaced from Settings.
- Each MLS credential carries `{account_id, username}`, and a linked device's carries its certificate from the account key. Key packages are checked when they're uploaded, and again by whoever adds the person. Whoever is invited checks that it's from who it says: the server has to have the inviter's key under their name. [docs/LINKED-DEVICES.md](docs/LINKED-DEVICES.md) has how linking works.

### Conversations are MLS groups

Every conversation is an MLS group; a 1:1 chat is a group of two.

- Ciphersuite `0x004D`: X-Wing (ML-KEM-768 + X25519), ChaCha20-Poly1305, SHA-256, Ed25519, via OpenMLS on libcrux.
- Commits and messages are always encrypted (`PURE_CIPHERTEXT`), so the server can't see who joins or leaves.
- No past-epoch secrets are kept, which gives the best forward secrecy MLS allows.
- Content is protobuf ([`content.proto`](proto/messenger/v1/content.proto): text with replies, threads and files; reactions, edits, deletes, receipts, typing, locations, wake tokens, profiles), framed and padded with Padmé before MLS encrypts it.

### Sending and receiving

```mermaid
sequenceDiagram
    participant A as Alice's app
    participant AC as Alice's core
    participant S as Server
    participant BC as Bob's core
    A->>AC: send_text
    Note over AC: protobuf, Padmé, MLS,<br/>outbox row: one transaction
    AC-->>A: shows it, as sending
    AC->>S: POST /v1/mailboxes/{mailbox}/messages<br/>prev_commit_seq, client_msg_id
    S-->>AC: sequence number
    BC->>S: POST /v1/fetch<br/>a cursor per mailbox, long-polling
    S-->>BC: what's new after each cursor
    Note over BC: decrypt in server order,<br/>update the read models
```

Messages are posted as soon as they're sent; anything that couldn't go waits in the outbox for the next sync. A sync sends what's queued, fetches every mailbox in one long-polling request, processes what came in order, and sends again. Posts are idempotent per client message id, so a retry after a lost response gets the original sequence number.

### Mailboxes and ordering

Each epoch of a group has its own mailbox: a 32-byte id derived from the MLS exporter. Only members can compute it, and it changes with every commit. Invitations go to each person's intro inbox.

The server orders everything with one rule: **a post is accepted only if its `prev_commit_seq` names the latest commit already in that mailbox.**

```mermaid
sequenceDiagram
    participant A as Alice
    participant M as Mailbox of epoch 5
    participant C as Carol
    A->>M: commit: add Dave<br/>prev_commit_seq: none
    M-->>A: accepted as seq 8
    C->>M: commit: remove Erin<br/>prev_commit_seq: none
    M-->>C: 409: the latest commit is seq 8
    Note over C: discard it,<br/>fetch and merge seq 8
    Note over A: read seq 8 back<br/>in order, merge it
    Note over A,C: Both are in epoch 6, which has a new mailbox.<br/>Carol tries removing Erin again there.
```

- At most one commit wins each epoch, and nothing is accepted from a member who hasn't seen the latest commit. A late message is refused the same way, then encrypted again in the new epoch and resent, so no member ever needs old epoch keys.
- An invalid commit is skipped by every honest member. Later posts name it in `prev_commit_seq`, so the group moves on.
- Everyone reads the same mailbox in the same order, so everyone sees the same timeline, in server order `(epoch, seq)`, with unsent messages at the end.

### Adding someone

```mermaid
sequenceDiagram
    participant A as Alice's core
    participant S as Server
    participant D as Dave's core
    A->>S: GET /v1/directory/dave
    S-->>A: account id, device key, intro inbox
    A->>S: POST /v1/directory/dave/key-package
    S-->>A: one of Dave's key packages
    Note over A: check it names Dave's account<br/>and device key, commit Add(Dave),<br/>hold the Welcome back
    A->>S: the commit, to the group's mailbox
    S-->>A: accepted
    A->>S: the Welcome, to Dave's intro inbox
    D->>S: fetch, intro inbox included
    S-->>D: the Welcome
    D->>S: GET /v1/directory/alice,<br/>unless they have a 1:1 chat
    S-->>D: her account id and key
    Note over D: check it's from her, join,<br/>derive the new epoch's mailbox
    Note over A: read the commit back in order,<br/>merge it, move to the new mailbox
```

Leaving posts an MLS Remove proposal for ourselves, and the next member to see it commits it. A 1:1 chat ends when either person leaves.

### Crash safety

OpenMLS writes group state through a storage provider that the core builds on the connection of an open SQLite transaction, so group state, outbox rows, messages and cursors commit together or not at all. A commit moves through three durable steps:

```mermaid
flowchart TB
    created["<b>1. Created</b><br/>commit and outbox<br/>row saved, Welcomes<br/>wait behind it"]
    accepted["<b>2. Accepted</b><br/>the server gave it<br/>a sequence number,<br/>Welcomes go out"]
    merged["<b>3. Merged</b><br/>read back in order<br/>and merged, then on<br/>to the next mailbox"]
    discarded["<b>Discarded</b><br/>the add or remove<br/>is tried again in<br/>the next epoch"]
    created --> accepted --> merged
    created -.->|"another commit won (409)"| discarded
```

A client killed between any two steps resumes from disk. `cargo test` covers this in process, and `scripts/kill-test.sh` with real processes exiting abruptly.

### Files

Photos, videos, voice messages and other files travel outside MLS, as encrypted blobs; the message that carries one holds what's needed to fetch and open it. The server keeps them in a folder, or in an S3-compatible bucket (Cloudflare R2 and the like): then it only signs links, and the bytes go straight between the phones and the bucket.

```mermaid
sequenceDiagram
    participant App as Sender's app
    participant C as Sender's core
    participant S as Server
    participant R as Recipient's core
    Note over App: strip metadata:<br/>re-encode photos, videos
    App->>C: send_media
    C-->>App: shows it, as sending
    Note over C: Padmé, then 64 KiB chunks<br/>sealed with ChaCha20-Poly1305<br/>under a fresh key
    C->>S: POST /v1/blobs<br/>size and SHA-256, signed
    S-->>C: random 256-bit blob id
    C->>S: PUT /v1/blobs/{id}<br/>(with a bucket: PUT to the signed link,<br/>then POST /v1/blobs/{id}/done)
    C->>S: MLS message: blob id, key, digest,<br/>thumbnail or waveform
    R->>S: fetch
    S-->>R: the message: its thumbnail shows
    R->>S: GET /v1/blobs/{id}, no sign-in
    S-->>R: the encrypted file<br/>(with a bucket: a redirect to a 10-minute link)
    Note over R: check the SHA-256,<br/>then decrypt
```

- Each chunk's nonce is its number plus a flag on the last one, so chunks can't be reordered, dropped or cut short without failing to open.
- The apps strip what files say about where, when and on what: photos are re-encoded to JPEG (at most 2048 px, no EXIF; GIFs go as they are), videos to 720p H.264 with no metadata (AVFoundation on Apple; Media3 and then `Mp4Scrubber` on Android).
- Photos and voice messages are fetched as soon as they arrive; videos and other files on a tap. A file whose message is deleted while it's on its way is thrown away.
- The server keeps files as long as messages (30 days by default), allows 100 MB per file and 2 GB per account per day, and gives an upload an hour to arrive. It never learns which account fetched a file.

### Notifications

```mermaid
sequenceDiagram
    participant A as Alice's core
    participant S as Server
    participant P as Push service
    participant B as Bob's device
    Note over S,B: Bob's device has a push target and a wake token,<br/>which Bob's core shares in each chat over MLS
    A->>S: a message naming<br/>the wake tokens to push
    S->>P: a push with no content,<br/>at most one per 2 s per device
    P->>B: wake up
    B->>S: fetch
    Note over B: decrypt, write the<br/>notification itself
```

- A push carries nothing: names and text never leave the device. Receipts, typing and locations name nobody, so they never wake anyone, and a reply in a group thread wakes only the people following it.
- Android uses UnifiedPush: a distributor gives Messenger a Web Push endpoint, and the server encrypts each push to the device (RFC 8291) and signs it with VAPID (RFC 8292). The distributor is an app such as ntfy, or the phone's own Google Play services once the person has agreed to that. There's no Google library, account or key in it, and phones without Google services work too.
- iPhone and Mac use Apple's push service, which needs a paid Apple developer account. The alert says "New message" until the app has synced and replaced it.
- The server folds bursts, stops at 300 pushes an hour per device, and forgets targets the push service reports gone.

### Location sharing

A position is an MLS application message in the chat it's shared with, so the server relays it without learning where anyone is. Sharing only starts on the device being located, runs for a set time or until stopped, and keeps no history: receivers hold only the latest position per person, and forget it when sharing stops, expires, or the person leaves. Maps are Apple Maps on iPhone and Mac, and MapLibre with OpenFreeMap tiles on Android.

### What the server learns

| It sees | It doesn't see |
|---|---|
| usernames, account ids, device and recovery public keys | message content, edits, reactions |
| key packages (public) | who is in which group (unless notifications are on), and group names |
| ciphertext sizes (Padmé-padded), timing, and the IP addresses of connections | the exact length of anything |
| the random id of the group each message is for, if it looks inside | which mailboxes belong together, but for that |
| how many messages each mailbox holds | which account reads or posts to a mailbox, unless linked by IP and timing |
| which username an address looks up, to invite them or because they sent an invitation | which chat that's for |
| which account uploaded a file, when, and its padded size | what the file is, which chat it went to, and which account fetched it |
| how many devices each account has, when each was added and was last active | what's in the sealed bundle and history archive that link a device |
| the hash of each invite code waiting to be used, and whose it is | who invited whom, once a code is used: it's deleted |

Fetches are batched over one connection, so the server can link the mailboxes a device polls together; an OHTTP relay and per-mailbox fetching are planned. With notifications on, the server also learns which accounts each message wakes, and so who chats with whom; turning notifications off takes that away. [ARCHITECTURE.md](docs/ARCHITECTURE.md#what-the-server-learns) has the details and the known gaps.

### The API

JSON over HTTPS, with binary fields as base64url. Calls that act for an account are signed by its device key.

| Call | What it does |
|---|---|
| `GET /v1/server` | Whether signing up needs an invite code, and whether calls are on and chat backups are kept |
| `POST /v1/accounts` | Register a username, device key, recovery key and intro inbox, with an invite code if the server asks for one |
| `POST /v1/invites` | A new invite code, which works once, for a week |
| `POST /v1/accounts/recover` | Move the account to a new device key, signed with the recovery key |
| `POST /v1/accounts/me/recovery-key` | Replace the recovery key. The chat backup made for the old one is deleted |
| `GET`, `PUT`, `DELETE /v1/backup` | The account's encrypted chat backup: find it, replace it with an uploaded file, or delete it |
| `DELETE /v1/accounts/me` | Delete the account, its key packages, its intro inbox and its files |
| `GET /v1/directory/{username}` | Look someone up: account id, device key, intro inbox |
| `POST /v1/directory/{username}/key-package` | Take one of their key packages, to add them to a group |
| `POST`, `DELETE /v1/key-packages` | Upload this device's key packages, or withdraw them |
| `GET /v1/key-packages/count` | How many are left |
| `POST /v1/mailboxes/{mailbox}/messages` | Post to a mailbox, under the ordering rule |
| `POST /v1/fetch` | Read several mailboxes after their cursors, long-polling |
| `GET`, `PUT`, `DELETE /v1/push` | What the server can push to; set or remove this device's push target |
| `POST /v1/push/wake-token` | A fresh wake token |
| `POST /v1/blobs` | Ask to upload a file of a given size and digest |
| `PUT`, `GET /v1/blobs/{id}` | Upload the file; fetch it with nothing but its id (with a bucket, the fetch redirects there) |
| `POST /v1/blobs/{id}/done` | With a bucket: the upload is in it; the server checks its size and digest |
| `GET /v1/directory/{username}/devices` | Someone's devices and the account key's certificates for them |
| `POST /v1/directory/{username}/device-key-packages` | Claim a key package for each of someone's devices |
| `GET`, `POST /v1/devices`, `DELETE /v1/devices/{id}` | List, link (with the account key's certificate) and remove our devices; at most 5 |
| `PUT`, `GET /v1/links/{id}` | Leave and collect the sealed bundle that links a new device (once, within 10 minutes) |
| `POST /v1/calls` | Open a room for a call on the media server |
| `POST /v1/calls/{room}/join`, `GET /v1/calls/{room}` | With the room's ticket: a token to connect with, and whether the call is still going |

## Run it

You need Rust from [rustup.rs](https://rustup.rs). To put the server on the internet, build an APK or a Mac disk image, or run on an iPhone with a free Apple ID, see [docs/DEPLOY.md](docs/DEPLOY.md).

### A demo on one Mac

```sh
scripts/demo.sh          # server, Mac app as vimu, iPhone simulator as maya, chats filled in
scripts/demo.sh stop     # stop the demo server
```

It builds everything, starts a fresh server, and fills chats from three more people (alex, sam, kai) with photos, a voice message, a file, a thread and reactions, then opens both apps signed in. The apps' current data is moved to `build/demo/backup-<time>` first.

### The server

```sh
cargo run -p messenger-server -- --listen 0.0.0.0:8080
cargo run -p messenger-server -- invite      # a code for the first person to sign up with
```

People sign up with an invite code. Whoever runs the server makes the first ones with `messenger-server invite` (`--count` for more); after that, anyone signed up can make more in the app, or with `messenger-cli invite`. A code works once, for a week, and each account can have ten waiting. `--sign-up open` lets anyone who finds the server in, which is handy on your own network.

| Flag | Default | |
|---|---|---|
| `--listen` | `127.0.0.1:8080` | Address to listen on; `0.0.0.0:8080` lets phones on your network reach it |
| `--db` | `messenger-server.db` | SQLite database, created if missing |
| `--blobs` | `blobs` next to the database | Folder for encrypted files |
| `--s3-endpoint`, `--s3-bucket`, `--s3-access-key`, `--s3-secret-key`, `--s3-region` | none (`auto`) | Keep files in an S3-compatible bucket instead, such as Cloudflare R2 |
| `--retention-days` | 30 | How long undelivered messages and files are kept |
| `--max-file-mb` | 100 | Largest file people may send (at most 100) |
| `--daily-upload-mb` | 2048 | Most each account may upload in a day |
| `--push-contact` | `mailto:admin@localhost` | Who runs the server, for push services |
| `--allow-private-push` | off | Allow Web Push endpoints on private networks, for a push service on your LAN |
| `--apns-key`, `--apns-key-id`, `--apns-team-id` | none | Apple push key, for notifications on iPhone and Mac |
| `--apns-topic` | `com.qwantarc.messenger` | The app's bundle id |
| `--livekit-url`, `--livekit-api-key`, `--livekit-api-secret` | none | The LiveKit server for calls ([docs/CALLS.md](docs/CALLS.md)); without it, calls are off |
| `--sign-up` | `invite` | `invite`: signing up needs a code; `open`: anyone can sign up |
| `--no-rate-limits` | off | Don't limit how fast anyone can sign up, look people up or claim key packages; only for load tests |

Each flag can also be set in the environment, as `MESSENGER_LISTEN`, `MESSENGER_DB` and so on.

### Tests

```sh
cargo test --workspace     # unit tests, and end-to-end tests with real clients and a real server
scripts/kill-test.sh       # crash a client mid-commit, check it recovers
(cd android && ./gradlew :app:testDebugUnitTest)   # the Android app's own rules
```

Before pushing, also run `cargo fmt --all` and `cargo clippy --workspace --all-targets -- -D warnings`.

### Two people on the CLI

Against a local server started with `--sign-up open` (or add `--invite <code>` to `register`):

```sh
cargo run -q -p messenger-cli -- --data /tmp/alice register alice
cargo run -q -p messenger-cli -- --data /tmp/bob register bob
cargo run -q -p messenger-cli -- --data /tmp/alice chat bob
cargo run -q -p messenger-cli -- --data /tmp/alice send bob "hi bob"
cargo run -q -p messenger-cli -- --data /tmp/bob watch
```

Files go the same way, encrypted on the server:

```sh
cargo run -q -p messenger-cli -- --data /tmp/alice send-file bob cat.jpg --caption "look"
cargo run -q -p messenger-cli -- --data /tmp/bob show alice              # the message, and its file's id
cargo run -q -p messenger-cli -- --data /tmp/bob download alice <id> --to cat.jpg
```

Every command explains itself with `--help`.

| | |
|---|---|
| Account | `register`, `invite`, `recover`, `whoami`, `new-recovery-key`, `backup`, `privacy`, `profile`, `profiles`, `status`, `sign-out`, `delete-account`, `wipe` |
| Devices | `link-code`, `link-wait` (on the new device), `approve`, `devices`, `remove-device`, `reset-identity` |
| Chats | `chat`, `group`, `group-look`, `add`, `remove`, `leave`, `members`, `safety`, `check`, `list`, `show`, `thread`, `search`, `start-over` |
| Chat actions | `pin`, `archive`, `mute`, `lock`, `unread`, `block`, `blocked`, `clear`, `delete-chat`, `vanish` |
| Messages | `send` (with `--reply-to`, or `--thread` and maybe `--also-in-chat`, `--silent`, `--in 2h`), `send-file`, `download`, `react`, `edit`, `delete`, `forward`, `typing`, `draft` |
| Waiting messages | `later`, `change-later`, `send-now`, `cancel-later` |
| Saved messages | `save` (with `--remind-in 3h`), `saved`, `unsave` |
| Polls | `poll`, `vote`, `close-poll` |
| Location | `share-location`, `stop-location`, `locate`, `locations` |
| Notifications | `notify` (what a group notifies for), `keyword`, `keywords`, `push-info`, `push`, `push-off`, `notifications` |
| Syncing | `sync`, `watch` |

### iPhone and Mac

Open `apple/Messenger.xcodeproj`, pick a simulator or My Mac, and press Run. A build phase compiles the Rust core for the selected platform and adds any missing rustup targets. The first build takes several minutes; after that it's incremental.

- The simulator and the Mac app reach a server on the same Mac at `http://localhost:8080`.
- To run on your iPhone, even with a free Apple ID, follow [docs/DEPLOY.md](docs/DEPLOY.md#4-iphone-with-a-free-apple-id). In the app, use `http://<your-mac's-LAN-IP>:8080` as the server.

### Android

Open `android/` in Android Studio and run the `app` configuration. Gradle builds the Rust core with [cargo-ndk](https://github.com/bbqsrc/cargo-ndk); `scripts/android-build-rust.sh` installs the rustup targets and cargo-ndk on first use. You need an NDK (Settings → Android SDK → SDK Tools → NDK). The emulator reaches a server on the host at `http://10.0.2.2:8080`.

Running from Android Studio compiles the core only for the ABI of the device you deploy to. Command-line and CI builds compile both arm64-v8a and x86_64.

### Notifications

Pushes say only "wake up"; each app decrypts and writes its own notifications.

- Android asks once, and then they come through Google Play services; nothing needs setting up. On a phone without those, or to do without Google, install a UnifiedPush app such as [ntfy](https://ntfy.sh) (F-Droid or its website) and choose it under Settings → Notifications → Delivery. Give the server an address push services can write to if something's wrong with its pushes: `--push-contact mailto:you@example.com`. For a push service on your own network, start it with `--allow-private-push`.
- iPhone and Mac need Apple's push service, which takes a paid Apple developer account: add the Push Notifications capability under Signing & Capabilities, and start the server with your APNs key:

  ```sh
  cargo run -p messenger-server -- --listen 0.0.0.0:8080 \
    --apns-key AuthKey_KEYID.p8 --apns-key-id KEYID --apns-team-id TEAMID \
    --apns-topic <your app's bundle id>
  ```

  Without it, the Mac shows notifications while Messenger runs, and the iPhone while Messenger is open, while it shares your location, and when iOS lets it refresh in the background.
- `--push-contact mailto:you@example.com` tells push services who runs the server.

### Generated code

Generated files are committed, so Xcode and Android Studio build without extra steps. Regenerate them after changing their sources; CI checks the bindings and the artwork are current.

| | |
|---|---|
| `scripts/bindings.sh` | Swift and Kotlin bindings from `crates/ffi` (`--check` only compares) |
| `scripts/artwork.py` | `Avatars` and `Artwork` in Swift and Kotlin from `design/avatars` and `design/artwork`; needs `pip install svgelements` |
| `scripts/emoji.py` | The emoji picker's `emoji.tsv`, from emojibase-data |
| `scripts/app-icons.py` | Every app icon size, from `design/artwork/mark.svg` |

## CI and releases

CI runs on every pull request: Rust (fmt, clippy, tests, the kill test, and the bindings and artwork checks) and, when a change touches them, an iOS Simulator and macOS build and an Android debug APK. Compiler errors show as annotations on the pull request.

"Release builds" is run by hand from the Actions tab. It builds an Android APK and a Mac disk image and drafts a GitHub release with both. The APK is signed with your own key once the `ANDROID_*` secrets are set; see [docs/DEPLOY.md](docs/DEPLOY.md).

## More

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how it works, every rule in full, and what the server can and can't see.
- [docs/DEPLOY.md](docs/DEPLOY.md): running the server on a Mac or a VPS, Android signing, the Mac disk image, and an iPhone with a free Apple ID.
- [docs/HANDOFF.md](docs/HANDOFF.md): where the work stands, the rules for working on it, and what comes next.
