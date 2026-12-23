# Web GUI on the real core, disguised as a spreadsheet: design

Date: 2026-12-23. Status: draft for approval (reviewer questions settled).

## Intent

The user wants to use the web GUI now, for real Messenger chats, on this Mac. The TUI comes
later. The web app in the repo root (`src/`, "Local") is a demo: `src/backend.ts` is a
`FakeBackend` with made-up chats and no connection to anything. This work connects it to the
real core (the Messenger connector, protocol v1) and reshapes it so that anyone **walking
past** sees someone working in a spreadsheet, not chatting.

## Goals

1. The web app shows and sends real Messenger chats through `dm-messenger-connector`, using
   the same core logic as the TUI (`tui/src/direct.rs`: history cache, pending sends and
   their reconciliation, restarts, refused commands, read marks, `pins.json`).
2. **Disguise mode** (on by default): the whole app looks like an Office-on-the-web
   spreadsheet at all times.
   - Messages are rows; chats are sheet tabs; you type in the formula bar.
   - A panic key jumps to a real-looking budget sheet.
3. Started with one command: `./discrete-messenger web`.

## Non-goals

- Running the TUI and the web app at the same time. They take turns; a lock enforces it.
- Use from a phone or another computer. This Mac only (`127.0.0.1`).
- Hiding from screen sharing, screen recording or monitoring software. Disguise is for a
  glance from someone walking past.
- Discord. It stays in the backlog.
- Sending attachments or stickers. The core cannot send them yet: `send` is text plus reply.
- The other cover styles: build log, code editor, notes. They come later, as choices.

## Anti-goals (failure even if it works)

- A web page open in another tab can read or send messages through the bridge.
- Tokens, cookies or message text reach logs, error text or stderr. This rule already holds
  for the core.
- **A giveaway in disguise mode:**
  - a sound or a desktop pop-up
  - an unread count in the tab title
  - the word "Messenger" or "Local" anywhere on screen
  - a visible "Unlock" button
- The Messenger session is lost or overwritten.
- Microsoft product logos (such as the Excel "X" tile) or the words "Microsoft" and
  "Excel" appear anywhere in the UI. They are trademarks. Everything else may match.

## Constraints

- The connector is AGPL-3.0-only and stays a separate process, speaking protocol v1
  (`docs/connector-protocol.md`).
- The TUI crate is synchronous: threads plus `std::sync::mpsc`, edition 2021, no async
  runtime. The bridge follows that model.
- The web app is React 19, Vite 6, Tailwind 4 and TypeScript strict. There is no lockfile
  yet.
- `scripts/check.sh` must cover the new parts and stay safe: temp HOME, never the user's real
  folders.
- The Vite dev server binds `0.0.0.0` today (`vite.config.ts`). That must become `127.0.0.1`.

## Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A (picked)** | A Rust bridge built on the TUI's core code. It serves the web app and a WebSocket. | It touches the Rust side, but the GUI and the TUI share one tested core and behave the same. |
| B | A Node bridge next to the web app that passes the connector's lines through. All logic lives in TypeScript. | Quickest start, but it duplicates the core untested, and the two drift apart. |
| C | The connector itself serves the browser (`serve` mode). | It puts a web server in the AGPL connector and still duplicates the core in TypeScript. |

The user picked A, because the core should be good first, and the GUI should be a second
front end on it, not a second core.

## Decided by the user

- **Rust bridge** (A).
- **One at a time:** GUI now, TUI later; no running them together.
- **Threat:** someone walking past.
- **Cover:** Office style first, and the spreadsheet over the document. Dev-style covers
  come later.
- **It should look 1:1 like Office**: a close match of Excel for the web, within the
  trademark limit above.
- **The chat itself is drawn as a spreadsheet.** Chats are **sheet tabs at the bottom**,
  one per chat (option A in the mockups). The user chose this over a chat-list column.

## Design

### 1. Session lock (connector)

`dm-messenger-connector run` takes an exclusive, non-blocking `flock` on
`<session file>.lock` before it connects, and holds it until it exits.

If the lock is taken, it emits `status failed` with the detail "another discrete-messenger
is using this Messenger session", then exits non-zero. The TUI and the bridge show that text
as they show any connector failure.

