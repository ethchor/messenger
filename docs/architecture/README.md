# Qchat's architecture, in short

[index.html](index.html) is the full version: open it in a browser, straight from disk. It explains the cryptography, the apps and the infrastructure, ranks what could be better, and ends in a map you can go inside, with four walk-throughs and a switch between today and improved. It makes no network requests.

[TECHNICAL.md](TECHNICAL.md) is for developers and AI agents: where things are, the rules that must stay true, how the main flows run through the code, and what to touch for a given change.

Written on 31 December 2026 from the code and docs at commit `220335a`. Line numbers are from then. Where the docs and the code disagree, this follows the code and [lists the difference](#where-docs-and-code-disagree).

## Main findings

- **Cryptography.** An account is a key, not a password. Every chat, 1:1 or group, is an MLS group (RFC 9420, OpenMLS) with a post-quantum key exchange, and its mailbox address changes with its keys. Files and calls have keys of their own. The server can't read content. It does see sizes, times and addresses, and with notifications on, who is in a chat with whom.
- **Apps.** One Rust core does the encryption, sync, storage and calls for Android, iPhone, Mac and the command line. Messages, keys and the outbox change in one database transaction, so a crash can't separate them.
- **Infrastructure.** One small server with one SQLite file, behind a tunnel it opens itself. Files go straight to a store, calls through a relay on a machine of its own, and a nightly encrypted backup to a separate place.
- **The weak spots are mostly around the core, not in it:** a trial account with an end date, backups nobody is warned about, no limit on unsigned posts, and no tests in the Swift and Kotlin code.

## What could be better, ranked

*Planned* is already in the docs. *Suggested* comes from writing this. The page has the evidence, the gain and a way to do each.

| | What | Kind | Size | Evidence |
|---|---|---|---|---|
| | **Do these first** | | | |
| 1 | Move the cloud account off its free trial before 6 February 2027 | Planned | Small | [`HANDOFF.md:123`](../../docs/HANDOFF.md) |
| 2 | Get told when a backup fails, and rehearse a restore | Suggested | Small | [`HANDOFF.md:124`](../../docs/HANDOFF.md) |
| 3 | Always ask before a locked chat opens from a notification | Suggested | Small | [`AppViewModel.kt:1169`](../../android/app/src/main/java/com/qwantarc/messenger/AppViewModel.kt) |
| 4 | Limit how much anyone can post without signing in | Planned | Small | [`routes.rs:60`](../../crates/server/src/routes.rs) |
| 5 | Publish the server image only after the tests pass | Suggested | Small | [`server-image.yml:5`](../../.github/workflows/server-image.yml) |
| | **Then these** | | | |
| 6 | Give quiet chats fresh keys on a schedule | Suggested | Medium | [`mls.rs:131`](../../crates/core/src/mls.rs) |
| 7 | Try everything on real phones | Planned | Medium | [`HANDOFF.md:127`](../../docs/HANDOFF.md) |
| 8 | Get the paid Apple account, for real notifications on iPhone | Planned | Medium | [`HANDOFF.md:127`](../../docs/HANDOFF.md) |
| 9 | Check dependencies for known holes, and pin what's pulled in | Suggested | Small | [`docker-compose.yml:34`](../../infra/docker-compose.yml) |
| 10 | Let the server finish what it's doing when it's stopped | Suggested | Small | [`main.rs:225`](../../crates/server/src/main.rs) |
| 11 | Keep opened photos and files sealed on the device | Planned | Medium | [`media.rs:872`](../../crates/core/src/media.rs) |
| 12 | Add tests for the Swift and Kotlin code | Suggested | Medium | [`AppModel.swift:1209`](../../apple/Messenger/AppModel.swift) |
| 13 | Hide the group's id from the server | Planned | Large | [`ARCHITECTURE.md:63`](../../docs/ARCHITECTURE.md) |
| 14 | Have every member check every device | Planned | Medium | [`ARCHITECTURE.md:313`](../../docs/ARCHITECTURE.md) |
| 15 | Notice by itself when members see different histories | Suggested | Medium | [`ARCHITECTURE.md:315`](../../docs/ARCHITECTURE.md) |
| | **Worth doing later** | | | |
| 16 | Publish a log of everyone's keys | Planned | Large | [`HANDOFF.md:139`](../../docs/HANDOFF.md) |
| 17 | Ask someone outside to audit it | Planned | Large | [`HANDOFF.md:139`](../../docs/HANDOFF.md) |
| 18 | Hide addresses with a relay | Planned | Large | [`ARCHITECTURE.md:292`](../../docs/ARCHITECTURE.md) |
| 19 | Wake only the people a message is for | Suggested | Medium | [`routes.rs:399`](../../crates/server/src/routes.rs) |
| 20 | Bring the server closer to the people using it | Suggested | Medium | [`ARCHITECTURE.md:247`](../../docs/ARCHITECTURE.md) |
| 21 | Keep the Claude connector's key in the system keyring everywhere | Suggested | Small | [`key.rs:2`](../../crates/cli/src/connector/key.rs) |
| 22 | Make reports provable | Suggested | Large | [`ARCHITECTURE.md:310`](../../docs/ARCHITECTURE.md) |
| 23 | Split the largest files | Suggested | Medium | [`store.rs`](../../crates/core/src/store.rs) |
| 24 | Shrink the Android app | Suggested | Small | [`build.gradle.kts:49`](../../android/app/build.gradle.kts) |
| 25 | Tidy away old mailboxes | Suggested | Small | [`db.rs:971`](../../crates/server/src/db.rs) |
| 26 | Find out whether a very long absence can jam a chat (suspected, not confirmed) | Suggested | Small | [`mls.rs:31`](../../crates/core/src/mls.rs) |

## Where docs and code disagree

| The docs say | The code does |
|---|---|
| Everything that needs no sign-in is rate-limited (`README.md:42`, `docs/ARCHITECTURE.md:302`) | Posting to a mailbox, collecting, and downloading files aren't (`crates/server/src/routes.rs:60`, `:61`, `:66`). `docs/TEAMS.md:479` does say so for posts. |
| Per-chat actions such as pin, mute and lock don't leave the device (`README.md:31`) | They're kept in step between a person's own devices, encrypted (`crates/core/src/sync.rs`) |
| Calls ring only while the app is running (`README.md:33`) | True on iPhone. On Android a push rings with the app closed, as `docs/HANDOFF.md` describes |
| The table of the server's API (`README.md:280` and on) | It leaves out `/v1/accounts/delete` and `/v1/health`, among others (`crates/server/src/routes.rs:48`) |
| Android's call service has the types phoneCall, microphone and camera, and uses `core-telecom` (`docs/CALLS.md:201`) | It has only microphone (`AndroidManifest.xml:99`), and `core-telecom` isn't a dependency |
| "How it works today: an account is one device" (`docs/LINKED-DEVICES.md:18`) | Out of date: linked devices are built, as the top of that page says |
| The repository and the server's image are private (`docs/DEPLOY.md:40`, `infra/setup-vps.sh:63`) | `docs/HANDOFF.md:35` says the repository is public. The image's setting wasn't checked. |
| Comments: keys aren't wrapped by the Android Keystore yet (`AndroidManifest.xml:42`), and "Phase 1" (`NotificationService.swift:5`) | `DatabaseKey.kt` seals the key with the Keystore. The second is an old plan's name. |
| The call relay's ports (`docs/CALLS.md`, the table near line 147) | The setup also uses UDP 30000 to 40000 on the machine itself, for TURN (`infra/media/livekit.yaml.in:29`) |

## What wasn't checked

- The live server and its settings, the backups, and the cloud accounts. Everything here is from the repository.
- Nothing was built, and none of Qchat's own tests were run.
- That the server is cut off when Docker stops it (number 10) was read in the code, not tried.
- Number 26 is a suspicion from reading the MLS library. Nobody has seen it happen.
