# Web bridge and spreadsheet disguise: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development
> or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox
> (`- [ ]`) syntax for tracking.

**Goal:** Run the web GUI on real Messenger through the core. It looks 1:1 like an Office
spreadsheet: chats are sheets, messages are rows, and a panic key shows a budget sheet.

**Architecture:**
- A `--web` mode of `discrete-messenger-tui`. It reuses `Connectors`/`Direct`/`Store` and
  serves `web/dist` plus a WebSocket on `127.0.0.1:47913`, guarded by an Origin check and a
  one-time key.
- The React app moves to `web/`. A `RealBackend` with `FakeBackend`'s surface speaks the
  JSON wire below. A spreadsheet shell replaces the terminal-log look when disguise is on.
- The connector takes a session lock, so the TUI and the web app take turns.

**Tech stack:**
- Rust 2021: `tiny_http`, `tungstenite`; std only for randomness and locking.
- React 19, Vite 6, Tailwind 4, TypeScript.
- Vitest.
- `@fluentui/svg-icons` (MIT).

**Spec:** `docs/superpowers/specs/2026-12-23-web-bridge-disguise-design.md`

## Global Constraints

- **Work on `main`.** The user wants one branch.
- **No commit per task.** Commit and push once, at the end, only when the user says so.
  This is the user's CLAUDE.md rule.
- **No AI attribution** in commits.
- **Addresses:**
  - the bridge binds `127.0.0.1` only, default port `47913`, overridable with `--port N`
  - the Vite dev server binds `127.0.0.1`
- **The key:**
  - 32 random bytes from `/dev/urandom`, as lowercase hex
  - it is only ever in the URL fragment `#k=`, in `sessionStorage`, and in the first
    WebSocket message
  - it is never logged
- **Accepted WebSocket:**
  - path `/ws`
  - `Origin` equals `http://127.0.0.1:<port>` exactly
  - the first text frame is `{"type":"hello","key":…}` within 5 s, compared in constant
    time
- **Never in logs, stderr or error text:** message text, cookies, tokens or the key.
- **Disguise never shows:**
  - the words "Messenger", "Local", "Microsoft" or "Excel"
  - the Excel logo tile
  - an unread count in `document.title`
  - a sound or a desktop notification
  - an "Unlock" button
- **Fixed copy:**

  | What | Text |
  |---|---|
  | Tab title | `Budget 2027 v3.xlsx` |
  | Header | `Budget 2027 v3` and `Saved` |
  | Status bar | `Ready`, `Syncing…`, `Offline (click to retry)`, `Sign-in needed` |
  | Lock detail | `another discrete-messenger is using this Messenger session` |
  | Port in use | `port N is in use (is the web app already running?)` |
  | Default unlock combination | Ctrl+Shift+Space |

- **Covered by `scripts/check.sh`.** It never touches the real HOME. Never run the launcher
  outside `check.sh`.

## Wire protocol (browser ↔ bridge)

Shared by Tasks 3–6. JSON, one object per WebSocket text frame. `chat` ids are room ids
(`messenger:<id>`).

```ts
// browser → bridge
{type:"hello", key}
{type:"open", chat}
{type:"send", chat, local, text, reply_to?}
{type:"retry", chat, message}
{type:"react", chat, message, emoji}          // "" removes
{type:"edit", chat, message, text}
{type:"unsend", chat, message}
{type:"delete_for_me", chat, message}
{type:"mute", chat, until_ms}
{type:"mark_read", chat}
{type:"load_older", chat}
{type:"load_more_chats"}
{type:"pin", chat}
{type:"unpin", chat}
{type:"reconnect"}

// bridge → browser
{type:"snapshot", self_id, chats:Chat[], pins:string[], connection:Conn, has_more_chats}
{type:"chat", chat:Chat}                       // upsert
{type:"chat_removed", chat}
{type:"messages", chat, messages:Msg[], reached_start}   // replaces that chat's loaded list
{type:"incoming", chat, message:Msg}           // live, from someone else
{type:"typing", chat, names:string[]}
{type:"status", connection:Conn, code?, text?}
{type:"error", code, text, chat?}
{type:"replaced"}                              // another tab took over; then the socket closes

Chat = {id, title, is_group, participants:{id,name}[], last_activity_ms, unread,
        muted_until_ms, e2ee, can_send, pinned}
Msg  = {id, sender_id, sender_name, from_me, ts_ms,
        kind:"text"|"image"|"file"|"video"|"audio"|"unsupported",
        text, name?, delivery:"sending"|"sent"|"failed", error?, reply_to?, edited,
        reactions:{who,emoji}[], seen_by:string[]}
Conn = "connecting"|"connected"|"reconnecting"|"offline"|"signed_out"
code = "session_in_use"|"signed_out"|"offline"|"refused"|"send_failed"|"action_failed"|"bad_request"
```

