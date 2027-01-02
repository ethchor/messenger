# Qchat, for whoever works on the code

For developers and AI agents. It says where things are, what must stay true, how the main flows run through the code, and what to touch for a given change. [index.html](index.html) explains the same system in plain language; [README.md](README.md) ranks what could be better.

Written on 31 December 2026 from commit `220335a`. When this and the code disagree, the code is right: fix this file.

**Read in this order:** the [rules that must stay true](#2-rules-that-must-stay-true), then the [recipe](#8-to-change-something-start-here) for your change, then [HANDOFF.md](../HANDOFF.md) for how work is done here ("Working rules"), what's next, and the traps found so far ("Things learned the hard way"). The design behind each part is in [ARCHITECTURE.md](../ARCHITECTURE.md), [LINKED-DEVICES.md](../LINKED-DEVICES.md), [CALLS.md](../CALLS.md) and [TEAMS.md](../TEAMS.md).

**How code is named here:** `core/outgoing.rs::flush` is the symbol `flush` in that file. Search for the symbol; line numbers move.

| Short form | Folder |
|---|---|
| `core/` | `crates/core/src/` |
| `server/` | `crates/server/src/` |
| `protocol/` | `crates/protocol/src/` |
| `kt/` | `android/app/src/main/java/com/qwantarc/messenger/` |
| `swift/` | `apple/Messenger/` |

**Contents:** [1 Map](#1-map-of-the-repository) · [2 Rules](#2-rules-that-must-stay-true) · [3 Build and test](#3-build-run-and-test) · [4 Core](#4-the-core) · [5 Wire and cryptography](#5-wire-formats-and-cryptography) · [6 Server](#6-the-server) · [7 Apps](#7-the-apps) · [8 Recipes](#8-to-change-something-start-here) · [9 State of things](#9-built-planned-and-broken) · [10 Finding faults](#10-finding-faults)

## 1. Map of the repository

```text
proto/messenger/v1/content.proto     what travels inside MLS
        │
crates/protocol ──► crates/server    axum + one SQLite file; relays ciphertext
        │
        └────────► crates/core       all client state and logic
                      ├── crates/ffi    UniFFI: the only API the apps see
                      │     ├── apple/Messenger/Core/Generated   (Swift, committed)
                      │     └── android/core                     (Kotlin, committed)
                      └── crates/cli    `messenger`, and `messenger mcp` for Claude's apps
```

The product is called Qchat. In the code it's still `messenger`, and the package is `com.qwantarc.messenger`.

| Where | What it owns |
|---|---|
| `core/backup.rs` | The chat backup: sealing it, when it's made, bringing it back |
| `core/client.rs` | `Client`, its lock and transactions, sign-up, recovery, chats, sending |
| `core/engine.rs` | Sync rounds, commits, everything that arrives |
| `core/outgoing.rs` | The outbox: what goes first, and which chats at once |
| `core/store.rs`, `core/ahead.rs` | The app's tables, migrations, queries; reading the file ahead as it's opened |
| `core/mls.rs`, `core/keys.rs`, `core/provider.rs` | Group settings and the one way to commit; keys, certificates, key packages; OpenMLS on our SQLite connection |
| `core/judge.rs`, `core/rules.rs`, `core/pins.rs` | Whether a chat's rules allow a change; the rules; pinned messages. Switched off, see [section 9](#9-built-planned-and-broken) |
| `core/devices.rs`, `core/sync.rs`, `core/back.rs`, `core/inviters.rs` | Linking; keeping one person's devices in step and history transfer; coming back after a long absence; checking who an invitation is from |
| `core/calls.rs`, `core/media.rs`, `core/push.rs`, `core/location.rs` | Calls and their keys; files; wake tokens; live location |
| `core/views.rs` | What the screens show, as finished read models |
| `core/connector.rs`, `core/connector_tools.rs` | Claude as a limited member of chosen chats |
| `core/settings.rs`, `core/later.rs`, `core/saved.rs`, `core/reminders.rs`, `core/search.rs`, `core/polls.rs`, `core/mentions.rs`, `core/profile.rs`, `core/disappearing.rs`, `core/vanish.rs` … | One feature each. The comment at the top of a file says what it does and why |
| `server/routes.rs`, `server/db.rs` | Every endpoint; every table and query |
| `kt/AppViewModel.kt`, `swift/AppModel.swift` | Each app's one state holder and sync loop |
| `infra/` | Docker Compose, Caddy, set-up and backup scripts, the media machine |

## 2. Rules that must stay true

Breaking one of these loses messages, splits a chat for good, or weakens the encryption. Most compile fine when broken.

### State and transactions

1. **MLS state and app state change in one SQLite transaction.** Do it inside `core/client.rs::with_tx`, with the `Ctx` it hands you. `core/provider.rs::Provider` puts OpenMLS's own writes in the same transaction.
2. **No network call while holding the state lock.** `core/client.rs::Client` has one mutex over its state. A long poll under it would freeze the app.
3. **Network work reads, then posts, then records.** Anything may have changed in between, so check again inside the second transaction, as `core/engine.rs::on_accepted` and `core/engine.rs::retry_ops` do.
4. **Local trouble isn't a bad message.** `core/engine.rs::process_envelope` skips a message only on `Error::Mls`. A storage error has to abort, so the message is tried again. Don't turn one into the other (`core/error.rs::keeping_storage_trouble_apart`).

### Order and epochs

5. **A commit is merged only when it comes back from the mailbox,** never when it's made or accepted.
6. **One commit in flight per group,** and nothing of ours is encrypted while one is waiting.
7. **Every commit in a chat goes through `core/mls.rs::commit`.** OpenMLS's own add and remove helpers would skip the chat's rules.
8. **No keys from past epochs are kept** (`max_past_epochs(0)`). This is safe only because the server refuses posts that don't name the latest commit. Loosening either one needs a new design for both.
9. **A Welcome isn't sent before its commit is accepted.** It waits as `BLOCKED` in the outbox.

### Trust

10. **An account id in a credential proves nothing.** Anyone can write one. Use `Ctx::is_ours`, or `Ctx::is_our_device` to leave connectors out (`core/client.rs::Ctx`), and `core/keys.rs::member_is_valid`.
11. **An invitation is checked against the server's directory first,** before anything in it is believed (`core/inviters.rs::check`).
12. **The server never gets content, group names or member lists.** Don't log mailbox ids, tokens, keys or plaintext on either side.
13. **Mailbox ids, blob ids, wake tokens and call tickets are capabilities:** whoever has one can use it. They travel only inside MLS.

### Compatibility

14. **Never edit a released migration.** Add one at the end of `core/store.rs::MIGRATIONS` or `server/db.rs::MIGRATIONS`.
15. **Something new about a message gets its own table,** never a column in `messages`. An older app refuses a history archive with a column it doesn't know, and skips a table it doesn't know.
16. **Never reuse or renumber a protobuf field.** Older apps must still make sense of a message, so new kinds carry plain text they can show.
17. **Never change a cryptographic label, extension number or byte layout** listed in [section 5](#5-wire-formats-and-cryptography). Make a `v2` beside it.
18. **Once `core/rules.rs::READY` is on, `core/judge.rs` never changes an answer.** Every member decides alone; two answers split the chat. `crates/core/tests/judged.json` holds the answers, and a failing case there is never "fixed" in the file.
19. **Generated bindings are committed.** After touching `crates/ffi`, run `scripts/bindings.sh`. Don't edit them by hand.

## 3. Build, run and test

You need Rust 1.85 or later. The first build compiles OpenSSL for SQLCipher and takes a few minutes.

**A server and two people, without any app:**

```bash
cargo run -q -p messenger-server -- --sign-up open
```

```bash
cargo run -q -p messenger-cli -- --data /tmp/alice register alice
```

```bash
cargo run -q -p messenger-cli -- --data /tmp/bob register bob
```

```bash
cargo run -q -p messenger-cli -- --data /tmp/alice chat bob
```

```bash
cargo run -q -p messenger-cli -- --data /tmp/alice send bob "hello"
```

```bash
cargo run -q -p messenger-cli -- --data /tmp/bob sync
```

```bash
cargo run -q -p messenger-cli -- --data /tmp/bob show alice
```

Each `--data` folder is one device. `chat` starts the chat, and `send` needs it. `messenger --help` lists the rest. The CLI's database is **not encrypted**: use test accounts only.

**What CI runs** (`.github/workflows/ci.yml`), on pull requests and pushes to `main`:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

```bash
scripts/kill-test.sh
```

```bash
scripts/bindings.sh --check
```

```bash
scripts/artwork.py --check
```

It also builds the iPhone, Mac and Android apps when the core or that app changed. The apps have **no tests of their own**: a green CI means they compile.

| To test | Run |
|---|---|
| One end-to-end test | `cargo test -p messenger-core --test e2e NAME` |
| Groups, rules, pins, coming back | `cargo test -p messenger-core --test teams NAME` |
| Calls, connectors | `cargo test -p messenger-core --test calls`, `--test connector` |
| Server endpoints | `cargo test -p messenger-server` |
| Devices away for months, 200 random games | `AWAY_GAMES=1..200 cargo test -p messenger-core --test teams away_at_random` |
| A crash in the middle of a commit | `scripts/kill-test.sh` |

The core's end-to-end tests start a real server on a random port with real clients. Copy a nearby test, starting from `start_server` in `crates/core/tests/e2e.rs`.

**Android:** `./gradlew :app:assembleDebug` in `android/` builds the core too, and needs an NDK. To check only Kotlin, without the NDK: `./gradlew :app:compileDebugKotlin -x cargoBuild`. For a debug app and a server on the same computer, run `adb reverse tcp:8080 tcp:8080` and use `http://localhost:8080`. The app refuses plain HTTP to `10.0.2.2`, though some docs still give that address.

**iPhone and Mac:** open `apple/Messenger.xcodeproj` and run the `Messenger` scheme. `scripts/xcode-build-rust.sh` builds the core as part of it.

## 4. The core

### Threads and calls

Every method of `Client` blocks. The apps call it from background threads. `sync(wait_ms)` waits for news for as long as you ask, and other calls don't wait for it. They do wait for the state lock, in the order they ask for it (`core/client.rs::lock`), so a chat can be opened in the middle of taking in hundreds of messages.

The apps turn on `leave_sending(true)`: an action then returns once it's saved here, a sync only takes in, and the app calls `send_queued()` after both to post what there is. That returns true once something the app shows has gone, like a message that's now sent; the rest goes with the next call, so an app calls it until it returns false. An action after which the app forgets that stays on the phone until the next one or the next sync. Changing a group (its name, its members) does it all by itself.

### Reading

The apps keep nothing of their own: after every action and every sync they read again what's on screen. So these queries have to stay quick however much there is:

- The list of chats reads each table once for all of them (`core/views.rs::conversations`). A chat finds its page of messages first, and then only what's about those (`on_page`, in each file that keeps something about messages). `a_long_chat_costs_no_more_than_a_short_one` counts SQLite's steps for these.
- **Say the order you need.** A statement without one follows whichever index SQLite picks, and that's another with the next index.
- `core/ahead.rs` has the system read the file from one end to the other as it's opened. With nothing of it in memory, as on a phone that was just started, SQLite asks for a page here and a page there, and that takes several times as long. It keeps the file open until the connection is closed: a process that closes any handle of a file loses all its locks on it, SQLite's too.

`crates/core/tests/speed.rs` measures this on a large database, and all that waits for the network over a slow line. Its first lines say how to run it.

### Tables

`meta` holds single values; its keys are in `core/client.rs::meta_key`. OpenMLS keeps its own tables in the same file.

| Tables | What |
|---|---|
| `conversations` | One row per MLS group. `kind` is 1 direct, 2 group, 3 our own devices, 4 a call. `store::conversations` leaves calls out; `store::call_groups` has them |
| `messages` | Ordered by `(epoch, seq)`, the server's order and the same for everyone. `NULL` until sent |
| `outbox`, `ops` | What waits to be posted; group changes to try again until they win |
| `reactions`, `read_receipts`, `attachments`, `mentions`, `for_us`, `via`, `link_previews`, `in_chat`, `silent`, `polls`, `votes`, `disappearing`, `went_to`, `to_confirm`, `call_notes` | About a message. All are in `core/store.rs::ABOUT_MESSAGES`, so they go and move with it |
| `settings` | Synced between a person's devices: last change wins, unknown kinds are kept |
| `conversation_prefs`, `blocked`, `read_ahead` | Pin, mute, lock, archive, block and read marks, also synced |
| `calls`, `call_devices`, `call_ready` | Calls going on, and whose app takes them |
| `past_calls`, `past_call_people` | What a call was, for its notes. A trigger deletes both with the last note |
| `message_words`, `words_waiting` | Full-text search, filled in by triggers and `tend_index` |
| `people`, `wake_tokens`, `locations`, `location_shares`, `group_pictures`, `chat_rules`, `drafts`, `reminded`, `carried_on`, `vanish_mode`, `connector_state`, `connector_leaves` | What their names say; the comments in `MIGRATIONS` have the details. `profiles` is left over from before `people` |

### Sending a message

1. `core/client.rs::send_message` checks the chat and its rules. In one transaction it adds the message, as sending, and an outbox row, `QUEUED`, with padded plaintext (`core/client.rs::queue_content`).
2. `core/outgoing.rs::send_out` posts to up to 4 mailboxes at once, one thread at a time for each (`Turns`), and looks anew after every post for the most urgent: what starts, answers or ends a call, then what people did, then typing and receipts, then what nobody waits for (`outbox.rank`). `seal_next` encrypts for the current epoch and records its mailbox and `prev_commit_seq`: `READY`. It passes over groups with a commit or a request to leave waiting, and encrypts nothing more while something is ready: posts go in the order they were encrypted in.
3. It's posted with the other devices' wake tokens. If accepted, the row is `ACCEPTED` and the message shows as sent.
4. On 409 it's `CONFLICT`: someone committed first. After the next fetch it goes back to `QUEUED`, to be encrypted again in the new epoch.
5. It comes back from the mailbox, recognised by its `client_msg_id`, and the row goes.

`client_msg_id` also makes posting safe to repeat: the server answers a repeat with the first one's number.

```text
QUEUED ──encrypt──► READY ──accepted──► ACCEPTED ──comes back──► gone
   ▲                  │ 409
   └── next fetch ── CONFLICT          BLOCKED: a Welcome waiting for its commit
```

### Changing a group

1. The change is saved as a `core/client.rs::Op`, state `PENDING`.
2. `core/engine.rs::retry_ops` turns it into a commit through `core/mls.rs::commit`. Commit (`READY`) and Welcomes (`BLOCKED`) go in the outbox in the same transaction. Crash point: `commit-created`.
3. The server accepts it if nobody else committed first (`commit-accepted`). The Welcomes are released.
4. It comes back, and `process_envelope` merges it (`commit-merge`). `enter_new_epoch` moves the chat to its new mailbox, starts reading at 0, and adds the "… added …" lines.
5. If someone else won, our commit is dropped and the op is `PENDING` again, in the new epoch. After 8 tries (`MAX_OP_ATTEMPTS`) it's given up, except leaving and `Refresh`, which never are.

Leaving is a proposal another member commits: MLS doesn't let anyone commit their own removal.

### Receiving

`core/engine.rs::sync_once` is the loop, at most 16 rounds (`MAX_ROUNDS`) in one call:

1. Before fetching: add newly linked devices, ask for settings, see to calls, retry ops, and send. For an app that sends by itself it's only what a call needs, and if a call changed the sync returns there and then: a phone rings before it has its way into the room.
2. Fetch the invitation inbox, every chat, and the device and connector mailboxes in one request. Only the first round waits.
3. Invitations go to `process_intro` and `join_from_welcome`, messages to `process_mailbox` and `process_envelope`, content to `apply_content`. Messages of one mailbox share a transaction for up to 25 ms (`take_in`), each in a savepoint of its own: one that can't be saved takes none of the others with it.
4. Once caught up: send what was due, tend devices and connectors, index for search. Confirming what came and topping up key packages belongs to sending, so it's done in `send_queued()` for an app that calls that.

It returns a `SyncReport` saying what changed. The app then reads those views again.

| What arrives | What happens |
|---|---|
| Can't be decrypted, or isn't valid | Skipped, as every honest member does. A skipped commit still counts in the order |
| Storage error | Nothing is saved; tried again |
| Messages gone from the server, no commit among them | A line in the chat says some were lost |
| A commit gone from the server | The chat has fallen behind (`note_missed`); `core/back.rs` asks the person's other devices to let this one back in. With no other device, a 1:1 chat can be started over (`core/client.rs::start_over`), and in a group someone has to remove and add the person |

### Linked devices

An account has up to 5 devices, each a member of every chat in its own right. The new device shows a QR code (`core/devices.rs::begin_link`). The old one seals it a bundle with the account key and a certificate (`approve_link`), then adds it to each chat (`add_linked_devices`). History goes as an encrypted archive (`core/sync.rs::upload_history`, `import_history`). After that a private group of the person's own devices keeps settings in step (`core/sync.rs::queue_sync`).

A first device has no certificate: its device key is the account key. Code that handles only one of the two cases is a common mistake. Use `Account::account_key` and `MemberInfo::account_key`.

### Calls

A call is a short MLS group of its own (`kind` 4), so commits and the outbox work as for a chat. `core/calls.rs` keeps the state and the keys; the apps only connect to LiveKit and hand it keys. When any member could do something, the lowest leaf goes first and the others wait their turn (`ops.not_before`). Keys change on every join and leave, and at least every 10 minutes (`REKEY_AFTER`).

## 5. Wire formats and cryptography

[`content.proto`](../../proto/messenger/v1/content.proto) has the messages, with a comment on each field. HTTP bodies are in `protocol/api.rs`; binary fields are base64url without padding.

| What | Value | Where |
|---|---|---|
| MLS suite | `0x004D`: X-Wing (ML-KEM-768 + X25519), ChaCha20-Poly1305, SHA-256, Ed25519 | `protocol/lib.rs::CIPHERSUITE_ID` |
| Group extensions | `0xF5A0` details, `0xF5A1` chat rules | `protocol/lib.rs::GROUP_META_EXTENSION_TYPE`, `CHAT_RULES_EXTENSION_TYPE` |
| Key package extension | `0xF5A3` places it may take | `protocol/lib.rs::PLACES_EXTENSION_TYPE` |
| Padding | `u32 length ‖ content ‖ zeros` to a Padmé length, at least 64; MLS then pads to 64 | `protocol/padding.rs`, `core/mls.rs::PADDING_SIZE` |
| Limits | 1 MiB for an MLS message, 64 KiB for text, 5 devices, 16 devices in a call | `protocol/lib.rs` |
| Key packages | 20 kept, more made at 8, and one last resort | `core/keys.rs` |

**Labels.** Each separates one use of a key from every other:

| Label | For |
|---|---|
| `messenger delivery id v1` | MLS exporter, 32 bytes: the epoch's mailbox |
| `messenger call v1`, `messenger call v1 sender` | MLS exporter for a call, then HKDF for each sender's media key |
| `messenger recovery v1` | HKDF salt: recovery key to Ed25519 key, and (`chat backup key`) to the key that seals chat backups |
| `messenger backup v1` | Associated data for a chat backup's header, with the account id |
| `messenger attachment v1` | Associated data for each 64 KiB chunk of a file |
| `messenger link v1` | HPKE info for the bundle a new device gets |
| `messenger place v1`, `messenger back v1`, `messenger back v1 secret` | Coming back into chats |
| `messenger connector v1`, `messenger connector v1 secret` | Connector ids and set-up |
| `messenger chat check v1`, `messenger call check v1` | Codes people compare |
| `0xFF` + `messenger request v1`, `register`, `recover`, `new recovery key`, `delete account`, `device certificate` | Signatures (`protocol/auth.rs`). No MLS signature can start with `0xFF`, so one is never taken for the other |

**A signed request** covers the method, path with query, account id, time, nonce and SHA-256 of the body (`protocol/auth.rs::request_payload`). The server allows 5 minutes of clock difference and remembers nonces, in memory only (`server/auth.rs::ReplayCache`).

**A file:** pad, encrypt under a key of its own, upload the ciphertext, and send id, key and SHA-256 inside MLS (`core/media.rs::encrypt_file`). The receiver checks the hash before opening it (`decrypt_file`).

## 6. The server

One process, one SQLite connection behind a mutex. Handlers go through `server/lib.rs::with_db`, off the async threads, so **every query makes the others wait**: keep them short and indexed. `server/lib.rs::sweep_forever` clears what's old every hour.

The ordering rule is all in `server/db.rs::post_message`: a repeat returns the first one's number; anything but a Welcome must name the latest commit, or gets 409; a commit becomes the latest.

| Endpoint | Who may | Limited |
|---|---|---|
| `GET /v1/health`, `GET /v1/server`, `GET /v1/push` | Anyone | No |
| `POST /v1/accounts`, `/v1/accounts/recover`, `/v1/accounts/delete` | Proof of the keys, or the recovery key | Yes |
| `DELETE /v1/accounts/me`, `POST /v1/accounts/me/recovery-key` | Signed | |
| `GET`, `PUT`, `DELETE /v1/backup` | Signed | One per account |
| `POST /v1/invites` | Signed | Open codes per account |
| `GET /v1/directory/{username}`, `…/devices` | Anyone | Yes |
| `POST /v1/directory/{username}/key-package`, `…/device-key-packages`, `…/devices/{device_id}/key-package` | Anyone | Yes, also per device |
| `POST`, `DELETE /v1/key-packages`, `GET /v1/key-packages/count` | Signed | |
| `POST /v1/mailboxes/{mailbox}/messages` | Whoever has the id | **No** |
| `POST /v1/fetch` | Whoever has the ids; at most 1000 of them, waits up to 30 s | **No** |
| `PUT`, `DELETE /v1/push`, `POST /v1/push/wake-token` | Signed | |
| `POST /v1/blobs` | Signed | Bytes a day per account |
| `PUT`, `GET /v1/blobs/{id}`, `POST /v1/blobs/{id}/done` | Whoever has the id | **No** |
| `GET`, `POST /v1/devices`, `DELETE /v1/devices/{device_id}` | Signed; adding one, by the account key | |
| `PUT /v1/links/{link_id}` | Signed | |
| `GET /v1/links/{link_id}` | Whoever has the id, once, for 10 minutes | Yes |
| `POST /v1/calls` | Signed | Per account |
| `GET /v1/calls/{room}`, `POST /v1/calls/{room}/join` | Whoever has the ticket | Yes |

Limits are in `server/limits.rs::Kind`, in memory, per client address unless it says otherwise. `/privacy`, `/terms` and `/delete-account` appear only when an operator is set.

**Tables:** `accounts`, `devices`, `key_packages`, `mailboxes`, `messages`, `push_targets`, `wake_tokens`, `links`, `invites`, `blobs`, `server_keys`. The first schema is `SCHEMA`, then 3 migrations. Settings are flags or `MESSENGER_*` variables, all in `server/main.rs`.

**Push** (`server/push/mod.rs`) carries no content. Wakes are gathered for 250 ms, at least 2 s apart and at most 300 an hour for a device. A ring goes at once.

**Only one copy can run.** The database, replay memory, rate limits and the signal that ends a long poll (`posted`) are all in one process. A second copy would need each of them moved out first.

## 7. The apps

The core decides; the apps show. They keep no messages of their own, and ask the core again after each `SyncReport`. If the two apps would need the same logic, it belongs in the core.

| | Android | iPhone and Mac |
|---|---|---|
| State and actions | `kt/AppViewModel.kt` (`UiState`) | `swift/AppModel.swift` |
| Opens the core | `kt/MessengerCore.kt` | `swift/Core/CoreBridge.swift` |
| Sync loop | `startSync` | `startSyncLoop` |
| Posts what's queued | `kt/Sending.kt` | `sendNow` |
| Takes in what came while closed, without a push | `kt/Receiving.kt`, for the other workers | `backgroundRefresh` |
| Screens | `kt/ui/`, Compose | `swift/Views/`, SwiftUI |
| Calls | `kt/calls/` | `swift/Core/Calls/` |
| Database key | `kt/DatabaseKey.kt`, Keystore | `swift/Core/DatabaseKey.swift`, Keychain |
| Woken by a push | `kt/push/PushSyncWorker.kt` | `apple/NotificationService`, which only says "New message" for now |
| Way to a message | `AppViewModel.go` | `AppModel.go` |

- The long poll is 25 s. It has threads of its own, so it never holds up an action.
- After a failure the loop backs off, and polls without waiting until it's back. On a new network it starts over.
- Only one sync hears that a call changed, and it leaves the rest for the next one: what else came, what's due, and whether files wait. So whatever syncs has to let the call ring and sync again, work in the background too (`Receiving.all`). On Android a worker then hands the call to `PushSyncWorker`, which lasts for as long as it rings: one that WorkManager started again may run without a job, Android freezes the app after ten seconds, and the ringtone goes on by itself.
- On screen, show people through `nameOf` (Kotlin) or `model.name` (Swift). What goes to the core is always the username.
- Error text from the core is written for people. Show it as it is.

## 8. To change something, start here

**A new kind of message content**
1. Add the message and a new `oneof` number in `content.proto`. Decide what an older app shows.
2. Send it from `core/client.rs` or a file of its own, through `queue_content`.
3. Handle it in `core/engine.rs::apply_content`. Check blocked people, the chat's rules, and whether a connector may say or keep it.
4. Store it in a new table (next recipe) and show it in `core/views.rs`.
5. Test two clients, an edit, a delete, and a message that arrives before what it's about.

**A new client table**
1. Add a migration at the end of `MIGRATIONS`.
2. If it's about messages, add it to `ABOUT_MESSAGES`.
3. For a newly linked device to get it, add it to `core/sync.rs::archived_tables` and `import_extras`. Add it to `connector_tables` only if Claude may see it.

**A setting shared by a person's devices:** add a `Setting.Kind` in `content.proto` and use `core/settings.rs`. For one device only, use a `meta_key`.

**A new kind of group change:** add an `Op`, handle it in `retry_ops`, and go through `core/mls.rs::commit`. Old `ops` rows are JSON in people's databases, so new fields need `#[serde(default)]`. Test two people making changes at once.

**Something new for the apps to call**
1. Write it in the core, then a thin method in `crates/ffi/src/lib.rs`. New arguments get a default (`#[uniffi::method(default(name))]`), so existing calls still compile.
2. Run `scripts/bindings.sh` and commit what it makes.
3. Use it in both apps, off the main thread.

**A new endpoint**
1. Types and the table at the top of `protocol/api.rs`; route in `server/routes.rs::router`; call in `core/api.rs`.
2. Signed: `server/auth.rs::authenticate` first. Not signed: give it a limit in `server/limits.rs`.
3. Old apps meet the new server, and new apps an old server. Test both.

**A new screen:** state in `UiState` or `AppModel`, screens in `ui/` or `Views/`, on both platforms. Check a locked chat, the app's own lock, a small phone, large text, and a slow connection.

**A new version of OpenMLS:** the riskiest update here. Run every core test, the kill test and `away_at_random`, and open a database from before. It must accept and refuse the same commits as the old version, or chats split. `rusqlite` has to stay on the version OpenMLS's storage uses.

## 9. Built, planned and broken

**Built, but switched off**
- **Chat rules:** admins, pins, descriptions and timers for disappearing messages (`core/rules.rs::READY` is `false`). To try them, build with the `fault-injection` feature and set `MESSENGER_RULES`.

**Planned in the docs, not in the code**
- Shared expenses ([EXPENSES.md](../EXPENSES.md)).
- Text in iPhone notifications while the app is closed, ringing there, and CallKit. These need a paid Apple account.
- Fetched files encrypted on the device. For now they lie decrypted in the app's folder.
- Hiding a group's id from the server, key transparency, an OHTTP relay, an outside audit.

**Known faults**
- **A tapped message notification can open a locked chat without asking.** The lock is asked for only when the way leads to something inside the chat, and a plain chat gets past that: `kt/AppViewModel.kt::show`, `swift/AppModel.swift::arrive`. Not fixed yet.
- **On `docker stop` the server is cut off,** not shut down: `server/main.rs::shutdown_signal` listens for Ctrl-C only. Read in the code, not tried.

**Suspected, not confirmed**
- Someone who misses more than 1000 messages from one sender in one epoch may not be able to read what follows. OpenMLS's default allows 1000 skipped, and `core/mls.rs::join_config` doesn't change it.

[README.md](README.md) has the full list of improvements, and where the docs and the code disagree.

## 10. Finding faults

| What you see | Look at |
|---|---|
| A message stays on "sending" | Its `outbox.state`. `QUEUED`: a commit or a request to leave is waiting in that group. `READY`: posts fail, and one refused post holds up those behind it. `CONFLICT`: waiting for a fetch |
| "A group change kept conflicting…" | 8 lost races: something commits again and again |
| "skipping message N in a group" in the log | The MLS error after it. If only one member logs it, their state differs from the others' |
| Members see different things | Compare the chat's code (`core/views.rs`), then the epochs in `conversations` |
| "This device was away too long…" | `note_missed`, then `core/back.rs` |
| Works in a test, not on a phone | Speed. The live server is up to a second away for each trip, and a server on your own computer hides that |
| The app crashes only in a debug build | The 512 KiB stacks of the calling threads; keep `[profile.dev.package."*"]` in `Cargo.toml` |
| "… needs the newest version of the app first" | Chat rules are switched off (section 9), or that person's app is older |
| `bindings.sh --check` fails | Run `scripts/bindings.sh` and commit |

To stop a client at an exact point, build the CLI with `--features fault-injection` and set `MESSENGER_CRASH_AT` to `commit-created`, `commit-accepted` or `commit-merge`. `scripts/kill-test.sh` shows how.

## Before you call it done

- The checks in [section 3](#3-build-run-and-test) pass, and new behaviour has a test.
- It works with an older app or server at the other end, and after a crash halfway.
- Both apps have it, or you say which one doesn't.
- You say what you didn't try. Neither CI nor a simulator shows how it behaves on a real phone.
- The docs are right again, this file included. For commits, branches and pull requests, follow "Working rules" in [HANDOFF.md](../HANDOFF.md).
- No secrets, server addresses or personal details went in.
