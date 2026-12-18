# Calls: an outside review, cross-checked

Status: notes, 18 December 2026.

An outside review of the first calls design (`docs/CALLS.md` on this branch, 62d5914) is checked here against:
- the code on `main`;
- LiveKit's own source: `config-sample.yaml`, and `api/crypto/frame_crypto_transformer.cc` in `webrtc-sdk/webrtc` branch `m150_release`, which its current SDKs ship;
- the second calls design: `docs/CALLS.md` at **3141fee** on `claude/epic-carson-25oshh`.

**Build from 3141fee**, with the changes at the end.

## In short

- **The review's main point is right:** keys from the chat's MLS group would let chat members who never joined a call decrypt it. 3141fee already fixes this with an MLS group per call that holds only the devices in the call, and new keys on every join and leave.
- **Three of its points are wrong for this app:** sending Android pushes through FCM because "Web Push is for web apps", having the server check chat membership before handing out a call token, and a media-transport trait in the Rust core.
- **Five changes still apply to 3141fee:**
  - the separate media VPS;
  - LiveKit's ports set explicitly;
  - surviving a restart of the call server;
  - replayed frames;
  - a fuller test list.

## Point by point

| Review point | Verdict | Where 3141fee stands |
|---|---|---|
| Keys from the chat group let non-participants decrypt | **Right.** Applies to every group call, and to anyone added to the chat mid-call. | **Fixed:** an MLS group per call (`PURE_CIPHERTEXT`, so the server can't see who joins). |
| "Option B first": random sender keys sent over the chat's MLS group | **Not as described.** An MLS application message in the chat reaches every chat member, so each key would need a second layer of encryption to each participant, plus acknowledgements and retries, which is where Element loses keys. The call group reuses what the core already has: groups, mailboxes, one commit per epoch, and hidden groups like the linked-devices group. It is no slower to build here. | Uses the call group. Keep it. |
| Prove the LiveKit E2EE integration | **Right.** Reading the source settles the API; devices must still show it. | Source read: a key per participant, raw 256-bit keys through HKDF, AES-256-GCM, no sending in the clear without a key. Device tests are in the trial below. |
| Check "epoch mod ring" against the API | **Right.** The trailer holds the key index in one byte, and the ring holds up to 256 keys. | Ring of 16, `epoch mod 16`, and old slots overwritten after 5 s. Test a key switch mid-call without reconnecting. |
| Android should use FCM, since Web Push is for web apps | **The mechanism is wrong, the concern is real.** UnifiedPush's server side *is* Web Push (RFC 8030/8291/8292, in `crates/server/src/push/webpush.rs`), and the app has no Google services by design. But a public release can't require people to install ntfy: without a distributor, a phone can't ring while the app is closed. | UnifiedPush at high urgency. Fallbacks before a public release (**decided**, below). |
| "A free Apple ID gets no push": verify it | **Already a fact.** Personal teams can't use the Push Notifications capability, and ARCHITECTURE.md already says push needs the paid account. | Decision 3 in 3141fee. Add the review's ringing cases to the tests. |
| Set the UDP mux and TURN/TLS port explicitly | **Right.** LiveKit's TURN defaults to 5349, and the mux needs `udp_port` set with no port range. | Ports are named but not configured. See the config below. |
| Bandwidth and sizing are estimates | **Right.** 62d5914's 1.35 GB an hour for 1:1 video counted only traffic out; 3141fee's 3–4 GB counts both ways. Check which way the provider meters, and measure. | Measure in the trial. |
| "LiveKit sees nothing personal" is too strong | **Right** for 62d5914. | **Already precise:** IPs, timing, who's speaking, microphone and camera state, video layers. Add replays (below). |
| Call membership apart from chat membership | **Right.** | **Covered:** only chat members may join, removal from the chat removes them from the call, and devices that crash are removed after 30 s. Missing: people you've blocked in a group call. |
| Several devices answering at once | **Right.** | Mostly covered: the server lets one commit through per epoch. Say it for 1:1 calls too (change 4). |
| The token endpoint must check chat membership | **Wrong for this app.** The server deliberately doesn't know who is in which chat (ARCHITECTURE.md, "What the server learns"). | **Keep tickets:** opening a room is signed and limited, and joining takes the room's 32-byte ticket. Tokens last 10 minutes, can only send and receive, and rooms hold at most 16 people. Someone with a ticket but outside the call group gets only ciphertext and isn't shown. |
| One SFU with no failover | **Right.** | When the SFU restarts, the call ends. Change 3. |
| 4–7 weeks is optimistic for production | **Right.** | 16–22 days of building gets working calls. Hardening and device testing add weeks. |
| Replacing LiveKit later; a `CallTransport` trait in the core | **The principle is right, the place is wrong.** Media runs in LiveKit's Swift and Kotlin SDKs, not in the core. The seam is a small media-session interface in each app, implemented with LiveKit, and a core that stays transport-neutral. Replacing LiveKit then means writing that interface again on each platform. Say so plainly. | "The core and the keys stay as they are" is true but incomplete. Change 6. |
| The labels aren't RFC 9605's | **Right.** | Says so: keys derived the way RFC 9605 does for MLS, in LiveKit's frame format, not SFrame. No interop claimed. |

## Found in the cross-check

1. **Replayed frames.** LiveKit's decryption has no replay check: its only window is the key ratchet. A frame's IV is its stream's SSRC, its RTP timestamp, and a per-stream counter.
   - So a malicious SFU can't make new sound or pictures, but it can play back frames someone sent earlier under the same key: the same epoch, so up to an hour in 3141fee.
   - 3141fee's "it can't put sound or pictures into one" needs that qualifier.
   - Fixes, in order of cost:
     1. a shorter key lifetime, which narrows the window (decided: 10 minutes);
     2. a receiver-side check that each stream's IV timestamps only move forward, which needs a patch to LiveKit's WebRTC fork;
     3. listing it for the crypto review.
2. **IVs.** IVs don't repeat under a key, since each key belongs to one sender for one epoch of at most an hour, and the IV holds the SSRC and RTP timestamp. That reasoning, and the IV layout, belong in the design for the crypto review.
3. **3141fee's decision 2(b) is inaccurate.** It says Cloudflare's TURN keeps the VPS's address hidden. It doesn't: LiveKit sends each client its own ICE candidates, with the server's public IP, whichever TURN server the client uses. The way to keep the messaging VPS hidden is a separate media VPS, which the user has already chosen.

## LiveKit settings for the media VPS (2 vCPU)

```yaml
rtc:
  udp_port: 7882-7883     # UDP mux, one port per vCPU; leave port_range_start/end unset
  tcp_port: 7881
  use_external_ip: true
turn:
  enabled: true
  domain: turn.<domain>   # DNS only (grey cloud); certificate by DNS-01
  tls_port: 443           # LiveKit's default is 5349
  udp_port: 3478
  external_tls: false     # LiveKit terminates TLS itself
  cert_file: /certs/turn.crt
  key_file: /certs/turn.key
room:
  max_participants: 16    # also set per room when messenger-server creates it
  departure_timeout: 60
```

**Firewall:** UDP 7882–7883, TCP 7881, UDP 3478 and TCP 443 are open; SSH is restricted; everything else is closed. Signalling (7880) goes out through a Cloudflare Tunnel on the media VPS. messenger-server reaches LiveKit's API through that tunnel, with the API key and secret in both machines' `.env`.

## The one-week trial

| Test | Passes when |
|---|---|
| Encryption | A LiveKit participant with the ticket but no keys gets only frames it can't decode. Real clients report every track encrypted. |
| Call isolation | A chat member outside the call group, holding the chat's full MLS state, derives none of the call's keys. (This is a Rust end-to-end test.) |
| Joins and leaves mid-call | Nobody reconnects, there's no gap longer than about 1 s, and the leaver can't decrypt after the switch. |
| UDP blocked | A call connects over TURN/TLS on 443. |
| Capacity | 8 people on 2 vCPU with acceptable sound and video. Record CPU, memory, loss and traffic both ways, then 10 and 16 people with simulated loss and latency. |
| Network change | Wi-Fi to mobile data mid-call keeps the call. |
| SFU restart | The call moves to a new room within seconds (once change 3 is in). |
| Ringing | The app killed, in the background, the phone locked, Focus on; several devices; answered elsewhere; network lost while ringing; a ring after the caller hung up. |

## Changes for 3141fee

1. **Separate media VPS (the user's decision).** LiveKit runs alone on its own VPS with the settings above, not beside messenger-server. Rewrite decision 2 to match, and correct 2(b).
2. **Replayed frames.** Qualify the SFU claim; change keys every 10 minutes (decided, below); list the receiver-side check for later.
3. **Survive an SFU restart or a change of IP.** Keep the call group and its keys. The member with the lowest index opens a new room and posts a `CallMoved` with the room and ticket in the call group, and everyone reconnects. A restart then costs seconds instead of the call, and the media VPS can be rebuilt on a new address in the middle of an attack.
4. **Two devices answering a 1:1 call at once.** Only one removal commit is accepted; the other device finds itself removed and shows "Answered on your other device".
5. **Blocked people in group calls.** The blocker's app neither subscribes to nor shows their tracks, and says someone they blocked is in the call.
6. **Replacing LiveKit.** Name the media-session interface in each app, and say what replacing LiveKit would cost.
7. **Tests.** Add the trial's tests and the review's ringing cases; check timings across the provider's metering; leave time for hardening in the estimates.

## Decided (18 December 2026)

1. **Android ringing: fallbacks before a public release.**
   - Calls are built on UnifiedPush at high urgency, for testers.
   - Before a public release, add FCM on phones with Google Play services, and Messenger's own background connection on phones with neither. That connection is a foreground service holding the server's long poll.
   - The ring path is built so the server can ring through any of these: each push target gains a kind.
2. **Key lifetime: 10 minutes.** Keys change every 10 minutes as well as on every join and leave, so a replay can only reuse frames from the last 10 minutes. This replaces 3141fee's hourly empty commit.
