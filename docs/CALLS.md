# Calls: design

Status: **replaced** (18 December 2026) by the design at 3141fee on `claude/epic-carson-25oshh`, with the changes in [CALLS-REVIEW.md](CALLS-REVIEW.md). Its keys come from the chat's MLS group, which an outside review rightly found lets chat members outside a call decrypt it. The choices of LiveKit and a separate media VPS still stand.

## The decision

- **Call server: LiveKit, self-hosted, now.** It is the only option with built-in end-to-end encryption that takes our own keys, plus maintained Swift and Android SDKs. It's Apache-2.0, a single binary with TURN built in, and Element Call already runs encrypted calls on it. Roughly 4–7 weeks of work.
- **Not our own str0m server from the start.** That's about 4–6 months: room logic, simulcast, bandwidth allocation, TURN, our own signalling, and libwebrtc with our own frame encryption on all three platforms, and group calls would sound worse for a long time. Because our keys and call messages don't depend on LiveKit, a str0m server can still replace it later if LiveKit runs into a limit.
- **Media on its own VPS with open ports, not through Cloudflare.** Calls can't pass through the Cloudflare Tunnel. A separate small "media VPS" runs only LiveKit, so its address is public while the messaging VPS stays behind the tunnel. A flood or a busy group call there never touches messaging.
- **Cloudflare TURN only as a fallback**, added if tests on Indian mobile and college networks show calls failing. It's free up to 1 TB a month.
- **Not Cloudflare's own call server (Realtime SFU).** It has no app SDK, so every app would need its own session code. Its pricing is metered past 1 TB, and it would see every call's metadata.

Also considered and turned down: Signal's calling server (AGPL, tied to Signal's own client library), mediasoup, Janus and Galène (no maintained phone SDKs), and Jitsi (too heavy for a small VPS).

## How others do it

| App | 1:1 calls | Group calls | Keys |
|---|---|---|---|
| Signal | peer to peer; a setting relays them to hide your address | its own Rust server | each sender makes a key and sends it in an encrypted message; new keys on every join or leave |
| Wire | peer to peer, relayed when needed | its own server | an MLS group per call; the key is exported every epoch |
| Discord (DAVE) | through a server | through a server | an MLS group per call; a key per sender, exported from MLS |
| Element | LiveKit | LiveKit | each sender's key sent as an encrypted message; keys sometimes go missing |
| WhatsApp, Threema | peer to peer (Threema relays calls with unverified contacts) | through a server | new keys on every join or leave |

The SFrame standard (RFC 9605) defines exactly how to make call keys from MLS (§5.2). LiveKit uses its own frame format, which is fine since both ends of every call are our apps.

## What's different here

- **Every call goes through the media server, 1:1 calls too.**
  - Contacts never see each other's IP address, like Signal's "relay calls" setting always on.
  - Connection setup goes over LiveKit's own connection, not our mailboxes. Mailboxes refuse posts from a member who is behind on commits, which is fine for "ringing" but too slow for connection setup.
  - Ringing several devices is simple: the first device to answer joins the room.
  - There is one code path for 1:1 and group calls.
  - The cost is about 1.35 GB per hour of 1:1 video through the media VPS.
- **Keys come from MLS, so nothing has to be sent.** Every device in the chat works out the same call keys from the chat's MLS group. Element's lost keys can't happen.
- **LiveKit sees nothing personal.** Rooms and participants get random ids for each call, and names come from MLS. LiveKit sees addresses, timing and those ids.

## The design

### Call messages

Call messages are MLS application messages in the chat: `Call call = 22` in `Content.body`.

`Call { call_id (16 random bytes), kind, video, room (16 random bytes), participant_id }`, where kind is one of INVITE, ACCEPT, DECLINE, BUSY, END, JOIN, LEAVE or ANSWERED_ELSEWHERE.

- **1:1 calls:**
  - An INVITE rings every device of everyone else in the chat. It's sent with an urgent push (below).
  - The first ACCEPT wins, and the caller's core sends ANSWERED_ELSEWHERE so the other devices stop ringing.
  - Nobody answering within 45 s makes it a missed call.
- **Group calls:** an INVITE to the chat. Members JOIN or LEAVE as they like, and the call ends when the room is empty.
- **The timeline** shows "Missed call" and "Call, 4 min", like other events.
- **Where it lives:** the call state machine is in `crates/core/src/calls.rs`, in memory, like location sharing and typing.

### Media keys

