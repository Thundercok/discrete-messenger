# Encrypted Messenger chats in the connector — design

Date: 2026-12-24. Status: draft for the user's approval.

## Why

Messenger now encrypts every 1:1 chat end to end. The connector only speaks Messenger's web
gateway (LightSpeed), which carries no content for encrypted chats, so it treats every non-group
chat as read-only (`connectors/messenger/src/map.rs`, `encrypted()`). The user's account has 29
chats, 0 non-encrypted groups: the app can list chats but cannot read or send anything. This is
what stops the user from using discrete-messenger at all.

## What the user decided

- **Option A:** native support for Messenger's end-to-end encryption inside the Rust connector.
- **From now on:** messages from the moment the app's device joins. No old history, no Messenger
  PIN, no Labyrinth backup restore.
- **Approach 1 (below):** our own Messenger layer on top of the lower crates of `whatsapp-rust`.
- Scope of the first version (proposed by me, accepted with "write the design doc"): read and send
  text, replies, reactions, edits, unsend, read receipts, typing; photos/files shown as
  `[image] name` / `[file] name` placeholders (no download/upload yet); encrypted group chats
  included; register the device once, never in a loop.

## Proven by the throwaway test (2026-12-24)

On the user's real account a Rust spike (`/private/tmp/…/scratchpad/e2ee-spike`, 1.5k lines, not
in the repo):
- registered one new device through Facebook's ICDC endpoint on the first try (`wa_device_id=122`);
- connected to `wss://web-chat-e2ee.facebook.com/ws/chat` (Noise XX, cert chain verified, `<success>`);
- uploaded prekeys, went active, and **decrypted the user's own test message** (`pkmsg` v3 →
  armadillo `ConsumerApplication` text, marker matched), plus one more message the user sent.

Not yet exercised: sending, group sender keys (`skmsg`), retry receipts, Kyber/PQ prekeys, CAT
refresh, reconnect. The spike report (protocol steps with source files) is the builder's
reference. It, the spike source and device 122's keys are kept privately (0700, outside git) in
`~/.local/share/discrete-messenger/messenger/e2ee-spike/`; copy the report (it holds no secrets)
into `docs/` with the plan.

## Goals

1. In encrypted 1:1 chats the TUI and the web app show every message received or sent (from any of
   the user's devices) after the app's device joined, live.
2. The user can send text, reply, react, edit and unsend there; reads and typing go both ways.
3. Encrypted group chats work the same way.
4. Messages that arrive while the app is closed show up at the next start (server offline queue).
5. Messages already shown survive an app restart (local message store, see "Local message store").
6. `discrete-messenger logout` also removes the app's encrypted-chat device from the account.

## Non-goals

- Old history from before the device joined; PIN / Labyrinth / secure-storage restore.
- Downloading, opening or sending photos, videos, voice notes, files (placeholders only).
- Calls, stories, polls, disappearing-message timers (shown as a short placeholder line if they
  arrive).
- Instagram DMs, Discord (backlog).
- Any change to the official apps' behaviour or to other devices.

## Anti-goals (would make this a failure even if it works)

- Registering more than one device per install, or re-registering in a loop (unknown device cap;
  the account is already at device number 122).
- Losing the user's Messenger web session, or the encryption keys, on upgrade or crash.
- Keys, cookies, the CAT token, or message text in logs, stderr, error texts or crash output.
- The web disguise showing "Messenger"/platform wording from new error texts.
- Breaking the non-encrypted path (groups via LightSpeed) that works today.

## Constraints

- Connector stays AGPL-3.0-only, Rust 2024, tokio, JSON-lines protocol to the TUI. Bump the
  protocol only if a new field is unavoidable, and keep it backward compatible.
- New dependencies: `wacore-noise`, `wacore-binary`, `wacore-libsignal`, `waproto` (0.9, MIT /
  BSD-3 / Apache-2.0, need rustc ≥ 1.95; local is 1.100). Pin exact versions.
- Proto definitions for armadillo (`waMsgTransport`, `waMsgApplication`, `waConsumerApplication`,
  `waCommon`, `waArmadillo*`) come from whatsmeow (MPL-2.0): vendored `.proto` files keep their
  licence header; note them in the connector's third-party list.
- Code ported from mautrix-meta / messenger-client is AGPL: fine for the connector, never into the
  TUI crate (which stays non-AGPL and does not link the connector).
- All files the feature writes: mode 0600, atomic replace, under the existing session lock.
- Tests never touch the network or the user's real folders (temp HOME, as `scripts/check.sh` does).

## Approaches considered

| | Approach | Verdict |
|---|---|---|
| **1 (chosen)** | Own Messenger layer (ICDC registration, client payload, CAT, armadillo, send fan-out, store) on `wacore-noise` / `wacore-binary` / `wacore-libsignal` / `waproto` | Spike proved the lower crates work unchanged against Facebook; ~4.5–5k lines incl. tests |
| 2 | Signal's `libsignal` plus our own Noise, binary-XML and protos | 2–3× the code for the same result |
| 3 | Go helper built from mautrix-meta / whatsmeow | Fastest, but a second toolchain and binary; user wants native Rust |
| — | `messenger-client`'s existing `e2ee.rs` (already a dependency) | Adopts a browser device instead of registering, Postgres (`sqlx`) store; reuse only its armadillo decoder |

`whatsapp-rust`'s high-level `Client` does not fit (WhatsApp-only login payload and post-login
flows, fixed URLs); it is not used.

