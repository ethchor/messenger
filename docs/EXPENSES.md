# Shared expenses: design

Status: **proposed** (31 December 2026), nothing is built. Vimu asked for something like Splitwise, more capable and easier to use, in groups and 1:1 chats. This note says what it would do, how it fits the encryption, and what has to be decided first.

## What you get

- **Add an expense where you talk about it.** From the composer's +: what it was, how much, who paid, who it's for. It shows in the chat as a card with your own part on it: "You owe ₹300".
- **Every usual way to split:** equally, by exact amounts, by percentages, by shares (a couple counts as two), or line by line, where each person taps what they had and tax and tip follow in proportion. More than one person can have paid.
- **Who owes whom, always in sight.** A line under the chat's name ("You owe Maya ₹450"), and a page with everyone's balance, what's behind it, and every change that was made.
- **The fewest payments.** In a group, what everyone owes is worked out so that as few payments as possible settle it.
- **Settling up.** "Paid" records a payment, and the other person can say that it arrived. With a UPI ID, one tap opens your payment app with the name and amount filled in. Qchat never touches money, and doesn't know whether a payment went through.
- **Across chats.** With one person: what's between you in your 1:1 chat and in every group you share, added up on your phone.
- **Receipts** as a photo on the expense, encrypted like any other.
- **Several currencies**, each with a balance of its own. A trip can have one currency for its totals, at a rate someone types in.
- **Later:** expenses that come back every month, categories and a month's summary, export as CSV, reading a receipt on the phone.

What Splitwise can't offer: nobody but the people in the chat can read any of it. The server sees messages, as always.

## How it works

**An expense is a message.** As with [polls](TEAMS.md), its text says the same in words ("💸 Dinner, ₹1,200, paid by Maya, split 4 ways"), so an older app shows that. A change, a payment and its confirmation are messages of their own that name what they're about.

```proto
message Text {
  …
  Expense expense = …;   // the next free number
}
message Expense {
  string what = 1;
  string currency = 2;          // ISO 4217
  uint64 amount = 3;            // in the smallest unit: paise, cents
  repeated Part paid = 4;       // adds up to amount
  repeated Part owed = 5;       // adds up to amount
  int64 day_ms = 6;             // when it was, not when it was typed
  bytes split = 7;              // how it was split, to edit it again
}
message Part { bytes account_id = 1; uint64 amount = 2; }

// New members of Content's body.
message ExpenseChange { bytes target = 1; Expense now = 2; bool deleted = 3; }
message Payment { bytes from = 1; bytes to = 2; string currency = 3; uint64 amount = 4; }
message PaymentSeen { bytes target = 1; bool arrived = 2; }
```

- **Whole numbers only**, in the smallest unit. Whoever adds the expense works out the parts and sends them, so no two phones can round differently. A paisa that's left over goes to the people in it in turn, by an order all devices agree on. An expense whose parts don't add up is refused.
- **Balances are worked out, never sent.** Every device goes through the same expenses, changes and payments in the server's order, which is the same for everyone, and gets the same result. The fewest payments come from the same numbers in a fixed order, so everyone sees the same.
- **Every message proves its sender**, so the history can say who added, changed or deleted what.

## The awkward cases

The first two decide whether the balances can be trusted, and are most of the work.

| Case | What happens |
|---|---|
| **Someone joins later** | They can't read what was said before, so their balances would be wrong. Whoever adds them sends the open balances along, encrypted, and the joining person starts from those. They see "Before you joined: Maya owes Sam ₹450", not the old expenses. |
| **A device misses something**, having been away too long | Each expense carries a short check of the sender's list. A device whose own doesn't match says "Some expenses may be missing here" instead of showing a wrong number, and asks another device in the chat for the balances. |
| The chat is cleared, or its messages disappear | Expenses are kept in a list of their own, and stay. The card says so when one is added. Deleting the chat asks first while something is open. |
| Vanish mode | No expenses: nothing is kept there. |
| Someone leaves, is removed, or deletes their account | What they owe stays, with their name. They can still be marked as paid. |
| Two people change the same expense at once | The one the server put last counts. Both are in the history. |
| You're offline | It shows at once and goes out later, like any message. |
| Someone who isn't on Qchat | Can take part by name only, in the first version not at all. |
| A 1:1 chat starts again | Its open balances move along, as saved messages do. |
| A locked chat | Its amounts stay out of the total across chats, and out of notifications. |
| Claude's connector | Reads an expense as its text, where it may read the chat. It can't add or settle any. |

## Limits

10,000 expenses in a chat, 50 people and 100 lines in one, 15 digits in an amount. All of it is in the encrypted database, and goes to a new device of yours with the history.

## Building it, in order

| Step | What |
|---|---|
| 1 | The core: messages, the list, balances, fewest payments, with tests of many people adding and changing in every order; the command line |
| 2 | Joining later, the check for missing ones, a chat that starts again |
| 3 | Android: adding, the card, the balances page, settling up, UPI |
| 4 | iPhone and Mac |
| 5 | Line by line, currencies with a rate, the total across chats |
| 6 | Every month, summaries, export, reading receipts |

Steps 1 and 2 belong together: without the second, anyone added to a group later sees wrong numbers.

## To decide

1. **Who may change an expense?** Proposed: whoever added it and everyone in it, with each change shown in the chat. Splitwise lets everyone in the group.
2. **Does a payment count before the other person confirms it?** Proposed: yes, marked "not confirmed yet". Otherwise one person who never opens the app holds up everyone.
3. **UPI in the first version?** Proposed: yes. A UPI ID is only shown to people in chats where you choose to share it.
4. **When?** It touches the core's message format, which chat rules (step 5 of [TEAMS.md](TEAMS.md)) are also changing. Proposed: after the step 4 screens are on every platform, before spaces.
