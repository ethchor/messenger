# Teams: what others do better, and what we take

Written 22 December 2026, from what each service said about itself that day. Signal's and Discord's help sites don't open for programs, and part of WhatsApp's didn't load, so for those pages this goes by search results, and by Signal's own blog.

In the tables, **Now** means it's in [TEAMS.md](TEAMS.md), with the step that builds it. **Later** means worth having, but not in this round. **No** means it doesn't fit us. **Have it** means the apps do it already.

## What changed in our design

Ten ideas were better than what we had, and moved in:

1. **Recent messages for someone new.** WhatsApp and Element now hand a newcomer the latest messages, still end-to-end encrypted. Ours couldn't, and it's the worst part of joining a team. (step 6)
2. **Send later, and send quietly.** (step 4)
3. **Drafts that survive.** (step 4)
4. **A thread reply that also shows in the chat.** (step 3)
5. **A chat's photos, files and links on one page.** (step 4)
6. **Asking before `@everyone`** in anything but a small group. (step 1)
7. **Admins can delete anyone's message.** (step 5)
8. **A say in calls:** who may start one in a group, and whether it rings everyone. (step 5)
9. **Guests:** someone from outside the team in one channel. (step 7)
10. **Quiet hours for everything,** not only for a space, and pronouns on a profile. (steps 7 and 2)

## Writing and reading

