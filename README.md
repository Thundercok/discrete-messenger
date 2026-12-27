<div align="center">

# Discreet Messenger

**A local-first Messenger client that lives in your terminal, your browser, or a native macOS window — and blends into a spreadsheet or code editor in one keystroke.**

[![Rust](https://img.shields.io/badge/Rust-TUI_%26_Connector-000000?logo=rust)](tui/)
[![React 19](https://img.shields.io/badge/React_19-Web_UI-107c41?logo=react)](web/)
[![macOS App](https://img.shields.io/badge/macOS-Native_WKWebView_App-107c41?logo=apple)](scripts/build-app.sh)
[![Local Only](https://img.shields.io/badge/Network-127.0.0.1_Only-2563eb)](#security-model)

</div>

---

## What It Looks Like

### 1. Spreadsheet Disguise Mode (`Budget 2027 v3.xlsx`)
Chats are bottom sheet tabs, messages are rows, reactions are red cell-note corners, and you compose directly in the `fx` formula bar. No notification sounds, no popups, no unread counts in the tab title, and no brand giveaways.

![Spreadsheet chat view](docs/screenshots/sheet-chat.png)

### 2. Instant Panic Covers (`Esc`, Tab Switch, or 2-Min Idle)
Hit **`Esc`** (or switch tabs / leave idle for 2 minutes) to unmount every message from the DOM and flip immediately to a working cover — choose between a 4-tab financial workbook (**Budget / Q1 / Q2 / Summary** with real `=SUM` formulas) or a TypeScript **Code Editor** (`budget-service`). Press **`Ctrl+Shift+Space`** to return.

| Spreadsheet Cover (`Budget`, `Q1`, `Q2`, `Summary`) | Code Editor Cover (`budget-service`) |
| :---: | :---: |
| ![Budget cover sheet](docs/screenshots/sheet-cover.png) | ![Code editor cover](docs/screenshots/code-cover.png) |

### 3. Clean Normal View & Terminal TUI
Toggle off Sheet View in Settings for a clean dark/light web messenger, or stay completely in your terminal with a docked (inline under your shell prompt) or full-screen Rust TUI.

![Normal web view](docs/screenshots/normal-view.png)

---

## Highlights

- **Three ways to run:**
  - **Native macOS Desktop App** (`dist/Budget 2027.app`, built via `sh scripts/build-app.sh`): standalone `NSWindow` + `WKWebView`, Dock icon, native `Cmd+C/V/Q`, fixed local port `47913` (keeps the page's origin and saved settings between launches), zero browser tab.
  - **Guarded Web App** (`./discreet-messenger web`): serves the React UI on `127.0.0.1:47913` with an Origin check and a per-launch 32-byte `#k=` key (valid until the bridge stops).
  - **Keyboard-Driven Terminal TUI** (`./discreet-messenger`): docked inline or full-screen (`-s`), built with `ratatui`.
- **Disguise-first UX:**
  - Instant cover on **`Esc`**, browser tab switch (`visibilitychange`), or 2 minutes idle; customizable return chord (default **`Ctrl+Shift+Space`**).
  - Privacy mode (`Hide names`) renames tabs to `Sheet1`, `Sheet2` and people to `a`, `b`.
  - Neutral status wording (`Ready`, `Syncing…`, `Offline (click to retry)`, `Sign-in needed`) — raw diagnostics live tucked away in **Settings → Details**.
- **Built for daily messaging:**
  - Vietnamese accent-insensitive search (`lan` matches `Lan` and `Lân`; `lân` matches only `Lân`) across chats, messages, and `@mentions`.
  - Reply, 6 quick reactions, edit, unsend, delete-for-me, retry failed sends, mute (`15m`/`1h`/`8h`/`1d`/indefinite), pin chats, typing indicators, and read receipts.
  - In-app Chrome sign-in and sign-out directly from the web/desktop UI or CLI.
- **Current scope & roadmap:**
  - **Works today:** Facebook Messenger plain group chats.
  - **Implemented, not yet verified on a real account end to end:** end-to-end encrypted 1:1 and group chats (see [Encrypted Chats](#encrypted-chats)). Offline tests cover them; live, only receiving was proven (spike, 2026-12-24, [report](docs/messenger-e2ee-spike-report.md)). Rows 32a–32q of the [real-account checklist](docs/messenger-checklist.md) are still empty.
  - **Planned:** Discord connector alongside Messenger.

---

## Quick Start

### Prerequisites
- **Rust via [rustup](https://rustup.rs)** (the Messenger connector pins Rust 1.100 in `connectors/messenger/rust-toolchain.toml`; `rustup` fetches it automatically)
- **A C compiler** (`xcode-select --install` on macOS, `build-essential` on Debian/Ubuntu)
- **Node.js & npm** (for the web UI / macOS desktop app)
- **Google Chrome or Chromium** (for manual sign-in, or set `DM_CHROME=/path/to/browser`)
- **zsh** (built-in on macOS)

### 1. Clone & Sign In

```sh
git clone https://github.com/Thundercok/discrete-messenger
cd discrete-messenger
./discreet-messenger login    # opens Chrome; sign in manually, session saved mode 0600
```

### 2. Run How You Prefer

```sh
# Standalone macOS desktop app (recommended on macOS)
sh scripts/build-app.sh
open "dist/Budget 2027.app"

# Web app in your browser
./discreet-messenger web

# Terminal TUI (docked under your shell prompt, or -s for full screen)
./discreet-messenger
./discreet-messenger -s

# Try the web UI offline with demo data (no account needed)
cd web && npm ci && npm run dev
# then open http://127.0.0.1:3000/?demo
```

To run from any folder, symlink the launcher onto your `PATH`:

```sh
ln -s "$PWD/discreet-messenger" ~/.local/bin/dm
```

### Upgrading from `aio-messenger` or `discrete-messenger`
Existing settings in `~/.config/aio`, `~/.config/discrete-messenger`, `~/.local/state/*`, and `~/.local/share/*` are migrated automatically to `discreet-messenger` on first launch without overwriting existing files. The `aio-messenger` shim and `AIO_*` environment variable names keep working.

---

## Encrypted Chats

Messenger's 1:1 chats (and some groups) are end-to-end encrypted. The connector joins your account as **one more encrypted-chat device** and decrypts on this computer.

- **Setup:** `./discreet-messenger login` offers it once; or run `./discreet-messenger setup-e2ee` (or Settings → Set up encrypted chats). `./discreet-messenger check` then prints `encrypted chats: device N`.
- **What works:** receive, send, reply, react, edit and unsend your own messages, read receipts, typing, in 1:1 chats and encrypted groups.
- **Placeholders:** attachments show by kind and name only (open them in the Messenger app); a message that cannot be decrypted shows a placeholder and the sender's device is asked to send it again.
- **History:** only messages this app received or sent. Earlier ones stay in the Messenger app.
- **Contacts' keys:** trusted on first use. When a contact's encryption key changes (new phone, reinstall, or an attacker), the new key is accepted, written to the connector log and shown as a notice in that chat (not kept after a restart); there is no safety-number check.
- **Trade-off:** encrypted messages are stored **in plain text** on this computer (`~/.local/share/discreet-messenger/messenger/e2ee-messages/`, mode `0600`) so restarts keep them. Disappearing messages are never stored.
- **Logout:** `./discreet-messenger logout` removes the device from Messenger, then deletes its keys (including keys of a device Messenger rejected earlier), those messages, the session and the sign-in browser profile. Offline, it deletes nothing; `logout --force` deletes anyway, and the device then stays listed in Messenger's settings until you remove it there.

---

## Security Model

- **Zero password handling:** Sign-in opens a real Chrome window on `messenger.com`. You complete password, 2FA, and checkpoints directly with Meta; only the resulting session cookies are saved atomically with mode `0600`.
- **Single-holder session lock:** `session.json.lock` prevents the TUI and web app from fighting over the same Messenger session.
- **Guarded local bridge:**
  - Binds `127.0.0.1` only (never `0.0.0.0`); the Vite dev server (`npm run dev`) does the same.
  - WebSocket `/ws` enforces an exact `Origin: http://127.0.0.1:<port>` check and requires a constant-time verified 32-byte random key (`{"type":"hello","key":"..."}`) within 5 seconds. A wrong key is closed with code 4001: a tab left open from an earlier start then stops retrying and asks for the new link.
  - The key travels only in `#k=` (stripped immediately via `history.replaceState` into `sessionStorage`); it is never written to a log file. The launcher prints the URL with the key once in your terminal.
  - Opening a second tab cleanly replaces the first (`replaced`), stopping reconnect loops.
  - Logs and errors never contain cookies, keys, tokens, or message plaintext.

---

## Terminal TUI Commands & Keys

### Slash Commands
| Command | Action |
|---|---|
| `/reply TEXT` | Reply to the newest message from someone else |
| `/react EMOJI [N]` / `/unreact [N]` | React (also `like`, `love`, `haha`, `wow`, `sad`, `angry`) or remove yours |
| `/edit TEXT` | Edit your newest sent message |
| `/unsend` / `/delete [N]` | Unsend for everyone or delete locally (repeat within 10 s to confirm) |
| `/o [N]` / `/s [N]` | Open or save attachment to `~/Downloads/messenger` |
| `/link [N]` / `/copy [N]` | Open link in browser or copy message text (pbcopy / wl-copy / xclip / OSC 52) |
| `/find TEXT` | Vietnamese accent-insensitive search in loaded messages |
| `/mute [15m\|1h\|8h\|1d\|forever]` / `/unmute` | Mute (any whole number of minutes, hours or days up to a year; none or `forever` until unmuted) or unmute chat |
| `/pin` / `/unpin` | Pin chat to the top of the list |
| `/older` / `/more` | Load earlier messages / older chats |
| `/retry` / `/reconnect` / `/status` | Retry failed send, restart connector, or inspect status |
| `//...` | Send a literal message starting with `/` |

### Keys
- **Docked:** `←` `→` switch chats, `↑` `↓` chat picker, `Ctrl+U` next unread, `Ctrl+O` search chats, `PgUp`/`PgDn` scroll, `Ctrl+J` newline, `Ctrl+D` quit.
- **Full-screen (`-s`):** `Tab` switches focus between chat list and message input.
- **Web Disguise:** `Esc` → instant cover sheet/code editor; `Ctrl+Shift+Space` → back to chat; Arrow keys navigate cells; typing jumps directly to the formula bar; right-click any row or tab for actions.

---

## Settings & Environment Variables

| Variable (`AIO_*` fallback supported) | Purpose |
|---|---|
| `DM_MESSENGER_SESSION` | Session file path (default `~/.config/discreet-messenger/messenger/session.json`) |
| `DM_CONNECTOR_LOG` | Connector diagnostic log (default `~/.local/state/discreet-messenger/messenger-connector.log`) |
| `DM_PINS` | Pinned chat IDs file (default `~/.config/discreet-messenger/pins.json`) |
| `DM_CHROME` | Path to Chrome / Chromium / Brave binary for `login` |
| `DM_LOGIN_TIMEOUT=600` | Seconds `login` waits for you to finish signing in (30 to 3600, default 300) |
| `DM_NOTIFY=1` | TUI: desktop notification for a new message through the terminal (OSC 9: iTerm2, kitty, WezTerm, Ghostty); off by default |
| `DM_BELL=0` | TUI: no terminal bell for a new message (on by default) |
| `DM_READ_RECEIPTS=0` | TUI and web bridge: send neither read receipts nor typing indicators |

On/off settings (`DM_NOTIFY`, `DM_BELL`, `DM_READ_RECEIPTS`) take `1`/`0`, `true`/`false`, `yes`/`no` or `on`/`off`.

Diagnostics and maintenance:
```sh
./discreet-messenger doctor   # toolchain, browser, session check, log summary (no secrets)
./discreet-messenger check    # verify saved session is still accepted
./discreet-messenger logout   # remove the encrypted-chat device, then delete keys, stored messages, session and browser profile
```

---

## Architecture & Development

```text
discreet-messenger          # zsh launcher (TUI, web, login, doctor, auto-migration)
connectors/messenger/       # AGPL-3.0-only Messenger connector (Rust 2024, JSON-lines over stdio)
tui/                        # Rust TUI + local HTTP/WebSocket web bridge (does not link connector)
web/                        # React 19 + Vite 6 + Tailwind 4 web UI (Sheet, Code Cover, Normal View)
macos/Launcher.swift        # Native AppKit + WKWebView macOS desktop app wrapper
scripts/check.sh            # Full test & lint runner (connector, TUI, launcher, web)
scripts/build-app.sh        # Packages dist/Budget 2027.app
```

Run the entire repository verification suite (connector tests + clippy, TUI tests + clippy, launcher tests, and web `tsc` + Vitest + production build):

```sh
sh scripts/check.sh              # everything
sh scripts/check.sh tui web      # only some parts: connector, tui, launcher, web
```

CI (`.github/workflows/ci.yml`) runs the same four parts as separate jobs on every push to `main`.

> **Licensing note:** The Messenger connector (`connectors/messenger/`) is licensed under **AGPL-3.0-only** and runs as a separate child process speaking JSON-lines over stdin/stdout (see [docs/connector-protocol.md](docs/connector-protocol.md)). Fluent UI System Icons bundled in `web/` are MIT-licensed (see [web/public/THIRD_PARTY.md](web/public/THIRD_PARTY.md)).