## Review Focus

1. **Another web page connects** to `ws://127.0.0.1:47913/ws`, with a foreign Origin or no
   key. It must get nothing, not even the chat list. Pinned in Task 3 (auth) and Task 5
   (an end-to-end rejection test).
2. **Reload or Cmd+W, then reopen the printed URL.** The app must reconnect. A second tab
   must take over, and the first must say it was replaced, not loop reconnecting. Pinned in
   Task 5 (`replaced`) and Task 7 (the `RealBackend` key from `sessionStorage`, no
   reconnect after `replaced`).
3. **A connector error that names Messenger** (lock, signed out) arrives in disguise mode.
   Only neutral wording may show. Pinned in Task 4 (codes) and Task 9 (`disguiseText`
   never returns a banned word).
4. **The unlock combination is swallowed by the OS.** Opening from the launcher must land
   on the chat. Pinned in Task 9: the starting state is `chat` when the URL had `#k=`,
   and the saved state otherwise.
5. **A long Vietnamese message, or one with a newline.** The cell must show it cut off with
   an ellipsis, and the formula bar must show all of it, without breaking the grid. Pinned
   in Task 10 (`cellText` single-line, `formulaText` full).

---

### Task 1: Session lock in the connector

**Files:**
- Modify: `connectors/messenger/src/session.rs`, `connectors/messenger/src/run.rs`
- Test: in `session.rs` tests

**Interfaces:**
- Produces:
  - `pub fn lock(path: &Path) -> Result<std::fs::File, SessionError>`, which opens or
    creates `<path>.lock` with mode 0600 and calls `File::try_lock()` (std)
  - `SessionError::InUse`, displayed as the fixed lock detail

- [ ] **Step 1: Write the failing test** `second_lock_on_the_same_session_is_refused`.
  - lock a temp session path: Ok
  - lock it again while the first `File` is alive: `Err(SessionError::InUse)`, displaying
    exactly `another discrete-messenger is using this Messenger session`
  - drop the first, lock again: Ok
- [ ] **Step 2:** Run `cargo test -p dm-messenger-connector second_lock`.
  Expected: FAIL, because `lock` is not defined.
- [ ] **Step 3: Implement `lock`.** In `run()`, after `session::load` succeeds, call
  `session::lock(path)` and keep the `File` alive for the whole run.
  - On `InUse`: emit `Hello` (as the signed-out branch does), then
    `io.status(WireStatus::Failed, 0, Some(e.to_string()))`, then exit with code 3.
- [ ] **Step 4:** Run `cargo test` in `connectors/messenger`.
  Expected: all pass (54).

### Task 2: Edit, retry and react by message id in the core

**Files:**
- Modify: `tui/src/aio_core.rs` (Store), `tui/src/direct.rs`
- Test: `tui/src/direct.rs` tests

**Interfaces:**
- Produces, in `Store`:
  - `pub fn take_failed(&mut self, id: &ConversationId, msg: &MessageId) -> Option<(MessageContent, Option<MessageId>)>`
  - `take_last_failed` becomes a call to it, with the newest failed id
- Produces, in `Direct`:
  - `pub fn edit(&mut self, id: &ConversationId, msg: &MessageId, text: &str) -> Result<(), String>`:
    refuses an empty text, a message not from me, a pending `local:` id, or an unknown id
  - `pub fn retry_message(&mut self, id: &ConversationId, msg: &MessageId) -> Result<(), String>`
  - `pub fn react_to(&mut self, id: &ConversationId, msg: &MessageId, emoji: &str) -> Result<(), String>`
  - `edit_last`, `retry` and `react` keep their signatures and results, but call these

