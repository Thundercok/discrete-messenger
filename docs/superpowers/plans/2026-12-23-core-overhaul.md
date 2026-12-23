# Core Overhaul Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the merged repo into a clean, direct-only, renamed discrete-messenger whose core
can run several connectors at once, then validate Messenger on a real account.

**Architecture:** The TUI (`tui/`) keeps its shape (App state + ratatui renderer + `Direct`
host over the JSON-lines connector protocol). The Matrix path is deleted; the view types it
owned move to `tui/src/view.rs`, CLI parsing to `tui/src/cli.rs`. `app.rs` becomes an `app/`
module. The App then holds a list of connectors and keys every chat as `platform:id`.

**Tech Stack:** Rust (TUI: edition 2021, ratatui 0.29, crossterm 0.28; connector: Rust 1.100
pinned), zsh launcher, `scripts/check.sh`.

**Spec:** `docs/superpowers/specs/2026-12-23-overhaul-discord-design.md` (this plan builds
goals 1, 2, 3, 5, 6, 7; Discord §5 is backlog).

## Global Constraints

- `sh scripts/check.sh` passes at the end of every task (baseline 2026-12-23: green, ~30 s).
- No change to keys, slash commands or Messenger behavior beyond renamed names and hints.
- Protocol stays version 1 (`docs/connector-protocol.md`).
- Message text, tokens and cookies never go to logs, error texts or stderr.
- Messenger connector stays AGPL-3.0-only and a separate process.
- Hints keep the existing style: say what happened, then the one command to run.
- **Git:** work on branch `overhaul-core` in the main checkout. No commits until the user asks
  (user's global rule: commit only at milestones or when asked). Never add AI attribution lines.
- Names: launcher `discrete-messenger`; TUI binary `discrete-messenger-tui`; connector binary
  `dm-messenger-connector`; env `DM_*` with `AIO_*` read as fallback; config
  `~/.config/discrete-messenger/`, state `~/.local/state/discrete-messenger/` (XDG vars honored).

## Review Focus

1. A user upgrading with `~/.config/aio/messenger/session.json` and `~/.config/aio/pins.json`
   keeps both: no re-login, pinned chats still pinned (Task 4 migration test; Task 6 legacy pin
   test).
2. Old and new config dirs both exist: nothing is overwritten, one stderr note (Task 4).
3. Scripts that call `./aio-messenger --direct …` keep working through the shim (Task 4).
4. One connector fails to start while another works: the app starts, chats of the working one
   show, `/status` names the failed one (Task 6).
5. Two platforms with chats of the same id or same name: both listed, `--chat NAME` opens the
   most recent match, commands reach the right connector (Task 6).

---

### Task 1: Remove the Matrix path outside the TUI; tidy the repo

**Files:**
- Delete: `bridge/` (whole), `tui/messenger_tui.py`
- Move: `data/` → `archive/state-centric-reasoning/data/` (untracked; plain `mv`)
- Modify: `.gitignore`, `scripts/check.sh`, `aio-messenger`

**Interfaces:**
- Produces: launcher with no Matrix branch; `--direct` accepted and ignored.

- [ ] **Step 1: Add launcher assertions to `scripts/check.sh`** (in the zsh block):
  - `zsh "$ROOT/aio-messenger" --matrix` exits 64 and stderr contains `the Matrix setup was removed`.
  - Same for `--stop` and for `AIO_MODE=matrix zsh "$ROOT/aio-messenger" path`.
  - `AIO_MESSENGER_SESSION=… zsh "$ROOT/aio-messenger" path` still prints the session path (exists).
- [ ] **Step 2: Run `sh scripts/check.sh`** — Expected: FAIL at the new `--matrix` assertion.
- [ ] **Step 3: Launcher:** delete `matrix_ready`, the `--stop` block, the whole Matrix start
  section and `BRIDGE`; mode is always direct. `--matrix`, `--stop`, `AIO_MODE=matrix` print
  `aio-messenger: the Matrix setup was removed; it is in git history before <short sha of HEAD at
  this task>` and exit 64. `--direct` is shifted off and ignored. Usage text loses Matrix lines.
- [ ] **Step 4: `check.sh`:** remove the Zalo bridge step. `.gitignore`: remove every `bridge/…`
  line, `synapse-venv/`, and the two `docs/*.md` lines; add `archive/state-centric-reasoning/data/`.
- [ ] **Step 5: Delete `bridge/` and `tui/messenger_tui.py`; move `data/`.**
- [ ] **Step 6: Run `sh scripts/check.sh`** — Expected: `all checks passed`; `git status` shows
  `data/` gone from the untracked list.

### Task 2: Move the view types and CLI out of the Matrix modules (pure move)

**Files:**
- Create: `tui/src/view.rs`, `tui/src/cli.rs`
- Modify: `tui/src/matrix.rs`, `tui/src/work_client.rs`, `tui/src/app.rs`, `tui/src/ui.rs`,
  `tui/src/direct.rs`, `tui/src/main.rs`

**Interfaces:**
- Produces in `view.rs` (moved unchanged from `matrix.rs`): `Room`, `MsgEvent`, `now_ms`,
  `home_dir`, `fold_vi`, `search_form`, `sender_label`, `format_rel_time`, `sender_color`,
  `as_file_path`, `spawn_fetch_url_thumb`, `thumb_lines`, `render_bmp_halfblocks`, and a trimmed
  `UiEvent { ThumbReady { mxc, lines }, Status(String), Error(String) }` — keep the Matrix-only
  variants in a temporary `matrix::MatrixEvent` until Task 3 deletes them, or keep the full enum
  in `view.rs` for this task only. Builder's choice; the result must compile with no behavior
  change.
- Produces in `cli.rs` (moved from `work_client.rs`): `CliOptions`, `parse_cli_args`,
  `usage_text`, `parse_lines_arg`, `parse_platform_arg`.

- [ ] **Step 1: Record the test count:** `cd tui && cargo test 2>&1 | grep 'test result'`
  (baseline: 97 passed). Moved tests move with their code.
- [ ] **Step 2: Move the items; fix `use` lines.** No renames, no logic edits.
- [ ] **Step 3: Run `sh scripts/check.sh`** — Expected: green, same TUI test count.

### Task 3: Delete Matrix from the TUI; direct is the only mode

**Files:**
- Delete: `tui/src/matrix.rs`, `tui/src/bridges.rs`, `tui/src/work_client.rs`
- Modify: `tui/src/main.rs`, `tui/src/app.rs`, `tui/src/ui.rs`, `tui/src/platform.rs`,
  `tui/src/cli.rs`, `tui/src/view.rs`, `tui/Cargo.toml`

**Interfaces:**
- Consumes: Task 2's `view.rs`, `cli.rs`.
- Produces:
  - `App::new(start_sidebar_hidden: bool, initial_chat: Option<String>, filter: PlatformFilter, inline_lines: u16, direct: Direct) -> App`
    (replaces `new`, `new_direct`, `new_without_threads`); field `direct: Direct` (not `Option`).
  - `App` has no `session`, `health`, `login_mode`, `frecency`, `member_names` fields. "Is this
    me" is `sender == direct::ME` via `view::is_me(sender: &str) -> bool`.
  - `Platform { Messenger, Discord }` with `name(self) -> &'static str` (`"messenger"`,
    `"discord"`), `from_name(&str) -> Option<Platform>`, `label(self) -> &'static str`
    (`"Messenger"`, `"Discord"`), `badge_text` (`[M]`, `[D]`), `color` (Messenger `LightBlue`,
    Discord `LightMagenta`). `PlatformFilter { All, Messenger, Discord }`, cycle All → Messenger
    → Discord → All; `from_arg` accepts `a|all`, `m|fb|meta|messenger`, `d|discord`.
  - `CliOptions { sidebar, inline_lines, platform_filter, initial_chat, show_help, show_version }`;
    `--direct` accepted and ignored; `--work-client`, `--homeserver`, `--hs`, `--user`,
    `--logout-on-exit`, `--allow-remote-https` are errors `"{flag}: the Matrix setup was removed"`.
  - `ureq` stays only if `view::spawn_fetch_url_thumb` / `direct::fetch_media` still use it.

- [ ] **Step 1: Write failing tests** in `cli.rs` and `platform.rs`:
  - `parse_cli_args(["--work-client"])` → `Err` containing `"the Matrix setup was removed"`.
  - `parse_cli_args(["--direct", "-s", "Lan"])` → `sidebar == true`, `initial_chat == Some("Lan")`.
  - `PlatformFilter::All.next().next() == PlatformFilter::Discord`; `.next()` of that is `All`.
  - `Platform::from_name("discord") == Some(Platform::Discord)`, `from_name("zalo") == None`.
- [ ] **Step 2: Run `cd tui && cargo test`** — Expected: FAIL (compile errors / assertions).
- [ ] **Step 3: Delete the three modules and every Matrix branch** in `app.rs`/`ui.rs`/`main.rs`
  (`run` becomes today's `run_direct`; health dots, bridge banner, cookie login mode, frecency
  and Matrix `UiEvent` arms go). Delete tests that only exercise Matrix/work-client
  (`work_app`, `work_client_blocks_disk_and_login_commands`, Matrix-only cases in `ui.rs`);
  `test_app()` builds an App over a fake `Direct::with(None, rx)`.
- [ ] **Step 4: Run `cd tui && cargo test`** — Expected: PASS. Every direct-mode test that
  existed before Task 3 still exists and passes (compare names with Step 1 of Task 2).
- [ ] **Step 5: Verify no Matrix left:** `grep -rniE 'matrix|synapse|mautrix|zalo|imessage|homeserver|work.client' tui/src`
  — Expected: no hits except the `"the Matrix setup was removed"` texts.
- [ ] **Step 6: Run `sh scripts/check.sh`** — Expected: green.

### Task 4: Rename to discrete-messenger, with migration

**Files:**
- Create: `discrete-messenger` (launcher, from `aio-messenger`), `tui/src/settings.rs`
- Modify: `aio-messenger` (becomes the shim), `tui/Cargo.toml`, `connectors/messenger/Cargo.toml`,
  `connectors/messenger/src/{main,session,login,run}.rs`, `tui/src/{main,direct,app,ui,cli}.rs`,
  `scripts/check.sh`

**Interfaces:**
- Produces:
  - `settings::var(name: &str) -> Option<String>`: `DM_{name}` if set and non-empty, else
    `AIO_{name}`. Used for every former `AIO_*` read (`MESSENGER_SESSION`, `CONNECTOR_LOG`,
    `PINS`, `CHROME`, `NOTIFY`, `BELL`, `READ_RECEIPTS`, `MESSENGER_CONNECTOR`, `MODE`). The
    connector crate gets its own copy of this 6-line function (separate crate, separate license).
  - Default paths: session `$XDG_CONFIG_HOME/discrete-messenger/messenger/session.json`, pins
    `…/discrete-messenger/pins.json`, log `$XDG_STATE_HOME/discrete-messenger/messenger-connector.log`.
  - Binaries: `discrete-messenger-tui` (`[package] name`), `dm-messenger-connector`
    (`[[bin]] name` or package name; the crate keeps its AGPL license file).
  - `--version` lines: `discrete-messenger <git describe>`, `discrete-messenger-tui 0.1.0`,
    `dm-messenger-connector …`.
  - Launcher function `migrate_old_dirs`: for config `aio` → `discrete-messenger` and state
    `aio` → `discrete-messenger` (each under its XDG base): when the old dir exists and the new
    one does not, `mv` it (mode bits kept) and print once to stderr
    `discrete-messenger: moved your settings from <old> to <new>`. When both exist, move nothing
    and print `discrete-messenger: <old> is no longer used; <new> is` once. Runs before any
    command except `--help`/`--version`.
  - `aio-messenger` shim: prints `aio-messenger is now discrete-messenger` to stderr, then
    `exec "${0:A:h}/discrete-messenger" "$@"`.

- [ ] **Step 1: Write failing tests:**
  - Rust (`settings.rs`): with `DM_X` unset and `AIO_X=1`, `var("X") == Some("1")`; with both
    set, the `DM_` value wins; empty `DM_X` falls through to `AIO_X`. (Use names unique to the
    test; env is process-wide.)
  - `check.sh`: replace every `aio-messenger` invocation with `discrete-messenger`, `^usage:
    aio ` and `^aio-messenger ` greps with the new names, `AIO_*` with `DM_*`; plus:
    - temp HOME with `.config/aio/messenger/session.json` (chmod 600) and `.config/aio/pins.json`:
      `discrete-messenger path` prints `$HOME/.config/discrete-messenger/messenger/session.json`;
      that file exists with mode 600 (`stat -f %Lp` on macOS, `stat -c %a` elsewhere); the old
      dir is gone; stderr contains `moved your settings`.
    - temp HOME with both dirs and different session contents: new one unchanged, stderr has
      `no longer used`.
    - `zsh "$ROOT/aio-messenger" --direct path` prints the same path as `discrete-messenger path`
      and stderr has `is now discrete-messenger`.
    - `AIO_MESSENGER_SESSION=$tmp/s.json discrete-messenger path` prints `$tmp/s.json` (fallback).
- [ ] **Step 2: Run `sh scripts/check.sh`** — Expected: FAIL.
- [ ] **Step 3: Implement** the rename (`git mv aio-messenger discrete-messenger`, then a new
  shim file), `settings.rs`, connector copy, default paths, binary names, every user-facing
  string (`grep -rn 'aio-messenger\|AIO\b\|"aio' tui/src connectors/messenger/src discrete-messenger`).
  The protocol keeps `platform: "messenger"`.
- [ ] **Step 4: Run `sh scripts/check.sh`** — Expected: green.
- [ ] **Step 5: Verify:** `grep -rn 'aio-messenger\|AIO_' tui/src connectors/messenger/src discrete-messenger`
  — Expected: only the `AIO_` fallback in the two `settings` functions and the launcher's
  migration/fallback lines.

### Task 5: Split `tui/src/app.rs` into `tui/src/app/`

**Files:**
- Create: `tui/src/app/mod.rs` (struct `App`, `Focus`, `UiExit`, `CommandAction`, `new`, `Drop`,
  constants), `app/chats.rs` (visible indices, selection, filter, pins, drafts, unread jump,
  `project_rooms`, `project_unread`), `app/commands.rs` (`execute_input`, `direct_command`,
  `message_action`, help text, `command_word`, `mute_until`, `reaction_emoji`), `app/send.rs`
  (`submit`, `submit_direct`, `hand_back`, `quit_note`, `quit_note_text`), `app/events.rs`
  (`handle_events`, `poll_direct`, `project_messages`, `open_direct`, notifications, bell,
  `connection_text`, `direct_error_text`, `log_tail`), `app/input.rs` (editing, cursor, paste,
  `complete_mention`, `mention_candidates`, scroll), `app/system.rs` (`open_path`,
  `clipboard_command`, `copy_locally`, `notify_enabled`, `bell_enabled`)
- Delete: `tui/src/app.rs`

**Interfaces:**
- Produces: the same public API as before (`crate::app::{App, Focus, UiExit, …}` paths
  unchanged for `ui.rs` and `main.rs`). Each test moves to the file of the code it exercises;
  the fake-connector end-to-end tests go to `app/tests.rs`.

- [ ] **Step 1: Record test names:** `cd tui && cargo test -- --list 2>/dev/null | sort > /tmp/before.txt`
  (scratchpad path when run by an agent).
- [ ] **Step 2: Move code**, no logic edits; private items become `pub(super)` where a sibling
  needs them.
- [ ] **Step 3: Verify:** `cargo test -- --list | sort` differs from before only in module path
  prefixes (`app::tests::x` → `app::chats::tests::x`); same count. `wc -l tui/src/app/*.rs` —
  no file over 900 lines.
- [ ] **Step 4: Run `sh scripts/check.sh`** — Expected: green.

### Task 6: Several connectors in one App

**Files:**
- Create: `tui/src/app/connectors.rs`
- Modify: `tui/src/app/{mod,chats,commands,send,events}.rs`, `tui/src/direct.rs`,
  `tui/src/main.rs`, `tui/src/cli.rs`, `tui/src/ui.rs`, `discrete-messenger`, `scripts/check.sh`

**Interfaces:**
- Produces:
  - `ChatKey { platform: Platform, id: ConversationId }` in `app/connectors.rs`, with
    `fn to_room_id(&self) -> String` = `"{platform.name()}:{id}"` and
    `fn parse(room_id: &str) -> Option<ChatKey>` (splits at the first `:`; unknown platform →
    `None`). Every App room id string (`Room.id`, `current_room`, `unread`, `drafts`, `pinned`,
    armed unsend/delete) is a `to_room_id()` string.
  - `Connectors { list: Vec<(Platform, Direct)> }` with
    `fn get_mut(&mut self, p: Platform) -> Option<&mut Direct>`,
    `fn route(&mut self, room_id: &str) -> Option<(&mut Direct, ConversationId)>`,
    `fn poll(&mut self) -> Vec<(Platform, Instant, AppEvent)>`, `fn platforms(&self) -> Vec<Platform>`.
    `App.direct: Direct` becomes `App.connectors: Connectors`.
  - `App::new(…, connectors: Connectors, start_errors: Vec<(Platform, String)>)`; start errors
    show in the status line and `/status`.
  - CLI: `--connector PLATFORM=PATH` (repeatable) → `CliOptions.connectors: Vec<(Platform, String)>`;
    none given → today's lookup for Messenger only (`DM_MESSENGER_CONNECTOR`, built binary,
    PATH). Unknown platform name → error `"--connector: unknown platform {name} (messenger or discord)"`.
  - Pins: `load_pins` maps a bare entry `123` to `messenger:123`; `save_pins` writes `platform:id`.
  - Refused command text when the owning connector did not list it in `hello.commands`:
    `"{Label} can't do that: its connector does not support /{cmd} (if it was just updated,
    quit and start again to rebuild it)"`.
  - `/status` prints one block per connector, headed by its label; `/reconnect` restarts every
    stopped connector, `/reconnect messenger` only that one.
  - Launcher: passes `--connector messenger=$CONNECTOR_BIN` for each platform with a saved
    session; `--only P` (before other args) limits it to `P`; no saved session for any platform →
    today's sign-in hint, exit 1. `login`/`logout`/`check`/`path` take an optional platform
    word, default `messenger`; any other word than `messenger` → `discrete-messenger: <word> is not
    available yet (messenger only)`, exit 64.

