# Calls: design

Status: **being built.** The server, the core, and voice and video calls inside the apps, between two people and in groups, are written (steps 1 to 3, 5 and 6; 23 December 2026). Android rings while its app is closed, with a page of its own over the lock screen (25 December); the rest of step 4, ringing a closed iPhone or Mac app and handing calls to the phone's own call handling, comes next. What has been tried, and what hasn't, is in [HANDOFF.md](HANDOFF.md). The design was revised on 18 December after an outside review, cross-checked in a second session. Four decisions are made and two are open; they're at the end.

## What you get

- **1:1 and group calls, audio and video,** end-to-end encrypted, on iPhone, Mac and Android. Up to 16 people in a call.
- **Every device rings.** A call rings on all the other person's devices; answer on any, and the rest stop ("Answered on your Mac").
- **The phone's own call screen.** On iPhone, CallKit: the lock screen, Bluetooth and CarPlay work as for a phone call. On Android, the system's call handling through Telecom: Bluetooth, watches and Android Auto too. The Mac shows a window of its own. Calls stay out of the phone's call history, so nothing reaches iCloud.
- **In the chat:** missed, declined and finished calls appear as notes ("Missed video call", "Call · 12 min"), and a group with a call going shows **Join**.
- **During a call:** mute, speaker, video on and off, front and back camera. A call carries on through a switch between Wi-Fi and mobile data, and through a restart of the call server.
- **A call check:** a code everyone in the call can open and read out. The same code for everyone means everyone is in the same call with the same keys.

## How it works today

The apps make calls to each other: between two people or in a group, with voice or video. An Android phone rings while the app is closed too, and lights up with the call while it's locked. What isn't there yet is ringing an iPhone or Mac whose app is closed, and handing calls to the phone's own call handling (step 4). The live server has calls on since 23 December; they connect while its media machine runs.

Chats are MLS groups ([ARCHITECTURE.md](ARCHITECTURE.md)); the server stores and orders their encrypted messages per mailbox, and wakes devices with pushes that carry nothing.

## What Signal does, and what we take from it

From Signal's current code (RingRTC and Signal-Calling-Service, read in December 2026):