## Design

### Shape

A new module tree `connectors/messenger/src/e2ee/` inside the existing connector process. The
connector runs two links side by side:

- **LightSpeed link** (today): chat list, names, groups that are not encrypted, mute, read marks
  for those.
- **E2EE link** (new): one task owning the encrypted socket. It is started after the web session
  is loaded and the page has given the user id, app id, CAT and version.

`engine.rs` routes per chat: when `Thread::encrypted()` is true, sends/reactions/edits/unsends/read
marks go to the E2EE link; incoming E2EE events are merged into the same wire events the TUI
already understands. Chats stay identified by the existing conversation id; the E2EE link maps
peer `fbid` (1:1) and group JIDs to it (`ops::e2ee_thread_key` already exposes the link for 1:1).

### Parts (one file each, roughly)

| Part | Does |
|---|---|
| `e2ee/store.rs` | Device (noise + identity keys, registration id, signed prekey, device id, `wa_device_id`), prekeys, Signal sessions, sender keys, identities. One JSON file per account, `~/.config/discrete-messenger/messenger/e2ee-<fbid hash>.json`, 0600, atomic write, written under `session.json.lock`. Implements the `wacore-libsignal` store traits. |
| `e2ee/register.rs` | ICDC `fb_register_v2`, guarded by a persisted state (see "Device lifecycle"). |
| `e2ee/socket.rs` | WebSocket with Messenger Origin/UA, Noise XX with the Messenger `ClientPayload`, frame codec, keepalive, reconnect with backoff, CAT refresh (`MAWCatQuery` or page refetch) when < 1 day left or on auth failure, prekey refill below threshold, `passive=false`. |
| `e2ee/recv.rs` | `<message>` → decrypt (`pkmsg`/`msg` v3, `skmsg` for groups, SKDM handling) → armadillo decode → events; acks and delivery receipts; retry receipts on decrypt failure; identity-change handling (accept and note). Typing and read receipts from peers. |
| `e2ee/armadillo.rs` + `proto/` | Decode/encode `MessageTransport` → `MessageApplication` → `ConsumerApplication`: text, reply quote, reaction, edit, revoke, media placeholders. Start from messenger-client's decoder. |
| `e2ee/send.rs` | Device-list lookup (peer + own other devices), prekey-bundle fetch, session setup, per-device encrypt, stanza with participants; group send with sender-key distribution. Text, reply, reaction, edit, unsend, read receipt, typing. Port of whatsmeow `sendfb.go`. |
| `e2ee/bridge.rs` | E2EE events ↔ wire protocol: map ids, mark own echoes (`from` = own fbid) as own, dedupe, write to the local message store. |
| `e2ee/msgstore.rs` | Local message store (below). |

### Local message store

Encrypted messages are delivered to this device once; the server keeps no copy we can fetch again.
To keep goal 5, decrypted messages are kept locally:
`~/.local/share/discrete-messenger/messenger/e2ee-messages/<fbid hash>/<chat>.jsonl`, 0600, the last 500
messages per chat (my call: enough to scroll back a day or two, small on disk). On opening an
encrypted chat, the connector answers the history request from this store; `full_history` stays
`false` and the UI shows one line at the top: "Earlier messages are in the Messenger app."
Messages with a disappearing-message timer are never written to this store: they are shown live
only and removed from the screen when their timer runs out.
Plain-text on disk is a conscious trade-off: the threat model is someone walking past, not disk
forensics; the official web client keeps the same data in browser storage. (Open for the user,
see "For the user".)

### Wire protocol

- Encrypted chats keep `e2ee: true`. A chat becomes sendable only on **positive evidence** that it
  is an E2EE chat: the peer's device list (fetched by the E2EE link) has devices, or an E2EE message
  arrived in it. `Thread::encrypted()` today is a guess (every non-group), and pages, businesses,
  Marketplace or Meta AI chats may not be E2EE; those stay read-only as today. With evidence and the
  link connected, `capabilities` become `send_text: true`, `react: true`, `open_marks_read: true`,
  `send_attachment: false`, `full_history: false`; otherwise they stay read-only and the status
  says why.
- The web app currently forces encrypted chats read-only (`web/src/wire.ts` `mapWireChat`:
  `e2eeReadOnly: wc.e2ee || !wc.can_send`) and `App.tsx` has hardcoded "read-only" labels. Both
  must follow `capabilities` instead; the TUI likewise.