- [ ] **Step 1: Write the failing tests:**
  - `edit_by_id_sends_edit_for_that_message`
  - `edit_by_id_refuses_others_and_pending`
  - `retry_message_resends_that_failed_one_only`: two failed sends, retry the older; one
    `send` goes out with its text; the newer stays failed
  - `react_to_by_id`

  Use the fake connector helpers already in `direct.rs` tests.
- [ ] **Step 2:** Run `cargo test edit_by_id retry_message react_to`.
  Expected: FAIL (not defined).
- [ ] **Step 3: Implement**, and route the old methods through the new ones.
- [ ] **Step 4:** Run `cargo test` in `tui`.
  Expected: all pass. No existing test changed.

### Task 3: `--web` options, key and connection checks

**Files:**
- Create: `tui/src/web/mod.rs`, `tui/src/web/auth.rs`
- Modify: `tui/src/cli.rs`, `tui/src/main.rs` (`mod web;`), `tui/Cargo.toml`
  (`tiny_http = "0.12"`, `tungstenite = "0.24"`; use whatever versions are newest that
  build)

**Interfaces:**
- Produces, in `CliOptions`:
  - `web: bool`
  - `web_root: Option<PathBuf>`
  - `port: u16` (default 47913)
- Produces, in `auth.rs`:
  - `pub fn new_key() -> io::Result<String>`: 64 hex characters
  - `pub fn origin_ok(origin: Option<&str>, port: u16) -> bool`
  - `pub fn key_ok(sent: &str, key: &str) -> bool`: constant time; false on a length
    mismatch
  - `pub fn hello_key(frame: &str) -> Option<String>`: parses `{"type":"hello","key":…}`
- `--web` without `--web-root` is a usage error, exit 2.

- [ ] **Step 1: Write the failing tests.**
  - **CLI:**
    - `--web --web-root /x --port 5000` parses
    - `--web` alone gives the error `--web needs --web-root DIR`
    - `--port 0` is accepted
    - `--port x` is an error
  - **auth:**
    - `new_key` gives 64 hex characters, and two keys differ
    - `origin_ok(Some("http://127.0.0.1:47913"), 47913)` is true
    - false for `http://localhost:47913`, `https://127.0.0.1:47913`, the wrong port, `None`
      and `"null"`
    - `key_ok` is true only for an exact match
    - `hello_key` rejects other types and non-JSON
- [ ] **Step 2:** Run `cargo test web:: cli::`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** The usage text gains:
  - `      --web                      Serve the web app instead of the terminal UI`
  - `      --web-root <DIR>           The built web app (with --web)`
  - `      --port <N>                 Web port (default 47913)`
- [ ] **Step 4:** Run `cargo test`.
  Expected: PASS.

### Task 4: Wire types, and mapping core to wire

**Files:**
- Create: `tui/src/web/wire.rs`, `tui/src/web/state.rs`

**Interfaces:**
- Consumes: `Connectors`, `Direct` (including the Task 2 methods),
  `direct::{load_pins, save_pins, pins_path}`, `ChatKey`, `Store::{conversation_list,
  messages, seen_by, typing}`
- Produces:
  - `wire.rs`: `enum ClientMsg` (serde, `#[serde(tag="type", rename_all="snake_case")]`)
    and `enum ServerMsg`, exactly matching the Wire protocol section.
    `ClientMsg::parse(&str) -> Result<ClientMsg, String>`.
  - `state.rs`: `pub struct Bridge { connectors: Connectors, pins: HashSet<String>,
    pins_path: Option<PathBuf>, open: Option<String> }`
    - `pub fn new(connectors: Connectors) -> Self`
    - `pub fn snapshot(&self) -> ServerMsg`
    - `pub fn handle(&mut self, msg: ClientMsg) -> Vec<ServerMsg>`: an immediate refusal
      becomes `error` with code `refused` and the core's own text
    - `pub fn poll(&mut self) -> Vec<ServerMsg>`: turns `Connectors::poll` events into
      `chat`, `messages` (for the open chat), `incoming`, `typing`, `status` and `error`
- **Error codes:**
  - `status Failed`, with the detail starting `another discrete-messenger is using` →
    `session_in_use`
  - `AuthExpired` → `signed_out`
  - `ConnectorExited` → `offline`
  - `ActionFailed` → `action_failed`
  - a failed send → `send_failed`
  - a frame that does not parse → `bad_request`