For each chat epoch `e` while a call is on:

```
base = MLS-Exporter("messenger call media v1", call_id, 32)
key  = HKDF-Expand(base, "sender" || participant_id, 32)
```

- The app gives each key to LiveKit as `setKey(key, participant_id, e mod ring)`. LiveKit's own key ratcheting stays off.
- The previous epoch's keys are kept for 10 s, then erased. Keys only ever live in memory.
- **What changes the key:**
  - Removing someone from the chat starts a new epoch, so a new key.
  - Leaving the call but staying in the chat doesn't change it, since that person could rejoin anyway.
  - Later: an MLS group per call, as Wire and Discord do, would change keys whenever the call itself gains or loses someone.

### Server

- **`POST /v1/calls/token`, signed by the device key.** It returns a short-lived LiveKit token for `{room, participant_id}`, the media server's address and the ICE servers, rate-limited per account.
  - The server learns which account asked for which room id. Privacy Pass can hide that later.
- **Urgent wake for an INVITE:**
  - On iPhone and Mac: an APNs VoIP push.
  - On Android: Web Push with `Urgency: high` and a 30 s TTL.
  - It isn't held back by the 2 s spacing of ordinary pushes, and has its own hourly limit.

### Media VPS

- **What runs there:** LiveKit only, with host networking, from `infra/media/`. LiveKit's signalling (7880) goes through a Cloudflare Tunnel on that machine at `livekit.<domain>`.
- **Open ports:**

  | Port | For |
  |---|---|
  | UDP 7882 | media, one port for all calls |
  | TCP 7881 | media over TCP |
  | UDP 3478 | TURN |
  | TCP 443 | TURN over TLS, for networks that block UDP |

  SSH is limited to known addresses or reached through a tunnel.
- **DNS and TLS:** `turn.<domain>` isn't proxied by Cloudflare (grey cloud). Its certificate comes from Let's Encrypt by DNS challenge, since port 80 stays closed.
- **Logging and state:** no webhooks, recording or Redis. The machine keeps nothing, so if its address is attacked we rebuild it on a new one.
- **Size:** 2 vCPU for group video calls of 8–10 people.
- **Bandwidth:** about 0.5 TB a month for 50 people, inside a 4–8 TB allowance.

### Apps

The core holds call state and keys. LiveKit's native SDKs carry the media, so libwebrtc isn't linked twice and the core needs no WebRTC.

**Android**
- Telecom through `androidx.core:core-telecom` (`CallsManager`, `MANAGE_OWN_CALLS`).
- A `CallStyle` notification with a full-screen intent, after checking `canUseFullScreenIntent()`.
- The `phoneCall` foreground service type, then `microphone` and `camera` once the call is answered.
- A hint to set ntfy to instant delivery.

**iPhone**
- CallKit, with the SDK's own audio session setup turned off and audio started in `didActivate`.
- A free Apple ID gets no push at all, so calls ring only while the app is open.
- With a paid account: a VoIP push reported to CallKit straight away, with a generic caller filled in after decrypting.
- Later: Apple's notification-filtering entitlement, which lets the notification extension decrypt a call before it rings.

**Mac:** our own ringing window and a time-sensitive notification, because CallKit is unreliable on macOS.

**Size:** about 10–25 MB more. Android ships split per CPU type.

## Order of work

0. **A one-week trial before committing.** Run LiveKit on the media VPS and call between two phones on Jio and Airtel, encrypted with a fixed key. Measure:
   - CPU for an 8-person call (`lk load-test`);
   - delay;
   - TURN over TLS on 443 from a Wi-Fi that blocks UDP.
1. **Core:** the proto, `calls.rs`, keys, and the FFI.
2. **Server and infra:** the token endpoint, urgent push, `infra/media/`, and updates to DEPLOY, HOSTING and ARCHITECTURE ("What the server learns").
3. Android, then 4. iPhone, then 5. Mac.

## Checks

- **`cargo test`:**
  - two members get the same key in each epoch, and a removed member gets a different one;
  - the first of three devices to answer wins;
  - the ring times out;
  - the proto round-trips.
- **`messenger-cli`:** two CLI clients call each other through a local server and `livekit-server --dev`.
- **Encryption:** a participant without keys gets frames it can't decode, and real clients report the frame cryptor as `ok`.
- **On devices:**
  - Android rings with the app closed, through ntfy;
  - iPhone rings with the app open;
  - the Mac shows its ringing window;
  - a forced relay over 443 connects.
