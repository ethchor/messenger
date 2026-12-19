# Calls: the trial

Status: **ready to run** (18 December 2026). The week on the media machine that comes before building calls ([CALLS.md](CALLS.md), "The trial"). Everything it uses is in `infra/media/`.

The machine is set up: `livekit-media`, an `e2-standard-2` in Delhi (asia-south2-a) at **34.131.86.80**, in the server's Google Cloud project, since 18 December. `https://livekit.qwantarc.com` answers through its own tunnel, and `turn.qwantarc.com` serves TURN with a Let's Encrypt certificate. The tests come next; to make tokens, log in as in step 3 and run step 5 there.

## What it settles

- Calls connect from Jio, Airtel and college Wi-Fi, with a delay people don't notice.
- Where UDP is blocked, calls still connect through TURN over TLS on port 443.
- 2 vCPU carry an 8-person video call, and we know how 10 and 16 go.
- The design's encryption works in LiveKit: a key per participant, 256-bit, through HKDF, in a ring of 16. Switching keys mid-call interrupts nothing, and someone without the keys gets nothing they can decode.
- What a call costs in traffic, measured rather than estimated.

## What's in `infra/media/`

| File | What it does |
|---|---|
| `gcloud.sh` | Makes the machine on Google Cloud: a fixed address, firewall rules for LiveKit's ports (and SSH only through Google's Identity-Aware Proxy), and an Ubuntu 24.04 VM, `e2-standard-2` in Delhi unless told otherwise. The VM gets this folder in its metadata and unpacks it to `/opt/messenger-media` on first boot. |
| `setup.sh` | Runs on the machine: Docker, the machine's own firewall, security updates, `.env`, TURN's certificate, LiveKit's settings, then starts LiveKit and the tunnel. Safe to run again. |
| `docker-compose.yml`, `livekit.yaml.in` | LiveKit 1.14.1 with the design's settings, and the Cloudflare Tunnel for its signalling. |
| `renew-cert.sh` | Gets and renews TURN's certificate by DNS challenge, so port 80 stays closed. Runs daily from cron. |
| `token.py` | Makes a token for one person in one room, and prints links for LiveKit Meet and the trial page. |
| `trial/index.html` | The trial page: joins a room with the design's encryption, and shows what each participant decodes. |
| `trial/check.mjs` | Runs the trial page against a LiveKit on your own computer, with Chromium's fake camera, and checks the encryption automatically. |

## What you need

- **Google Cloud:** the project messenger-server runs in, and `gcloud` signed in to it. Cloud Shell has that already; so does your computer, if `gcloud` works there. The repository has to be there too: in Cloud Shell, clone it with git, signing in with a GitHub token, since it's private.
- **Cloudflare**, where the domain's DNS is:
  - a new tunnel for the media machine (Zero Trust → Networks → Tunnels → Create), with the public hostname `livekit.<domain>` and the service `http://localhost:7880`; keep its token;
  - an API token from the template "Edit zone DNS" for the domain (My Profile → API Tokens), for TURN's certificate.
- **Phones:** at least two, one on Jio and one on Airtel, plus a laptop with Chrome.
- **For the capacity test:** the LiveKit CLI, `lk` 2.20.2, on a machine other than the media machine with a fast connection. A second, temporary VM in the same region works best.