| | Signal | Messenger |
|---|---|---|
| Code | RingRTC, the client (about 82k lines of Rust on Signal's own WebRTC fork), and Signal-Calling-Service, the server (about 69k lines); both AGPL-3.0, and tied to Signal's accounts | LiveKit's server and SDKs (Apache-2.0) for media; call setup and keys in our Rust core |
| 1:1 calls | peer to peer, or through Signal's relay; DTLS off, and keys from an X25519 exchange inside the encrypted offer and answer | through our forwarding server, as group calls are; keys from the call's own MLS group |
| Group calls | each sender makes a random key and sends it to each person in the call over their 1:1 chat sessions | each sender's key is derived from the call's MLS group |
| Someone joins | the keys move forward (a ratchet) | new keys, from an MLS commit |
| Someone leaves | new keys 5 s later | new keys at once (in use within a second; see Media keys) |
| Media encryption | AES-CTR with HMAC, per frame | AES-256-GCM, per frame |

Taken from Signal: per-sender media keys; a forwarding server (an SFU) that only ever sees encrypted frames; calls set up through the encrypted chat; and the system call screens. Not taken: RingRTC itself. It would make our apps AGPL, and moving it onto our MLS groups would mean keeping up a fork of about 150k lines that Signal keeps changing.

## The design

### The pieces

- **LiveKit's SDK in each app** (Swift; Android): camera and microphone, codecs, echo cancellation, smoothing over network jitter, reconnecting, and encrypting each frame with keys we give it.
- **A media session in each app:** one small interface (join a room, send and mute tracks, install keys, report who is there), written with LiveKit's SDK. Nothing else in an app talks to LiveKit.
- **LiveKit's server, the SFU,** alone on a small VPS of its own, the **media VPS**: forwards each person's encrypted frames to the others. It never has keys.
- **The Rust core:** the call's state (ringing, answered, missed…), its MLS group, and its media keys. The apps only install the key bytes the core hands them, so no crypto is written in Swift or Kotlin.
- **messenger-server:** carries call messages like any others (they are MLS messages in the chat), sends ring pushes, and opens LiveKit rooms and lets devices into them.

The core doesn't depend on LiveKit. Replacing LiveKit, with our own SFU on str0m (a Rust WebRTC library) for instance, would leave the core and the keys as they are, but each app's media session would have to be written again, on each platform.

### Every call is its own MLS group

- A call is a short-lived MLS group, the **call group**, with the chats' ciphersuite (X-Wing) and `PURE_CIPHERTEXT`, so the server can't see who joins or leaves it. Its `GroupMeta` kind is `CALL`, it names its chat, and it never shows as a chat. Mailboxes and ordering work as for any group.
- Its members are the devices in the call. A 1:1 call starts with the calling device and every device of the person called, so all of them can ring. The device that answers removes its owner's other devices in its first commit. From then on, only the devices in the call hold its keys.
- Joining a group call is an MLS add, and leaving is a remove. Each is a commit, a new epoch, and new keys.
- When the call ends, every device deletes the call group and its keys. All that stays is the note in the chat, and what it opens: who called, when, for how long, how it ended, and in a group who joined. That goes with the last note about the call.

Why not keys from the chat's own group: everyone in a group chat could then decrypt every call in it, whether they took part or not (so could anyone added to the chat during a call), and new keys on each join and leave would take a commit in the chat every time. A group per call keeps the keys to the devices in it, and lets a 1:1 call grow into a group call by adding someone.

### Media keys

For each epoch of the call group, the core derives a key for each member. This follows RFC 9605 (SFrame, section 5.2) for MLS, with one exporter secret per epoch and one key per member index, but uses our own labels:

```
call_secret       = MLS-Exporter("messenger call v1", room_id, 32)
sender_key[index] = HKDF-SHA256-Expand(call_secret, "messenger call v1 sender" ‖ u32(index), 32)
```

- The app installs `sender_key[index]` in LiveKit's key provider for that member's LiveKit identity, at key index `epoch mod 16`. LiveKit derives the frame key from it with HKDF-SHA256, and encrypts every audio and video frame with AES-256-GCM.
- **LiveKit's settings:** a key per participant (not one shared key), 256-bit keys, HKDF rather than PBKDF2, the same ratchet salt everywhere, no automatic ratcheting, a ring of 16 keys, and frames dropped while no key is ready. Every device must use the same values: a receiver checks each frame's key index against its own ring, and derives keys with its own salt and key size. The SDKs' defaults differ (Android's and Rust's ratchet window is 16, Swift's 0), so the apps set every value themselves and never inherit a default. Every key LiveKit is given goes through its key derivation; none is used as it stands.
- **When the keys change,** everyone installs the new epoch's keys as soon as they have the commit. Each sender switches to its own new key 1 s later, so the others have it before its first frame arrives. So someone who leaves can still decrypt for up to a second, where Signal allows five. Five seconds after a switch, the old slot is overwritten with random bytes.
  - On Android, the SDK's `setKey` switches the sending key at once when given our own key, so the app installs it through the native key provider and switches with `setKeyIndex` when it's time. On Apple devices, `setKey` never switches, and `setCurrentKeyIndex` does.
- **Every 10 minutes:** with no joins or leaves, a call still gets new keys every 10 minutes, from an empty commit by the member with the lowest index. That limits replays (below).
- **Nothing unencrypted is sent.** On Android the SDK connects a track before it attaches the track's encryption, so the app publishes the microphone silent and the camera black, and lets sound and pictures through once the encryption is there; again each time LiveKit reconnects. Apple's SDK attaches it a moment after publishing and doesn't say when. So there the app silences the microphone itself (`MicrophoneGate`) and sends black in place of the camera (`CallCamera`) until LiveKit reports that the track is being encrypted. If that takes more than 8 s, the call ends, or for a camera, the camera goes off.
- **One copy of a camera.** LiveKit can send a camera in a second format as well. The apps send it in one format only, so that what's checked above is all that leaves the device: on Apple devices LiveKit's `dynacast` stays off, and Android doesn't let a camera's pictures through if there's a backup format for it. **Check both again with every LiveKit upgrade.**
- **Nothing unencrypted is played or shown.** Apple's SDK leaves out decryption for a track the server labels as not encrypted (Android's doesn't). So on Apple devices the app never takes such a track, and keeps each person silent and unseen until LiveKit reports that what they send is being decrypted.