- [ ] **Step 1: Write the failing tests** (fake connectors from `app/connectors.rs` tests,
  moved into a `#[cfg(test)] pub(crate) mod testkit` that both use):
  - `snapshot_lists_chats_with_pins`
  - `each_command_reaches_the_connector`: one test per row; checks the command written to
    the fake's log, as `a_message_goes_only_to_the_connector_that_owns_the_chat` does
  - `send_shows_pending_then_sent`: a `messages` delivery goes `sending`, then `sent`
  - `a_refusal_is_an_error_with_code_refused_and_the_core_text`
  - `lock_failure_maps_to_session_in_use`
  - `auth_expired_maps_to_signed_out`
  - `pins_persist_through_save_pins`, using a temp `pins_path`
  - `bad_frame_is_bad_request`
- [ ] **Step 2:** Run `cargo test web::`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** `Msg.text` for media is the file name; for unsupported content
  it is `[kind]`.
- [ ] **Step 4:** Run `cargo test`.
  Expected: PASS. Run `cargo clippy -- -D warnings`.
  Expected: clean.

### Task 5: Serving: files, WebSocket, one client

**Files:**
- Create: `tui/src/web/server.rs`
- Modify: `tui/src/main.rs` (`run()` dispatches `opts.web` to `web::run`, after `start_connectors`)

**Interfaces:**
- Consumes: Task 3 `auth`, Task 4 `Bridge`. `main.rs` keeps its private
  `start_connectors(&CliOptions) -> io::Result<(Connectors, Vec<(Platform, String)>)>`, and
  passes the result in; start errors go into the first `snapshot` as `error` messages.
- Produces: `pub fn run(opts: &CliOptions, connectors: Connectors, start_errors: Vec<(Platform, String)>) -> io::Result<()>`. It:
  - binds, or fails with the port-in-use text
  - prints exactly one stdout line: `http://127.0.0.1:<port>/#k=<key>`
  - serves `web_root` files (`/` → `index.html`), refusing paths with `..`
  - upgrades `/ws` after the Origin check, then waits up to 5 s for the hello
  - on hello, sends `snapshot`, then loops: client frames go to `Bridge::handle`, and
    `Bridge::poll` runs every 30 ms
  - when a new authenticated client arrives, sends the old one `{"type":"replaced"}` and
    closes it
  - on SIGINT or SIGTERM, drops `Bridge` (the connector shutdown, as in the TUI)

  Threads plus `mpsc`, no async.

- [ ] **Step 1: Write the failing tests**, end to end on port 0, with a `tungstenite`
  client and the fake connector:
  - `serves_index_and_refuses_dotdot`
  - `rejects_foreign_origin`: no frames received
  - `rejects_wrong_key_and_slow_hello`
  - `hello_gets_snapshot`
  - `second_client_replaces_first`: the first gets `replaced`, then close
  - `prints_one_url_line`: calls the function that builds the line
- [ ] **Step 2:** Run `cargo test web::server`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Run `sh scripts/check.sh`.
  Expected: `all checks passed`.

### Task 6: Launcher `web`, and check.sh

**Files:**
- Modify: `discrete-messenger`, `scripts/check.sh`

**Interfaces:**
- Consumes: Task 5's stdout line, and `npm` in `web/` (Task 7)
- Produces: `./discrete-messenger web [messenger]`. It:
  - refuses without a session, using the same text as the TUI start
  - builds the connector and the TUI
  - builds `web/` when any file under `web/src`, `web/index.html` or `web/package*.json`
    is newer than `web/dist/index.html`, running `npm ci && npm run build`. Without `npm`,
    it says `discrete-messenger: web needs Node.js (npm) to build the web app`, exit 1.
  - starts the bridge, reads the first stdout line, and prints
    `Open: <url>   (Ctrl+C stops)`
  - runs `open <url>` and waits

  `web discord` → `not_yet`, exit 64.

- [ ] **Step 1:** In `check.sh`, add `web discord` to the exit-64 loop. Also add: when
  `node` is present, run `npm ci && npm run lint && npm test` in `web/`; otherwise print
  `web: skipped (no node)`.
- [ ] **Step 2:** Run `sh scripts/check.sh`.
  Expected: FAIL on `web discord`.
