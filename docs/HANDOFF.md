# Handoff

Where the work stands (22 December 2026), the rules for working on it, and what comes next. Read this first when picking the project up; [ARCHITECTURE.md](ARCHITECTURE.md) explains how things work, and [DEPLOY.md](DEPLOY.md) how to run them.

## What this is

The most secure messenger we can build, for Vimu, his partner and their friends, with a work section later. Every chat is an MLS group on the X-Wing post-quantum ciphersuite, and the server is trusted with nothing: it relays ciphertext and can't link mailboxes together. Apps for iPhone, Mac and Android sit on one Rust core.

## Working rules

- **Commits.** Commit as you go, authored as Vimu Kale (GitHub `ethchor`):

  ```sh
  git -c user.name="Vimu Kale" -c user.email="ethchor@gmail.com" commit -m "…"
  ```

  No `Co-Authored-By`, "Generated with …" or other tool lines in commit messages or pull request descriptions, ever.
- **Branches.** Real feature names that fit the work, such as `feature/wallpapers`. Never branches named after a tool.
- **Pull requests.** New work branches from `main`. A branch that needs work not merged yet starts from that branch instead, and its PR targets it; merge such a stack from the bottom up, retargeting each next PR to `main` (`main` keeps no branch protection, and merged branches aren't deleted, so GitHub doesn't retarget by itself).
- **Testing.** Vimu tries the apps himself: the iPhone app runs from his Xcode on the iPhone 17 Pro simulator (not from a separate simulator panel), the Mac app from Xcode or a local build. Both talk to a local server, `cargo run -q -p messenger-server -- --sign-up open` in the repo root (without `--sign-up open`, signing up needs a code from `cargo run -q -p messenger-server -- invite`), whose database and `blobs/` git ignores. Android's debug app builds here too: the command-line SDK is in `/opt/homebrew/share/android-commandlinetools`, and `ANDROID_HOME=… ./gradlew :app:assembleDebug` in `android/` makes it.
- **Before pushing:**

  ```sh
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  scripts/bindings.sh            # after any change to crates/ffi; CI runs --check
  scripts/artwork.py             # after changing design/artwork, design/avatars or design/illustrations; needs `pip install svgelements`
  ```

- **Style.** Docs, comments and app text are plain and short. Comments say why, not what. App text talks to people ("This file is no longer on the server."), not about systems.

## The first pull requests

All on `github.com/ethchor/messenger` (public since at least 18 December 2026), and all merged into `main` on 26 October 2026, from the bottom up with merge commits. Their branches are kept.

| PR | Branch | Based on | What |
|---|---|---|---|
| #1 | `feature/mailbox-server` | `main` | Mailbox server |
| #2 | `feature/client-core` | `feature/mailbox-server` | Client core (MLS, store, outbox, sync) and CLI |
| #3 | `feature/native-apps` | `feature/client-core` | iPhone, Mac and Android apps |
| #4 | `feature/settings` | `feature/native-apps` | Settings: account, privacy, security, app lock |
| #5 | `feature/panic-wipe` | `feature/settings` | Panic wipe |
| #6 | `feature/location-sharing` | `feature/panic-wipe` | Live location sharing |
| #7 | `feature/push-notifications` | `feature/location-sharing` | Push notifications (not yet tried on devices) |
| #8 | `feature/deploy-guide` | `feature/push-notifications` | Deploy guide, signing, release builds |
| #9 | `feature/appearance` | `feature/deploy-guide` | Drawn avatars, inks, chat paper, helper cards, the Q icon |
| #10 | `feature/threads-and-emoji` | `feature/appearance` | Threads, and reactions with any emoji |
| #11 | `feature/media` | `feature/threads-and-emoji` | Photos, videos, voice messages and files |
| #12 | `feature/readme` | `feature/media` | The README rewritten, with Mermaid diagrams of the architecture |

CI (`.github/workflows/ci.yml`) runs on every pull request: Rust (fmt, clippy, tests, the kill test, bindings and artwork checks) and, when the change touches them, an iOS Simulator and macOS build and an Android debug APK. Compiler errors become annotations on the PR (`scripts/ci-annotate.sh`); `gh api repos/ethchor/messenger/check-runs/<id>/annotations` reads them without the log.

## Later pull requests

All merged into `main` on 7 to 10 November 2026, each straight onto `main`. #28 (linked devices, step 2) was closed and its commits went in with #29.