What LiveKit's frame encryption does, read in its WebRTC fork (`webrtc-sdk/webrtc`, branch `m150_release`, `api/crypto/frame_crypto_transformer.cc`), the one its current Swift and Android SDKs ship:
- **Each frame** keeps a few of the codec's first bytes in the clear, so the SFU can pick quality layers: 1 for Opus audio; 10 for a VP8 key frame and 3 for other VP8 frames; H.264's NAL headers; none for AV1. Then come the ciphertext with its 16-byte tag, the 12-byte IV, and a 2-byte trailer (IV length, key index). The clear bytes are authenticated with the rest, so the SFU can't alter them.
- **The IV** is 12 bytes: the stream's SSRC, its RTP timestamp, and that timestamp minus a per-stream counter (mod 65,535), 4 bytes each. A key belongs to one sender for one epoch, which lasts at most 10 minutes, and within a stream the RTP timestamp moves on with every frame (it wraps only after 13 hours for video and 24 for audio). So no IV repeats under a key. This reasoning is for the crypto review.
- **A sender with encryption on but no key** drops the frame; it never sends one in the clear. The apps turn encryption on before they connect, and publish nothing if it isn't on.
- **The SFU can mark frames as its own,** to keep a stream alive. A receiver lets such frames through only if they are LiveKit's known blank frames or silence, and drops anything else that isn't encrypted. So the SFU can blank a stream, as it could by dropping packets, but it can't make up sound or pictures.
- **It can replay frames, though.** LiveKit's decryption has no replay check, so a malicious SFU could play back frames someone sent earlier under the same key. Keys that change at least every 10 minutes limit that to the last 10 minutes. A check on the receiving side that each stream's timestamps only move forward would stop it, but needs a patch to LiveKit's WebRTC fork: it's listed for later, and for the crypto review.
- **It isn't SFrame's format.** The keys come the way RFC 9605 derives them for MLS, so a move to SFrame later would change the frame format, not the keys.
- **Underneath,** the connection to the SFU is encrypted as well (DTLS-SRTP, as WebRTC always is), which hides even the clear bytes from the network. Only the SFU sees them.

**Who's who in a call:**
- Each device joins the LiveKit room under a random identity the server picks, and announces it in the call group (an MLS message). Apps install keys by those identities, and show people by their MLS identity, never by anything LiveKit says.
- If the SFU passed off one person's frames as another's, they would be decrypted with the wrong key and dropped. A LiveKit participant no member has announced gets no keys and isn't shown.
- As with any scheme of per-sender group keys (RFC 9605 says so too), people in the call could forge frames as each other, since each can derive everyone's keys. The protection is against everyone outside the call, the server included.

### Calling someone

1. Alice taps Call. Her device claims a key package for each of Bob's devices and makes the call group with them. It takes only devices that are in their chat, with the account key the chat knows, so the server can't slip one of its own in. It also asks our server for a room (`POST /v1/calls`), and gets a random room id and a **ticket**, a 32-byte secret.
2. It posts a `CallOffer` in their chat, with the call id, audio or video, the room id, the ticket, and the Welcome for Bob's devices. The post is marked to ring, so the server sends Bob's devices a ring push. It names only people whose apps take calls, and not Alice's own other devices. Alice's device joins the room meanwhile.
3. Each of Bob's devices fetches the offer, joins the call group from the Welcome, and rings. Only then does it ask for a token for the room, so nobody's phone rings later for that, and so that answering doesn't have to. It connects once it's answered: connecting shows the media server its address. Alice's other devices show "On a call on your iPhone".
4. Bob answers on his phone. It posts `CallAnswer` in the chat, and his other devices stop ringing. It also commits the removal of his other devices from the call group. Media flows as soon as both have the new keys.
5. Either of them hangs up: a `CallEnd` in the chat, and both delete the call group.

- **No answer within 45 s:** Alice's device ends the call. Bob's devices show "Missed call", and Alice's "No answer". `CallDecline` ends it sooner ("Declined"). A device already in a call answers with **busy**, which ends the call on all of Bob's devices.
- **Two of Bob's devices answer at once:** the server lets only one of their removal commits through. The other device finds itself removed, and shows "Answered on your other device".
- **Both call at once:** each device sees the other's offer while its own rings out. The call with the smaller call id goes ahead, and both drop the other one, as when two people start a chat at once. The device that was calling answers it by itself.
- **People you've blocked** can't ring you: their messages are dropped already.

### Group calls