- [ ] **Step 3: Implement** the launcher branch. `web` joins the platform-word `case`.
- [ ] **Step 4:** Run `sh scripts/check.sh`.
  Expected: `all checks passed`.

### Task 7: The web app in `web/` with `RealBackend`

**Files:**
- Move: `package.json`, `index.html`, `metadata.json`, `tsconfig.json`, `vite.config.ts` and
  `src/` → `web/`, using `git mv`
- Create: `web/package-lock.json` (via `npm install`), `web/src/realBackend.ts`,
  `web/src/backendTypes.ts`, `web/src/wire.ts`, `web/src/realBackend.test.ts`
- Modify:
  - `web/src/backend.ts`: the class stays; the types move to `backendTypes.ts`; it exports
    `backend`, chosen as `FakeBackend` when `location.search` has `demo`, else
    `RealBackend`
  - `web/vite.config.ts`: `host: '127.0.0.1'`; `server.proxy['/ws']` points to
    `ws://127.0.0.1:47913` with `ws: true` and the header
    `origin: 'http://127.0.0.1:47913'`
  - `web/package.json`: adds `"test": "vitest run"` and devDependency `vitest`
  - `.gitignore`: `web/node_modules/`, `web/dist/`

**Interfaces:**
- Produces: `class RealBackend`, implementing every public method `FakeBackend` has
  (`getSnapshot`, `subscribe`, `subscribeIncoming`, `sendMessage`, `retryMessage`,
  `addReaction`, `removeReaction`, `editMessage`, `unsendMessage`, `deleteMessage`,
  `pinChat`, `unpinChat`, `muteChat`, `unmuteChat`, `isChatMuted`, `markChatRead`,
  `reconnect`, `loadOlderMessages`, `loadMoreChats`, `getChatDisplayName`).
  - `getRateLimitStatus` returns "never limited".
  - `setConnectionState` does nothing.
  - `capabilities: {attachments:false, stickers:false, rateLimit:false, devTools:false}`;
    `FakeBackend` gets the same field, all true.
- Produces: `wire.ts`, the TS types of the Wire protocol section, plus
  `applyServerMsg(state, msg): state`, which is pure.
- **The key:**
  1. `#k=` from `location.hash`
  2. else `sessionStorage['dm.key']`

  It is saved to `sessionStorage`, and the hash is cleared with `history.replaceState`.
  With no key at all, connection is `signed_out`, with `error` code `bad_request` and text
  `open the link printed by ./discrete-messenger web`.
- **Reconnecting:** back-off of 1, 2, 4 … 30 s, but **never after `replaced`**.

- [ ] **Step 1: Write the failing tests** (Vitest, on `applyServerMsg` and a fake socket):
  - `snapshot_fills_state`
  - `messages_replace_the_chat_list`
  - `pending_send_shows_sending_then_sent`
  - `error_with_chat_marks_failed_send`
  - `replaced_stops_reconnecting`
  - `key_from_hash_moves_to_sessionStorage_and_hash_is_cleared`
  - `no_key_shows_signed_out`
- [ ] **Step 2:** Run `npm test` in `web/`.
  Expected: FAIL.
- [ ] **Step 3: Implement.** The UI hides attachment and sticker sending, the rate-limit
  text and the dev connection switcher when a capability is false.
- [ ] **Step 4:** Run `npm run lint && npm test && npm run build`.
  Expected: PASS. Run `sh scripts/check.sh`.
  Expected: `all checks passed`.

### Task 8: The spreadsheet shell (1:1 look)

**Files:**
- Create:
  - `web/src/sheet/SheetShell.tsx`: header, ribbon, name box and formula bar, grid frame
    with A/B/C… and 1/2/3… headers, sheet tab strip, status bar
  - `web/src/sheet/icons.ts`: imports from `@fluentui/svg-icons`
  - `web/src/sheet/sheet.css`
  - `web/THIRD_PARTY.md`: the Fluent UI System Icons MIT licence text
- Modify: `web/package.json` (dependency `@fluentui/svg-icons`)

**Interfaces:**
- Produces:
  `<SheetShell title nameBox formula onFormulaChange onFormulaEnter tabs activeTab onTab status onStatusClick>{grid}</SheetShell>`

  where `tabs: {id, label, bold}[]`.