- [ ] **Step 1: Write failing tests** (`app/tests.rs`, using two `ConnectorHost::spawn("sh",
  ["-c", script])` fakes as the existing fake-connector tests do; the second fake's `hello`
  says `"platform":"discord"`; both list a conversation with id `"1"`, titled `"Lan"` and
  `"Lan"`, the discord one newer):
  - `two_connectors_with_the_same_chat_id_list_two_chats`: rooms contain `messenger:1` and
    `discord:1`, discord first.
  - `a_message_goes_only_to_the_connector_that_owns_the_chat`: open `discord:1`, submit `"hi"`;
    the discord fake's stdin log has one `send` with `"conversation":"1"`; the messenger fake's
    has none.
  - `initial_chat_by_name_opens_the_most_recent_match`: `initial_chat = Some("lan")` opens
    `discord:1`.
  - `one_connector_stopping_keeps_the_others_chats`: messenger fake exits after `hello`; the
    discord chat still lists and sends; `/status` text contains `Messenger` and `stopped`
    (match the existing stopped-connector wording).
  - `a_connector_that_would_not_start_is_named`: `App::new` with one working connector and
    `start_errors = [(Messenger, "cannot start …")]`; status line contains `Messenger`.
  - `legacy_bare_pins_read_as_messenger`: pins file `["123"]` → `pinned` contains `messenger:123`;
    after `save_pins` the file holds `["messenger:123"]`.
  - `chat_key_round_trips`: `ChatKey::parse("discord:12:3")` → platform Discord, id `"12:3"`;
    `parse("zalo:1") == None`.
  - `check.sh`: `--connector foo=/x` on the TUI exits 2 with `unknown platform foo`;
    `discrete-messenger login discord` exits 64 with `not available yet`.