- **Starting:** someone taps Call in a group. Their device makes the call group with just itself, gets a room, and posts a `CallOffer` with the call id, audio or video, the room id and the ticket, but no Welcome. It rings everyone in the group, and the chat shows **Join** until the call ends.
- **Joining:** a member taps Join. Their device makes a fresh key package and posts `CallJoin` in the chat. The member of the call with the lowest index adds it with a commit and posts the Welcome in the chat. If that doesn't happen within 3 s, the next member does it, and so on; the server lets only one commit through. A joining device that hears nothing asks again after 15 s, and gives up after 45. Meanwhile the joining device connects to the room with the ticket, so media starts as soon as its keys arrive, usually within a second.
- **Who may join:** only members of the chat. The request comes through the chat's MLS group, and the device that adds someone checks that the key package belongs to the same account and device that asked.
- **Leaving:** hanging up proposes one's own removal in the call group, and the member with the lowest index commits it straight away. A device that drops out without a word (a crash, or a lost network) is removed the same way once it has been gone from the room for 30 s, and so is anyone removed from the chat, or whose device never says it's in the room (60 s).
- **People you've blocked:** a call they start doesn't ring. In a call with them, the core marks them as blocked and gives no key for them: your app doesn't receive or show their audio and video, and says that someone you've blocked is in the call.
- **Ending:** the last to leave posts `CallEnd`. If that never comes (a crash), devices find the room closed (`GET /v1/calls/{room}`, at most once a minute, when they sync) and the Join goes away.
- **Two calls started at once in one chat:** the smaller call id goes ahead, and the other call's people move to it.

### Voice and video

A call isn't one or the other for good:
- **Each person turns their own camera on and off,** whenever they like. The call shows as a video call while anybody's camera is on: pictures fill the screen, sound comes from the speaker, and the screen stays on. When the last camera goes off it's a voice call again, with the sound at the ear.
- **Nobody's camera goes on by itself.** The first time one goes on in a 1:1 voice call, the other person is asked whether to turn theirs on. In a group nobody is asked. A video call can be answered with voice only, and goes ahead without a camera if the app may not use it.
- **Told in the call group:** each device says in its `CallDevice` message whether it's muted and whether its camera is on, again when that changes, and again when someone joins. So it's the person's own device that says so, never the media server, and it's known before the first picture comes.
- **Over other apps, the call goes on** in the phone's own small window (picture-in-picture). It comes by itself when someone leaves the app during a call, voice or video, once it's past ringing here. It shows their picture, or else ours, or who it's with; in a group, whoever talks. The camera goes on meanwhile. The app itself counts as away: it locks, messages aren't marked read, and nothing of a chat shows in the window.
- **Off screen, the camera is off.** That's with the window closed, or the phone locked: the app turns the camera off itself and says so to the others, so nobody looks at a frozen picture. It goes on again when the app or its window is back. On iPhone the system also takes the camera when the window is pushed off the edge of the screen; the app then stops sending it until it gets it back.
  - iPhone: an app may only use the camera beside other apps with `voip` among its background modes, from iOS 18; before that, the window shows them and the camera is off. A Mac doesn't need any of this.
  - Android: `MainActivity` itself goes into the small window and shows nothing but the call there. Android 12 and later do that by themselves; before that, the app asks for it as someone leaves.
- **Seeing yourself** never waits for the encryption: on Apple devices the picture of yourself is a track of its own that isn't sent.
- **A wide picture on a tall screen** (a Mac seen on a phone) isn't cut down to a strip: at least 9/16 of it is shown, between bars.

### In the core

Written, in `crates/core/src/calls.rs`, with its tests in `crates/core/tests/calls.rs`.

- **What apps call:** `begin_call(chat, video)`, which only touches this device, so the page is up and the calling sound to hear at once, and then `place_call(id)`, which takes it through the network (`start_call` is both); `answer_call`, `decline_call`, `join_call`, `end_call`, `can_call` and `call_check`; `set_calls_enabled(true)` at every start, without which calls are ignored; and `end_interrupted_calls` at start, for a call the app was in when it crashed.
- **What apps tell it:** `set_call_person_present`, when LiveKit reports someone's device gone or back (30 s away takes it out); `set_call_sending`, when we're muted or our camera goes on or off; and `call_room_lost`, when LiveKit gives up reconnecting. The core then gets a new token for the same room, or if it has closed, the lowest member moves the call to a new one.
- **What apps read:** the report from `sync()` lists the calls that changed (`calls_changed`), and `call(id)` says everything about one: its state (calling, ringing, joining, active, elsewhere, open, ended and why) and its `media`: the room's address and token, this device's identity, the key index, and each person's identity and key, whether they're muted, and whether their camera is on. The core fetches the token itself, so the server's API stays in Rust. The app installs new keys at once and starts sending with its own a second later; the core doesn't time that.
- **The clock:** a call needs things done at certain times (giving up after 45 s, new keys every 10 minutes), so during a call `sync()` returns early when one is due. The app keeps calling it, as it does anyway.
- **In the database:** a call's state is kept like everything else, so a restart finds it. Its group is stored as any group is, as a kind that no list of chats includes, and its mailboxes are fetched in the same long poll. Ended calls are remembered for a week, without keys, so a late message can't bring one back.
- **The order decides:** whether an answer or a decline counts is settled by which came first in the chat, which every device sees the same.