- **Look:** Excel for the web as of 2026.
  - the header is green, `#107c41`
  - the ribbon tabs are File, Home, Insert, Formulas, Data and View. Home is selected and
    shows real icon groups: Clipboard, Font, Alignment, Number. They are decorative and do
    nothing.
  - Calibri 11 for cells, falling back to `-apple-system`; Segoe UI for chrome, falling
    back to `-apple-system`
  - gridlines `#e1dfdd`; header cells `#f3f2f1`; the selected cell has a 2 px `#107c41`
    border and its row and column headers are highlighted
- **Not allowed:** a logo tile, a waffle, the words from the banned list.

- [ ] **Step 1: Write the failing test** `shell_text_has_no_banned_words`. Render
  `SheetShell` to a string with `react-dom/server` and check it contains none of
  `Messenger|Local|Microsoft|Excel`, ignoring case and matching whole words.
- [ ] **Step 2:** Run `npm test`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Run `npm test`.
  Expected: PASS.
- [ ] **Step 5: Compare side by side.**
  1. Run `npm run dev` together with a bridge started by hand, or `?demo`.
  2. Screenshot it in the Browser pane.
  3. Put the screenshot next to a public Excel for the web screenshot, used as reference
     only and not saved to the repo.
  4. Fix spacing, colors and sizes until they match at a glance.
  5. Show both to the user.

### Task 9: The disguise state (cover, unlock, settings, giveaways)

**Files:**
- Create: `web/src/disguise/disguise.ts` (pure logic), `web/src/disguise/disguise.test.ts`
- Modify: `web/src/App.tsx`: wire it in; it replaces `LockScreen` when disguise is on

**Interfaces:**
- Produces, all pure and tested:
  - `type View = 'chat' | 'cover'`
  - `initialView(hadKeyInUrl: boolean, saved: View | null): View`: `'chat'` when
    `hadKeyInUrl`, else `saved ?? 'chat'`
  - `matchesCombo(e: {key, ctrlKey, shiftKey, altKey, metaKey}, combo: string): boolean`:
    the combo format is `"Ctrl+Shift+Space"`
  - `disguiseText(code: string | undefined, conn: Conn): string`: one of the fixed status
    texts, or `Couldn't save changes` (`send_failed`, `action_failed`) or
    `Not available in this sheet` (`refused`)
  - `type Settings = {disguise: boolean, combo: string, hideNames: boolean, readReceipts: boolean}`
  - `loadSettings(storage): Settings` and `saveSettings(storage, s)`, under
    `localStorage['dm.settings']`. Defaults: `{disguise:true, combo:'Ctrl+Shift+Space',
    hideNames:false, readReceipts:true}`.
- **What App does in disguise:**
  - the view becomes `'cover'` on Esc (when no menu is open), on `visibilitychange` to
    hidden, and after 2 min idle
  - `matchesCombo` brings it back to `'chat'`
  - `document.title` stays `Budget 2027 v3.xlsx`, and the favicon is a green-square data
    URL; both are set once and never changed
  - `playQuietNotificationSound` and `showPrivateNotification` are skipped
  - while on `'cover'`, no `mark_read` is sent
  - the view is saved in `sessionStorage['dm.view']` for reloads
  - Settings → Details lists the last 20 full error texts

- [ ] **Step 1: Write the failing tests:**
  - `initialView` (all 4 cases)
  - `matchesCombo`: exact modifiers only, so Ctrl+Space alone does not match
    Ctrl+Shift+Space
  - `disguiseText_never_names_the_platform`: for every code × conn, the result is not
    matched by `/messenger|local|microsoft|excel|discrete/i`
  - settings round trip, defaults on empty or corrupt storage
- [ ] **Step 2:** Run `npm test`.
  Expected: FAIL.
- [ ] **Step 3: Implement**, and wire it into `App.tsx`. With disguise off, today's
  terminal-log UI and `LockScreen` are unchanged.
- [ ] **Step 4:** Run `npm run lint && npm test`.
  Expected: PASS.

### Task 10: Chat as a sheet, and the cover sheet

**Files:**
- Create:
  - `web/src/sheet/ChatSheet.tsx`
  - `web/src/sheet/CoverSheet.tsx`
  - `web/src/sheet/rows.ts`, with `rows.test.ts`
