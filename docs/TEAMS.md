# Teams and spaces: design

Status: **proposed** (18 December 2026). Nothing here is built yet. It takes in three of the smaller ideas in [HANDOFF.md](HANDOFF.md): message search, @mentions, and disappearing-message timers for groups.

## What you get

- **@mentions**, and a choice for each group: hear about every message, or only about mentions of you and replies to you.
- **Big groups that stay quiet:** a message wakes only the people it's for.
- **Names, job titles, local time and a status** ("On leave until 3 Jan") on profiles, with a separate profile for work.
- **Pinned messages, polls, formatting, links you can tap, and search** across every chat on the device.
- **Saved messages and reminders.**
- **Groups that can be run:** admins, announcement channels, invite links and QR codes with approval, and messages that disappear after a set time.
- **Spaces** for a team: a directory of people, open and private channels, groups such as `@design` to mention, Personal and Work kept apart with working hours, and one step to take someone out of everything when they leave.
- **Bots** that post from CI and monitoring, and answer when someone @mentions them, as @Claude does in Slack. They run on the team's own machine and say where what they're asked goes.
- **Claude, as in Slack:** @claude in the chats that add it, a 1:1 chat with Claude, and a connector so Claude Code, Claude Desktop and claude.ai can read and send your messages, listed in Claude's connector directory.

All of it is opt-in where that makes sense. What concerns a whole chat is a setting of that chat; what's personal stays on your devices. The server learns very little that's new.

## How it works today

- Anyone in a group can add, remove and rename; there are no admins.
- A profile is a drawing or a photo, and people show as their usernames.
- Mute (8 hours, a week, always) is the only say over notifications. It's applied on the device, after decrypting.
- A text message names the wake token of every device in the chat, at most 100 (`MAX_WAKE_TOKENS`), cut in account-id order. About 50 people with a phone and a Mac each reach that, and past it the same people miss every push. A reply in a group thread already wakes only its followers (`wake_tokens_for_message`).
- Search finds chats by name. Messages are drawn as plain text, so links can't be tapped.
- Vanish mode is for 1:1 chats only.
- Someone added to a group can't read what came before. Profiles and wake tokens are shared again for them; nothing else is.

## The design

### Where settings live