The lock lives in the connector so that every host gets it, whichever one starts it. The
lock file holds no secrets.

### 2. The bridge (Rust, in the TUI crate)

- **Started as** `discrete-messenger-tui --web` *(my call: a mode of the existing binary,
  so `direct.rs`, `connector.rs` and the rest are reused without splitting the crate into a
  library)*.
- **Arguments:**
  - `--web-root DIR`: the built web app
  - `--port N`: optional; default `47913` *(my call)*. The port is fixed so the
    browser origin stays the same between launches, and saved settings survive. If the
    port is in use, the bridge exits with "port N is in use (is the web app already
    running?)".
  - `--connector messenger=PATH`: as today
- **Libraries:** `tiny_http` for files and the HTTP upgrade, `tungstenite` for the WebSocket.
  Both are synchronous *(my call)*.
- **Address:** it binds `127.0.0.1` only.
- **On start:** it creates a 32-byte random key from the OS random source. It prints one
  line to stdout, `http://127.0.0.1:PORT/#k=<hex key>`, and nothing else on stdout. The key
  goes in the URL fragment, so it never appears in an HTTP request line or a server log.
- **Connection checks.** A WebSocket upgrade to `/ws` is accepted only when:
  1. the `Origin` is exactly `http://127.0.0.1:PORT`, and
  2. the client's first message is `{"type":"hello","key":"<hex>"}`, matching in constant
     time, within 5 s.

  Anything else closes the socket. Wrong-key attempts are logged without the key.
- **Getting back in after a reload or a closed tab** *(my call)*:
  - The web app keeps the key in `sessionStorage`, so a reload in the same tab reconnects.
  - The launcher also prints the full URL in the terminal, so a new tab can be opened from
    there.
- **Clients:** one at a time. A new authenticated connection replaces the old one, and the
  old one is closed with a "opened in another tab" reason.
- **State:** the bridge owns a `Connectors` (Messenger only) and projects state much as
  `App` does:
  - chats sorted pins first, then by activity
  - unread counts
  - members' names
  - messages per opened chat
  - pins in `pins.json`

  Where `App` logic is plain data handling (sorting, unread counting, pins), the builder
  moves it into shared functions both front ends call, instead of copying it.