### The media VPS

LiveKit runs alone on a small machine of its own (2 vCPU), from `infra/media/`. On Google Cloud, where messenger-server runs, `infra/media/gcloud.sh` makes it: an `e2-standard-2` VM in Delhi with a fixed address (Mumbai has no quota for E2 machines on that project).
- **Why a separate machine:** call media can't go through a Cloudflare Tunnel, which carries no UDP, so the call server needs a public address and open ports. On a machine of its own, that's all it gives away. messenger-server's VPS stays behind its Tunnel with no ports open, and a flood or a busy call on the media VPS never touches messaging. If the media VPS is attacked, it can be rebuilt on a new address, and calls move with it (see When things go wrong).
- **Cloudflare's TURN** is only a fallback, if the trial shows calls failing on Jio, Airtel or college Wi-Fi. It wouldn't hide the media VPS's address anyway: LiveKit gives every device the server's own address while setting up the connection, whatever relay the device uses.
- **Signalling** (a WebSocket, port 7880) goes out through a Cloudflare Tunnel on the media VPS, at an address such as `livekit.qwantarc.com`. messenger-server reaches LiveKit's API through the same tunnel, with the API key and secret in both machines' `infra/.env`.
- **Open ports,** and nothing else; SSH is limited to known addresses or reached through a tunnel:

  | Port | For |
  |---|---|
  | UDP 7882–7883 | media, through LiveKit's UDP mux: one port per vCPU |
  | TCP 7881 | media over TCP |
  | UDP 3478 | TURN |
  | TCP 443 | TURN over TLS, for networks that block UDP |

- **TURN's name,** such as `turn.qwantarc.com`, points straight at the media VPS (DNS only, not proxied by Cloudflare). Its certificate comes from Let's Encrypt by DNS challenge, since port 80 stays closed.
- **LiveKit's settings,** all set explicitly:

  ```yaml
  rtc:
    udp_port: 7882-7883     # UDP mux, one port per vCPU; leave port_range_start/end unset
    tcp_port: 7881
    use_external_ip: true
  turn:
    enabled: true
    domain: turn.<domain>   # DNS only; certificate by DNS challenge
    tls_port: 443           # LiveKit's default is 5349
    udp_port: 3478
    external_tls: false     # LiveKit terminates TLS itself
    cert_file: /certs/turn.crt
    key_file: /certs/turn.key
  room:
    max_participants: 16    # also set per room when messenger-server opens it
    departure_timeout: 60   # close a room 60 s after the last person leaves
  ```

- **Nothing kept:** LiveKit stores no media and records nothing, with no recording service (Egress), webhooks or Redis. The machine keeps nothing, which is what makes rebuilding it cheap.
- **Traffic:** a 1:1 video call moves roughly 3 to 4 GB an hour through the media machine counting both ways, about half of it outbound, and an audio call well under 0.1 GB. Google Cloud bills outbound traffic by the GB, where most VPS plans include an allowance, so the trial measures it.

**messenger-server gains:**

