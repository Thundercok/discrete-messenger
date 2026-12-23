# discrete-messenger overhaul: rename, direct-only, Discord

Status: **approved 2026-12-23, core first.** The user moved Discord to the backlog: "the core
systems must be good first". This round builds goals 1, 2, 3, 5, 6 and 7 below. Goal 4 (the
Discord connector, §5) is **backlog**; its design is kept here so it can plug in later, with one
open question (which Discord messages ring the bell: Discord's own notification settings, or
only DMs and @mentions).

## Intent

The repo was just merged from `aio-messenger-cli` into `discrete-messenger`. The overhaul makes
it one coherent product under its new name, drops the old Matrix path nobody needs, makes the
core solid and platform-neutral, and later adds **Discord on the user's own account** next to
Messenger, in one chat list.

## Goals

1. **Rename** everything user-facing from AIO / `aio-messenger` to discrete-messenger, without
   losing the saved Messenger session, pins or logs.
2. **Direct mode only.** Remove the Matrix/Synapse/mautrix/Zalo path and the legacy Python TUI.
3. **Several connectors at once.** The TUI runs one connector per signed-in platform and merges
   their chats into one list, each tagged with its platform. This round: built and tested with
   fake connectors; Messenger is the only real one.
4. *(Backlog)* **Discord connector** (`connectors/discord/`) for the user's own account: DMs,
   group DMs and server text channels; history, live messages, send, reply, react, edit,
   unsend, mark read, typing.
5. **Tidy the repo:** move stray research data, fix `.gitignore`, split `tui/src/app.rs` and
   draw a clear line between the App (view and input) and the core/connector side.
6. **README** rewritten for the new name and direct-only setup.
7. **Messenger real-account checklist:** a written list of steps (sign-in, list, history,
   older history, send, reply, react, edit, unsend, delete-for-me, mute, attachments open and
   save, typing and seen, reconnect after network loss, quit with unconfirmed sends) that the
   user runs once on their account; each failure becomes a fix with an offline test.

## Non-goals