- [ ] **Step 2: Run `cd tui && cargo test`** — Expected: FAIL.
- [ ] **Step 3: Implement** `ChatKey`, `Connectors`, routing in every command path
  (`submit_direct`, `message_action`, `/older`, `/more`, `/retry`, `/mute`, `/pin`, `/o`, `/s`,
  `/link`, `/copy`, `/find`, mark-read, typing/seen notes), merged `project_rooms` across
  connectors sorted by last activity with pins first, chat-list badge from `Platform::badge_span`
  shown only when more than one platform is running, CLI and launcher changes.
- [ ] **Step 4: Run `cd tui && cargo test`** — Expected: PASS, including every earlier test.
- [ ] **Step 5: Run `sh scripts/check.sh`** — Expected: green.

### Task 7: README and docs

**Files:**
- Modify: `README.md`, `connectors/messenger/README.md`, `docs/connector-protocol.md`,
  `docs/ARCHITECTURE-v2.md`

- [ ] **Step 1: README:** title discrete-messenger; clone URL
  `https://github.com/Thundercok/discrete-messenger`; every command as `./discrete-messenger …`
  (no `--direct`); PATH link example `ln -s "$PWD/discrete-messenger" ~/.local/bin/dm`;
  settings table with `DM_*` names plus one line "the older `AIO_*` names still work"; a
  "Upgrading from aio-messenger" note (settings move by themselves, `./aio-messenger` still
  starts it); remove the Matrix section and the Zalo mention in Architecture; Architecture
  lists `tui/`, `connectors/messenger/`, `docs/`; add "Planned: Discord" one line.
