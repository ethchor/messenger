# Deploy and test

How to run the server where your devices can reach it, and how to get Messenger onto Android phones, Macs and iPhones. An iPhone needs only a free Apple ID.

## 1. The server

Every device talks to one server. An account belongs to the server it signed up on, so settle on the address before your partner and friends sign up.

| Where the server runs | Good for | Server address in the apps |
|---|---|---|
| Your Mac, same Wi‑Fi | trying it out at home | `http://<your Mac's IP>:8080` |
| Your Mac, over [Tailscale](https://tailscale.com) | phones anywhere, nothing public | `http://<your Mac's Tailscale name>:8080` |
| A small VPS with Docker | everyday use | `https://chat.example.com` |

Messages are end-to-end encrypted in every case. Plain `http` is fine on your own network or a tailnet; on the open internet, use https so the network can't see usernames and timing.

### On your Mac

```sh
cargo run --release -p messenger-server -- --listen 0.0.0.0:8080
cargo run --release -p messenger-server -- invite --count 2    # in another terminal, from the same folder
```

- People sign up with an invite code. The second command prints codes for the first people; once someone has signed up, they can make more in the app, under Settings. Each code works once, for a week. To let anyone on your network sign up without one, start the server with `--sign-up open`.
- The server keeps its data in `messenger-server.db`, in the folder you start it from.
- Your Mac's address on the Wi‑Fi: `ipconfig getifaddr en0`. If macOS asks whether `messenger-server` may accept incoming connections, allow it.
- The Android emulator reaches your Mac at `http://10.0.2.2:8080`, and the iPhone simulator at `http://localhost:8080`.
- With Tailscale on the Mac and the phones, use the Mac's name from the Tailscale menu (or its `100.x.y.z` address). It works away from home too, and Tailscale encrypts the traffic.

### On a VPS

[HOSTING.md](HOSTING.md) compares where to run it; the plan is a small Indian VPS behind a Cloudflare Tunnel, with the files in Cloudflare R2. The server can be reached two ways, set by `COMPOSE_PROFILES` in `infra/.env`: `tunnel` (a Cloudflare Tunnel; no ports open, Cloudflare handles HTTPS) or `caddy` (Caddy on ports 80 and 443 with its own certificate).

**What to have ready:**

- **A VPS:** 1 vCPU and 1–2 GB of RAM is plenty for a circle of friends (Hetzner, DigitalOcean, Vultr…), with Ubuntu 24.04 and SSH access as root.
- **A domain name:** such as `chat.example.com`. Settle on it before anyone signs up: accounts belong to the server's address. With the tunnel, its DNS is on Cloudflare and points at the tunnel; with Caddy, an `A` record (and `AAAA` for IPv6) points at the VPS.
- **With the tunnel:** a tunnel made in Cloudflare (Zero Trust → Networks → Tunnels → Create, type Cloudflared), its public hostname set to your hostname with the service `http://server:8080`, and its token. The setup script asks for the token.
- **A contact address:** for push services (`mailto:you@example.com`).
- **To pull the published image:** while the repository is private, a GitHub token that can read packages (classic token, `read:packages`). Without one the VPS builds the image itself, which takes a while.
- **Recommended, for files and backups:** a Cloudflare R2 bucket for the files and another for backups, each with an API token (R2 → Manage API tokens), and an age key made on your own computer (`age-keygen -o messenger-backup.key`). See [HOSTING.md](HOSTING.md#files-in-the-volume-or-in-a-bucket).
- **Optional, for notifications on iPhone and Mac:** an APNs key (`AuthKey_KEYID.p8`), its key id and your team id, from a paid Apple developer account.

**Set it up:** on the VPS, as root:

```sh
git clone https://github.com/ethchor/messenger.git /opt/messenger
cd /opt/messenger
echo "$GITHUB_TOKEN" | docker login ghcr.io -u ethchor --password-stdin   # optional, see above
infra/setup-vps.sh
```

The script installs Docker, opens only SSH (and HTTP and HTTPS for Caddy), turns on security updates, asks for the hostname and push contact and writes them to `infra/.env` (from `infra/.env.example`), starts the server behind the tunnel or Caddy, and schedules a nightly backup. In the apps, use `https://<your hostname>` as the server.

- **The first invite codes:** people sign up with an invite code, so make one for each of the first people (after that, anyone signed up can make more in the app):

  ```sh
  docker compose -f infra/docker-compose.yml exec server messenger-server --db /data/server.db invite --count 3
  ```

  `MESSENGER_SIGN_UP=open` in `infra/.env` lets anyone who finds the server sign up instead.
- **Settings:** in `infra/.env`: retention, file size and daily upload limits, the bucket for files (`MESSENGER_S3_*`), backups (`BACKUP_*`), and the APNs key (copy the `.p8` into `infra/secrets/` and uncomment the four `MESSENGER_APNS_*` lines), and the media server for calls (`MESSENGER_LIVEKIT_*`; without it the apps show no call buttons). After a change: `docker compose -f infra/docker-compose.yml up -d`.
- **For people you don't know** (an app store asks for all of this): set `MESSENGER_OPERATOR`, `MESSENGER_CONTACT` and `MESSENGER_HOSTING` in `infra/.env`, and the server has three pages of its own: `/privacy`, `/terms`, and `/delete-account`, where someone without the app closes their account with their recovery key. The apps then link to the first two, at sign-up and under You. Read the texts first (`crates/server/src/pages/`): they speak in your name, and what you say about where the data is has to be true. `MESSENGER_REPORTS_TO` is the username that gets people's reports, as ordinary encrypted chats, and turns on **Report** in the apps; whoever has that account has to look at them, as the terms promise.
- **The website:** `site/` is Qchat's own, and `node site/build.mjs` makes it in `site/dist` (`--preview` also puts all of it in one file). The server's image has it in `/site`; `MESSENGER_SITE=/site` in `infra/.env` shows it at the front page, next to the three pages above, which stay as they are. Its privacy policy, terms and account page are made from the same texts as the server's, but with the name, address and hosting that `site/build.mjs` says: change both. Pictures come only from archives that mark them as public domain, each with its source in `site/credits.json`.
- **Asking people to update:** `MESSENGER_ANDROID_LATEST` in `infra/.env` is the newest version people can get: older apps show a card over the chats, which can be closed until the next version. `MESSENGER_ANDROID_OLDEST` is the oldest that may still be used: older ones show only that they have to be updated, also offline, until they are or the setting is lowered. Messages still arrive meanwhile. The same goes for `MESSENGER_IPHONE_…` and `MESSENGER_MAC_…`.
  - Set them only once the new version can really be downloaded: Google's review can take days. `OLDEST` can't be above `LATEST`, and the server won't start if it is.
  - The numbers are the build's own: on Android the version code (Play Console shows it, and it goes up with each build by itself), on iPhone and Mac `CURRENT_PROJECT_VERSION` in Xcode, which you raise by one before each version you give people.
  - On Android the button opens Google Play. The iPhone and Mac apps aren't in a store, so they say to ask whoever gave them the app.
  - Apps from before this check (Apple build 1, Android up to 499641) don't know of it and never ask.
- **Closing an account** that breaks the terms, or for someone who lost their recovery key: `docker compose -f infra/docker-compose.yml exec server messenger-server --db /data/server.db remove <username>` says what would go, and does it with `--yes`. It can't be undone.
- **Updates:** CI publishes `ghcr.io/ethchor/messenger-server:latest` from `main`, and a tagged image for each `v*` tag. To update: `cd /opt/messenger && git pull && docker compose -f infra/docker-compose.yml pull && docker compose -f infra/docker-compose.yml up -d`. To pin a version, set `SERVER_IMAGE=ghcr.io/ethchor/messenger-server:v0.1.1` in `infra/.env`. If you copy the database first, call the copy `/data/before-<something>.db`: the nightly backup deletes it after 30 days, as the privacy policy says.
- **Backups:** `infra/backup.sh` runs nightly: a consistent copy of the database (SQLite's online backup, so the server keeps running), plus the files if they're kept on the VPS, encrypted to your age key and uploaded to the backup bucket when those are set in `infra/.env`. The last 14 stay in `infra/backups/`, for 30 days at most. [HOSTING.md](HOSTING.md#backups) has what to keep safe and how to restore.
- **Logs:** `docker compose -f infra/docker-compose.yml logs -f server`. Caddy keeps no access logs, so no IP addresses or paths are written down.

## 2. Android

### Get an APK

- **From GitHub:** Actions → **Release builds** → **Run workflow**. When it's done, download `android-apk` from the run's page (`android-bundle` is for [Google Play](#google-play)). Pushing a tag like `v0.1.1` also makes a draft release with the APK and the Mac disk image attached.
- **Build it yourself** (Android Studio installs the SDK; you also need the NDK and [Rust](https://rustup.rs)):

  ```sh
  cd android && ./gradlew :app:assembleRelease
  # → android/app/build/outputs/apk/release/app-release.apk
  ```

### Install it

- **With a cable:** turn on Developer options and USB debugging on the phone, then `adb install -r Messenger.apk`.
- **Without one:** get the APK onto the phone any way you like, open it, and allow installing apps from wherever you opened it. If Play Protect warns about an unknown app, choose to install anyway.

### Your own signing key (do this once)

Android installs an update only if it's signed with the same key as the app already there. Without your own key, every build from GitHub gets a new throwaway key, so each update means uninstalling first, and that erases the messages on the phone.

```sh
keytool -genkeypair -v -keystore messenger-release.jks -alias messenger \
  -keyalg RSA -keysize 4096 -validity 10000
```

Keep the `.jks` file and its passwords somewhere safe, like your password manager. If you lose them, every phone has to uninstall and reinstall.

For builds on your Mac, create `android/keystore.properties` (git ignores it):

```properties
storeFile=/Users/you/keys/messenger-release.jks
storePassword=…
keyAlias=messenger
keyPassword=…
```

For builds on GitHub, add the same as secrets:

```sh
base64 -i messenger-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_STORE_PASSWORD
gh secret set ANDROID_KEY_ALIAS --body messenger
gh secret set ANDROID_KEY_PASSWORD
```

Android Studio signs what it runs on the emulator with your Mac's debug key, so uninstall that copy before installing a release APK on the same device.

### Google Play

The app is **Qchat** there, with the package name `com.qwantarc.messenger`.

- **What to upload:** `android-bundle` from the **Release builds** run (an `.aab`; Google makes each phone's APK from it). Build it from `main`. Its version is the hour it was built in, so two uploads need an hour between them.
- **The signing key:** Google signs what it hands out. Give it our own key (above) before the first release, under the release's **Change signing key**. With a key Google makes, nobody who got the app from us by hand could update from Play: they'd have to uninstall, which erases their messages.
- **Internal testing** is open to a new account at once: up to 100 people, listed by the Google account on their phone, who join through a link. Google doesn't review it first.
- **Closed testing** comes next, and a personal account needs it: 12 people for 14 days in a row before the app can be public or have an open beta. Google reviews it, and asks for these first:
  - a privacy policy, and a page to delete an account on, both on the web: the server's own `/privacy` and `/delete-account`
  - an account its reviewers can sign in with: a username and its recovery key work again and again, so make two that have a chat with each other
  - terms people accept before they write, and ways to report and to block someone in the app: they're there once the server has its settings (above)
  - a short video each of a call and of sharing a location, for the two services that go on in the background
  - its forms on data safety, age rating and audience, an icon, a banner and at least two screenshots
- **Photos** come from Android's own picker. Google allows an app to read them all (`READ_MEDIA_*`) only if it can't do without, which isn't so here.
- **After the 14 days** Google asks what the testers did and what they said, so they have to really use it.

### Notifications

Say yes when Messenger asks; they come through Google Play services, and Settings → Notifications says **Instant**. On a phone without those, or to do without Google, install [ntfy](https://ntfy.sh) from F-Droid or its website, then choose it there under **Delivery**.

## 3. Mac

### Get a disk image

```sh
scripts/make-dmg.sh
# → build/Messenger-0.1.0.dmg, for Apple silicon and Intel
```

Or download `mac-dmg` from the **Release builds** workflow on GitHub.

### Install it

Open the disk image and drag Messenger onto Applications.

- A copy you built on this Mac opens normally.
- A downloaded copy isn't notarized (that takes a paid Apple developer account), so macOS won't open it at first. Try to open it once, then go to System Settings → Privacy & Security, scroll down and click **Open Anyway**.
- Without a team, each new build is signed differently, so macOS asks for location and notification access again. To stop that, sign with your team: set `MESSENGER_MAC_SIGN_IDENTITY = Apple Development` in your `Signing.local.xcconfig` (see step 2 of the iPhone setup).

### Claude Desktop's extension

```sh
scripts/make-mcpb.sh
# → build/Messenger-for-Claude-0.1.0.mcpb, for Apple silicon and Intel
```

Or download `claude-extension` from the **Release builds** workflow. It lets Claude into the chats someone picks for it: [CONNECT-CLAUDE.md](CONNECT-CLAUDE.md). It isn't signed with an Apple developer account either, so macOS asks about its Keychain item again after each new version. With the paid account, `SIGN_AS="Developer ID Application: …" scripts/make-mcpb.sh` signs it.

## 4. iPhone with a free Apple ID

You need a Mac with Xcode and your Apple ID, and the iPhone on the same Wi‑Fi (or a cable). No paid developer account. These steps follow Xcode 27; older versions call Device Hub "Devices and Simulators".

1. **Add your Apple ID to Xcode.** Xcode → Settings → Apple Accounts → **+**. A team called "*Your Name* (Personal Team)" appears.

2. **Set your team and an app id of your own.** Copy the example settings (git ignores the copy):

   ```sh
   cp apple/Config/Signing.local.xcconfig.example apple/Config/Signing.local.xcconfig
   ```

   In the copy, set `MESSENGER_BUNDLE_ID` to something only you use, like `com.yourname.messenger`; a free team can't register an id another team already has. Set `DEVELOPMENT_TEAM` to your team's 10-character ID. To find it, make a certificate once (Xcode → Settings → Apple Accounts → your Apple ID → **Manage Certificates…** → **+** → Apple Development), then run:

   ```sh
   security find-certificate -c "Apple Development" -p | openssl x509 -noout -subject
   ```

   The ID is the `OU=` value. Close and reopen the project so Xcode reads the file.

   You can pick the team from the Team menu under Signing & Capabilities instead, for both the Messenger and NotificationService targets; Xcode then saves it in the project file, so keep that change out of your commits. Either way, set the bundle id only in `Signing.local.xcconfig`, not in Xcode's Set Up Signing sheet: the notification extension's id is built from it.

3. **Pair the iPhone.** In Xcode, open the run destination menu → **Manage Devices…**, which opens Device Hub.
   - On iOS 27 or later: click **+** → **Pair Nearby Device…** and follow the steps.
   - Otherwise, connect a cable, tap **Trust** on the iPhone, select it in Device Hub, and click **Pair**.

   If the iPhone asks for Developer Mode: Settings → Privacy & Security → Developer Mode → on. It restarts and asks you to confirm. Once paired, the iPhone runs apps from Xcode over Wi‑Fi, without the cable.

4. **Run it.** Choose your iPhone as the run destination and press ▶. The first build takes a few minutes while the Rust core compiles for iOS.

5. **Trust your certificate on the phone.** The first launch stops with "Untrusted Developer". On the iPhone: Settings → General → VPN & Device Management → your Apple ID → **Trust**. Press ▶ again.

6. **Sign up against your server.** Enter your server address (from section 1) and an invite code on the sign-up screen, and allow local network access when asked.

Your partner's or a friend's iPhone works the same way: pair it with your Mac and press ▶. It's signed with your Apple ID.

**What a free Apple ID can't do:**

- **The app stops opening after 7 days.** Press ▶ in Xcode again to renew it. Your account and messages stay, as long as the bundle id doesn't change.
- **At most 3 apps** from free teams on one phone, and **10 new app ids a week**.
- **No Apple push.** Notifications come while Messenger is open or sharing its location, and when iOS lets it refresh in the background, which it does on its own schedule. The Mac app shows notifications whenever it's running.

A paid Apple developer account removes all three, and adds TestFlight for sending builds to friends.

## 5. A first test

1. Start the server, make two invite codes (`messenger-server invite --count 2`), and sign up on two devices with them, with different usernames. Write each recovery key down.
2. Start a chat by username and send a few messages both ways.
3. Open the chat's info and compare safety numbers in person.
4. Put one app in the background, then send it a message from the other one. A notification should appear.

## 6. When something's off

| You see | Try |
|---|---|
| "Offline. Retrying…" | Check the server address, that the server is running, and that the phone is on the same network or tailnet. On a Mac server, allow incoming connections in System Settings → Network → Firewall. |
| Xcode: "Failed to register bundle identifier" | Another team has that id. Pick a different `MESSENGER_BUNDLE_ID`. |
| iPhone: "Untrusted Developer" | Step 5 of the iPhone setup. |
| iPhone: the app won't open after a week | The free 7-day signature ran out. Press ▶ in Xcode again. |
| Android: "App not installed" when updating | The new APK is signed with a different key. Set up your own key (section 2), or uninstall the old copy first. |
| Mac: "Apple could not verify Messenger" | System Settings → Privacy & Security → **Open Anyway**. |