- No change to existing keys, slash commands or Messenger behavior (beyond renamed hints).
- No Discord voice, video, stage, threads, forum channels, server/channel management,
  friend requests, presence/status setting, or sending attachments (Messenger can't either).
- No Discord mute in v1 (Discord's mute is per-guild settings; Messenger's `/mute` stays).
- No new platforms beyond Messenger and Discord.

## Anti-goals (would be a failure even if it works)

- Asking for the Discord password or a pasted token. Sign-in is by hand in a browser window.
- Sending anything the user didn't type: no automatic replies, no bulk reads, no scraping of
  servers' member lists, no polling loops beyond what the official web client does. The user
  accepted Discord's Terms-of-Service risk on that basis; the connector must keep the footprint
  of a normal web client.
- Losing the user's existing Messenger session on upgrade (forcing a re-login).
- Message text, tokens or cookies ever reaching a log, an error message or the terminal
  scrollback outside the drawn UI (same rule as today's protocol doc).

## Constraints

- Rust; connectors pin Rust 1.100 via `rust-toolchain.toml` (Messenger already does).
- `scripts/check.sh` (fmt, test, clippy `-D warnings`, launcher checks) must pass at every step.
- The connector protocol stays version 1 and stays platform-neutral
  (`docs/connector-protocol.md`). `hello.platform` gains the value `discord`.
- Messenger connector stays AGPL-3.0-only and separate from the TUI process.
- Messenger and Discord ids are both numeric strings, so they **can collide**: the host must
  keep chats from different connectors apart.
- Only offline tests can run in CI; real-account checks are done by the user.

## Approaches considered (Discord connector)

| | Approach | Trade-off |
|---|---|---|
| **A (picked)** | Rust connector written directly against Discord's gateway (websocket) and web API, sign-in by capturing the session from a Chrome window | Most work (heartbeat, resume, reconnect by hand); one toolchain; same `login`/`doctor`/`logout` shape as Messenger; closest to the real web client's footprint |
| B | Node connector on a self-bot library (e.g. `discord.js-selfbot-v13`) | Fastest; adds Node; unofficial library lags Discord changes; fingerprint less like the real client |
| C | Old Matrix path with `mautrix-discord` | Little connector code; keeps Synapse and the bridge stack the overhaul removes; two architectures |

The user picked **A**, and picked **their own account** over a bot account, accepting the
Terms-of-Service risk.

## Design

### 1. Name

| Was | Becomes |
|---|---|
| `./aio-messenger` launcher | `./discrete-messenger` (the old name kept as a one-line shim that prints the new name and `exec`s it, for one release) |
| `messenger-tui` crate/binary | `discrete-messenger-tui` |
| `aio-messenger-connector` | `dm-messenger-connector` |
| (new) | `dm-discord-connector` |
| `AIO_*` env vars | `DM_*`; each `AIO_*` still read when its `DM_*` is unset |
| `~/.config/aio/` | `~/.config/discrete-messenger/` |
| `~/.local/state/aio/` | `~/.local/state/discrete-messenger/` |
| "AIO" in texts, `--version`, protocol doc | discrete-messenger |

**Migration:** on start, the launcher moves `~/.config/aio/messenger/session.json` (keeping
mode 600), `~/.config/aio/pins.json` and the state dir to the new places when the new ones do
not exist yet, and says so once on stderr. It never overwrites a file that exists.

Suggested short link for PATH: `ln -s "$PWD/discrete-messenger" ~/.local/bin/dm`.

### 2. Direct-only

Removed: `bridge/` (Synapse, mautrix-meta, Zalo Go bridge and Node sidecar, `meta_login.py`),
`tui/messenger_tui.py`, `tui/src/matrix.rs`, `tui/src/bridges.rs`, and the Matrix parts of
`tui/src/work_client.rs`. Things the direct path still uses move to new modules first:
`MsgEvent` (renderer's message view), CLI parsing (`parse_cli_args`, `usage_text`),
`SessionContext` only as far as the renderer needs "who is me". `platform.rs` keeps
`Messenger` and adds `Discord`; `IMessage`, `Zalo` and the Matrix ghost-id rules go.
`PlatformFilter` cycles All → Messenger → Discord.

`--direct` is accepted and ignored (old habit). `--matrix`, `--stop` and `AIO_MODE=matrix` exit
with "the Matrix setup was removed; see git history before <commit>".

### 3. Several connectors

- At start, the TUI starts one connector for each platform with a saved session. None saved:
  it exits with `run: discrete-messenger login messenger` / `login discord`.
- `--only messenger|discord` starts just one (useful while one is broken).
- Each connector keeps its own core `Store`, restart counter, log file
  (`messenger-connector.log`, `discord-connector.log`) and status. The App holds a list of them
  and a merged chat list. Chats are keyed by **(platform, conversation id)** everywhere in the
  App (pins, unread, drafts, `--chat`/picker), so equal ids never collide. Pins file entries
  become `platform:id`; old bare entries are read as Messenger.
- The chat list shows a short platform tag per chat (e.g. `M`/`D` or a colored marker; exact
  glyph left to the builder, must read in a plain 16-color terminal).
- Footer/status show each connector's state; `/status` lists both. `/reconnect [platform]`
  restarts one or all stopped connectors.
- Each command goes to the connector that owns the open chat. A command that connector did not
  list in `hello.commands` is refused in the TUI with "Discord can't do that" (the host already
  refuses unknown commands; the message names the platform instead of "rebuild").
- Sending pace (5 per 5 s, 30 per minute) is per connector.

### 4. Launcher commands

```
discrete-messenger [--only P] [-s] [-l N] [CHAT]   start the TUI
discrete-messenger login P [--replace]             P = messenger | discord
discrete-messenger logout P
discrete-messenger doctor [P]                      both when P is left out
discrete-messenger check|path P
discrete-messenger --help | --version
```

`login` with no platform names both choices and exits 64. `doctor` reports per platform:
toolchain, browser, session file, sign-in check, log summary, then one verdict line each.

### 5. Discord connector (`connectors/discord/`)

Same CLI shape as the Messenger connector (`run`, `login [--replace]`, `check`, `logout`,
`path`, `browser`), same libraries (tokio, tokio-tungstenite, reqwest with rustls, serde),
session file `~/.config/discrete-messenger/discord/session.json` (mode 600, override
`DM_DISCORD_SESSION`).

**Sign-in.** Opens Chrome (same lookup rules as Messenger: `DM_CHROME`, PATH, then
/Applications) with a fresh profile at
`https://discord.com/login`. The user signs in by hand (password, 2FA, captcha are all theirs).
Over the Chrome DevTools protocol, the connector watches the web app's own requests to
`discord.com/api` and takes the `Authorization` header from them, plus the browser's
User-Agent. It saves only after `GET /users/@me` with that token succeeds. It never reads
the page's storage or injects script. No screen (plain SSH): same message as Messenger, how to
copy the session file over.

**Run.** Gateway (current API version the web client uses, JSON encoding): identify with
properties matching the Chrome that signed in (browser, user agent, OS); heartbeat on the
server's interval; on drop, resume with session id + sequence, else re-identify; back off on
repeated failures; `status auth_expired` on 4004 (then the TUI says
`discrete-messenger login discord --replace`). REST for history, send, edit, delete, react, ack,
honoring `429` `Retry-After` and per-route buckets.

**Mapping to protocol v1.**

| Protocol | Discord |
|---|---|
| `conversations` | From READY: DMs and group DMs (title = recipients' names, or the group's name), and text/announcement channels of each server the user can read, titled `Server #channel`. Sorted by last activity like Messenger (from each channel's `last_message_id` snowflake time). Server channels and servers muted in Discord show as muted (🔕, no bell). |
| `load_history` | `GET /channels/{id}/messages?before=&limit=` |
| `received` | `MESSAGE_CREATE`, and `MESSAGE_UPDATE` → `edited` |
| `removed` | `MESSAGE_DELETE` |
| `send` | `POST /channels/{id}/messages` with a nonce = `local`; confirmed by the echo or the response; `reply_to` → `message_reference`; `mentions` → `<@id>` in the text |
| `react` | `PUT/DELETE .../reactions/{emoji}/@me` (unicode emoji; Messenger names like `like` map to 👍 etc. as today). Custom server emoji received show as `:name:` |
| `edit` | `PATCH /channels/{id}/messages/{mid}` (own messages) |
| `unsend` | `DELETE /channels/{id}/messages/{mid}` (own messages) |
| `mark_read` | `POST /channels/{id}/messages/{mid}/ack`, only for the chat on screen, as Messenger does; `DM_READ_RECEIPTS=0` turns it off |
| `typing` | `TYPING_START` (Discord sends it once per ~10 s) |
| `read_by` | not sent (Discord has no seen-by) |
| `delete_for_me`, `mute`, `load_more_conversations` | not in `hello.commands` |
| `reaction` | `MESSAGE_REACTION_ADD/REMOVE` |

Received text: `<@id>`, `<#id>`, `<@&id>` become `@name`, `#channel`, `@role`; custom emoji
`<:name:id>` become `:name:`; embeds give title + link like Messenger's shared posts;
attachments become `Media` with the CDN URL (the TUI's `allowed_media_url` gains
`cdn.discordapp.com` and `media.discordapp.net`). Capabilities: `send_attachment: false`,
`open_marks_read: true` (as Messenger's group chats: the host then sends `mark_read` for the
chat on screen while the terminal has focus, unless `DM_READ_RECEIPTS=0`; the connector acks
only on `mark_read`, never by itself).

**Client footprint (settled during review).** At sign-in, from the same watched request, the
connector also saves the `X-Super-Properties` header (it carries the real client's build
number, OS and browser). It sends that header and the saved User-Agent on every REST call and
derives the gateway identify properties from it. The gateway uses the web client's
`zlib-stream` compression (`flate2`). It does **not** fetch Discord's JavaScript to find build
numbers, and does **not** try to imitate Chrome's TLS fingerprint: rustls as in the Messenger
connector. When the saved build number gets old, nothing breaks; `login --replace` refreshes it.

**Login code.** `connectors/messenger/src/login.rs` is AGPL (adapted from Beirun/messenger-cli),
so the Discord connector's browser lookup, Chrome launch and DevTools code are written fresh,
not copied. No shared crate.

Never logged: message text, token, cookies, full gateway payloads. Logged: event names,
counts, timings, close codes.

### 6. Repo tidy-up

- `data/` (46 MB FANToM/OpenToM, untracked) moves to `archive/state-centric-reasoning/data/`,
  ignored by git.
- `.gitignore`: drop bridge entries and the two tracked docs files; add `connectors/*/target/`
  (already) and the new binaries.
- `tui/src/app.rs` (3,349 lines) splits by area into a `tui/src/app/` module: state and
  construction, chat list and switching, input and slash commands, sending and actions,
  connector polling. Pure move; no behavior change; tests move with their code.
- `docs/ARCHITECTURE-v2.md` gets a short header saying it describes the Matrix-era migration
  and the current shape is in the README; the protocol doc is renamed in text only and gains
  `discord`.

### 7. Order

Each phase ends green on `scripts/check.sh` and is usable on its own:

This round:

1. Tidy-up and direct-only removal.
2. Rename and migration.
3. Split `app.rs`; App vs core/connector boundary.
4. Several connectors in the TUI (tested with two fake connectors from the test harness).
   Launcher commands take a platform (§4) but only `messenger` exists; `login`/`logout`
   default to `messenger` while it is the only one.
5. README and docs.
6. Messenger real-account checklist (`docs/messenger-checklist.md`); user runs it; fixes.

Backlog: Discord connector (§5), offline-tested against recorded/synthetic gateway and REST
payloads, then tried on the user's account.

## Left to the builder

- Module layout inside `connectors/discord/`, gateway state machine details, exact identify
  properties (must match a real Chrome web client, not invented values).
- Exact platform tag glyphs/colors in the chat list.
- How the App's merged list is stored (one map keyed by (platform, id) or per-connector views).
- Wording of new hints, in the existing style (say what happened and the one command to run).

## Calls made without the user (correctable)

- Launcher name `discrete-messenger`, short link `dm` suggested only in the README.
- Server channels are all listed (sorted by activity), not only DMs.
- No Discord mute or attachment sending in v1.
- The Discord connector gets no license file, like the rest of the repo (only the Messenger
  connector is AGPL, because of its dependency).
- `aio-messenger` kept for one release as a shim.