| What | |
|---|---|
| `POST /v1/calls` (signed) | Opens a room on the media VPS: returns its id, a ticket, and LiveKit's address. At most 30 an hour per account (10 at once, then one every 3 minutes). |
| `POST /v1/calls/{room}/join` (ticket only) | A LiveKit token for that room only, under a random identity, valid 10 minutes: it can send and receive media, nothing else. 404 once the room has closed, since LiveKit opens it again for anyone with a token (so a token from the call's last 10 minutes still could, until `room.auto_create: false` is set in `livekit.yaml.in`, which has to wait for the trial: its links rely on rooms opening themselves). Rate-limited per address, as the other calls without signing in are. |
| `GET /v1/calls/{room}` (ticket only) | Whether the room is still open, and how many people are in it. |
| `ring: true` on a post | The devices woken get a ring push instead of a plain one. On an iPhone it's a VoIP push (`apns-push-type: voip`); through UnifiedPush it's sent at high urgency; on a Mac it's an alert. Each expires after 45 s, skips the 2 s spacing, and is limited to 10 a minute per account; past that it's an ordinary push. |
| `PUT /v1/push` | iPhones also register a VoIP push token (`apns_voip`), kept beside the alert one and used only for rings. Each push target has a kind, so FCM and the app's own connection can be added as ways to ring before a public release. |
| `GET /v1/server` | Says whether calls are on, so apps hide the call buttons when they aren't. |

The server keeps nothing about a call. A ticket is an HMAC of its room's id under a key of the server's own, so it can be checked without being stored, and LiveKit knows which rooms are open. The ticket goes in a header (`x-messenger-call-ticket`), never in an address, which could end up in a log. Because a ring expires, a phone that was off learns of the call from the missed-call note, which wakes it as any message does.

Tokens are JWTs signed with HMAC-SHA256, which the server makes with the crates it already had. Calls work like files: opening a room is signed, as an upload is, and joining one takes only the ticket, as fetching a file takes only its id. So the server isn't told which account joined which call, though timing and addresses can link them. The server deliberately doesn't know who is in which chat, so it can't check that; the ticket, the call group and end-to-end encryption do that work.

### On each device

**iPhone:**
- LiveKit's Swift SDK, and CallKit for the call screen. `includesCallsInRecents` is off, so calls stay out of the phone's Recents and iCloud.
- Ringing while Messenger is closed takes PushKit's VoIP pushes, under a strict rule: an app that gets one must report a call to CallKit at once, or iOS ends the app, and an app that keeps failing to stops getting VoIP pushes at all. So the app reports "Messenger call" straight away, fetches and decrypts the offer (one request), then fills in who is calling. If the call has already been answered or cancelled, it ends it. The server sends VoIP pushes only for posts marked to ring. Someone in a chat could mark other posts to ring; the phone would then show the call screen for a moment and end it, and the limit of 10 a minute keeps that rare.
- PushKit needs the paid Apple developer account (decision 5). Without one, an iPhone rings only while Messenger is open.
- Before the first unlock after a restart, the database can't be opened, so a call then shows as missed.

**Mac:**
- The same SDK and call views, in a window. macOS has neither CallKit's incoming-call screen nor VoIP pushes, so a call rings while Messenger is running (it keeps running with its window closed), with a time-sensitive notification and the call window.

**Android:**
- LiveKit's Android SDK, and Jetpack's `core-telecom` (1.1.0) to hand the call to the system: Bluetooth, watches and Android Auto. During a call there's a foreground service of types `phoneCall`, `microphone` and `camera`.
- Ringing is a `CallStyle` notification with a full-screen intent. On a phone in use that's Android's own notice, with Decline and Answer, for as long as it rings. A locked or dark phone lights up with `CallActivity`: the call, and nothing else of the app. It's an activity of its own, so that no chat can show there by accident. Answering there takes no PIN, once the microphone is allowed. Android's questions, the chats, and a call going on once the phone is unlocked are `MainActivity`'s.
- With names left out of notifications, or for a locked chat, the page says "Qchat" until the call is answered. The power button and the volume keys quiet the ringing, there and in the app; the call can still be answered.
- Ring pushes come at high urgency, the way the phone's other pushes do: through Google Play services or a UnifiedPush app such as ntfy. They have no topic: Google holds back pushes that replace each other once there are many, and a ring held back is no use. The app fetches the offer in an expedited job, and the job lasts as long as the phone rings. Without that, Android freezes the app after half a minute; the ringtone plays on, and nobody hears that the caller has given up. If the job is cut short, the notification's own timeout ends the ringing. A call nobody answered leaves a notification. For phones with neither service, Messenger's own background connection (a foreground service holding the server's long poll) may come later.
- From Android 14 on, the permission for full-screen intents can be taken away, and Google Play gives it only to apps that are declared there as being for calls. Without it a locked phone rings with its screen dark, the line on its lock screen opens the same page, and Settings › Notifications leads to where Android allows it.
- The SDK's `setKey` takes only a string, so the app installs the raw key bytes through the SDK's native key provider, byte for byte the same as on Apple devices.

**CLI:** can place, answer and end calls without media, as the core's end-to-end tests do. LiveKit's Rust SDK has no 256-bit key option yet, so media in the CLI waits for that.

### What there is to hear

The apps make these themselves (`Ringer.swift`, `Ringer.kt`), the same on both.

- **While it rings at the others':** what a phone line sounds like in Europe and India, 425 Hz for 1.2 s of every 4, with overtones, which a phone's small speaker carries better. It comes from the loudspeaker, or from the earpiece while something is right at the screen, and is heard on a phone that's on silent, as with any call. It begins with the page and stops when someone answers; in a group, when the first one joins, or after 45 s.
- **When a call is over:** two falling notes, where the call was, or out loud when the phone isn't at an ear. None for one that only rang here.
- **When a message goes:** a short soft pop. Not on silent, and not during a call.