- **Wire protocol (browser ↔ bridge):** JSON, one object per WebSocket text frame.
  - **Bridge to browser:**
    - `snapshot` on connect: self, people, chats, pins, connection, has-more-chats
    - then deltas: `chat` (upsert), `messages` (a page for a chat, with `reached_start`),
      `message` (upsert), `removed`, `reaction`, `typing`, `read_by`, `status`,
      `send_result`, `action_failed`, `notice` (for refusals such as "cannot do that in this
      chat")
  - **Errors carry a code and a text** *(my call)*. Every error-like message (`notice`,
    `action_failed`, a failed `send_result`, a `failed` or `auth_expired` status) has a
    stable `code` (such as `session_in_use`, `signed_out`, `not_supported`, `send_failed`,
    `offline`), plus the core's own `text`.
    - In disguise mode the web app shows only neutral spreadsheet wording for the code, in
      the status bar. For example: "Couldn't save changes", "Sign-in needed", "Not
      available in this sheet".
    - The full `text` is shown only in Settings → Details, and when disguise is off.
    - This is how "the refusals are the same as the TUI's" holds without "Messenger"
      appearing in disguise.
  - **Browser to bridge:** `open`, `send` (`text`, `reply_to`, a client `local` id),
    `retry`, `react`, `edit`, `unsend`, `delete_for_me`, `mute`, `mark_read`, `load_older`,
    `load_more_chats`, `pin`, `unpin`, `reconnect`
  - Field names and shapes are the builder's. Each command maps to the `Direct` method of
    the same meaning, and the refusals are the same as the TUI's.
  - **Edit, Retry and React by message id** *(my call)*. Today `Direct` edits only the
    newest own message (`edit_last`), retries only the newest failed one, and reacts by
    position (`Target`). The core gains `edit(id, msg, text)`, `retry_message(id, msg)` and
    `react_to(id, msg, emoji)`.
    - The TUI's existing commands resolve their target and then call these, so the TUI's
      behaviour is unchanged and its tests keep passing.
    - The web app's right-click menu then works on any row: Edit on any of your messages
      (the connector still refuses what Messenger refuses), and Retry on any failed one.
- **Shutdown:** Ctrl+C, or the launcher's SIGTERM, shuts the connector down the way the TUI
  does: `shutdown`, then kill after 2 s.
- **Logging:** stderr gets errors and status, never message text.

### 3. The web app

- **Moved into `web/`** *(my call)*: `package.json`, `src/`, `index.html`, configs. The repo
  root then holds `tui/`, `connectors/`, `web/`.
- **A lockfile is added** (`package-lock.json`).
- **`vite.config.ts`:**
  - the dev server binds `127.0.0.1`
  - it proxies `/ws` to a bridge started separately, for UI work
- **`RealBackend`** has the same public surface as `FakeBackend`: `getSnapshot`,
  `subscribe`, `subscribeIncoming`, `sendMessage`, `retryMessage`, and the rest.
  - It reads the key from `location.hash`, then clears the hash with `history.replaceState`.
  - It connects to `/ws` and keeps the snapshot up to date from deltas.
  - If the connection drops, it reconnects with back-off, using the same key.
- **`FakeBackend` stays for UI work** without an account, selected only with `?demo`
  *(my call)*.
- **No core support yet, so hidden with the real backend:**
  - sending attachments and stickers
  - the rate-limit display (`getRateLimitStatus`)
  - the fake connection switcher (`setConnectionState`)
- **Received attachments** show as link-styled text, "[image] name.png", not openable in
  v1. Unsupported content shows as "[share]", "[poll]" and so on.

### 4. Disguise mode (the default look)

The whole app is a spreadsheet workbook, "Budget 2027 v3".

**Fidelity: as close to Excel for the web as possible**, side by side at a glance:
- the same layout, sizes, spacing, borders and colors: header bar, ribbon, name box and
  formula bar, column and row headers, gridlines, sheet tab strip, status bar
- the ribbon's icons come from **Fluent UI System Icons**, which Microsoft publishes under
  the MIT license; the licence file ships with the app
- the font is Segoe UI where it is installed, then the closest system font: `-apple-system`
  on macOS. No font files are copied.
- **not copied:** the Excel logo tile, the app-launcher "waffle" branding, and the words
  "Microsoft" and "Excel". The header shows the workbook name where Excel shows its own name.

The builder works from public screenshots of Excel for the web, as reference only, and
compares the app with them side by side before calling the look done.

- **Tab title and icon:** always "Budget 2027 v3.xlsx" with a plain green square icon. They
  never change: no unread count, no flashing.
- **Chrome:**
  - a green title bar saying "Budget 2027 v3 · Saved"
  - ribbon tabs (File, Home, Insert, Formulas, Data, View), for show only
  - a formula bar with a cell reference box
  - a status bar showing "Ready" and "Count: n"
- **A chat is a sheet.**
  - Row 1 holds the headers: Time, From, Message, Status.
  - Each message is one row.
  - Your own messages are dark blue. Status shows `sending`, `sent` or `seen`.
  - Long text is cut off with an ellipsis. Clicking the cell shows the full text in the
    formula bar, as Excel does.
  - Reactions show as a small red corner on the cell; hovering shows them, like a comment.
  - A reply shows as "↪ R<row>", and clicking it selects that row.
  - Scrolling to the top loads older messages.
- **Composing:**
  - The selected cell is the Message cell of the next empty row.
  - You type in the formula bar; Enter sends and Shift+Enter adds a new line.
  - A failed send shows `failed` in Status, and right-click offers Retry.
- **Sheet tabs** sit at the bottom, one per chat:
  - pinned chats first, then the most recent
  - unread chats in bold with "(n)"
  - a ▾ menu at the end lists every chat, with search; the existing Ctrl+O picker becomes
    this menu
  - right-clicking a tab gives Pin, Mute and Hide names
- **Right-clicking a row** gives Reply, React, Edit (own messages), Unsend (own messages)
  and Delete for me.
- **Connection state** shows in the status bar in spreadsheet words, never the platform's
  name: "Ready" when connected, "Syncing…" while connecting, "Offline (click to retry)"
  when offline, "Sign-in needed" when signed out *(my call on the wording)*.
- **The cover sheet ("Budget"):**
  - a believable budget table with formulas shown in the formula bar
  - cells can be clicked and selected, and the page can be scrolled
  - it shows **when:**
    - the panic key is pressed (Esc, today's lock key)
    - the browser tab is hidden
    - 2 minutes pass idle
  - **getting back** needs a key combination, Ctrl+Shift+Space by default, changeable in
    Settings. There is no button and no hint.
  - while the cover is up, the chat keeps syncing but **nothing in it is drawn**, and it
    does not mark chats read
- **In disguise mode:**
  - **no sounds**
  - **no desktop notifications**
  - **no unread count in the tab title**
- **Starting state and the way back in** *(my call)*:
  - A page opened from the launcher's URL starts **on the chat**.
  - A reload keeps the last state: on the cover if it was on the cover.
  - **Fallback:** if the unlock combination never reaches the page (an input-source
    shortcut or a Vietnamese typing tool can take Ctrl+Shift+Space), restarting with
    `./discrete-messenger web` always opens on the chat, where the combination can be
    changed in Settings.
- **Settings are saved** *(my call)*. They live in `localStorage` on the fixed origin:
  - disguise on or off
  - the unlock combination
  - Hide names
  - read receipts

  They hold no message text and no key.
- **Hide names** (the existing option) changes sheet tabs to "Sheet1, Sheet2…" and senders
  to "a, b, you".
- **Turning disguise mode off** in Settings brings back today's terminal-log look.

### 5. Launcher

`./discrete-messenger web`:

1. Refuses if there is no Messenger session yet, with the same message as the TUI.
2. Builds the connector, the TUI binary, and the web app. The web app build is `npm ci`,
   then `npm run build`, and runs only when `web/` sources are newer than `web/dist`.
3. Starts `discrete-messenger-tui --web --web-root web/dist --connector messenger=…`.
4. Reads the URL line and opens it with `open`.
5. Waits; Ctrl+C stops the bridge and the connector.

`web` takes the same optional platform word as the other commands (`web discord` →
"not available yet", exit 64).

### 6. Tests and checks

- **Rust:**
  - the lock: a second connector on the same session fails with the right detail
  - the bridge's connection checks: wrong Origin, missing key, wrong key, and a slow hello
    are each rejected
  - every error-like message carries a `code`
  - the new core methods (edit, retry, react by id) have tests, and the TUI's existing tests
    still pass
  - each browser command maps to the right `Direct` call, using the fake connectors the
    TUI tests use
  - a snapshot is sent on connect
  - the URL line format
- **Web:**
  - `tsc --noEmit`
  - unit tests (Vitest) for how `RealBackend` applies a snapshot and each delta, including
    reconciling a pending send
- **`check.sh`:**
  - runs the Rust tests as today
  - runs `npm ci && npm run lint && npm test` in `web/` when `node` is present, and prints
    "web: skipped (no node)" otherwise
  - launcher: `web discord` exits 64
- **Manual:** add web steps to `docs/messenger-checklist.md`:
  - sign in, open the app, send a message
  - panic key and the way back
  - switching tabs shows the cover
  - a second tab replaces the first
  - starting the TUI while the web app runs is refused

## Reviewer questions settled

A builder-style review raised five questions. All were settled as calls above, marked
*(my call)*:

1. Settings persistence: fixed port plus `localStorage`.
2. Re-entry after a reload: `sessionStorage`, plus the URL printed in the terminal.
3. Error text in disguise: codes plus neutral wording.
4. Starting state and lock-out fallback.
5. Id-based edit, retry and react in the core.

## Left to the builder

- Exact wire message shapes and field names.
- Which `App` logic moves into shared functions, and how.
- How many sheet tabs are visible before the ▾ menu takes over.
- The budget sheet's contents.
- Styling details, as long as nothing from the anti-goals appears.