- [ ] **Step 2: Protocol doc:** "AIO" → "discrete-messenger" in text; `hello.platform`
  values `messenger`, `discord`. No field changes.
- [ ] **Step 3: `ARCHITECTURE-v2.md`:** a 2-line header: historical (Matrix-era migration
  notes); the current shape is in the README.
- [ ] **Step 4: Connector README:** new binary/launcher names and paths.
- [ ] **Step 5: Verify:** `grep -rn 'aio-messenger\|--direct\|--matrix' README.md connectors/messenger/README.md`
  — only the upgrade note and the shim mention.

### Task 8: Messenger real-account checklist

**Files:**
- Create: `docs/messenger-checklist.md`

- [ ] **Step 1: Write the checklist:** one numbered line per check, each with the exact
  action and the expected result, covering: `login` (and `--replace`), `doctor` verdict, chat
  list and group names, open a chat (history shows), `/older`, `/more`, send text, send a
  pasted multi-line block, `/reply`, `/react 👍` and `/react love`, `/unreact`, `/edit`,
  `/unsend` (twice), `/delete`, `@name` tag in a group, `/mute 15m` then `/unmute`, `/pin`,
  receive a picture → `/o` and `/s`, voice message `/o`, `/link`, `/copy`, `/find`, typing
  shown, "Seen by", read mark on the phone, Wi-Fi off 30 s then on (reconnects, no lost
  messages), quit right after sending, a 6th message within 5 s (pace message), E2EE 1:1 shows
  read-only. Columns: `#`, action, expected, result (✅/❌ + note).
- [ ] **Step 2: Hand it to the user** to run on their account (Claude never signs in for them).
- [ ] **Step 3: For each ❌:** reproduce it offline (recorded or synthetic payload in the
  connector's or TUI's tests), fix, `sh scripts/check.sh` green. Each fix is its own small task.

---

## Self-review notes

- Spec goals 1 → Task 4; 2 → Tasks 1, 3; 3 → Task 6; 5 → Tasks 1, 2, 5; 6 → Task 7;
  7 → Task 8. Spec §1 table (TUI binary name) uses `discrete-messenger-tui`; connector
  `dm-messenger-connector`, as the spec says.
- Spec §4's "`login` with no platform names both choices" is for when Discord exists; while
  Messenger is the only one, `login` defaults to it (spec §7 item 4).