On an iPhone, LiveKit doesn't give the phone's sound back when a call ends (`isAutomaticDeactivationEnabled`): `Ringer` does, after the last note.

### Quality and battery

- **Audio:** Opus at 48 kHz with discontinuous transmission, so almost nothing is sent in silence, plus in-band forward error correction and redundant packets (RED), so a lost packet costs nothing.
- **Video:** VP8 in three simulcast layers. The SFU sends each person the layer that fits their network and the size they show the video at, and nothing of a camera they aren't showing (LiveKit's adaptive stream). On Android, layers nobody watches aren't encoded either (`dynacast`); on Apple devices that's off (see Media keys), so all three are, all the time, which costs some battery. VP8 is LiveKit's default and works the same on every device. Once calls work, H.264 on the phones' hardware encoders is worth measuring for battery, and AV1 for quality.
- **Fast answers:** the caller is already in the room while it rings, and so is each ringing device (receiving nothing). Answering only starts the microphone, and sound flows as soon as the new keys are in.
- **Group calls:** each device receives only the videos on its screen, at the size shown.
- **Keys** cost a few HKDF calls per change. LiveKit's PBKDF2 option (100,000 rounds a key) isn't used.

### When things go wrong

- **Switching networks:** LiveKit resumes or reconnects the media itself; the keys stay.
- **The SFU restarts, or the media VPS moves:** the call group and its keys stay. The member with the lowest index opens a new room and posts `CallMoved`, with the new room and ticket, in the call group, and everyone reconnects. A restart costs seconds, not the call.
- **messenger-server unreachable during a call:** media carries on, but joins and leaves wait. So someone who leaves keeps valid keys until the server is back and their removal goes through.
- **The app killed during a call:** the others remove its device once LiveKit reports it gone. On its next start, the app deletes the call group and notes the call as ended.
- **A ring that arrives late** finds the call answered or ended, or its room closed, and ends at once (on an iPhone after the call screen shows briefly, as iOS requires). How old an offer is goes by the sender's clock, which may be off, so that alone counts only past 5 minutes. If the caller's app died and the room hasn't closed yet, the phone rings for at most 50 s.
- **A call that poses as a chat:** a call's id is also its group's, and people in a chat know the chat's id. An offer with the id of anything already on the device is dropped, and whatever is done to a call touches only groups that are calls.

### The call check

As with the chat check, everyone in a call can open a code made from the call group's epoch authenticator. The same code for everyone means everyone is in the same call group with the same keys. It changes with every join and leave, and reading it out takes seconds.

## What the server learns

| It sees | It doesn't see |
|---|---|
| which account opened each call room, and when | what's said or shown: every frame is end-to-end encrypted |
| which devices a ring woke, and when (as for messages with notifications on); with the room's timing, who called whom | which chat a call belongs to, or who is in its call group |
| the IP addresses in each room, for how long, how many, and how much each sends and receives | who the people in a room are: LiveKit has only random identities, unless addresses and timing link them |
| who is speaking when: apps send audio levels in the clear so the SFU can tell who's talking, as Signal's do | |
| whether each person's camera is on, and which video layer each receives; and whether their microphone picks anything up (muted looks the same as silent) | |

Apple's push service sees that a device got a VoIP push (so, a call), and on Android Google's or the UnifiedPush app's can tell one by its topic and its 45 seconds to live; none sees from whom. Beyond what it learns, a malicious media server could replay recent frames (see Media keys).

## Limits and choices

| Choice | Proposal |
|---|---|
| People in a call | 16 |
| 1:1 calls | Through the SFU, as group calls are: one path to build and test, and the two people don't see each other's IP addresses. Peer to peer could come later, if the extra hop shows. |
| Ringing | 45 s, then "Missed call" |
| Muted chats | Don't ring; the call shows as missed |
| Starting a call in a group | Rings everyone in it who hasn't muted it, and shows Join in the chat |
| Call history | Notes in the chat, which open the call's details; no separate Calls tab |
| The phone's call history | Left out (and so iCloud) |
| A call while on a call | Busy; no call waiting in the first version |
| Adding someone to a 1:1 call | Later; the design allows it |
| Screen sharing | Later |
| Recording | Never: the server can't decrypt, and the apps don't record |

## Compatibility

Apps from before calls ignore call messages, so a call to someone on one would ring nowhere. Apps therefore say in every chat that they take calls (an `Abilities` message, sent again when someone joins), and until someone's app does, their Call button says they need to update (`can_call`). With a handful of people this is again "everyone updates the same week". The server offers calls only when it's set up with the media VPS, and says so in `GET /v1/server`.