| Place | Who changes it | Holds today | Gains |
|---|---|---|---|
| `GroupMeta`, the group context extension every member agrees on | anyone in the chat, by a commit (as the chat's rules allow) | kind, title, colour, the chat it replaces | nothing (see below) |
| **`ChatRules`**, a new group context extension | the chat's admins, by a commit, or anyone while it has none | – | admins; who may add, edit and post, and add bots; quiet; the timer; pins; a description; the invite link; the space |
| `ChatPrefs`, synced over your own devices' group | you alone, for one chat | pin, archive, mute, lock | the notification level; the space you file it under |
| **A space group**, new, never shown as a chat | the space's admins | – | the channel list, user groups, who may make channels |

Older apps rebuild `GroupMeta` from the fields they know (a rename does), so they'd wipe anything new in it. New chat-wide state goes in `ChatRules` instead, which no older app can share a chat with (see Chat rules).

Choices that cover all your chats (keywords, saved messages, working hours, your profiles) sync between your devices like `ChatPrefs`, over `DeviceSync`.

### Mentions

```proto
message Text {
  …
  // Who this message mentions, in the order they appear in the text.
  repeated Mention mentions = 7;
}

message Mention {
  bytes account_id = 1;   // empty for @everyone or a user group
  bool everyone = 2;
  string user_group = 3;  // a space's group: "design" for @design
  // Where "@name" sits in the text, in UTF-8 bytes.
  uint32 start = 4;
  uint32 length = 5;
}
```

- Typing `@` lists the chat's members by name and username, and a space's user groups. The text keeps "@maya", which is what older apps show.
- The core keeps who each message mentions and hands the apps the ranges to highlight. A mention of you puts an @ on the chat's row, and the Chats list gets a Mentions filter.
- `Edit` gains the same field. A mention added by an edit is highlighted but doesn't notify.
- `@everyone` is open to everyone or to admins only, as the chat's rules say. A user group mentions those of its members who are in the chat.
- 1:1 chats have no mentions.

### Notification levels

`ChatPrefs` gains a level for each group: **All**, as now, or **Mentions and replies**: mentions of you, `@everyone`, replies to your messages, and replies in threads you follow. Mute stays as it is and silences everything, mentions included. A 1:1 chat stays all or muted.

- `take_notifications` checks the level where it checks mute. With the app closed on an iPhone, both wait for the notification extension to read the database.
- A group at Mentions and replies adds to the app's badge only for those.
- **Keywords** are words that count as a mention of you, such as your first name. Only your devices know them, so in a quiet chat (below) they can't wake you; they notify when your device next syncs.

### Quiet chats, and the wake cap

A **quiet** chat (a rule in `ChatRules`) wakes only the people each message is for: those it mentions, the author of the message it replies to, and the followers of its thread. `@everyone` wakes everyone. The rest get it at their next sync: when they open the app, or when the phone syncs in the background. This extends `wake_tokens_for_message`, which already does it for thread replies.

- The server's cap goes from 100 wake tokens a post to 500, and `GET /v1/server` says what it is, so apps send as many as their server takes. Pushes to each device stay limited (one every 2 s, 300 an hour).
- Mentioned people's devices go first in the list, so a cut never drops them.
- Channels in a space start quiet. Other groups don't.

### Profiles for work

```proto
message Profile {
  …
  string name = 4;        // "Maya Rao"; empty shows the username
  string title = 5;       // "Designer"
  string time_zone = 6;   // IANA, "Asia/Kolkata"; empty unless turned on
  Status status = 7;
  string sends_to = 8;    // bots only (see Bots)
}

message Status {
  string emoji = 1;
  string text = 2;        // "On leave"
  uint64 until_ms = 3;    // 0: until cleared
}
```

- Every field is optional. The time zone stays off until you turn it on, since it says roughly where you are.
- Writing to someone shows their status and local time above the composer: "Maya is away until 3 Jan · 11:40 pm for her".
- A status goes out like any profile change: to every chat, replacing a profile message that hasn't gone yet.
- **A work profile for each space.** You keep a personal profile and one per space. Each chat already gets its own `Profile` message, so chats in a space get that space's profile and the rest get your personal one. Coworkers see your full name, title and work photo; friends keep your nickname.
- So receivers keep the newest profile **for each account in each chat**, where today they keep one per account. A chat shows what was sent to it, a space's directory what was sent to the space group, and anywhere else the newest one from a chat outside any space.

### Pins, polls, formatting and links

- **Pins** are a list in `ChatRules`, changed by a commit like a rename, so people added later see them too. They can't read the pinned message, so each pin keeps a copy: its sender, time and up to 500 bytes of text. A chat has at most 10. With admins, pinning follows the edit rule. With a timer on, a pin is hidden when its message goes, and dropped at the rules' next change.
- **Polls** travel inside a text message whose text is the poll written out, so older apps show that:

  ```proto
  message Text {
    …
    Poll poll = 8;
  }
  message Poll {
    string question = 1;
    repeated string options = 2;
    bool multiple = 3;
  }

  // A new member of Content's body.
  Vote vote = 22;
  message Vote {
    bytes target = 1;
    repeated uint32 choices = 2;   // empty takes the vote back
    bool close = 3;                // only from the poll's author
  }
  ```

  Each person's latest vote counts. Votes show who cast them: every MLS message proves its sender, so an anonymous poll would need a scheme of its own.
- **Formatting** stays plain text with markers: `*bold*`, `_italic_`, `~strike~`, `` `code` ``, code blocks between ` ``` ` lines, `>` quotes, and `-` or `1.` lists, as in WhatsApp and Slack. The core parses it into spans the apps draw, so all three platforms agree, and older apps show the markers. The Mac takes ⌘B and ⌘I; phones offer them for selected text.
- **Links** are found by the same parser and can be tapped.
- **Link previews** are off by default and made by the sender. Their device fetches the page and puts its title, description and a small picture in the message (`Text.preview = 9`), as Signal does. The site sees the sender's address; the people reading never contact it.

### Search, saved messages and reminders

- **Search** is an FTS5 index of message text and file names inside the core's database, so SQLCipher encrypts it with everything else. FTS5 is already compiled into the bundled SQLite and SQLCipher. The index is roughly the size of the text.
  - It matches words and the starts of words, with `from:`, `in:`, `has:file`, `has:link`, `before:` and `after:`.
  - A result opens its chat, or its thread, at the message.
  - Vanish messages are never indexed. A message that's deleted or disappears leaves the index with it. Locked chats stay out of the results until unlocked.
  - A migration indexes the messages already there.
- **Saved messages** and **reminders** ("in 20 minutes", "tomorrow at 9", or a time) are a list of your own, synced over `DeviceSync`. Each device shows a reminder as a local notification, and marking it done on one marks it done on all. A saved message that's deleted or disappears leaves the list.

### Chat rules: admins, announcement channels, timers

```proto
// Private-use group context extension (type 0xF5A1). A chat gets it when
// someone first turns a rule on, and from then on requires it.
message ChatRules {
  enum Who {
    EVERYONE = 0;
    ADMINS = 1;
  }
  repeated bytes admins = 1;      // account ids
  Who add = 2;                    // who may add people
  Who edit = 3;                   // name, colour, description, pins
  Who post = 4;                   // ADMINS: an announcement channel
  Who mention_everyone = 5;
  bool quiet = 6;
  uint32 disappear_after_s = 7;   // 0: messages stay
  repeated Pin pins = 8;
  string description = 9;
  JoinLink join_link = 10;
  bytes space = 11;               // a channel: its space's group id
  bool admins_add_bots = 12;      // only admins add bots, whatever `add` says
}

message Pin {
  bytes target = 1;
  string sender = 2;
  uint64 sent_at_ms = 3;
  string text = 4;
}

message JoinLink {
  bytes secret = 1;
  bytes request_key = 2;          // private half; the public half is in the notice
  bool approval = 3;
  uint64 until_ms = 4;
}
```

**Roles.** Admins and members. Whoever turns the first rule on becomes the first admin. While a chat has admins, only they remove people, change the rules and make other admins, and `add`, `edit` and `post` say who may do the rest. With no admins, or none of those listed still in the chat, everyone may do everything, as today. The last admin is asked to choose another before leaving.

**Always allowed,** whatever the rules: leaving (and committing someone else's leave), adding and removing your own devices (linking one adds it to every chat, in `add_device_to_chats`), and updating your own keys.

**How every member enforces them.** In `process_envelope`, before `merge_staged_commit`, a member checks the commit's author and each proposal's sender against the rules as they stood before it. A commit that breaks them is skipped, the way an invalid commit is skipped now, and later posts name it in `prev_commit_seq`, so the chat moves on. Every member holds the same state, so every honest member decides the same way.

- **A check uses one chat only:** that chat's rules and members, nothing from other chats. Two members can have read other chats to different points, and if their answers depended on that, the chat would split. So anything that crosses chats (asking to join a channel, leaving a space) only prompts someone who's allowed in the other chat to make an ordinary change there.
- **Every app has to enforce them.** A chat with rules lists `ChatRules` among its required capabilities, as every chat lists `GroupMeta` today, so an app that doesn't know the rules can't be added. A member's leaf shows what their app supported when they joined, so an updated app refreshes its leaf in each chat once (a small commit) and replaces the key packages it left on the server. Rules can be turned on once everyone's leaf supports them; until then the rules screen says who still has to update.
- **Changes don't clash.** Each change is an op applied to the rules as they stand when it's committed, as a rename is now, so two admins changing different things both get through.
- **Every extension is carried forward on every change.** `group_extensions` builds the list afresh today, and would drop `ChatRules` on a rename.

**Announcement channels** (`post` is `ADMINS`). The server can't refuse a post it can't read, so honest apps drop text and polls from anyone else, and show them "Only admins can send messages" in place of the composer. Everyone can still react, vote and reply in threads.

**Disappearing messages** (`disappear_after_s`): off, 1 day, 1 week, 4 weeks or 90 days. Each device deletes a message, its files and its search entry that long after it arrived, or after it was sent for our own. The timer covers everything after the commit that set it, which every member reads at the same point, and the chat notes "Alex set messages to disappear after 7 days". In a 1:1 chat either person can set it. Vanish mode stays as it is.

### Invite links

A link or QR code that lets people ask to join a chat, or a space. With approval on, an admin lets each person in; with it off, any member's device does. The link (in a scheme of the app's own; the apps register none yet) carries the server's address and a 32-byte secret.

- **The box.** From the secret, a device derives a mailbox id and a key. That mailbox is the link's box, an ordinary mailbox, since posting doesn't need a sign-in. An admin's device posts a **notice** there, sealed with the key and signed with their device key: the chat's name and colour, how many are in it, who invites, when the link ends, and the public half of a request key (X-Wing). Mailboxes keep messages 30 days, so the notice is posted again every two weeks while the link lasts.
- **Asking.** The joiner's app reads the box, opens the newest notice, checks its signature against the inviter's keys from the directory, and shows "Join Design team? 12 people, invited by maya". Joining posts a **request** sealed to the request key and signed by the joiner's device, with their username and a note if they like. Nobody can ask in someone else's name, and the people who have the link can't read each other's requests.
- **Letting in.** `ChatRules.join_link` holds the secret, the request key's private half, whether approval is on, and when the link ends. So the admins' devices (or everyone's, without approval) fetch the box along with their mailboxes. Letting someone in is an ordinary add, checked like any other, and the Welcome goes to their intro inbox as now.
- **No wake-ups.** A request wakes nobody's phone: a wake token in a link that can be passed on would let strangers buzz an admin's phone. Requests show at the next sync, which on a Mac that's running is straight away.
- **Ending.** A link ends at its time, or when an admin resets it: a new secret, and the old box is no longer read.
- **Someone new.** Signing up takes a code, so an invite made for one person can carry one of the inviter's sign-up codes. They sign up and ask to join in one go.
- **Flooding.** Posting isn't rate-limited today. It needs a per-address limit like the other unsigned calls, so nobody who has a link can flood its box.

### Spaces

A space is a team: its people, its channels and its rules.

- **The space group** is an MLS group of everyone in the space. It's a new kind (`GroupMeta.Kind.SPACE = 4`), never shown as a chat, like your own devices' group. An older app would show an unknown kind as a group, so the space group requires a new extension, which keeps older apps out:

  ```proto
  // Private-use group context extension (type 0xF5A2), in space groups.
  message SpaceInfo {
    repeated Channel channels = 1;          // the open ones
    repeated UserGroup user_groups = 2;
    ChatRules.Who create_channels = 3;
    repeated bytes bots = 4;                // the team's bots, vouched for by its admins
  }
  message Channel {
    bytes group_id = 1;
    string name = 2;
    string topic = 3;
    bool default = 4;                       // everyone joins it with the space
  }
  message UserGroup {
    string handle = 1;                      // "design", for @design
    string name = 2;
    repeated bytes members = 3;             // account ids
  }
  ```

  The space group's own `ChatRules` say who its admins are and who may add people. People added later get `SpaceInfo` in their Welcome.
- **The directory** is the space group's members, with the work profiles they share there.
- **Channels** are groups whose `ChatRules.space` names the space. Open channels are listed in `SpaceInfo`. Private ones aren't, and show only to the people in them. New channels start quiet.
- **Joining an open channel.** "Join" posts a `JoinChannel` message (`join_channel = 23` in `Content`'s body) in the space group. The devices of those in the channel who may add people add the person. If several try at once, the server lets one commit through, and the others' adds find the person already in and are dropped, as adds are now. Until then the channel shows as joining.
- **Default channels.** When someone joins the space, the same happens for every channel marked `default`.
- **Leaving the team.** When someone leaves the space or is removed from it, the devices of each channel's admins (or anyone's, in a channel without admins) take them out of it. One "Remove from space" covers every channel, private ones included, as long as someone allowed is in each.
- **Personal and Work.**
  - The Chats list gets a switch (All, Personal, and each space), and the Mac's sidebar a row of spaces.
  - Channels belong to their space. Any other chat is personal until you file it under a space (`ChatPrefs`), and a 1:1 chat started from a space's directory is filed there already. Filing is yours alone, and decides which profile the chat gets.
  - **Working hours** for each space (weekdays 9 to 6, say): outside them its chats don't notify, though they still sync. "Pause" does the same until you resume. Both are yours alone.
- **Size.** Made for small teams: up to about 100 people and 50 channels. A change to `SpaceInfo` is a commit that carries all of it, a few kilobytes at that size. The harder ceiling is the server's 1 MiB per post. A Welcome carries the whole MLS tree, and with post-quantum keys each device takes up to about 3 KB of it, so groups of a few hundred devices come near it. Past that, Welcomes would have to go as files, like attachments.

### Activity and the Mac

- **Activity:** one list of mentions of you, replies to your messages and replies in threads you follow, newest first, each opening at its message. It's a read model in the core, like threads, and an item is new while its message is unread.
- **The Mac:** ⌘K to jump to any chat or person, ↑ to edit your last message, and a window for each chat, next to today's ⌘N, ⌘F and ⌘1–3.

### Bots

A bot is an account like anyone's (so it needs a sign-up code), run by the CLI on a machine the team owns. It's a member of each chat it's added to and holds that chat's keys, so it needs the care a member's laptop does. It stays connected, so it needs no pushes. It does two things.

**Posting in.** `messenger-cli bot --listen 127.0.0.1:8090` takes `POST /send` with a chat, some text and, if wanted, a thread, behind a token of its own, so CI and monitoring can post.

**Answering when asked**, as @Claude does in Slack. Someone writes "@helper what did we decide about pricing?"; the bot hands it to a program the team picks, and posts the program's answer in the thread.

```sh
messenger-cli --data /srv/helper bot --listen 127.0.0.1:8090 \
  --on-mention ./answer --sends-to "Anthropic's API"
```

- **What's for it:** a message that mentions it, or a user group it's in, and anything in a 1:1 chat with it. `@everyone` doesn't count, and neither do edits or vanish messages. To follow up in a thread, mention it again.
- **What it passes on:** the program gets JSON on its input: the chat's name, the message, and the rest of its thread as far as the bot has it (each message's sender, time and text, and any files, fetched); in a 1:1 chat, the conversation so far. Nothing else from the chat.
- **The answer:** what the program prints is posted as the reply, in the thread (in a 1:1 chat, as a message), formatting included. Meanwhile the bot shows as typing, for up to 10 minutes. If the program fails, the bot says so in a line. Mentions are answered in the order they came, and one deleted before its turn is dropped.
- **The program** can call Claude through Anthropic's API, run Claude Code on a copy of a repository on that machine, or run a model on the machine itself. Only the last keeps everything there.

**Knowing it's a bot.** The flag goes in the bot's MLS credential, next to its username:

```proto
message MemberIdentity {
  …
  bool bot = 7;   // set when the account is made (`register --bot`)
}
```

- Every member sees it from the group itself, from the moment the bot is added, and the apps mark it wherever its name shows.
- `Profile.sends_to` says where what it's asked goes. The apps show it on the bot's profile and in the @ list, and the bot says it in a message of its own when it's added ("I'm a bot. What you ask me goes to Anthropic's API"), which older apps show too.
- A chat's rules can leave adding bots to admins (`admins_add_bots`), even where anyone may add people. An add carries the newcomer's key package, credential included, so every member can check it like any other rule.
- A space's admins can vouch for the team's bots (`SpaceInfo.bots`), and their label says so.

**What a label can't do.** A bot is a member, and any member, bot or person, can copy what it reads. "Only the message and its thread" is a promise of the CLI's code, not something the encryption enforces, which is why the team runs its bots itself. Anything sent to an AI service leaves end-to-end encryption and is kept on that service's terms, where a disappearing timer can't reach it. And like anyone added later, a bot can't read what came before it joined: add it to a channel early, or quote what it needs.

### Claude, as in Slack

In Slack, Claude works two ways: you @mention it in a channel, a thread or a DM and it answers there, and Claude's own apps can search and read Slack through a connector. Anthropic runs Claude's side and gets the messages from Slack, whose servers can read them all. Here only the people in a chat can read it, so whoever brings Claude in runs that part on their own machine, and each chat decides whether to let it in.

**@claude in your chats** is a bot (see Bots) whose program asks Claude:

```sh
messenger-cli --data /srv/claude bot --listen 127.0.0.1:8090 \
  --on-mention ./ask-claude --sends-to "Anthropic's API"
```

- Mention it in a group or a thread, or write to it in a 1:1 chat, and it answers, as in Slack. It's added to a chat like a person, and a chat's rules can leave that to admins.
- Questions and summaries ("@claude what did we decide about pricing?") take one call to Anthropic's Messages API, with the message and its thread: Claude Opus 5.5 by default.
- Tasks that need tools ("@claude fix the failing test") need an agent. Anthropic's Managed Agents runs the agent's loop and a sandbox for its tools. It's in beta, bills the session's running time on top of tokens, and keeps a session's history until it's deleted, so the bot deletes each session once it has answered. For work in a repository on the team's machine, the program can run Claude Code there instead.
- The bot sees only what it's asked about. To have Claude look through your own chats, use the connector below.
- Its machine needs an Anthropic API key, and the team pays for what it uses. Whoever runs it holds the keys of every chat it's in: for a circle of friends, perhaps whoever runs the server.

**Claude's apps reading Messenger, on your computer.** `messenger-cli mcp` is a connector: an MCP server (the protocol Claude's apps use for connectors) that Claude Code or Claude Desktop starts on your computer. It's one of your linked devices, linked like any other, so it counts towards the five.

- Its tools list chats, read a chat or a thread, search (once search exists), send a message, reply in a thread and react. Each says whether it only reads or changes something, so a Claude app can let it read freely and still ask you before anything goes out.
- It shows only the chats you list (`--chats`), never locked chats or vanish messages. Reading through it marks nothing read and sends no receipts.
- Its keys and database stay on your computer, encrypted as the apps' are: the CLI's database isn't today, and a connector's has to be. What Claude reads through it goes to Anthropic.
- A message Claude sends for you says so (`Text.via = 10`, "Claude"), and the apps show it as "with Claude".
- It syncs when it runs. Like any device, one left off longer than the server keeps messages falls behind.
- For Claude Desktop it comes as a [desktop extension](https://claude.com/docs/connectors/building/mcpb), an `.mcpb` file that installs with one click, handed out with each release. Anthropic's directory no longer takes desktop extensions on their own.

**In Claude's connector directory,** for claude.ai on the web and phones, and for anyone who'd rather press Connect than install anything. Claude reaches a directory connector from Anthropic's servers, at one public HTTPS address on port 443, signed in with OAuth ([Anthropic's requirements](https://claude.com/docs/connectors/building/review-criteria)). So it can't run on your computer, and whatever answers at that address sees what Claude reads.

- **The address is the server's,** `https://<server>/mcp`, since a listing has to be on the service's own domain. It holds no keys and keeps nothing: it passes each request to one of your devices, which keeps a connection open for them while it can answer. That device answers from its own copy, with the same tools and limits as above, and keeps a log of what Claude read and sent, shown in the app.
- **Connecting** opens a page at the server's address with a code. You approve it in the app, as when linking a device, and choose which chats Claude may see (kept on your device, which enforces them) and which device answers. Claude gets a token for that alone. Disconnecting, in the app or in Claude, ends it.
- **It works while that device is on:** in practice a Mac or PC, since a phone answers only while the app is open. Otherwise the tool says "Your Mac is off, so Messenger can't answer right now."
- **What the server sees.** What Claude reads and sends passes through it, so the server could see it, and could ask your device for the chats you allowed in Claude's name; your device's log would show those requests. Through the Cloudflare Tunnel, Cloudflare could see it too. The connect page says so. To have no one in the middle, run the connector on a machine of your own that's reachable on port 443, and add its address in Claude as a [custom connector](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp).
- **The listing.** Anthropic reviews a connector before listing it, and again later. It needs OAuth, a title and a reads-or-changes mark on every tool, clear errors, the Streamable HTTP transport, and a documentation page, a privacy policy, a support contact and an icon. It's submitted from a paid Claude account. Until it's listed, and for people on other servers, it's added by address as a custom connector.

## The server

| Today | With this |
|---|---|
| at most 100 wake tokens a post | 500, and `GET /v1/server` says how many |
| unsigned posts aren't rate-limited | a per-address limit on them, generous enough for normal use |
| no connector | `/mcp` and OAuth sign-in for Claude's directory connector, passing requests to your devices and keeping nothing |

Invite link boxes and space groups are ordinary mailboxes; beyond these rows, nothing changes.

## What the server learns

| It sees | It doesn't see |
|---|---|
| one more mailbox for each space and each live invite link | a space's name, channels, people, roles or user groups, or which groups are channels |
| posts to an invite box from the addresses of the people asking, and fetches from admins' devices | which chat a link is for, or who asked |
| with notifications on, which accounts each message in a quiet chat wakes: who it mentions or answers | mentions in other chats, notification levels, filing, keywords, working hours, saved messages |
| which accounts are bots: the flag is in their key packages | what bots are asked or answer, or where they send it |
| one more linked device on your account, for the connector | what Claude reads or sends through it |
| with the directory connector on, what Claude reads and sends through it, as it passes | the rest of your chats: it holds no keys |

With notifications on, the server already learns who is in a chat with whom. Quiet chats narrow that to whom each message is for, which tells it a little more.

## Limits and choices

| Choice | Proposal |
|---|---|
| Formatting markers | `*bold*`, `_italic_`, `~strike~`, as in WhatsApp and Slack, rather than Markdown's `**bold**` |
| A mention in a muted chat | stays silent; the chat shows an @ |
| A mention added by an edit | highlighted, no notification |
| Wake cap | 500 a post, mentioned people first |
| Roles | admins and members; whoever turns the first rule on is the first admin |
| Chats' default | everyone can do everything, as today; rules are opt-in |
| Announcement channels | everyone can react, vote and reply in threads |
| Pins | at most 10, each with a copy of up to 500 bytes |
| Polls | votes show who cast them; the author closes them |
| Disappearing timer | off, 1 day, 1 week, 4 weeks or 90 days, from when a message arrives |
| Invite links | approval on; a week unless set otherwise; no wake-ups |
| Link scheme | one of the app's own; https links later, which need the server to serve app association files |
| Spaces | about 100 people and 50 channels; anyone in a space can make a channel; channels start quiet |
| What bots answer | mentions of them, and everything in a 1:1 chat with them; not `@everyone`, edits or vanish messages |
| What a bot passes on | the message and its thread; in a 1:1 chat, the conversation so far |
| Adding bots | like adding people, unless the chat's rules leave it to admins |
| A bot's answer | up to 10 minutes, shown as typing |
| Claude's model | Claude Opus 5.5; one Messages API call for questions, Managed Agents or Claude Code for tasks |
| Managed Agents sessions | deleted once the bot has answered |
| What the connector shows | the chats you list; never locked chats or vanish messages; it marks nothing read |
| Messages Claude sends for you | marked "with Claude" |
| The directory connector | answered by one of your devices, never by a device kept on the server, so the server holds no keys |
| The connector's log | every read and send, kept on the device that answered |
| Time zone | off until turned on |
| Link previews | off; made by the sender |

## Compatibility

- **Alongside older apps:** mentions, formatting, links, profile fields, polls and bots. Older apps show the text ("@maya", `*bold*`, the poll written out, the message in which a bot says it's a bot) and skip what they don't know, as the proto's rules intend. Pins, votes, link previews, the bot label and the "with Claude" mark are simply missing there.
- **Everyone updated, chat by chat:** rules and spaces. Required capabilities make that automatic: a chat can't turn rules on while an older app is in it, or add one once it has them.
- **The server first:** the higher wake cap, the post limit and the connector's address. Apps send no more than `GET /v1/server` allows, so they keep working with an older server.

## Building it, in order

| Step | What | Rough size |
|---|---|---|
| 1 | Mentions, notification levels, keywords, quiet chats, the wake cap | 2–3 days |
| 2 | Names, titles, time zones and statuses; profiles kept for each chat | 1–2 days |
| 3 | Formatting and links in one parser, polls, link previews | 2–3 days |
| 4 | Search, saved messages, reminders | 2–3 days |
| 5 | Chat rules: admins; the add, edit and post rules; pins; descriptions; timers | 3–4 days |
| 6 | Invite links and QR codes, and the limit on posts | 2–3 days |
| 7 | Spaces: the space group, directory, channels, joining, Personal and Work, working hours, removal | 5–7 days |
| 8 | Activity, the Mac's shortcuts | 1–2 days |
| 9 | Bots: posting in, answering mentions, the bot flag and label, the rule on adding them | 2–3 days |
| 10 | Claude: the connector on your computer, as a desktop extension, and the program that lets a bot ask Claude | 3–4 days |
| 11 | Claude's directory: the connector at the server's address, OAuth sign-in through the app, passing requests to your devices, then the listing | 4–6 days |

The connectors need nothing else in this note, so they could come first.

Each step gets its own pull request with end-to-end tests: people with linked devices, an admin and a member, a commit against the rules being skipped by everyone, joining by link with and without approval, a space with an open and a private channel, removal from a space, a bot answering a mention in a thread, and the connectors reading and sending through a linked device, directly and through the server.

## Not in this note

- Calls and huddles, which get their own design in `docs/CALLS.md`.
- Guests from outside a space, and channels shared between servers.
- Bots run by anyone outside the team, such as a shared service for many teams: whoever runs a bot holds the keys of every chat it's in.
- Online and last-seen indicators. They'd show coworkers each other's routines and give the server a steady signal; statuses cover most of the need.
- Admins reading messages, server-side search, legal hold and compliance export: impossible by design. Disappearing timers, and a member exporting a chat, are the honest substitutes.
