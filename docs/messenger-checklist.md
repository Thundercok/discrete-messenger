# Messenger real-account checklist

Run on your own account, in order. Fill **Result** with ✅, or ❌ plus a short note (what you saw,
what you expected). Never paste cookies, the session file or message text into a note; `doctor`
output and the log are safe to share.

Before you start: a group chat with at least one other person who can reply, react and send a
picture and a voice message; a phone with Messenger open on the same account.

| # | Action | Expected | Result |
|---|---|---|---|
| 1 | `./discreet-messenger login` and sign in on messenger.com in the window that opens | Window closes by itself; prints the account id and the session path; no password asked in the terminal | |
| 2 | `./discreet-messenger login --replace` | Same as 1; the old session is replaced | |
| 3 | `./discreet-messenger doctor` | `result:    ready; start with: …`; `session:` shows mode 600 | |
| 4 | `./discreet-messenger` | Status says connecting, then the chat list; dot `M●` turns green | |
| 5 | Look at the chat list | Groups show their names; unnamed groups show member names or a count; most recent first | |
| 6 | Open a group (←→ or ^O and type part of its name) | History shows within a few seconds, newest at the bottom | |
| 7 | `/older` (or PgUp at the top) | "Loading older messages…", then earlier messages appear above | |
| 8 | `/more` | Older chats are added to the list | |
| 9 | Type a short message, Enter | Shows as sending, then sent; it appears on the phone | |
| 10 | Paste a block of 3 lines, Enter | Sent as one message with its 3 lines, on the phone too | |
| 11 | `/reply ok` | Phone shows it as a reply to the newest message from someone else | |
| 12 | `/react 👍` | "Reacting 👍 to …"; phone shows 👍 on that message | |
| 13 | `/react love` | Phone shows ❤ (Messenger's love reaction) | |
| 14 | `/unreact` | "Removing your reaction on …"; gone on the phone | |
| 15 | `/edit fixed text` | "Changing …"; your newest message shows "(edited)" here and on the phone | |
| 16 | `/unsend`, then `/unsend` again within 10 s | First: "Type /unsend again within 10 s …"; second: "Removing it for everyone…"; gone on the phone | |
| 17 | `/delete`, then `/delete` again within 10 s | Message leaves your view only; the phone (other person) still shows it | |
| 18 | In a group, type `@` and two letters of a member's name, Tab, then send | Name completes; the phone shows a real tag (the member gets a mention) | |
| 19 | `/mute 15m`, then `/unmute` | "Muting … until …"; 🔕 shows; Messenger on the phone shows it muted, then not | |
| 20 | `/pin` | "Pinned: …"; 📌 and the chat stays at the top after a new message elsewhere | |
| 21 | Have someone send a picture; `/o`, then `/s` | `/o` opens it; `/s` says "Saved …" in `~/Downloads/messenger` | |
| 22 | Have someone send a voice message; `/o` | Plays in your default player | |
| 23 | Have someone send a link; `/link` | "Opening …" and the browser opens it | |
| 24 | `/copy` | "Copied …"; paste elsewhere shows the newest message's text | |
| 25 | `/find` with a word from an older loaded message | Lists matches with how far back each is | |
| 26 | Have someone type in the open chat | "… is typing…" under the messages, gone when they stop | |
| 27 | Send a message; have them open the chat | "✓ Seen by …" under your newest sent message | |
| 28 | Have someone send a message while the chat is on screen and the terminal has focus | The phone (or their side) shows it read | |
| 29 | Turn Wi-Fi off for 30 s; have someone send 2 messages; turn it back on | `M●` turns grey and the footer says "Messenger reconnecting…", then `M●` is green again; both messages show, none lost or doubled | |
| 30 | Send a message and quit (^D) right away | Waits up to 3 s; quits cleanly; names any message not confirmed | |
| 31 | Send 6 messages within 5 s | The 6th fails with "sending too fast: wait a few seconds, then /retry"; `/retry` later sends it | |
| 32a | `./discreet-messenger check` | Prints `encrypted chats: device 122` (or the device `setup-e2ee` registered) | |
| 32b | Receive a message in an encrypted 1:1 chat | It appears within a few seconds, in that chat | |
| 32c | Send to yourself (your own 1:1 chat) | The phone shows it | |
| 32d | Send to a friend who agreed to test | They get it; the row turns `sent` | |
| 32e | Reply to one of their messages | Their app shows it as a reply to that message | |
| 32f | React, then remove the reaction | Their app shows the reaction, then not | |
| 32g | Edit one of your messages | Their app shows the new text, marked edited | |
| 32h | Unsend one of your messages | Their app shows it as removed | |
| 32i | Read receipts both ways | Opening their message marks it seen on their side; theirs shows here | |
| 32j | Typing both ways | Each side sees the other typing | |
| 32k | Encrypted group: receive, send, react | Messages arrive named by sender; yours reaches every member; a reaction shows for them | |
| 32l | Quit and start again, open a chat | Earlier messages are there; above them: "Earlier messages are in the Messenger app." | |
| 32m | Have someone write while the app is closed, then start it | Those messages arrive at the start | |
| 32n | Web: send in an encrypted chat; check the disguise | It sends; the sheet shows no new wording | |
| 32o | `./discreet-messenger logout` (online) | Says the device was removed; Messenger's settings no longer list it | |
| 32p | `logout` with the network off | Fails with `(offline); nothing was deleted`; `check` still shows the device | |
| 32q | `logout --force` with the network off | Deletes; says the device stays listed in Messenger's settings until removed there | |
| 33 | Run `./discreet-messenger web` | Opens the browser directly on the chat sheet (`Budget 2027 v3`) | |
| 34 | Send a message from the formula bar (Enter) | Row status shows `sending`, then `sent`; it appears on the phone | |
| 35 | Press Esc (with no menu open), then Ctrl+Shift+Space | Esc shows the budget cover sheet; Ctrl+Shift+Space returns to the chat sheet | |
| 36 | Switch browser tabs and come back | Budget cover sheet is showing on return | |
| 37 | Reload the page | Reconnects automatically without needing the link again | |
| 38 | Open the printed URL in a second tab | Second tab takes over; first tab shows offline/replaced and stops reconnecting | |
| 39 | Start the TUI while the web app is running | TUI reports the session is in use; the web app keeps working | |
| 40 | Have someone send a message in disguise mode | No sound and no desktop notification arrives | |
| 41 | Watch the browser tab title during unread arrivals | Title stays `Budget 2027 v3.xlsx` with no unread count | |

When a line fails, `./discreet-messenger doctor` and `/status` inside the app say what the
connector saw. Each ❌ gets reproduced offline in a test, then fixed.