## Building it, in order

| Step | What | Rough size |
|---|---|---|
| 0 | The trial on the media VPS (below), before building the rest | 1 week |
| 1 | **Written.** `infra/media/`, and the server: rooms, tickets and tokens; ring pushes, including VoIP on iPhone, with a kind for each push target; limits; `/v1/server` | 2–3 days |
| 2 | **Written.** Core: call messages; the call group and its keys; ringing, answered elsewhere, declined, busy, missed, both calling at once; joining and leaving; 10-minute keys; moving to a new room; the FFI | 3–4 days |
| 3 | **Written.** Apps: the media session, and 1:1 audio inside the app, without the system call screens yet, on iPhone, Mac and Android | 3–4 days |
| 4 | Ringing and the system call screens: full-screen intents on Android (**written**), PushKit and CallKit, `core-telecom`, the Mac's notification | 2–3 days |
| 5 | **Written.** Video: camera, switching, simulcast, layouts | 2 days |
| 6 | **Written.** Group calls: start, Join, adding and removing, blocked people, the grid, who's speaking | 3–4 days |
| 7 | Polish: picture-in-picture (**written**), Bluetooth and AirPods, a call quality indicator, battery and heat, accessibility | 2–3 days |

That's about 17–24 days of building for working calls. Hardening and testing on phones add weeks on top, before calls are turned on for everyone. Each step gets its own PR with tests, and from step 3 on, each also needs trying on phones.

### The trial

A week on the media machine before building the rest. [CALLS-TRIAL.md](CALLS-TRIAL.md) has the steps and a table for the results; the trial page in `infra/media/trial/` uses the design's encryption settings, and LiveKit Meet stands in on phones:

| Test | Passes when |
|---|---|
| Encryption | A participant with the ticket but no keys gets only frames it can't decode, and real clients report every track encrypted. |
| A key change mid-call | Switching to keys at a new index takes no reconnecting, and leaves no gap longer than about a second. |
| UDP blocked | A call connects over TURN on 443 from a network that blocks UDP. |
| Mobile networks | Calls between phones on Jio and Airtel, and on college Wi-Fi, with the delay measured. |
| Capacity | 8 people on 2 vCPU with acceptable sound and video, recording CPU, memory, loss and traffic both ways; then 10 and 16 people with simulated loss and latency. |
| Network change | A switch from Wi-Fi to mobile data mid-call keeps the call. |

## Testing

- **End-to-end tests in Rust,** against a real server as for chats: every device rings; answered elsewhere, including two devices answering at once; declined; busy; missed; both calling at once; joining and leaving; a leaver's keys no longer matching; 10-minute keys; moving to a new room; a late offer; two members adding the same person at once. They check that every device in a call derives the same keys, and that no other device can.
- **Call isolation:** a member of the chat who isn't in the call, holding the chat's full MLS state, derives none of the call's keys.
- **Test vectors** for the key derivation, in the core. The apps implement no crypto, so there's nothing to repeat in Swift or Kotlin.
- **Media:** a debug view in the apps shows each track's encryption state. A track that isn't encrypted, or doesn't decrypt, is never played, and the call says something is wrong. Joins and leaves mid-call cause no reconnecting, no gap longer than about a second, and the leaver can't decrypt after the switch. A CI job with a LiveKit server and two headless clients can follow once LiveKit's Rust SDK takes 256-bit keys.
- **The SFU restarting:** the call moves to a new room within seconds.
- **Ringing,** on phones: the app killed, in the background, the phone locked, Focus on; several devices; answered elsewhere; the network lost while ringing; a ring after the caller hung up.
- **Upgrades:** LiveKit's server and SDKs are pinned, and each upgrade gets its frame encryption read again.

## Decisions

Made:
1. **The call server:** self-hosted LiveKit, with our own str0m SFU as an option later.
2. **Media on a separate small VPS** with open ports, so messenger-server's VPS stays hidden behind its Tunnel. Cloudflare's TURN only as a fallback, if the trial shows calls failing.
3. **Android ringing:** UnifiedPush at high urgency, through Google Play services or an app such as ntfy (24 December). Messenger's own background connection, for phones with neither, may come later.
4. **Key lifetime:** keys change every 10 minutes, as well as on every join and leave (18 December).

Open:

5. **The paid Apple developer account:** an iPhone can't ring while Messenger is closed without it. Notifications need it already.
6. **The proposals under Limits and choices,** or changes to them.