- Modify: `web/src/App.tsx`: in disguise it renders `SheetShell` with `ChatSheet` or
  `CoverSheet`; `ContextMenu` is reused for the row and tab menus

**Interfaces:**
- Consumes: Task 8 `SheetShell`, Task 9 `View` and `Settings`, `backend` (Task 7)
- Produces (pure, in `rows.ts`):
  - `messageRows(msgs: Message[], label: (id) => string): Row[]`, with
    `Row = {n, time, from, text, status, mine, reactions, replyToRow?, id}`.
    - rows start at 2, under a header row 1 of Time/From/Message/Status
    - `status` is `sending`, `sent`, `seen` or `failed`
    - `replyToRow` is the row number of `reply_to` when it is loaded
  - `cellText(text): string`: the first line, with newlines shown as `⏎`. CSS cuts it off
    with an ellipsis.
  - `formulaText(text): string`: the full text
  - `sheetTabs(chats, pins, unread, hideNames): {id, label, bold}[]`:
    - pinned first, then by `last_activity_ms`
    - an unread chat gets the label `"<name> (n)"` and bold
    - `hideNames` gives `Sheet1…`
- **Behaviour:**
  - The selected cell is the next empty row's Message cell, and the name box shows it
    (for example `C9`).
  - The formula bar edits the draft; Enter sends; Shift+Enter adds a newline.
  - Clicking a message cell shows `formulaText` read-only in the formula bar. Esc or
    clicking the empty row goes back to the draft.
  - Scrolling to the top calls `loadOlderMessages`.
  - Right-clicking a row: Reply, React (the six usual emoji), Edit and Unsend (mine only),
    Retry (failed only), Delete for me.
  - Right-clicking a tab: Pin/Unpin, Mute 1 h / 8 h / until turned on / Unmute, Hide names.
  - Up to 8 tabs show, then `▾`, which opens the existing chat picker, restyled as a
    sheet list.
  - The status bar shows `disguiseText`, and `Count: <rows>` on the right. Clicking it when
    offline calls `reconnect`.
  - `CoverSheet` is a static budget of about 12 rows × 6 columns, with plausible items and
    `=SUM` totals. Clicking a cell selects it and shows its formula. Its tabs are Budget,
    Q1, Q2 and Summary.
  - Reactions show as a red corner, with the list in a `title` tooltip.

- [ ] **Step 1: Write the failing tests** (`rows.test.ts`):
  - `rows_start_at_2_with_header`
  - `reply_points_to_loaded_row`
  - `seen_when_seen_by_non_empty`
  - `cellText_single_line_formulaText_full` (Vietnamese text with `\n`)
  - `tabs_pinned_first_then_recent`
  - `unread_tab_bold_with_count`
  - `hideNames_gives_SheetN`
- [ ] **Step 2:** Run `npm test`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Run `npm run lint && npm test && npm run build`, then
  `sh scripts/check.sh`.
  Expected: PASS and `all checks passed`.
- [ ] **Step 5: Try it with `?demo`** in the Browser pane:
  - send, reply, react, edit, unsend, retry
  - switch tabs
  - Esc to the cover, and the combination back
  - hide the tab and come back: the cover shows

  Then screenshot it for the user.

### Task 11: Checklist

**Files:**
- Modify: `docs/messenger-checklist.md`

- [ ] **Step 1:** Add the web checks, numbered after #32:
  - `./discrete-messenger web` opens on the chat sheet
  - a real send shows `sending`, then `sent`
  - Esc shows the budget; Ctrl+Shift+Space comes back
  - switching browser tabs shows the budget on return
  - a reload reconnects
  - a second tab takes over, and the first goes quiet
  - starting the TUI while the web app runs gives the session-in-use message, and the web
    app keeps working
  - no sound or pop-up arrives in disguise
  - the tab title never changes
- [ ] **Step 2:** Run `sh scripts/check.sh`.
  Expected: `all checks passed`.

## Closing checks

- Run `sh scripts/check.sh`.
  Expected: `all checks passed`, with the web tests run, not skipped.
- Confirm that `~/.config/aio`, `~/.local/state/aio` and `~/.local/share/aio` still exist
  and that no `~/.config/discrete-messenger` was created.
- Run `grep -rniE '\b(microsoft|excel)\b' web/src`.
  Expected: no hits outside comments and `THIRD_PARTY.md`.