**Cost.** An `e2-standard-2` VM, a fixed address, and traffic out of Google's network, which Google bills by the GB, unlike most VPS plans with a monthly allowance. Google's [network pricing](https://cloud.google.com/vpc/network-pricing) page has the current rate for Delhi (Premium Tier). A week of test calls costs little; the traffic test below says what calls would cost for real, and so whether they stay on Google Cloud. On a free trial the credit pays for all of it, but when the trial ends Google stops everything on the account unless it has been upgraded ([HOSTING.md](HOSTING.md)).

## Setting it up

1. **Make the machine**, from the repository, where `gcloud` is signed in:
   ```bash
   PROJECT=<project id> infra/media/gcloud.sh
   ```
   It prints the machine's address.
2. **DNS:** in Cloudflare, an A record `turn.<domain>` → that address, **DNS only** (grey cloud). TURN can't work through Cloudflare's proxy.
3. **Log in to the machine,** from Cloud Shell or wherever `gcloud` is signed in. SSH goes only through Google's Identity-Aware Proxy:
   ```bash
   gcloud compute ssh livekit-media --zone asia-south2-a --project <project id> --tunnel-through-iap
   ```
4. **On the machine, run the setup.** It asks for TURN's name, an email for Let's Encrypt, the tunnel's token and the Cloudflare API token:
   ```bash
   sudo /opt/messenger-media/setup.sh
   ```
   It ends with "LiveKit answers on port 7880". From your computer, `curl https://livekit.<domain>` should print `OK`.
5. **Tokens,** one per person and device, made on the machine (it has the API secret):
   ```bash
   sudo python3 /opt/messenger-media/token.py --identity alice --url wss://livekit.<domain> --passphrase '<a passphrase for this trial>'
   ```
   It prints the token, a **LiveKit Meet** link for phones (LiveKit's own web app, pointed at our server, encrypting with the passphrase) and a **trial page** link for the laptop. Send each person their own link.

## The tests

Write each result in the table at the end.

### 1. Encryption, as designed (laptop)

The trial page needs `localhost` for the camera, so it runs on a computer, not on a phone.
1. On your computer, from the repository: `python3 -m http.server 8000 --directory infra/media/trial`
2. Make four tokens (alice, bob, eve, carol) and open each one's trial page link in its own Chrome window. Choose **Everyone's keys** for alice and bob, **No keys** for eve, and **Only everyone's first key** for carol. Click **Join** in each.
3. Alice and bob see and hear each other. Eve sees black tiles, and her status shows `framesDecoded: 0` for everyone. Carol sees both.
4. Click **Next key** in alice's window. Bob still sees her without a pause, but carol's picture of alice freezes and her `framesDecoded` for alice stops rising: the key really changed.

**Passes when** all four behave as described. The same checks run automatically against a LiveKit on your own computer, with no media machine: `LIVEKIT_SERVER=/path/to/livekit-server node infra/media/trial/check.mjs` (with Node and Playwright installed).

### 2. Mobile networks (phones)

Two phones with Wi-Fi off, one on Jio and one on Airtel, each opening its own LiveKit Meet link. Talk with video for 5 minutes, then again from college Wi-Fi.

**Passes when** the call connects in a few seconds, video doesn't freeze, and there's no echo. Clap once and count how long until the other phone hears it: well under half a second is good. Note the connection-quality bars Meet shows.

### 3. UDP blocked

On a network that blocks UDP (often college or office Wi-Fi), or on a Linux laptop with UDP blocked for the test:
```bash
sudo iptables -I OUTPUT -p udp ! --dport 53 -j REJECT
```
Join with a trial page or Meet link in Chrome, and open `chrome://webrtc-internals`. Afterwards, unblock UDP:
```bash
sudo iptables -D OUTPUT -p udp ! --dport 53 -j REJECT
```

**Passes when** the call connects and the selected candidate pair is a relay over TLS on 443. If TURN connects but no media flows, check that the firewall rules for UDP 30000–40000 from the machine's own address exist (`gcloud.sh` and `setup.sh` add them).

### 4. Capacity

From the second machine, not the media machine:
```bash
lk perf load-test --url wss://livekit.<domain> --api-key <key> --api-secret <secret> --room load --video-publishers 8 --subscribers 8 --duration 5m
```
The key and secret are in `/opt/messenger-media/.env`. Meanwhile, on the media machine, watch `docker stats` and `top`. Then repeat with 10 and 16 publishers. Then repeat 8 with loss and delay added on the second machine:
```bash
sudo tc qdisc add dev ens4 root netem loss 3% delay 80ms
```
Remove it after:
```bash
sudo tc qdisc del dev ens4 root
```

**Passes when** 8 people run with the CPU below about 70% and no loss the server causes. Record the CPU, memory and bitrates for 8, 10 and 16.

### 5. Network change

During a Meet call on a phone, turn Wi-Fi off so the phone moves to mobile data, then back on.

**Passes when** the call carries on within a few seconds each time, without rejoining.

### 6. Traffic

On the media machine, read the counters before and after a 10-minute 1:1 video call with nothing else going on:
```bash
ip -s link show ens4
```

**Record** GB in and GB out per hour of call. Outbound is what Google bills.

## Results

| Test | Date | Network or size | Result | Numbers | Notes |
|---|---|---|---|---|---|
| 1. Encryption | | laptop | | | |
| 2. Jio ↔ Airtel | | | | delay: | |
| 2. College Wi-Fi | | | | delay: | |
| 3. UDP blocked | | | | | |
| 4. Capacity, 8 | | 2 vCPU | | CPU: memory: | |
| 4. Capacity, 10 | | | | | |
| 4. Capacity, 16 | | | | | |
| 4. 8 with loss | | 3% loss, 80 ms | | | |
| 5. Network change | | | | | |
| 6. Traffic | | 1:1 video | | GB/h in: out: | |

## Afterwards

- **If it passes,** the machine stays: step 1 of building calls (CALLS.md, "Building it, in order") points messenger-server at it.
- **If TURN over 443 fails,** Cloudflare's TURN is the fallback (CALLS.md, decision 2).
- **To stop paying for it,** delete the VM and the address, then the firewall rules:
  ```bash
  gcloud compute instances delete livekit-media --zone asia-south2-a --project <project id>
  ```
  ```bash
  gcloud compute addresses delete livekit-media --region asia-south2 --project <project id>
  ```
  ```bash
  gcloud compute firewall-rules delete livekit-media-media livekit-media-turn-relay livekit-media-ssh-iap livekit-media-ssh-deny --project <project id>
  ```