| Feature | Who does it best | Us | Why |
|---|---|---|---|
| Threads | [Slack](https://slack.com/help/articles/115000769927-Use-threads-to-organize-discussions-): a reply tells only the people in the thread. [Teams](https://support.microsoft.com/en-us/teams/teams-channels/follow-threads-in-microsoft-teams) also follows one for you when you're mentioned | **Have it**; following by mention **now** (1), by hand (8) | |
| "Also send to channel" | [Slack](https://slack.com/help/articles/115000769927-Use-threads-to-organize-discussions-): a tick box under the reply | **Now** (3) | The answer to a thread is often news for everyone |
| Topics | [Zulip](https://zulip.com/help/follow-a-topic): each one can be followed, muted or [marked resolved](https://zulip.com/help/resolve-a-topic) | **Later**: marking a thread done | Threads do most of it, and people know them |
| Drafts | [Google Chat](https://workspaceupdates.googleblog.com/2026/09/pick-up-where-you-left-off-with-persistent-drafts-in-Google-Chat.html), since September 2026. [Zulip](https://zulip.com/help/view-and-edit-your-message-drafts) keeps them on one device | **Now** (4) on each device; between devices **later** | Syncing every pause in typing would be a lot of messages for a small gain |
| Send later | [Slack](https://slack.com/help/articles/1500012915082-Schedule-messages-to-send-later), in threads too; [Teams](https://support.microsoft.com/en-us/teams/chat/schedule-chat-messages-in-microsoft-teams), [Zulip](https://zulip.com/help/schedule-a-message), [Telegram](https://telegram.org/blog/scheduled-reminders-themes) | **Now** (4) | Costs us something: their servers hold the message, ours can't. Whichever of your devices is on sends it |
| Send without a sound | [Telegram](https://telegram.org/blog/silent-messages-slow-mode) | **Now** (4) | Good for writing to someone at night |
| Polls | [Signal](https://signal.org/blog/polls/): up to 10 options, one or several choices, votes shown with names | **Now** (3) | |
| Pinned messages | [Signal](https://signal.org/blog/pinned-messages/): three, for a day to forever; people who join later don't see them | **Now** (5): ten, and people who join later see a copy | |
| A chat's files | [Slack](https://slack.com/help/articles/32368498524691-A-new-layout-for-channels-and-DMs): folders and tabs in a channel | **Now** (4): one page with photos, files and links | From this device's own copy, so nothing new to share |
| Shared notes | [Slack](https://slack.com/help/articles/32368498524691-A-new-layout-for-channels-and-DMs): canvases and lists | **No**, for now | Several people editing one text without a server that reads it is a project of its own. A pinned message and the chat's description cover the small cases |
| Custom emoji | [Slack](https://slack.com/help/articles/206870177-Add-custom-emoji-and-aliases-to-your-workspace): anyone adds them. [Matrix](https://matrix.org/blog/2026/07/08/matrix-v1.19-release/) has packs of them | **Later** | Each one is a picture everyone's device has to fetch; nice, not needed |
| Translation | [Slack](https://slack.com/intl/en-in/features/ai) and [Teams](https://learn.microsoft.com/en-us/microsoftteams/messaging-policies-in-teams), on their servers | **Later**, on the device only | The text must not leave the phone. iPhone and Mac can do that; Android needs checking |
| Mark as unread | [Slack](https://slack.com/help/articles/226410907-View-all-your-unread-messages): from any message on | **Have it** for a chat; from a message **later** | |

## Being told, and being left alone

| Feature | Who does it best | Us | Why |
|---|---|---|---|
| Choosing what notifies, chat by chat | [Discord](https://support.discord.com/hc/en-us/articles/215253258): everything, only mentions, or nothing | **Now** (1): All, or Mentions and replies, and Mute | |
| A mention in a muted chat | [Signal](https://support.signal.org/hc/en-us/articles/360049726672--Mentions-in-Group-Chats): you choose whether it gets through | **No**: muted is silent | "Mentions and replies" already does that; two settings for one thing confuse |
| `@everyone` | [Slack](https://slack.com/help/articles/202009646-Notify-a-channel-or-workspace): asks first from six people up, does nothing in threads, can be kept to admins | **Now** (1; admins only: 5) | |
| Adding a mention by editing | [Slack](https://slack.com/help/articles/205240127) stays silent; [Zulip](https://zulip.com/help/mention-a-user-or-group) notifies | Silent, like Slack (1) | An edit that buzzes a phone is a surprise |
| Words that count as a mention | [Zulip](https://zulip.com/help/dm-mention-alert-notifications): alert words | **Now** (1) | They stay on your own devices |
| Do not disturb | [Slack](https://slack.com/help/articles/214908388-Pause-notifications-with-Do-Not-Disturb): hours for each day. [Teams](https://support.microsoft.com/en-us/teams/platform/quiet-time-in-microsoft-teams-for-mobile-devices): hours and whole days | **Now** (7) | Slack shows others that you're on it; we don't, since it tells people your routine |
| People who always get through | [Slack](https://slack.com/help/articles/214908388-Pause-notifications-with-Do-Not-Disturb): VIPs, and one "notify anyway" a day | **Later** | |
| Online, away, last seen | [Teams](https://learn.microsoft.com/en-us/microsoftteams/presence-admins): away after a few idle minutes | **No** | It shows people each other's routines and gives the server a steady signal. A status you set yourself covers most of the need |
| A status | Slack and [Teams](https://support.microsoft.com/en-us/teams/notifications-settings/change-your-status-in-microsoft-teams) | **Now** (2) | |
| Seen by | [Teams](https://support.microsoft.com/en-us/teams/chat/use-read-receipts-for-messages-in-microsoft-teams): in groups of up to 20, and you can turn it off | **Have it**, any size, and you can turn it off | |
| One list of what's for you | [Teams](https://support.microsoft.com/en-US/teams/platform/what-s-new-in-microsoft-teams): Activity and Catch up | **Now** (8) | |
| Summaries of what you missed | [Slack](https://slack.com/intl/en-in/features/ai), on its paid plans | **Now**, through the Claude connector (step 1b) | It has to be your choice, chat by chat, since it sends messages to Anthropic. Nothing in the app does it by itself |
| Saved messages, reminders | [Slack](https://slack.com/help/articles/55757634348435-Later-is-now-To-dos): to-dos since October 2026. [Zulip](https://zulip.com/help/schedule-a-reminder) | **Now** (4) | Ours are always about a message: a to-do without one isn't there |
| Urgent messages, "please confirm" | [Mattermost](https://docs.mattermost.com/end-user-guide/collaborate/message-priority.html) | **No** | A poll with one choice, "Got it", shows who has seen it |

## Running a group

| Feature | Who does it best | Us | Why |
|---|---|---|---|
| Roles | [Google Chat](https://workspaceupdates.googleblog.com/2025/09/new-role-chat-spaces-owner-manager.html): owners, managers, members | **Now** (5): admins and members | Two are enough for a hundred people |
| Who may add, edit and post | [Slack](https://slack.com/help/articles/360004635551-Manage-channel-posting-permissions): up to 100 named people may post. [Signal](https://support.signal.org/hc/en-us/articles/360007319331-Group-chats) | **Now** (5) | Every member's app enforces it, not the server |
| Who may start a call, and whether it rings | [Signal](https://support.signal.org/hc/en-us/articles/360007319331-Group-chats) lets admins say who. [Slack](https://slack.com/help/articles/4402059015315-Use-huddles-in-Slack) shows a channel's huddle without ringing anyone | **Now** (5) | |
| Admins deleting messages | [Slack](https://slack.com/help/articles/201314026-Permissions-by-role-in-Slack) | **Now** (5) | |
| A log of changes | [Discord](https://docs.discord.com/developers/resources/audit-log) | **Now** (5): each change is a line in the chat, with who made it | No log of who read or searched what: nobody could collect it but the devices |
| The last admin leaves | [WhatsApp](https://faq.whatsapp.com/3862936950594201/) picks a member at random. [Signal](https://support.signal.org/hc/articles/360007060712) has you choose one first | **Now** (5): the app asks first; if there's none, everyone may change the group | Every device must reach the same answer by itself, so nothing random |
| Disappearing messages | [Signal](https://support.signal.org/hc/en-us/articles/360007320771-Set-and-manage-disappearing-messages): counted from when each person reads | **Now** (5): counted from when it arrives | A message nobody opens goes too |
| Slow mode | [Discord](https://support.discord.com/hc/en-us/articles/4403205878423-Threads-FAQ), [Telegram](https://telegram.org/blog/silent-messages-slow-mode) | **No** | It's for crowds |
| Invite links | [Discord](https://support.discord.com/hc/en-us/articles/208866998-Invites-101): they run out. [Signal](https://support.signal.org/hc/en-us/articles/360051086971-Group-Link-or-QR-code): approval, and a reset | **Now** (6): all three | |
| What someone new can read | [WhatsApp](https://blog.whatsapp.com/introducing-group-message-history-a-more-private-way-to-catch-up-in-group-chats): the last 25 to 100 messages, sent by a member, and everyone is told. [Element](https://element.io/blog/seamless-encrypted-history-sharing-arrives-in-element/): the person who invites hands over the keys | **Now** (6), like WhatsApp | |
| Labels for people in a group | [Signal](https://support.signal.org/hc/en-us/articles/10302538199834-Group-Member-Labels) | **No** | A job title on the profile does it |

## Teams

| Feature | Who does it best | Us | Why |
|---|---|---|---|
| Channels everyone starts with | [Slack](https://slack.com/help/articles/201898998-Set-default-channels-for-new-members) | **Now** (7) | |
| Groups of people to mention | [Teams](https://learn.microsoft.com/en-us/microsoftteams/manage-tags): tags, up to 200 people each | **Now** (7) | |
| An announcement chat | [WhatsApp](https://faq.whatsapp.com/438859978317289/): every community has one | **Now** (5, 7) | |
| Sorting your own list | [Slack](https://slack.com/help/articles/360043207674-Organize-your-sidebar-with-custom-sections): sections, on its paid plans | Spaces, pins and archive **now** (7); your own sections **later** | |
| Bookmarks and tabs | [Slack](https://slack.com/help/articles/32368498524691-A-new-layout-for-channels-and-DMs): up to 15 tabs | **No** | Pins and the description hold links |
| Guests | [Slack](https://slack.com/help/articles/202518103-Understand-guest-roles-in-Slack) | **Now** (7): a person from outside in one channel, marked as a guest | |
| Channels between companies | [Slack](https://slack.com/help/articles/360035092414-Use-Slack-Connect-to-work-with-other-companies-in-channels): up to 19 others | **No** | Our servers don't talk to each other. People on one server can be guests |
| Slash commands, workflows | [Slack](https://slack.com/help/articles/360057554553-Use-shortcuts-to-take-actions-in-Slack) | **No** | They run on a server that reads the chat. A bot you mention does the same job (9), and other programs can post through it |
| Forms and approvals | [Teams](https://learn.microsoft.com/en-us/power-automate/teams/native-approvals-in-teams) | **No** | Votes in our polls carry names, so "Approve" or "Not yet" works as one |
| Bots | [Telegram](https://core.telegram.org/bots/features): by default a bot is handed only what's meant for it | **Now** (9) | Ours holds the chat's keys, so this is a promise of its code, and we say so |
| Claude in the chat | [Slack](https://docs.slack.dev/ai/slack-mcp-server/) and [Mattermost](https://docs.mattermost.com/agents/docs/mcp_tools), whose AI posts are marked as such | **Now** (1b, 10, 11) | |
| Keyboard and screen readers | [Slack](https://slack.com/help/articles/360000411963-Use-Slack-with-a-screen-reader), with a page on each | **Now**, in every step | See "Accessibility" in TEAMS.md |
| Admins reading messages, exports for legal cases, search on the server | Slack, Teams | **No** | Impossible here, on purpose |

## What encryption costs us

Being honest about it, these are worse than in Slack because the server can't read anything:

- **Send later** needs one of your devices to be on at that time, or within an hour of it. An iPhone alone can only remind you.
- **Search** covers what this device has, not everything ever written.
- **Someone new** sees only what a member chooses to hand over, and has to take that member's word for it.
- **Summaries and translation** happen on your device or go to a service you picked, never by default.
- **A device that's away for more than 30 days** loses what the server no longer keeps. Your other devices let it back into its chats.
- **Rules are kept by everyone's app.** A changed app could ignore them for what it shows its own user, though not for anyone else.