- No new event types are needed for text/reply/reaction/edit/unsend/typing/read; existing events
  carry them. If a "history starts here" marker needs a field, add an optional one (protocol stays
  v1-compatible).
- Connection state: the E2EE link reports through the existing status event. A new error code
  only if the existing ones (`offline`, `signed_out`, `refused`, `send_failed`, `action_failed`)
  cannot express it; the web disguise maps codes to neutral text already.

### Sign-in, sign-out, upgrade

### Device lifecycle

The store has a `registration` state: `none` → `pending{device_uuid}` → `registered{wa_device_id}`
→ (`rejected`). Rules:

- **Automatic registration happens at most once per account store:** on the first start after
  sign-in with state `none`. Keys and a device UUID are saved as `pending` *before* the request.
- **`pending` at start** (crash, lost reply, failed request): never registers automatically. The
  E2EE link stays off; status says encrypted chats need setup.
- **The one user action that allows a (re)try:** `discrete-messenger login` while already signed in
  now offers "set up encrypted chats" (and the web Settings gets the same button). It retries with
  the **same** UUID and keys, so a request that succeeded server-side but lost its reply does not
  create a second device. At most one request per user action.
- **Server rejects the device later** (removed in Messenger settings, `<failure>` that a CAT refresh
  does not fix): state `rejected`, link stays off, status explains; only the same user action
  registers a new device (new UUID and keys, old store archived).
- **Account switch** (`login --replace` with another account): stores are per account
  (`<fbid hash>`), so the other account's keys and messages are untouched and never shown. The
  same account keeps its store.

### Sign-in, sign-out, upgrade

- After `discrete-messenger login` (or the web sign-in) the connector sets up the E2EE device on
  its next start following the lifecycle rules above. No PIN.
- **Device 122 from the test:** its keys are saved in `~/.local/share/discrete-messenger/messenger/e2ee-spike/device.json`.
  Stage 1 imports them once into the store as `registered{122}` (with its prekeys and sessions), so
  the account gets no further device.
- `logout` first removes this device from the account (`fbid:devices` remove IQ). If that cannot
  be sent (offline, expired cookies or CAT), logout fails with a clear message and keeps the keys;
  `logout --force` deletes them locally anyway and says the device stays listed in Messenger's
  settings until removed there. The web sign-out shows that failure instead of ignoring the
  command's result (`tui/src/web/state.rs`).
- Upgrades never delete or rewrite `e2ee.json` except through the store code; a store from a
  newer version that this version cannot read makes the E2EE link stay off with a clear error,
  never re-register.

### Errors and privacy

- Error texts never include keys, tokens, cookies, ids in clear, or message text. Chat and user ids
  in logs are 8-hex hashes (as the spike did).
- Decrypt failures show a placeholder line in the chat ("Couldn't show this message") and send a
  retry receipt; they never stop the link.
- Web disguise: any new error reaches the browser only as an existing code.

### Testing

- Unit: store round-trip and atomic write; registration request encoding (golden form fields with
  fake keys); client payload encoding; armadillo decode/encode with golden protobuf bytes built in
  the test; send fan-out building against a fake device list.
- Crypto round-trip: two in-memory parties (`wacore-libsignal`) — encrypt with our send path,
  decrypt with our receive path, 1:1 and group sender keys.
- Socket layer against a fake server speaking Noise XX over an in-process pipe (no network).
- Engine routing: encrypted chat send goes to the E2EE link, non-encrypted to LightSpeed.
- Manual checklist rows on the real account (added to `docs/messenger-checklist.md`): receive,
  send to self, send to a consenting friend, react, edit, unsend, read receipt, typing, group,
  restart keeps messages, offline messages arrive, logout removes the device.

### Stages (each one usable on its own)

1. Store, registration (or import of device 122), socket, receive 1:1 text into the TUI and web,
   local message store.
2. Send text and replies; read receipts; typing.
3. Reactions, edits, unsend both ways.
4. Encrypted group chats (sender keys).
5. Logout removes the device; checklist and docs.

Rough size: ~4.5–5k lines including tests; about 3–4 weeks of focused work.

## Left to the builder

Exact proto subset to vendor; store JSON layout and versioning; reconnect/backoff numbers;
prekey refill threshold; how history requests for encrypted chats are answered from the store;
id mapping details between LightSpeed thread keys and E2EE JIDs (1:1 and groups); whether to
send Kyber prekeys (only if senders refuse classic X3DH).

## For the user (calls I made — check while reading)

- Last 500 messages per encrypted chat kept as plain text on disk (0600) so they survive restarts.
- Photos/files are placeholders in this version.
- Device 122 is reused (its keys are saved); no further device.
- Registration is automatic only once; any retry needs you to choose "set up encrypted chats".
- Send is enabled only in chats proven encrypted; others stay read-only.
- Disappearing messages are never stored on disk.
- `logout` fails (keeps keys) if it can't remove the device; `logout --force` deletes anyway.
- `logout` removes the app's device from your account.
