# Shared expenses: design

Status: **built, but for what's marked as later** (31 December 2026): the core, the command line, Android, iPhone and Mac. The Mac app is compiled with it, but not tried. Vimu asked for something like Splitwise, more capable and easier to use, in groups and 1:1 chats, and left the open questions to be settled here: they're under [Decided](#decided).

## What you get

- **Add an expense where you talk about it.** From the composer's +: what it was, how much, who paid, who it's for. It shows in the chat as a card with your own part on it: "You owe ₹300".
- **Every usual way to split:** equally, by exact amounts, by percentages, by shares (a couple counts as two), or equally with something on top for some. More than one person can have paid.
- **Who owes whom, always in sight.** A line under the chat's name ("You owe Maya ₹450"), and a page with everyone's balance, what's behind it, and every change that was made.
- **Few payments.** What a group owes is settled in at most one payment fewer than there are people in it, however many expenses there were.
- **Settling up.** "Paid" records a payment, and the other person can say that it arrived. With a UPI ID, a tap hands the name and amount to your payment app. Qchat never touches money, and doesn't know whether a payment went through.
- **Across chats.** With one person: what's between you in your 1:1 chat and in every group you share, added up on your device.
- **A home for all of it,** across chats: see [The home view](#the-home-view).
- **What's around an expense:** a category, a note, a refund, bringing back a deleted one, and answering it like any message. Qchat's search finds expenses as it finds any message.
- **What a chat spent** in all, and your share of it.
- **Several currencies**, each with a balance of its own.
- **Later:** line by line, where each person's lines are picked and tax and tip follow in proportion; a receipt as a photo on the expense; a nudge that puts a friendly message in the composer; one currency for a trip's totals, at a rate someone types in; expenses that come back every month; a split of your own that a chat starts with; a month's summary; export as CSV; reading a receipt on the phone.

What Splitwise can't offer: nobody but the people in the chat can read any of it. The server sees messages, as always.

## The home view

**Expenses** is on You, and under + in Chats. A switch at the foot of the page, also under You → Chats and appearance, makes it a tab of its own, next to Chats and Map; on the Mac, in the sidebar.

- **At the top,** what you're owed and what you owe in all, for each currency on its own.
- **People:** what's between you and each person in every chat you share, the largest first. A tap shows which chats it comes from, and settles all of them at once.
- **Chats:** each with its balance. Settled ones are folded away under "Settled up".
- **Lately:** the last expenses, changes and payments from all chats. A tap leads to the message.
- **Add** asks which chat first, the latest one on top.
- A locked chat is left out, and a line says that there is one, without its name or amounts. The view works without a connection, and nobody else learns that you looked.

## Next to Splitwise

From Splitwise's help pages and its App Store page, read on 31 December 2026. "Pro" is what it charges for.

| What | Splitwise | Here |
|---|---|---|
| Split equally, by amount, percentage, shares | yes | first version |
| Adjustment (equal, and something on top) | yes | first version |
| Refunds | on the web only | first version |
| Line by line | by hand; from a scanned receipt with Pro | later |
| More than one person paid | yes | first version |
| Fewer payments | a switch for each group | always, and the page says why |
| Balance with one person across groups | yes | first version |
| Expenses in a day | 4, more with Pro | no limit but the chat's 10,000 |
| Search | Pro | first version, with all messages |
| Comments, history of changes | yes | first version: the thread, and the history |
| Bring back a deleted expense | yes | first version |
| Categories | yes | first version |
| Currencies | each on its own; converting with Pro | each on its own; a rate later |
| Charts of what you spent | Pro | a month's summary later |
| A chat's own default split | Pro | later |
| Every week, month or year | yes | later |
| Export as CSV | yes | later |
| Paying | Venmo and PayPal in the US, Paytm in India | any UPI app |
| Works offline | yes | yes |
| People without the app | yes | not yet |
| On the web | yes | no: Qchat has no web app |
| Bringing in card payments | Pro, in some countries | no: it would need your bank |
| Who can read it | Splitwise | the people in the chat |

## How it works

**An expense is a message.** As with [polls](TEAMS.md), its text says the same in words ("💸 Dinner, INR 1,200.00, paid by maya, split 4 ways"), so an older app shows that. So do the texts of a change and of a payment: someone with an older app must not miss that a debt was paid. Only the answer to a payment, a UPI ID and what devices tell each other have no text, and an older app skips them.

```proto
message Text {
  …
  // At most one of these. Numbers: the next free ones when it's built.
  Expense expense = 13;
  ExpenseChange expense_change = 14;
  Payment payment = 15;
  ListCheck list_check = 16;    // along with any of these
}
message Expense {
  string what = 1;
  string currency = 2;          // ISO 4217
  uint64 amount = 3;            // in the smallest unit: paise, cents
  repeated Part paid = 4;       // adds up to amount
  repeated Part owed = 5;       // adds up to amount
  int64 day_ms = 6;             // when it was, not when it was typed
  Split split = 7;              // how it was split, only to edit it again
  bool refund = 8;              // money that came back: the parts count the other way
  string category = 9;          // "food", "travel"…; one we don't know shows as other
  string note = 10;
}
message Part { bytes account_id = 1; uint64 amount = 2; }
message ExpenseChange {
  bytes target = 1;             // the expense's message
  Expense was = 2;              // as its sender had it, for who came later
  Expense now = 3;              // none: it's deleted
  bytes added_by = 4;           // for who came later, too
}
message Payment { bytes from = 1; bytes to = 2; string currency = 3; uint64 amount = 4; }

// New members of Content's body.
message PaymentAnswer {
  bytes target = 1;
  enum Answer { NONE = 0; ARRIVED = 1; NOT_ARRIVED = 2; TAKEN_BACK = 3; }
  Answer answer = 2;
  // As its sender had it, for who came later:
  Payment payment = 3;
  bytes recorded_by = 4;
  Answer before = 5;
}
message PayTo { string upi = 1; }            // the sender's own; empty takes it back
message Balances {                           // for someone new, or who asked
  repeated bytes for_accounts = 1;
  ListCheck at = 2;
  repeated Balance balances = 3;
}
message Balance { bytes account_id = 1; string currency = 2; sint64 amount = 3; }
message AskBalances {}
// The sender's balances at a place in the chat's order.
message ListCheck { uint64 epoch = 1; uint64 seq = 2; bytes hash = 3; }
```

The form doesn't say whose app is too old to count along: `Abilities` has no flag for it. Nobody has an app with expenses switched on yet, and an older one shows the text.

- **A balance is one number for each person and currency:** what they paid, less what they owe, plus payments they made, less payments they got. All balances in a chat add up to zero. They're worked out on each device and never taken from a message, but for the starting point of someone new.
- **Whole numbers only**, in the currency's smallest unit (yen have none, Kuwaiti dinars three digits). Whoever adds the expense works out the parts and sends them, so no two devices can round differently. What's left over after an equal split goes out one unit each, starting from a person picked by the amount, so it isn't always the same one who pays the extra paisa, and the form shows the parts as they'll be sent.
- **The server's order decides**, as for votes. It's the same for everyone. Our own unsent ones show at once and count last.
- **Who pays whom** is worked out from the balances: first any two that cancel each other, then the largest debt to the largest credit, ties by account id. Every device gets the same plan. It takes at most one payment fewer than there are people with a balance. Finding the very fewest would mean trying every grouping of people; this was within one payment of it in 4,000 random groups of up to nine.
- **So you may be asked to pay someone who didn't pay for you.** The page says why ("Sam owes you, and you owe Maya: pay Maya"). A payment counts as itself whatever the plan says by then, and paying too much just turns the balance around.
- **A payment for several chats** is recorded as one in each, for that chat's part.

### What counts

These go by the message and what's in the chat alone, so every device answers the same. Once in use they never change; their answers are kept in a file of tests, like `judged.json`.

| What | Counts when |
|---|---|
| An expense | its parts add up, twice; nobody is in `paid` or in `owed` twice; everyone in it is in the chat; the amount isn't zero; its text begins with the same name and amount |
| A change | its sender added the expense, or is in it as it stands. What it says now is held to the same as a new expense, but that someone who has since left may stay in it, as long as their balance doesn't get worse. A deleted one can be brought back the same way, by the same people |
| A payment | its sender is the one who paid or the one who got it, and the two aren't the same person |
| Arrived, or not | it comes from whoever got the money. The latest answer counts |
| Taken back | it comes from whoever recorded the payment. That's final |

What messages go through **never changes a balance**. Clearing the chat, its timer, deleting the card "for everyone", an admin deleting it, or blocking someone takes away the card at most. An expense goes only by **Delete expense**, which is a change, with its line in the chat and in the history.

### Someone new, and what's missing

Whether the balances can be trusted hangs on this, and it's most of the work.

- **Someone who joins** can't read what was said before. The device that adds them reads up to its own commit and sends the balances as they were there. The server takes nothing from a member who hasn't seen the latest commit, so everything before it is in those balances and everything after it can be read by the new person: nothing counts twice or not at all. They see "Before you joined: Maya gets ₹450", not the old expenses. Until it comes: "Balances are on their way".
- **A change to an expense from before they came** brings the version it changes and who added it, so the new person's device can hold it to the rules and count the difference. An answer to an older payment brings the payment and the answer before. A device that has the original goes by that.
- **Nobody has to be believed.** A device that joined, was away, or had an app from before expenses knows that it may lack some. Only such a device takes balances from others, and only until one check has matched. Every expense, change and payment (not the answer to one) carries a check of its sender's balances at a place in the chat's order. A device compares it with its own at that same place, so messages that cross are no false alarm. If a new person was given wrong balances, the next check from anyone else says so.
- **A device that missed something** (30 days away, an app from before expenses, a check that doesn't match) says "Some expenses may be missing here" next to the balances, and asks whoever's check it was, in the chat. An answer from someone else says whose it is ("From Maya's list"). While the checks of two people disagree, the warning stays; no device picks a winner.

## Other cases

| Case | What happens |
|---|---|
| The chat's messages disappear | The list stays, and the form says so before one is added. |
| The chat is deleted | Your list goes from your devices, nobody else's does. |
| Vanish mode | No expenses: nothing is kept there. |
| Someone leaves, is removed, or deletes their account | Their balance stays, with their name. They can't be put in new expenses. Whoever is owed can record that they paid. |
| They come back | Under the same account, they have their balance again, and get the balances like anyone new. |
| Two people change the same expense at once | The one the server put last counts. Both are in the history. |
| You're put in an expense you had no part in | You're told, and can change it, as you're in it. The chat shows who did what. |
| A payment is answered "not arrived" | It stops counting, and both see it. |
| Someone you blocked | Their cards are hidden, but what they add counts: leaving it out would make your balances wrong. The balances page shows it. |
| Only admins may post | Only they add expenses. Changes, payments and answers are open to those they're about, as votes are. |
| Someone's app is too old | They see every text, and once updated ask for the balances. |
| You're offline | It shows at once and goes out later, like any message. |
| Someone who isn't on Qchat | Can't take part yet. One person can take their share too, by shares. |
| A 1:1 chat starts again | The list moves along on each device, as the messages do. If the other person has a new key, they get the balances only once you say so. |
| A locked chat | Its amounts stay out of the total across chats, and out of notifications. |
| An expense is forwarded | Only its text goes. |
| Claude's connector | Reads an expense as its text, where it may read the chat. It can't add, change or settle any. |

## Paying by UPI

- **Your UPI ID is yours to share, chat by chat.** It often has your phone number in it, and the app says so before it's sent. A device takes one only from the person it belongs to, so nobody can put their own in Maya's place.
- **The rest of the chat has it from then on.** Someone who joins later gets it with the next expense you add there, not before: your device sends it again once people were added.
- **The button is there for rupees only**, on Android and iPhone. A Mac shows a QR code to scan. Payment apps may turn down a payment to a private person that another app filled in, so the ID can always be copied. Which ones do has to be tried on real phones.
- **Coming back from the payment app proves nothing.** Qchat asks "Did you pay Maya ₹450?" and records it only on a yes.

## Limits

10,000 expenses in a chat, 50 people and 100 characters for what it was, 12 digits in an amount (just under ₹1,000 crore). All of them together stay well inside a 64-bit number. The sender's app keeps to the number of expenses; others don't refuse one for it, since someone new can't count those from before. The rest is part of what counts.

All of it is in the encrypted database, in tables of its own, so an older app can still take in a history archive that has them.

## Building it, in order

| Step | What | |
|---|---|---|
| 1 | The core: messages, what counts, balances, who pays whom; the command line. Tests with many people adding and changing in every order | built |
| 2 | Someone new, the check and asking for balances, a chat that starts again, a new device | built |
| 3 | Android: adding, the card, the balances page, the home view, settling up, UPI | built |
| 4 | iPhone and Mac | built; the Mac app is compiled, but not tried |
| 5 | Line by line, a receipt's photo, a nudge | later |
| 6 | A rate for a trip's totals, every month, summaries, export, reading receipts | later |

Steps 1 and 2 go out together: without the second, anyone added to a group later sees wrong numbers. No app offers expenses before both are in.

## Decided

Vimu left these to be settled here (31 December).

1. **Who may change an expense:** whoever added it and everyone in it, with each change shown in the chat. Splitwise lets everyone in the group; someone it isn't about has no need to.
2. **A payment counts at once**, marked "not confirmed yet". Otherwise one person who never opens the app holds up everyone. If the other says it didn't arrive, it stops counting.
3. **UPI is in the first version**, as above. It's what most people here pay each other with, and it needs nothing from the server.
4. **It's built now**, on top of the step 4 screens and before step 6 of [TEAMS.md](TEAMS.md): Vimu said so on 31 December. It doesn't need the chat rules switched on, and keeps to them where they are.
5. **From a thread, no expenses.** They're added in the chat, where everyone sees them.
