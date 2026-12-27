# dm-messenger-connector

The Messenger connector for discreet-messenger (`./discreet-messenger`). It is a separate
program: the TUI starts it and talks to it over stdin/stdout with the
[connector protocol](../../docs/connector-protocol.md). No Matrix, Synapse, `mautrix-meta`
or Matrix token is involved.

## License

**AGPL-3.0-only** ([LICENSE](LICENSE)), unlike the rest of this repository, which declares no
license. That was the owner's choice (option B in
[ARCHITECTURE-v2](../../docs/ARCHITECTURE-v2.md#3-licensing)): the connector links
`messenger-client` from [rgryta/messenger-sync](https://github.com/rgryta/messenger-sync)
(AGPL-3.0-only), so the connector is AGPL; the discreet-messenger core and TUI only talk to it over a pipe and
link none of its code. If you give someone a build of this connector, you must also offer them
its source. This is not legal advice.

Attribution:

- `messenger-client` (rgryta/messenger-sync, AGPL-3.0-only) is a dependency, pinned by git
  revision in `Cargo.toml`.
- `src/login.rs`, the page classification in `src/web.rs`, the peer-id layout in `src/map.rs`
  and the send task payload in `src/engine.rs` are adapted from
  [Beirun/messenger-cli](https://github.com/Beirun/messenger-cli) (AGPL-3.0-only).
- `proto/*.proto` are copied unchanged from [whatsmeow](https://github.com/tulir/whatsmeow)
  (MPL-2.0), commit `64f7de6`; `src/e2ee/armadillo.rs` follows them and whatsmeow's
  `armadillomessage.go` and `sendfb.go`.

The pin is messenger-sync `a9f52ba`, not the `4dc955e` that messenger-cli uses: `4dc955e`
depends on a whatsapp-sync commit that no longer exists upstream, so it cannot be fetched.
`a9f52ba` differs from it only in that dependency line.

## Build

Rust 1.100 (`rust-toolchain.toml`). The protocol crate is fetched with git:

```sh
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo build --release
```

`./discreet-messenger` (and `login`, `doctor`, …) runs this build every time, so after
pulling changes the next start picks them up; a build with nothing to do takes a moment.

## Sign in

```sh
./discreet-messenger login            # first time
./discreet-messenger login --replace  # after Messenger signed the session out
./discreet-messenger check            # is the saved session still signed in?
```

`login` opens Google Chrome (or `$DM_CHROME`) on messenger.com with its own profile under
`$XDG_DATA_HOME/discreet-messenger/messenger/chrome-profile`. You sign in yourself, including any two-factor
step or security check; nothing is typed or clicked for you. When the browser holds a signed-in
session, the command reads the cookies over Chrome's DevTools protocol, saves them and prints
only the account id and the file path. It gives up after `$DM_LOGIN_TIMEOUT` seconds: whole
seconds from 30 to 3600, default 300; anything else (`10m`, `abc`) is refused.

It never asks for a password or for cookies in the terminal, and takes no secret as an argument.

## Session storage

- File: `$DM_MESSENGER_SESSION`, else `$XDG_CONFIG_HOME/discreet-messenger/messenger/session.json`,
  else `~/.config/discreet-messenger/messenger/session.json`. `dm-messenger-connector path` prints
  it. The older `AIO_*` names of these settings still work.
- Written atomically: a temporary file created with mode `0600`, fsynced, renamed, and the
  directory (mode `0700`) fsynced.
- `login` refuses to replace an existing session without `--replace`.
- `run` refuses a session file readable by group or others, and says which `chmod` fixes it.
- Cookies Messenger rotates while running are saved back only if the file still belongs to
  the same account.
- **macOS Keychain: not implemented.** The `security` command line tool would put the secret in
  its arguments, which the security rules forbid, and the Keychain API could not be tested
  here (no macOS). The file is the only storage for now.

## What works, and what does not

Sign-in, the conversation list and group names were confirmed on a real account. Everything
else in this table, history and sending included, was checked only offline (unit tests on
hand-built protocol rows, a fake connector, and the binary without a session).

| Feature | Plain group chats (gateway) | End-to-end encrypted chats, 1:1 and groups |
|---|---|---|
| Conversation list | Yes, from the page snapshot | Listed, marked 🔒 |
| Unnamed groups | Named after up to 3 other members (`Lan, Minh, Tú +2`), or `Group (N members)` while no names are known | Same |
| History | Yes, in pages (`/older` in the TUI) | Only what this app received or sent; above it, "Earlier messages are in the Messenger app." |
| Live messages | Yes, on one long-lived gateway connection | Yes, on a second connection as this app's own encrypted-chat device |
| Send text, replies | Yes, confirmed when the echo arrives (15 s timeout) | Yes, once the chat is proven encrypted and the link is up; confirmed by the server's ack |
| Reactions, edits, unsend | Sent and shown | Yes, for messages stored here; edit and unsend for your own only |
| Delete for me, mute, @mentions | Sent and shown | Delete for me: no; mute: through the gateway, not yet tried; @mentions: sent as plain text |
| Read receipts, "is typing" | Yes | Yes |
| Received attachments | Open or save by link (`/o`, `/s`); stickers as pictures | Shown by kind and name only; open them in the Messenger app |
| Sending attachments | Not implemented | Not implemented |
| A message that cannot be decrypted | | A placeholder; the sender's device is asked to send it again |

Encrypted chats use Messenger's own end-to-end encryption (the Signal protocol): the
connector registers itself as one more device of your account (`setup-e2ee`, offered by
`login`; never more than one), keeps its keys in `e2ee-<id>.json` beside the session (mode
`0600`), and decrypts on this computer. Received and sent encrypted messages are kept **in
plain text** under `~/.local/share/discreet-messenger/messenger/e2ee-messages/` (mode `0600`),
so a restart still shows them; disappearing messages are never stored. `logout` removes the
device from Messenger first, then deletes the keys, those messages and the session; if the
device cannot be removed it deletes nothing, unless `logout --force`.

Only real-account checks can confirm the encrypted path; see `docs/messenger-checklist.md`
rows 32a–32q.

The connector keeps one gateway connection open, follows the sync stream, pings it and
reconnects with backoff (1, 2, 4 … 60 s) while still answering the TUI. `load_conversations`
answers from what that connection has learned; it does not fetch the snapshot again.

## Protocol fragility

The gateway (LightSpeed over MQTT-over-WebSocket) is Messenger's private web protocol. It
changes without notice, and so do the page markers used to tell a signed-in page from the
sign-in page or a checkpoint. Expect breakage after Messenger updates. Accounts that use it
may be challenged or limited by Meta.

## Troubleshooting

- The connector's stderr goes to `$DM_CONNECTOR_LOG`, else
  `$XDG_STATE_HOME/discreet-messenger/messenger-connector.log`, else
  `~/.local/state/discreet-messenger/messenger-connector.log` (mode `0600`). It holds timings and errors, never
  cookies or message text.
- "needs you to sign in": run `./discreet-messenger login --replace`.
- "Messenger wants a security check confirmed": open messenger.com in your usual browser,
  finish the check there, then start discreet-messenger again.
- "… is readable by other users": run the `chmod 600` the message gives.
- `./discreet-messenger doctor` reports the toolchain, the browser for `login`, the
  session, a sign-in check and the log's last errors, without secrets.
- In the TUI, `/status` shows the connection state, whether the chat list arrived, the log
  file and the measured timings.