| PR | Branch | What |
|---|---|---|
| #13 | `feature/illustrations` | Colourful illustrations |
| #14 | `feature/demo-ready` | Thread actions, inks, profile and tabs, compact tips, camera, and the demo script |
| #15 | `feature/wallpapers` | Nature doodle wallpapers (since removed) |
| #16 | `feature/settings-sections` | Settings in pages |
| #17 | `feature/wallpaper-scenes` | Whole-screen scenes (since removed) |
| #18 | `feature/server-infra` | The server on a VPS behind a Cloudflare Tunnel |
| #19 | `feature/android-ios-look` | Android with the iPhone app's look |
| #20 | `feature/r2-media` | Files in Cloudflare R2, and encrypted off-server backups |
| #21 | `feature/live-wallpapers` | Chat papers that move: Arcs and Contours |
| #22 | `feature/live-server` | Sign up on qchat.qwantarc.com by default |
| #23 | `feature/one-chat-per-person` | A restarted 1:1 chat carries on |
| #24 | `feature/chat-actions` | Read, pin, archive, mute, lock, block, clear, delete |
| #25 | `feature/vanish-mode` | Vanish mode in 1:1 chats |
| #26 | `docs/linked-devices` | The linked devices design |
| #27 | `feature/devices-server` | Linked devices, step 1: the server |
| #29 | `feature/devices-apps` | Linked devices in the core and the apps: history, sync, Reset identity |
| #30 | `feature/balanced-design` | The balanced design on iPhone, Mac, iPad and Android |
| #31, #32 | `fix/map-and-mac` | Map, Mac layout, lock screen, message menu, emoji, photo crop and viewer |

## This round (December 2026)

On `claude/epic-carson-25oshh`, not yet in a pull request. Rust is tested end to end, and Kotlin was compiled with the Android SDK; the Swift hasn't been compiled, so CI on a pull request (or Xcode) has to check it first.

- **Rate limits** on everything that needs no sign-in, and a per-device cap on one-time key packages (server only).
- **Invite-only sign-up**, the default: `messenger-server invite` for the first codes, You → Invite someone after that. **Update the server and the apps together**: a server with this and apps without it can't take new sign-ups (or start it with `MESSENGER_SIGN_UP=open` until the apps are out).
- **Two crossed 1:1 chats** become one, on every device.
- **Away longer than the server keeps messages**: noted, or the chat falls behind and starts again (1:1) or someone adds the person again (group). Also fixed: someone removed from a group couldn't be added back.
- **"This chat right now"** in chat info, to catch a forked history.
- **The history archive** for a new device never touches the disk in the clear.
- **The CLI** gained devices, chat actions, vanish mode, forwarding, start-over and check.
- **The database is encrypted** (SQLCipher), with a key in the Keychain or sealed by the Android Keystore; an existing one is encrypted in place on the first open. The Android library was cross-compiled with it here (arm64, OpenSSL built in, nothing but libc and friends needed).

## Done

Features, per the README's status list: sign-up by invitation with a recovery key, recovery onto a new device and replacing the key; up to five linked devices with history; 1:1 and group chats with replies, threads, reactions with any emoji, edits, delete-for-everyone and forwarding; one chat per person; vanish mode; chat actions; group names, colours and pictures; profile photos; photos, videos, voice messages and files (in R2 on the live server); adding, removing and leaving; read receipts and typing, each switchable; live location with a map; notifications that carry nothing readable; deleting the account, in the app or on the web, or removing it from a device; reporting someone; a privacy policy and terms; panic wipe; app lock, app-switcher hiding and screenshot blocking; safety numbers with QR codes and the chat check; handling a device away longer than the server keeps messages; rate limits; crash recovery at every step of a commit. The live server is qchat.qwantarc.com, on a free `e2-micro` VM on Google Cloud ([HOSTING.md](HOSTING.md) has where, and what it costs).

Design assets, all generated from sources in `design/`:

- **App icon:** the Q, an off-white ring with a coral tail on near-black (`design/artwork/mark.svg`). `scripts/app-icons.py` draws every size: iOS light, dark and tinted, the Mac's squircle on Apple's 824/1024 grid, Android adaptive and monochrome icons and the notification icon.
- **Avatars:** 30 animals in one continuous line each, Signal-style (`design/avatars/*.svg`, in the order of `design/avatars/order.txt`). `scripts/artwork.py` turns them into `Avatars.swift` and `Avatars.kt`; the apps draw them on a pastel of the person's ink, clipped to a circle.
- **Type:** Bricolage Grotesque (OFL) for titles and names, Satisfy (Apache 2.0) for one yellow word in a glad headline (`AccentHeadline`), never in messages, settings, buttons, amounts or anything about security, and the phone's own font for everything read. Both of ours are set in `Type.swift` and `Type.kt`, and no screen names a font. The script's yellow, `lemon`, is only for that word, with a black outline on light grounds. TikTok Sans was tried for what's read and taken out: Vimu preferred the phones' own.
- **Illustrations:** eight coloured scenes in the avatars' style, with the animals in them, for empty screens, helper cards, onboarding, the lock screen and the map (`design/illustrations/*.svg`): the fox, panda and cat sharing an umbrella on the welcome screen, a mouse on a paper plane, a penguin saying hello, an owl on a key, a bear asleep on a padlock, a map with a pin, a rabbit and a frog comparing phones, and a bird on a bell. The same script turns them into `Illustrations.swift` and `Illustrations.kt`; `IllustrationArt` draws them in their own colours on a circle in the pastel of the ink, the same in dark mode. Anything that would vanish on a dark background (a plain line, a dashed trail) stays inside that circle.
- **Line drawings:** the Q mark and the doodle paper (`design/artwork/*.svg`), generated into `Artwork.swift` and `Artwork.kt` by the same script.
- **Chat papers:** five, in one row under Settings → Chats: Plain, Dots and Grid, and two that move, Arcs and Contours (`LivePaper.swift`, `LivePaper.kt`). The moving ones are drawn natively at most 30 times a second, bend towards a finger or the pointer, ripple when a message goes or comes, and hold still when motion is reduced, in Low Power Mode and as swatches. The doodle wallpapers, the two scenes, Ruled, Doodles and Ink wash were removed; a chat that had one turns plain.
- **Icons for pinned chats:** 36 small drawings that move (`Shapes.swift`, `Shapes.kt`, the same paths in both), or any emoji. Left alone, a chat gets one from its id. Holding the chat and choosing "Icon and colour" changes it. The card's colour is picked on the same page (`CardColour`, the same names in both apps); left alone it's the group's, the person's ink, or one from the chat's id. Both choices are settings (`Setting.Kind.ICON` and `CARD_COLOUR`), so they reach the person's other devices.
- **A chat's header** has WhatsApp's distances: 16 to the edge of the screen, circles and pills 44 high and 8 apart, a picture of 36 set 4 in, 7 to the name and 16 after it. A group has one call button with a choice, as the names need the room; a 1:1 chat has both. On iPhone the pill draws its own glass (`GlassPill`): a toolbar's leaves no room after a view of ours, and glass brightens a picture inside it.
- **Under a header** the page blurs, more and more towards the top, as in WhatsApp: the same on every page and sheet. On iPhone it's Apple's own soft edge (`HeaderBlur.swift`): `pageHeader` for a header of ours, `softEdge` under Apple's bar, `mapHeader` for the map. On Android it's ours, drawn to the same numbers (`HeaderBlur.kt`): `HeaderPage` for a header of ours, `BarPage` for Material's bar, `keptAs` and `headerBlur` for a page that lays itself out. It takes the room and the scrolling it's given (`top`, `top.scroll`), so a page that hasn't moved is sharp. Before Android 12 there's no blur, only the page's colour. A map or a camera on such a page has to draw as a texture, as anything with a surface of its own isn't there to blur. Round buttons and filters on a header are solid, so nothing shows through them.
- **The card on You** (`MeCard`, `BigQ`, on both phones) isn't the canvas's: Vimu picked this one from drawings. It's black, with the icon's Q engraved in it. A tap on the Q lets your ink run into it (`Appearance.inkedCard`, kept on the device); words on the ink are dark there. It shows no picture and no emoji. Profile has the same card, without the pencil; the avatar has its own row below it, and "Edit" there opens the ways to change it.
- **Search in the settings** goes by a list of names and other words for them (`SettingsSearch.swift`, `SettingsSearch.kt`): a new setting has to be added to both.
- **Emoji:** `scripts/emoji.py` builds `emoji.tsv` (in the Apple Resources and Android assets) from emojibase-data 17.0.0 (MIT), up to Emoji 15.0, with skin tones.

## Media (`feature/media`, PR #11)

Files are encrypted and kept on the server as blobs (ARCHITECTURE.md, "Files"). In the apps:

- **Attaching:** a + in the chat and thread composers (photos and videos, the camera on phones, any file); what's picked waits above the text box, which becomes the caption. On phones all of it is a card where the keyboard would be, which grows when dragged up (`MediaSheet.swift`, `MediaSheet.kt`), as in the Claude app: the + always leads to what there is to add, and the card's × back to the keyboard. On iPhone the newest photos are in that card too. On Android they were until Google Play: it allows reading all photos only to an app that can't do without, so **Photos** opens Android's own sheet. The same sheet inside our card (Google's embedded picker) needs AGP 9 and compileSdk 37. Holding the microphone records a voice message; sliding left cancels.
- **Preparing** strips metadata: photos re-encoded to JPEG (2048 px, no EXIF), videos re-encoded at 720p. Android's videos go through Media3 and then `Mp4Scrubber`, which blanks `udta`, `meta` and `uuid` boxes and creation times in place.
- **Showing:** a grid of photos and videos in the bubble ("+N" after four), voice messages with a waveform and seeking, files with name and size; a full-screen viewer with zoom, video and sharing (and Save on the Mac). Photos and voice messages are fetched as they arrive, videos and files on a tap.
- **Sending** runs in the background: `sendPending` after sending, at launch and when a sync reports unsent files, with background time on iPhone and a WorkManager job on Android.
- On iPhone, the lock screen and what the app switcher shows have a window of their own (`CoverWindow` in `AppLock.swift`), over the app's and under a call's: sheets open above the page, so a cover on the page leaves them in sight and in reach.
- On Android, the phone's own pickers are registered on `MainActivity` and their answers go to the view model, which keeps each chat's tray: with app lock set to "immediately", the lock screen replaces the chat screen while a picker is open.

## Next, in order

1. **Before 6 February 2027, upgrade Google Cloud's billing account to a paid one.** It's a free trial, and when that ends Google stops everything on it, the live server included ([HOSTING.md](HOSTING.md)). The server's `e2-micro` stays free after upgrading.
2. **This round is in `main`** (#33, merged 18 December, with the iPhone and Mac app compiled by CI). The live server has it since 23 December, so signing up there takes an invite code (You → Invite someone). The server's nightly backup had never been scheduled (`setup-vps.sh` stopped before adding it on a machine with an empty crontab); it was added on 18 December, and one ran and was uploaded the same day.
3. **Fetched files at rest:** photos and files sit decrypted in the app's folder, under the platform's file encryption only; sealing them with a key from the database would cover them too.
4. **"Release builds" works** (first run 18 December, from `main`), and the four `ANDROID_*` secrets are set, so each APK installs over the last. The signing key itself is `messenger-release.jks` with its password, which Vimu keeps; GitHub won't give it back. iPhone builds from the cloud need the paid Apple account.
5. **Calls**, 1:1 and group, audio and video: designed in [CALLS.md](CALLS.md), revised after an outside review. Decided: self-hosted LiveKit alone on a separate media VPS; rings through Google Play services or a UnifiedPush app (24 December), and perhaps the app's own connection later; keys changing every 10 minutes. Open: the paid Apple developer account, without which an iPhone can't ring while Messenger is closed, and the proposals under Limits and choices. First comes a one-week trial on the media machine: [CALLS-TRIAL.md](CALLS-TRIAL.md), with everything it needs in `infra/media/`. The machine is set up (`livekit-media` in Delhi, 18 December): `livekit.qwantarc.com` and `turn.qwantarc.com` answered. It's stopped between test sessions, to save money: `gcloud compute instances start livekit-media --zone asia-south2-a`. None of the trial's tests has run yet; they need phones. Built and in `main`: the server (`crates/server/src/calls.rs`: rooms, tickets, tokens; ring pushes; limits), the core (`crates/core/src/calls.rs`, the FFI, and `call`, `answer`, `sending` and `hang-up` in the CLI), and voice and video calls inside the apps, 1:1 and in groups: Android in `calls/` and `ui/CallScreen.kt`, iPhone and Mac in `Core/Calls/` and `Views/CallScreen.swift`. Apps ignore calls until they call `set_calls_enabled(true)`. The live server has calls on since 23 December, with `MESSENGER_LIVEKIT_*` in its `infra/.env`: the apps show their call buttons, and calls connect while the media machine runs.
   - **Tried,** between the iPhone simulator and an Android emulator on one Mac (22 December), with test pictures for cameras: voice both ways; a camera on and off mid-call from either side; flipping; the call put away as a card; the iPhone app in the background and back; the same code on both; and the 10-minute key change with video running. Between two emulators: voice, with the network lost six times; a call started as video and answered with **Voice only**; missed and declined calls; and, with a third person in the CLI, a group video call (23 December): leaving and coming back with **Join**, a camera off, the same code for all three, new keys each time, and the call going on without whoever started it.
   - **Over other apps** (picture-in-picture, 24 December), tried between the iPad simulator and an Android 15 emulator: each left the app while the other kept seeing a moving picture; left while it still rang; a camera going on and off meanwhile; back by the icon and by the window; the window dragged away on Android; the call ending in it; the app lock on; a picker and a permission question coming up, which aren't leaving. The iPhone simulator has no such windows, only the iPad's does, and no simulator has a camera: that an iPhone lets the camera go on, takes it with the window pushed off the edge and gives it back needs a real one. Android 8 to 11 go another way (`onUserLeaveHint`), not tried on such a phone.
   - **Ringing over the lock screen** (25 December), tried on an Android 15 emulator with the app closed: the screen dark, locked with a PIN, and in use; Qchat's own lock on; names hidden, and a locked chat; voice, video and a group; answered, declined, given up by the caller, and answered by nobody; the power button and the volume keys; a message coming meanwhile; the call going on in the app once the phone is unlocked; and without Android's permission for it. Not on other versions of Android, where the notice looks different, nor on phones whose makers have a switch of their own for it (Xiaomi, Oppo and Vivo call it "Show on lock screen").
   - **Not tried yet:** calls in the Mac app, a group call with an iPhone in it, and anything on real phones, so nobody has judged how it sounds.
   - Simulators have no camera, so debug builds of the Apple apps show a moving ball there; a Mac does too when started with `-testCamera YES`.
   - In short: each call is its own short-lived MLS group of the devices in it, with per-sender AES-256-GCM keys derived from it as RFC 9605 does for MLS, and new keys on every join and leave;
   - LiveKit (Apache-2.0) forwards the encrypted frames, and its SDKs handle the media behind a small media-session interface in each app; the core keeps the call state and the keys; CallKit on iPhone, `core-telecom` on Android;
   - not Signal's RingRTC or calling service (AGPL, and tied to Signal's accounts and WebRTC fork), though the design borrows from them;
   - LiveKit's frame encryption was read in its source (December 2026): per-participant keys, AES-256 and HKDF are options, a sender with no key drops frames rather than send them in the clear, and the SFU can inject only blank frames and silence. It has no replay check, hence the 10-minute keys.
6. **Offline chats over Bluetooth mesh**, like bitchat: not designed yet; start with a design note in ARCHITECTURE.md. The server's ordering rule is what keeps MLS consistent, so a mesh can carry messages within an epoch but changes to a chat must wait for the server.
7. **Message text in iPhone notifications** while Messenger isn't running: the notification extension reading the database through an App Group, once it's encrypted; needs the paid Apple account to be tried.
8. **Key transparency, Privacy Pass, an OHTTP relay** (only worth it with someone independent running the relay), then an external audit. Before those, hide a group's id: an MLS message names its group and epoch in the clear, so a server that looks inside can tell which mailboxes belong together, though each has an id of its own. One more seal around each post, with a key from the same epoch as the mailbox's id, would do. Every app in a chat has to be able to read it first, so it goes out with something else that needs that, as chat rules do.
9. **Teams and spaces**, with the Claude connector: designed in [TEAMS.md](TEAMS.md), approved on 22 December, and being built in the order at its end, one pull request a step; it says which are in. [TEAMS-COMPARED.md](TEAMS-COMPARED.md) says how Slack, Teams and others do it, and what we took. It covers what were smaller ideas here: message search, drafts, @mentions, timers for groups, and adding someone back without removing them first. Step 4 has its screens on Android, iPhone and Mac (31 December). They were tried on an Android emulator and in the iPhone simulator, against a server on this computer, not on a phone. **The Mac app is only compiled with them, by CI:** nobody has run it. For later work on it:
   - **Where it is:** `LaterScreen.kt` (what waits in all chats), `Drafts.kt`, `SavedScreen.kt`, `SearchScreen.kt`, `SharedScreen.kt`, `SendMenu.kt` (what holding the send button offers), `TimeCard.kt` and `TimePick.kt` (sliding to a time, and its sums), `WaitingBubble.kt` (what waits, at the end of its chat), and `Reminders.kt` (the alarm, the notifications and their buttons). Anything that leads to a message goes through `AppViewModel.go(Destination)`, which asks for the lock first in a locked chat.
   - **A chat open at an old message** shows `messagesAround` it, not the latest 500 (`UiState.around`). It gets more at either end as one scrolls, and sending, or the round button, goes back to the latest.
   - **Waking up on time** needs Android's leave for exact alarms (`SCHEDULE_EXACT_ALARM`), which since Android 14 is off until the person allows it. Without it a message or a reminder can be up to an hour late; the card that picks a time says so and leads there. Alarms are gone after a restart, so `RECEIVE_BOOT_COMPLETED` sets them again.
   - **To try the debug app with a server on this computer**, `adb reverse tcp:8080 tcp:8080` and sign up on `localhost:8080`: it allows plain HTTP to that, not to 10.0.2.2.
   - **On iPhone and Mac** the same is in `LaterView.swift`, `Drafts.swift`, `SavedView.swift`, `SearchView.swift`, `SharedView.swift`, `SendMenu.swift`, `TimeCard.swift`, `TimePick.swift`, `WaitingBubble.swift` and `Finding.swift`; the way to a message is `AppModel.go(to: Place)`. The app can't wake up at a time there, so the system is given each reminder ahead (`AppModel.refreshReminders`), at most 40, and a message due on an iPhone alone goes out once the app is opened.
   - **Sending later looks as it was drawn and picked on 25 December** (built that way on 1 January): the menu grows out of the send button and the keyboard stays, the time is slid to on a card where the keyboard was, and what waits is in dashed bubbles after the last message. The card keeps what changes as it slides to itself (`TimePick`): a chat that reads it is laid out again with every line that goes by. A time that's picked stays when one goes back to the text, and the button shows a clock, so nothing meant for later goes out at once. Closing the card, or deleting all of the text, drops it.
   - **To look at first on a Mac:** the send button's menu, the card that picks a time (two fingers, the wheel and the arrow keys slide it too), what waits in a chat, and the info pages in the Mac's column.
   - **Reading further up on iPhone** waits until the list is at rest (`Found.atRest`): one that still rolls can't be kept where it is, and jumps.
   - **What answers a tap on a notification there** uses the completion handler, on the main thread. The `async` one ended the app.
   - **Not as drawn yet**, though picked on the same day: search (chips for photos, links, files and polls, found words in yellow, a small picture beside a photo), a chat's photos, files and links (edge to edge, the first one big with its month over it, the switch at the bottom), and saved messages (a list to tick off, by when they're due).
   - **Not there:** a poll can't be sent later or without a sound from its sheet, though the core can.
10. **Shared expenses**, as in Splitwise, in groups and 1:1 chats: designed in [EXPENSES.md](EXPENSES.md) and compared with Splitwise there (31 December). Built on `feature/shared-expenses`, on top of the step 4 screens: the core, the command line, and the screens on Android, iPhone and Mac, with a tab of their own (Expenses). Tried on an Android emulator and in the iPhone simulator against a server on this computer, with a second and third person on the command line; not on a phone, so whether real UPI apps take the payment link is still open. **The Mac app is only compiled with them**, as with step 4. What's left for later is in the table at the end of EXPENSES.md. The same branch makes the sheets on iPhone and Mac as tall as what's in them (`FittedSheet.swift`): new sheets use `KitSheet`, or `.fittedSheet()`.
11. **A full check of the work**, and testing on phones, when Vimu asks.
12. **Public on Google Play**, as Qchat (24 December): Vimu wants it public there, and only there. The private test is up since 24 December. Then Google wants 12 people for 14 days, and a second look; [DEPLOY.md](DEPLOY.md#google-play) has what it asks for. Sign-up stays by code. Notifications through Google Play services came after the version in review (499475): upload a new bundle once that's through, and take the sentence about needing ntfy out of the store text then. They were tried on an emulator with Android 15, also in Doze, without a network and next to another push app; not on a real phone yet.

## Things learned the hard way

- A call's group is a row in `conversations` of kind 4, so the outbox, commits and sync work for it as for any group. `store::conversations` leaves those out, so code that goes through every chat doesn't meet them; `store::call_groups` has them.
- In calls, what any member could do is done by the lowest leaf first, and by the others only if it's still undone after their turn (`ops.not_before`). Whatever waits its turn has to be dropped once the epoch changes, or it hides the next one like it.
- `store::touch_conversation(conn, id, 1)` marks the message *just inserted* as unread, so call it right after inserting one.
- Anyone can write any account id in an MLS credential, and make a group that says it's your devices' own. `Ctx::is_ours` tells whether a device is really ours (our account key vouches for it); comparing account ids doesn't. It says yes to our connectors too (Claude on a computer); `Ctx::is_our_device` leaves those out. An invitation is held to the server's directory before anything in it is believed (`inviters.rs`), and anything else that can reach a device from outside its chats needs the same.
- A connector is a member of a chat that belongs to nobody's list of devices. Code that goes through a chat's members finds it under its person's account, so count people with `mls::people()`, and ask `MemberInfo::is_connector()` before expecting anything of a device.
- Claude Desktop's extensions (`.mcpb`) are zips, and Anthropic's unpacker gives up on one that has entries for folders: `zip -D`. How it passes on settings nobody filled in isn't documented, so the program takes nothing, "null" and the placeholder itself for not set.
- People are found by username and shown by name. In the apps, ask `nameOf(username)` or `nameOf(chat)` (Kotlin) and `model.name(username)` or `model.name(of: chat)` (Swift) for anything on screen; everything passed to the core stays a username. In the core, a notice's text holds usernames between invisible marks: `Names::fill` turns them into names, so don't show or index that text as it is.
- A person's devices share one wake token on the server, but each device tells the chat its own copy: send each person's once.
- The server refuses a post with more wake tokens than it takes, and a refused post stops everything behind it in the outbox. So the core asks the server how many it takes, and asks again after a refusal.
- In SQLite, `LIMIT` and `OFFSET` can't use the outer query's columns; `ROW_NUMBER()` can do the same.
- Under `set -euo pipefail`, `( crontab -l | grep -v … ; echo "$line" ) | crontab -` stops before the echo when nothing is left after the grep (an empty crontab, or one holding only that line), and installs an empty crontab. `grep -v … || true` fixes it; both setup scripts have it.
- `ureq`'s body limit fails when the body is exactly the limit. The core reads with `limit(max + 1)` and checks the length itself.
- `svgelements` drops an element's transform unless its path is taken as `abs(Path(shape))`. `scripts/artwork.py` does this.
- In Compose, `rememberUpdatedState(::localFunction)` keeps the first one: two references to a local function count as equal, whatever they capture. Give it a lambda.
- In SwiftUI, letting go after a hold counts as a tap too, on a button and on a link in a text. What holds and opens drops the tap while its menu is up (`opensUnlessHeld`, `LinkInHand`).
- Whether a chat's end is in sight must not be a state that the chat's own view reads: its messages are laid out again, which moves the end in and out of sight, and the app hangs. It's in `ChatEnd`, which only `StaysAtEnd` watches.
- Everything feels quick next to a server on the same machine. The live one is a third of a second to a second away from India for each trip, and a call takes five until it rings. Try the apps behind a line that slow (a few lines of Python between the app and the server) before calling something done: what waits for the network shows at once. For the core there's one in `crates/core/tests/line`; `speed.rs` beside it says how long everything takes over it.
- What reads a text that's being typed is drawn again with every letter. If that's the chat, so are all its messages. In SwiftUI it's the view whose `body` reads it, also just for `.onChange(of:)`, so that goes into a modifier of its own (`TellsTyping`, `KeepsDraft`). In Compose it's the nearest composable around it (`Apart`).
- In Compose, don't delegate to another object's property (`var draft by box::text`): every lambda that uses it is a new one each time, so whatever gets one is drawn each time. Write `box.text`. And what was read again counts as new even if it says the same, so the app keeps the objects it had (`keeping` in `AppViewModel.kt`).
- On iPhone a message is drawn again only when its `MessageRow` isn't `==` to the one before. Something new that it gets passed and shows has to be compared there too.
- A chat on screen has its last 500 messages (`around` aside), so in a long one their number doesn't change as a new one comes: what follows a new message goes by the last one's id.
- On iPhone a chat that's just opening can't be scrolled yet: its messages are in sight only once the page has slid in, half a second later. So going to one of them tries until it's there (`LooksBack`).
- What isn't drawn again keeps showing the time of day after midnight. Rows pass `shortTime` the day it is: `model.today` (Swift), `LocalToday` (Kotlin).
- iOS: a `contextMenu` takes the keyboard away, and the text box with it. What's held beside the text box opens a menu of our own (`SendMenu.swift`).
- Android: Java's localized times go by the phone's language, not by its 12 or 24 hours. Write them with `hourAndMinute`, which asks (`HourCycle`).
- Swift: `dateComponents([.day], from:to:)` counts full days. Where the clocks change at midnight that day starts at 1:00, and tomorrow is 0 days away. Ask `isDateInTomorrow`, or round as `TimePick` does, and go through a whole year of such sums with `TZ=Africa/Cairo`.
- SwiftUI: `accessibilityHidden(false)` isn't nothing. Around a chat it kept every message from being found by touch in a test (`isHittable`), and so most likely by a finger with VoiceOver, though it all looked right. With `accessibilityElement(children: .contain)` before it, it's fine (`outOfReach`). `.isModal` on what lies over it changed nothing that a test could see.
- Kotlin: `ExperimentalLayoutApi` is in `androidx.compose.foundation.layout`.
- Android: that the phone was unlocked (`ACTION_USER_PRESENT`) is told by the lock screen, an app of its own, so a receiver that isn't exported never hears of it. Android still lets nobody else send it.
- Google passes on 20 pushes of one topic to a phone, and then one every 3 minutes; what waits past its time is dropped, though the server was told it's sent. Whoever tests with many calls or messages in a row meets that first.
- Check that an Android library call exists in the version `libs.versions.toml` pins before using it. Media3 is at 1.5.1, and `Presentation.createForShortSide` only arrived in 1.8.
- Both databases migrate with `PRAGMA user_version`, append-only: the client's `MIGRATIONS` in `store.rs` (32 so far: 14 merged chats, 15 fallen behind, 16 calls, 17 muted and camera in calls, 18 mentions and settings, 19 connectors, 20 profiles with names, 21 link previews, 22 group pictures, 23 polls and thread replies in the chat, 24 search, 25 drafts and messages without a sound, 26 reminders that rang, 27 chat rules, 28 messages that disappear, 29 shared expenses, 30 who got a message and what calls were, 31 what goes out first, 32 indexes), the server's in `db.rs` (3: linked devices, invites, push targets for rings). Never edit one that's been released; add another.
- A table that keeps something about messages goes in `ABOUT_MESSAGES` in `store.rs`: its rows then go with a message that vanishes or a chat that's cleared, and move along when a chat carries on in another. For a newly linked device to get them, add it to `archived_tables` and `import_extras` in `sync.rs` too, and to `connector_tables` if Claude may see them. New things about a message get a table of their own, never a column in `messages`: an older app refuses an archive with columns it doesn't know, and skips tables.
- Whether a chat's rules allow a change is decided in `judge.rs`, by every member for itself. Two versions of the app that decide differently split the chat for good. So once rules are switched on (`rules::READY`), what it answers never changes again, and neither does what it goes by (`keys::member_is_valid`, the certificate's payload in the protocol). `crates/core/tests/judged.json` has its answers: a new case is added with `STORE_JUDGED=1 cargo test`, and one that fails is never put right in that file. A new version of OpenMLS has to take and refuse the same commits too.
- Make every commit through `mls::commit`. OpenMLS's own ways to add, remove or rename would drop a chat's rules, or post what the others refuse.
- OpenMLS holds what a group requires against every leaf that's in it, also one the same commit takes out. So taking an outdated device out and requiring something new are two commits.
- A fetch brings invitations before what happened in the chats, so one can be to a chat this device still believes it's in. Whatever refuses an invitation has to ask whether it only came too early (`inviters::hold`).
- What devices make of each other after a long time away has more cases than anyone thinks of. `away_at_random.rs` plays them: months in which devices go off and come back while people and chats change. After a change to `back.rs`, `devices.rs`, `sync.rs` or how 1:1 chats merge, play a few hundred: `AWAY_GAMES=1..200 cargo test -p messenger-core --test teams away_at_random`. One that goes wrong tells what happened in it, and its number plays it again.
- OpenMLS refuses a Welcome for a group id it already has (`GroupAlreadyExists`), even one we were removed from. `StagedWelcome::build_from_welcome(..).replace_old_group()` stages it anyway; `join_from_welcome` decides whether that's allowed, and deletes the old group state first.
- Key packages expire, and OpenMLS checks the date in three places: when you add someone; when you join, for every member whose key hasn't changed since they joined (`mls::open_invitation` skips it, or nobody could join an old chat); and when you read the change that added someone, however late that is. The last can't be switched off, and whoever fails it is stuck in that chat, so a key has to outlive the messages a server keeps. Everything in a test is seconds old: make keys that last two seconds, and wait.
- UniFFI 0.32 takes default arguments as `#[uniffi::method(default(name))]`: the generated Swift and Kotlin get `= nil` / `= null`, so adding an optional argument doesn't break the apps' existing calls.
- CI runs only on pull requests and pushes to `main`. Kotlin can be compiled on Linux without the NDK: install the Android SDK (platform 35, build-tools 34), then `ANDROID_HOME=… ./gradlew :app:compileDebugKotlin -x cargoBuild`. Swift needs Xcode or CI.
- SQLCipher's crypto: `bundled-sqlcipher` on Apple targets uses CommonCrypto (and links Security and CoreFoundation); everywhere else `bundled-sqlcipher-vendored-openssl` builds OpenSSL from source, since Android's NDK has none. Set per target in `crates/core/Cargo.toml`. The first build of OpenSSL takes a few minutes; the server's Docker image builds only `messenger-server`, so it stays plain SQLite.
- In the end-to-end tests every client connects from 127.0.0.1, so they run with rate limits off (`start_server_as` turns them on); `messenger_server::forget_messages_before` stands in for the retention sweep.
- GitHub's machines can take several seconds for what takes a tenth of one here. A test in which something runs out gives it seconds, and then waits for that moment, not for a while.
- From a sandbox where GitHub's GraphQL API and log downloads are blocked, `gh api` (REST) still works for creating and editing pull requests, and check-run annotations stand in for logs.
- Unoptimised ML-KEM key generation overflows the 512 KiB stacks of the threads the apps call the core from (an iPhone debug build crashed signing up). Debug builds optimise dependencies (`[profile.dev.package."*"]` in Cargo.toml); keep it. Those of the apps optimise our own crates a little too (the two `…-build-rust.sh` scripts): without that, reading a chat takes twice as long.
- iOS 26 and later, the blur under a header: left alone it can end in a line, so `.soft` has to be asked for, and in each sheet again. It goes down to the lowest words or picture in the header; room under those doesn't count. A `Map` with a header or Apple's bar on it draws a band of its own that ends in a line, whatever is set, so the map's header sits on an empty page over it.
- macOS 27: a scroll view's `defaultScrollAnchor(.bottom)` aligns short content by adding a top inset, which the toolbar's scroll edge effect then covers, hiding messages. `MessageScroll` makes the list at least as tall as the scroll view instead.
- macOS: a Text with `fixedSize(horizontal: false, vertical: true)` outside a list makes the window's smallest height huge, since it's measured at a tiny width, and the window grows past the screen. A row of a Mac sidebar list doesn't grow for wrapped text either.
- iOS: a toolbar puts a button away in a "…" menu if there's no room for it when it comes, and leaves it there. A chat's call buttons come once it's connected, so its name keeps room for them from the start (`AtMost`).
- iOS: a tap and a hold on the same place in a list have to be one gesture (`LongPressGesture(…).exclusively(before: TapGesture())`). As `onTapGesture` and `onLongPressGesture` on a clear view over a text, every hold came as a tap.
- Compose: two references to a local function count as equal, so `rememberUpdatedState(::go)` keeps the first one and what it knew. Use a lambda.
- Xcode 27 has no Simulator.app; Device Hub shows the simulators.
- `scripts/xcode-build-rust.sh` runs cargo in a clean environment, without `SDKROOT`, so `cc` must be `/usr/bin/cc`, which finds the SDK itself. Xcode's own bare `clang` doesn't, and `ring` fails on `TargetConditionals.h`. So the system folders come before the PATH Xcode passes, which stays at the end only for finding Rust (GitHub's macOS image of 21 October moved rustup).
