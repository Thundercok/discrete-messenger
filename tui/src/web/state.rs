//! The bridge's brain: the same connectors the TUI uses, projected into wire messages, and
//! browser commands turned into calls on them. No networking here.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Instant;

use super::wire::{self, Chat, ClientMsg, Code, Conn, Kind, Msg, Person, Reaction, ServerMsg};
use crate::aio_core::{
    ConnectionStatus, Conversation, ConversationId, Delivery, Message, MessageContent, MessageId,
};
use crate::app::events::{connection_text, direct_error_text};
use crate::app::{ChatKey, Connectors, NO_CONNECTOR};
use crate::direct::{self, AppError, AppEvent, Direct, SendResult, ME};
use crate::platform::Platform;

/// How a `Failed` status starts when another copy of the app holds the session.
const LOCK_PREFIX: &str = "another discreet-messenger is using";

/// One connector's connection, as the browser is told it.
#[derive(Clone, Debug, PartialEq)]
struct Link {
    conn: Conn,
    code: Option<Code>,
    text: Option<String>,
}

impl Link {
    fn plain(conn: Conn) -> Self {
        Self {
            conn,
            code: None,
            text: None,
        }
    }

    fn down(conn: Conn, code: Code, text: String) -> Self {
        Self {
            conn,
            code: Some(code),
            text: Some(text),
        }
    }

    /// Lower is worse; the worst connector's link is the one shown.
    fn rank(&self) -> u8 {
        match self.conn {
            Conn::Offline | Conn::SignedOut => 0,
            Conn::Reconnecting => 1,
            Conn::Connecting => 2,
            Conn::Connected => 3,
        }
    }

    fn to_msg(&self) -> ServerMsg {
        ServerMsg::Status {
            connection: self.conn,
            code: self.code,
            text: self.text.clone(),
        }
    }
}

/// A command not done: becomes an `error` message.
struct Refusal(Code, String, Option<String>);

fn refuse(code: Code, text: String, chat: Option<&str>) -> Refusal {
    Refusal(code, text, chat.map(String::from))
}

impl From<Refusal> for ServerMsg {
    fn from(Refusal(code, text, chat): Refusal) -> Self {
        ServerMsg::Error {
            code,
            text,
            chat,
            local: None,
        }
    }
}

fn error(code: Code, text: String, chat: Option<&str>) -> ServerMsg {
    ServerMsg::Error {
        code,
        text,
        chat: chat.map(String::from),
        local: None,
    }
}

enum LoginEvent {
    Progress(String),
    Done(Result<(), String>),
}

pub struct Bridge {
    connectors: Connectors,
    pins: HashSet<String>,
    pins_path: Option<PathBuf>,
    /// The chat the browser shows: only its messages and typing are sent.
    open: Option<String>,
    links: HashMap<Platform, Link>,
    /// Connectors that stopped for a reason a restart would not fix (the session is in
    /// use elsewhere, or signed out): their exit does not turn that into a plain
    /// "offline", until `reconnect` or `Connected`.
    held: HashSet<Platform>,
    /// The status last sent.
    shown: Link,
    /// The chats as last sent, by id.
    sent_chats: HashMap<String, Chat>,
    /// Who was last shown typing in the open chat.
    typing: Vec<String>,
    /// In-flight browser login (`dm-messenger-connector login --replace`), if open.
    login_rx: Option<Receiver<LoginEvent>>,
}

impl Bridge {
    /// Pins come from, and are saved to, `pins.json` (`direct::pins_path`).
    pub fn new(connectors: Connectors) -> Self {
        Self::with_pins_path(connectors, direct::pins_path())
    }

    /// As `new`, with pins kept at `pins_path` (none: not kept).
    pub fn with_pins_path(connectors: Connectors, pins_path: Option<PathBuf>) -> Self {
        let links = connectors
            .list
            .iter()
            .map(|(p, d)| {
                let link = if d.running() {
                    Link::plain(Conn::Connecting)
                } else {
                    Link {
                        conn: Conn::Offline,
                        code: Some(Code::Offline),
                        text: None,
                    }
                };
                (*p, link)
            })
            .collect();
        let pins = pins_path
            .as_deref()
            .map(direct::load_pins)
            .unwrap_or_default();
        let mut b = Self {
            connectors,
            pins,
            pins_path,
            open: None,
            links,
            held: HashSet::new(),
            shown: Link::plain(Conn::Connecting),
            sent_chats: HashMap::new(),
            typing: Vec::new(),
            login_rx: None,
        };
        b.shown = b.overall();
        b
    }

    /// Everything the browser needs to draw, for a new connection. Send `current_status`
    /// right after it: the snapshot has no code or text.
    pub fn snapshot(&self) -> ServerMsg {
        let mut pins: Vec<String> = self.pins.iter().cloned().collect();
        pins.sort();
        ServerMsg::Snapshot {
            self_id: ME.into(),
            chats: self.chats(),
            pins,
            connection: self.overall().conn,
            has_more_chats: self.connectors.list.iter().any(|(_, d)| d.running()),
        }
    }

    /// The connection as it is now, with its code and text.
    pub fn current_status(&self) -> ServerMsg {
        self.overall().to_msg()
    }

    /// One frame from the browser; one that does not parse is `bad_request`.
    pub fn handle_frame(&mut self, frame: &str) -> Vec<ServerMsg> {
        match ClientMsg::parse(frame) {
            Ok(m) => self.handle(m),
            Err(e) => vec![ServerMsg::bad_request(e)],
        }
    }

    /// Does what the browser asked. A refusal is an `error` with code `refused` and the
    /// core's own text; results that come later arrive through `poll`.
    pub fn handle(&mut self, msg: ClientMsg) -> Vec<ServerMsg> {
        let mut out = Vec::new();
        let mut send_local = None;
        let res = match msg {
            // Authentication happens before the bridge sees frames; a second hello is moot.
            ClientMsg::Hello { .. } => Ok(()),
            ClientMsg::Open { chat } => self.open_chat(chat, &mut out),
            ClientMsg::Send {
                chat,
                text,
                reply_to,
                local,
            } => {
                send_local = Some(local);
                let res = self.act(&chat, |d, id, _| {
                    d.send_text_reply(id, text, reply_to.map(MessageId))
                });
                // Pending at once, or failed when the connector is down.
                out.extend(self.messages(&chat));
                res
            }
            ClientMsg::Retry { chat, message } => {
                let res = self.act(&chat, |d, id, _| d.retry_message(id, &MessageId(message)));
                out.extend(self.messages(&chat));
                res
            }
            ClientMsg::React {
                chat,
                message,
                emoji,
            } => self.act(&chat, |d, id, _| {
                d.react_to(id, &MessageId(message), &emoji)
            }),
            ClientMsg::Edit {
                chat,
                message,
                text,
            } => self.act(&chat, |d, id, _| d.edit(id, &MessageId(message), &text)),
            ClientMsg::Unsend { chat, message } => {
                self.act(&chat, |d, id, _| d.unsend(id, MessageId(message)))
            }
            ClientMsg::DeleteForMe { chat, message } => {
                self.act(&chat, |d, id, _| d.delete_for_me(id, MessageId(message)))
            }
            ClientMsg::Mute { chat, until_ms } => self.act(&chat, |d, id, _| d.mute(id, until_ms)),
            ClientMsg::MarkRead { chat } => self.act(&chat, |d, id, _| {
                d.mark_read(id);
                Ok(())
            }),
            ClientMsg::Typing { chat, typing } => self.act(&chat, |d, id, _| {
                d.sync_typing(typing.then_some(id), Instant::now());
                Ok(())
            }),
            ClientMsg::LoadOlder { chat } => self.act(&chat, |d, id, p| {
                d.load_older(id)
                    .map(|_| ())
                    .map_err(|e| direct_error_text(p, &e))
            }),
            ClientMsg::LoadMoreChats => self.load_more_chats(),
            ClientMsg::Pin { chat } => self.set_pin(chat, true),
            ClientMsg::Unpin { chat } => self.set_pin(chat, false),
            ClientMsg::Reconnect => self.reconnect(&mut out),
            ClientMsg::Login => self.start_account_command(
                &["login", "--replace"],
                "Waiting for sign-in window",
                &mut out,
            ),
            ClientMsg::SetupEncryption => {
                self.start_account_command(&["setup-e2ee"], "Setting up encrypted chats", &mut out)
            }
            ClientMsg::Logout => self.logout(&mut out),
        };
        if let Err(e) = res {
            let mut refusal = ServerMsg::from(e);
            if let ServerMsg::Error { local, .. } = &mut refusal {
                *local = send_local;
            }
            out.insert(0, refusal);
        }
        self.diff_chats(&mut out);
        self.typing_check(&mut out);
        out
    }

    /// Applies what the connectors sent since the last call. Never blocks.
    pub fn poll(&mut self) -> Vec<ServerMsg> {
        let mut out = Vec::new();
        self.poll_login(&mut out);
        let events = self.connectors.poll();
        if !events.is_empty() {
            self.apply(events, &mut out);
            self.diff_chats(&mut out);
        }
        // Typing ends by time as well as by events.
        self.typing_check(&mut out);
        out
    }

    fn poll_login(&mut self, out: &mut Vec<ServerMsg>) {
        loop {
            let ev = {
                let Some(rx) = self.login_rx.as_ref() else {
                    return;
                };
                rx.try_recv()
            };
            match ev {
                Ok(LoginEvent::Progress(line)) => {
                    self.set_link(
                        Platform::Messenger,
                        Link {
                            conn: Conn::Connecting,
                            code: None,
                            text: Some(line),
                        },
                        out,
                    );
                }
                Ok(LoginEvent::Done(Ok(()))) => {
                    self.login_rx = None;
                    self.held.remove(&Platform::Messenger);
                    let _ = self.reconnect(out);
                    return;
                }
                Ok(LoginEvent::Done(Err(why))) => {
                    self.login_failed(why, out);
                    return;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.login_failed("sign-in ended".into(), out);
                    return;
                }
            }
        }
    }

    /// A sign-in that failed or was closed leaves the old session file in place when
    /// there was one: go back to it. Without one, this is signed out.
    fn login_failed(&mut self, why: String, out: &mut Vec<ServerMsg>) {
        self.login_rx = None;
        if self.has_session() {
            self.held.remove(&Platform::Messenger);
            self.set_link(Platform::Messenger, Link::plain(Conn::Connecting), out);
            let _ = self.reconnect(out);
            out.push(error(Code::ActionFailed, why, None));
        } else {
            self.held.insert(Platform::Messenger);
            self.set_link(
                Platform::Messenger,
                Link::down(Conn::SignedOut, Code::SignedOut, why.clone()),
                out,
            );
            out.push(error(Code::SignedOut, why, None));
        }
    }

    /// Whether the connector says its session file is there.
    fn has_session(&mut self) -> bool {
        let Some(program) = self
            .connectors
            .get_mut(Platform::Messenger)
            .and_then(|d| d.program().map(str::to_owned))
        else {
            return false;
        };
        Command::new(program)
            .arg("path")
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| {
                o.status.success()
                    && std::path::Path::new(String::from_utf8_lossy(&o.stdout).trim()).is_file()
            })
    }

    // --- commands ---

    /// Runs `f` on the connector that owns `chat`; its `Err` is a refusal.
    fn act(
        &mut self,
        chat: &str,
        f: impl FnOnce(&mut Direct, &ConversationId, Platform) -> Result<(), String>,
    ) -> Result<(), Refusal> {
        let Some(key) = ChatKey::parse(chat) else {
            return Err(refuse(
                Code::BadRequest,
                "that is not a chat id".into(),
                Some(chat),
            ));
        };
        let Some(d) = self.connectors.get_mut(key.platform) else {
            return Err(refuse(Code::Refused, NO_CONNECTOR.into(), Some(chat)));
        };
        f(d, &key.id, key.platform).map_err(|e| refuse(Code::Refused, e, Some(chat)))
    }

    /// Opens `chat` so its history loads, and sends what is loaded now.
    fn open_chat(&mut self, chat: String, out: &mut Vec<ServerMsg>) -> Result<(), Refusal> {
        self.act(&chat, |d, id, p| match d.open(id) {
            Some(AppEvent::Error(e)) => Err(direct_error_text(p, &e)),
            _ => {
                d.switch_shown(id);
                Ok(())
            }
        })?;
        self.open = Some(chat.clone());
        self.typing.clear();
        out.extend(self.messages(&chat));
        Ok(())
    }

    fn load_more_chats(&mut self) -> Result<(), Refusal> {
        let mut asked = false;
        let mut refused = Vec::new();
        for (_, d) in &mut self.connectors.list {
            match d.load_more_conversations() {
                Ok(()) => asked = true,
                Err(e) => refused.push(e),
            }
        }
        if asked {
            Ok(())
        } else {
            Err(refuse(Code::Refused, refused.join("; "), None))
        }
    }

    fn set_pin(&mut self, chat: String, on: bool) -> Result<(), Refusal> {
        if ChatKey::parse(&chat).is_none() {
            return Err(refuse(
                Code::BadRequest,
                "that is not a chat id".into(),
                Some(&chat),
            ));
        }
        let changed = if on {
            self.pins.insert(chat.clone())
        } else {
            self.pins.remove(&chat)
        };
        match &self.pins_path {
            Some(path) if changed => direct::save_pins(path, &self.pins).map_err(|e| {
                refuse(
                    Code::ActionFailed,
                    format!("could not save pins: {e}"),
                    Some(&chat),
                )
            }),
            _ => Ok(()),
        }
    }

    /// Starts every stopped connector again; a running one reconnects by itself.
    fn reconnect(&mut self, out: &mut Vec<ServerMsg>) -> Result<(), Refusal> {
        self.held.clear();
        let mut started = false;
        let mut refused = Vec::new();
        let mut events = Vec::new();
        for (p, d) in &mut self.connectors.list {
            match d.reconnect() {
                Ok(evs) => {
                    started = true;
                    events.extend(evs.into_iter().map(|(at, ev)| (*p, at, ev)));
                }
                Err(e) => refused.push(e),
            }
        }
        self.apply(events, out);
        if started {
            Ok(())
        } else {
            Err(refuse(Code::Refused, refused.join("; "), None))
        }
    }

    /// Runs `<connector> <args>` (sign-in, or the encrypted-chat setup) in a background
    /// thread with the connector stopped, so the session lock is free and the WebSocket loop
    /// is not blocked; `poll_login` restarts the connector when it ends.
    fn start_account_command(
        &mut self,
        args: &'static [&'static str],
        waiting: &str,
        out: &mut Vec<ServerMsg>,
    ) -> Result<(), Refusal> {
        let what = if args.first() == Some(&"login") {
            "sign-in"
        } else {
            "the setup"
        };
        if self.login_rx.is_some() {
            return Err(refuse(
                Code::Refused,
                "sign-in or setup is already running".into(),
                None,
            ));
        }
        let Some(d) = self.connectors.get_mut(Platform::Messenger) else {
            return Err(refuse(Code::Refused, NO_CONNECTOR.into(), None));
        };
        let Some(program) = d.program().map(str::to_owned) else {
            return Err(refuse(
                Code::Refused,
                format!("cannot run {what} for this connector"),
                None,
            ));
        };
        d.stop();
        self.held.insert(Platform::Messenger);
        self.set_link(
            Platform::Messenger,
            Link {
                conn: Conn::Connecting,
                code: None,
                text: Some(waiting.into()),
            },
            out,
        );

        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut child = match Command::new(&program)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(LoginEvent::Done(Err(format!(
                        "could not start {what}: {e}"
                    ))));
                    return;
                }
            };
            let mut last_line: Option<String> = None;
            if let Some(stderr) = child.stderr.take() {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        last_line = Some(trimmed.to_owned());
                        let _ = tx.send(LoginEvent::Progress(trimmed.to_owned()));
                    }
                }
            }
            let outcome = match child.wait() {
                Ok(status) if status.success() => Ok(()),
                Ok(_) => Err(last_line.unwrap_or_else(|| format!("{what} did not complete"))),
                Err(e) => Err(format!("{what} failed: {e}")),
            };
            let _ = tx.send(LoginEvent::Done(outcome));
        });
        self.login_rx = Some(rx);
        Ok(())
    }

    /// Stops the connector and runs its `logout`, which removes the encrypted-chat device
    /// first. When that fails the connector starts again with the chats kept, and the error
    /// is shown; otherwise the cached chats are cleared and the account is signed out.
    fn logout(&mut self, out: &mut Vec<ServerMsg>) -> Result<(), Refusal> {
        if self.login_rx.is_some() {
            return Err(refuse(
                Code::Refused,
                "cannot sign out while sign-in is open".into(),
                None,
            ));
        }
        let Some(d) = self.connectors.get_mut(Platform::Messenger) else {
            return Err(refuse(Code::Refused, NO_CONNECTOR.into(), None));
        };
        let program = d.program().map(str::to_owned);
        if let Some(program) = program {
            d.stop();
            let failed = match Command::new(&program).arg("logout").output() {
                Ok(o) if o.status.success() => None,
                Ok(o) => Some(
                    String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .map(str::trim)
                        .rfind(|l| !l.is_empty())
                        .map_or_else(|| "sign-out did not complete".to_owned(), str::to_owned),
                ),
                Err(e) => Some(format!("sign-out failed: {e}")),
            };
            if let Some(why) = failed {
                let _ = self.reconnect(out);
                return Err(refuse(Code::ActionFailed, why, None));
            }
        }
        if let Some(d) = self.connectors.get_mut(Platform::Messenger) {
            d.reset_for_logout();
        }
        self.open = None;
        self.typing.clear();
        self.sent_chats.clear();
        self.held.insert(Platform::Messenger);
        self.set_link(
            Platform::Messenger,
            Link::down(Conn::SignedOut, Code::SignedOut, "Signed out".into()),
            out,
        );
        out.push(self.snapshot());
        Ok(())
    }

    // --- events ---

    fn apply(&mut self, events: Vec<(Platform, Instant, AppEvent)>, out: &mut Vec<ServerMsg>) {
        let mut open_changed = false;
        for (p, _, ev) in events {
            let rid = |c: &ConversationId| ChatKey::new(p, c.clone()).to_room_id();
            match ev {
                AppEvent::ConnectionChanged(s) => self.on_status(p, &s, out),
                AppEvent::ConversationsLoaded | AppEvent::ConversationUpdated(_) => {}
                AppEvent::MessageReceived(c) | AppEvent::MessageSent(SendResult::Confirmed(c)) => {
                    open_changed |= self.open.as_deref() == Some(rid(&c).as_str());
                }
                AppEvent::MessageSent(SendResult::Failed {
                    conversation,
                    error: why,
                }) => {
                    let chat = rid(&conversation);
                    open_changed |= self.open.as_deref() == Some(chat.as_str());
                    out.push(error(Code::SendFailed, why, Some(&chat)));
                }
                AppEvent::Incoming(c, id) => {
                    if let Some(message) = self.arrived(p, &c, &id) {
                        out.push(ServerMsg::Incoming {
                            chat: rid(&c),
                            message,
                        });
                    }
                }
                AppEvent::Restarting(_) => {
                    if !self.held.contains(&p) {
                        self.set_link(p, Link::plain(Conn::Reconnecting), out);
                    }
                }
                AppEvent::ActionFailed { error: why, .. } => {
                    out.push(error(Code::ActionFailed, why, None));
                }
                AppEvent::Error(e @ AppError::ConnectorExited) => {
                    if !self.held.contains(&p) {
                        let text = direct_error_text(p, &e);
                        self.set_link(p, Link::down(Conn::Offline, Code::Offline, text), out);
                    }
                }
                AppEvent::Error(e) => {
                    let running = self.connectors.get(p).is_some_and(|d| d.running());
                    let code = if running {
                        Code::ActionFailed
                    } else {
                        Code::Offline
                    };
                    out.push(error(code, direct_error_text(p, &e), None));
                }
            }
        }
        if open_changed {
            if let Some(open) = self.open.clone() {
                out.extend(self.messages(&open));
            }
        }
        for (_, d) in &mut self.connectors.list {
            d.projected();
        }
        if let Some(open) = &self.open {
            if let Some((d, id)) = self.connectors.route(open) {
                d.switch_shown(&id);
            }
        }
    }

    fn on_status(&mut self, p: Platform, s: &ConnectionStatus, out: &mut Vec<ServerMsg>) {
        let link = match s {
            ConnectionStatus::Connected => {
                self.held.remove(&p);
                Link {
                    conn: Conn::Connected,
                    code: None,
                    text: self.connectors.get_mut(p).and_then(|d| d.notice.clone()),
                }
            }
            ConnectionStatus::Connecting => Link::plain(Conn::Connecting),
            ConnectionStatus::Reconnecting { detail, .. } => Link {
                conn: Conn::Reconnecting,
                code: None,
                text: detail.clone(),
            },
            ConnectionStatus::Disconnected => {
                Link::down(Conn::Offline, Code::Offline, connection_text(p, s))
            }
            ConnectionStatus::AuthExpired => {
                self.held.insert(p);
                Link::down(Conn::SignedOut, Code::SignedOut, connection_text(p, s))
            }
            ConnectionStatus::Failed(why) if why.starts_with(LOCK_PREFIX) => {
                self.held.insert(p);
                Link::down(Conn::Offline, Code::SessionInUse, why.clone())
            }
            ConnectionStatus::Failed(why) => Link::down(Conn::Offline, Code::Offline, why.clone()),
        };
        self.set_link(p, link, out);
    }

    /// Records `p`'s link and sends the overall status when that changed.
    fn set_link(&mut self, p: Platform, link: Link, out: &mut Vec<ServerMsg>) {
        self.links.insert(p, link);
        let now = self.overall();
        if now != self.shown {
            out.push(now.to_msg());
            self.shown = now;
        }
    }

    /// The worst connector's link (the first, of equals); no connector is offline.
    fn overall(&self) -> Link {
        self.connectors
            .list
            .iter()
            .filter_map(|(p, _)| self.links.get(p))
            .min_by_key(|l| l.rank())
            .cloned()
            .unwrap_or_else(|| Link::plain(Conn::Offline))
    }

    // --- projection ---

    /// Every chat, pinned first, then the most recent.
    fn chats(&self) -> Vec<Chat> {
        let mut chats: Vec<Chat> = self
            .connectors
            .list
            .iter()
            .flat_map(|(p, d)| {
                d.store
                    .conversation_list()
                    .into_iter()
                    .map(|c| self.chat(*p, c))
            })
            .collect();
        chats.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.last_activity_ms.cmp(&a.last_activity_ms))
                .then_with(|| a.id.cmp(&b.id))
        });
        chats
    }

    fn chat(&self, p: Platform, c: &Conversation) -> Chat {
        let id = ChatKey::new(p, c.id.clone()).to_room_id();
        Chat {
            pinned: self.pins.contains(&id),
            id,
            title: c.title.clone(),
            is_group: c.participants.len() > 2,
            participants: c
                .participants
                .iter()
                .map(|x| Person {
                    id: x.id.clone(),
                    name: x.display_name.clone(),
                })
                .collect(),
            last_activity_ms: c.last_activity_ms,
            unread: c.unread_count,
            muted_until_ms: c.muted_until_ms,
            e2ee: c.end_to_end_encrypted,
            // As the core decides: text only where the connector allows it.
            can_send: c.capabilities.send_text,
        }
    }

    /// Upserts for chats that changed since last sent, removals for those gone.
    fn diff_chats(&mut self, out: &mut Vec<ServerMsg>) {
        let now = self.chats();
        let ids: HashSet<String> = now.iter().map(|c| c.id.clone()).collect();
        for c in now {
            if self.sent_chats.get(&c.id) != Some(&c) {
                self.sent_chats.insert(c.id.clone(), c.clone());
                out.push(ServerMsg::Chat { chat: c });
            }
        }
        let mut gone: Vec<String> = self
            .sent_chats
            .keys()
            .filter(|id| !ids.contains(*id))
            .cloned()
            .collect();
        gone.sort();
        for chat in gone {
            self.sent_chats.remove(&chat);
            out.push(ServerMsg::ChatRemoved { chat });
        }
    }

    /// `chat`'s loaded messages; none for a chat no connector owns.
    fn messages(&self, chat: &str) -> Option<ServerMsg> {
        let (d, id) = self.connectors.route_ref(chat)?;
        Some(ServerMsg::Messages {
            chat: chat.into(),
            messages: d
                .store
                .messages(&id)
                .iter()
                .map(|m| to_msg(d, &id, m))
                .collect(),
            reached_start: d.store.reached_start(&id),
        })
    }

    /// The message that just arrived, as stored (not the chat's newest: a late message is
    /// older than ones already shown). None when the store no longer holds it.
    fn arrived(&self, p: Platform, chat: &ConversationId, id: &MessageId) -> Option<Msg> {
        let d = self.connectors.get(p)?;
        let m = d
            .store
            .messages(chat)
            .iter()
            .rev()
            .find(|m| &m.id == id && !m.from_me)?;
        Some(to_msg(d, chat, m))
    }

    /// Sends who is typing in the open chat when that changed.
    fn typing_check(&mut self, out: &mut Vec<ServerMsg>) {
        let Some(open) = self.open.clone() else {
            return;
        };
        let names = self
            .connectors
            .route_ref(&open)
            .map(|(d, id)| d.store.typing(&id, Instant::now()))
            .unwrap_or_default();
        if names != self.typing {
            self.typing = names.clone();
            out.push(ServerMsg::Typing { chat: open, names });
        }
    }
}

/// A core message on the wire. Media's text is its file name; what cannot be shown is
/// `[kind]`.
fn to_msg(d: &Direct, id: &ConversationId, m: &Message) -> Msg {
    let media = |kind, x: &crate::aio_core::Media| (kind, x.name.clone(), Some(x.name.clone()));
    let (kind, text, name) = match &m.content {
        MessageContent::Text(t) => (Kind::Text, t.clone(), None),
        MessageContent::Image(x) => media(Kind::Image, x),
        MessageContent::File(x) => media(Kind::File, x),
        MessageContent::Video(x) => media(Kind::Video, x),
        MessageContent::Audio(x) => media(Kind::Audio, x),
        MessageContent::Unsupported(k) => (Kind::Unsupported, format!("[{k}]"), None),
    };
    let (delivery, error) = match &m.delivery {
        Delivery::Pending(_) => (wire::Delivery::Sending, None),
        Delivery::Sent => (wire::Delivery::Sent, None),
        Delivery::Failed(e) => (wire::Delivery::Failed, Some(e.clone())),
    };
    let me = d.account().map(|a| a.0.as_str());
    Msg {
        id: m.id.0.clone(),
        sender_id: if m.from_me {
            ME.into()
        } else {
            m.sender.id.clone()
        },
        sender_name: m.sender.display_name.clone(),
        from_me: m.from_me,
        ts_ms: m.timestamp_ms,
        kind,
        text,
        name,
        delivery,
        error,
        reply_to: m.reply_to.as_ref().map(|r| r.0.clone()),
        edited: m.edited,
        // By person id, this account's own as `self_id`.
        reactions: m
            .reactions
            .iter()
            .map(|(who, emoji)| Reaction {
                who: if Some(who.as_str()) == me {
                    ME.into()
                } else {
                    who.clone()
                },
                emoji: emoji.clone(),
            })
            .collect(),
        seen_by: if m.from_me && m.delivery == Delivery::Sent {
            d.store.seen_by(id, m.timestamp_ms)
        } else {
            Vec::new()
        },
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::direct::Direct;
    use crate::platform::Platform;
    use crate::testkit::{command_loop, commands, script, silent, temp};
    use crate::web::wire::{Code, Conn, Delivery, Kind, Msg};
    use std::path::Path;
    use std::time::{Duration, Instant};

    const CAPS: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":true}"#;
    const LOCK: &str = "another discreet-messenger is using this Messenger session";

    /// Two chats: "1" with Lan, and the group "2". Opening "1" loads Lan's "chào" and my
    /// "của tôi", and shows Lan typing. A send whose text holds "fail" fails; others are
    /// confirmed.
    fn rich(log: &Path) -> Direct {
        let cases = r#"*'"cmd":"load_history"'*'"conversation":"1"'*)
  echo '{"v":1,"event":"history","conversation":"1","reached_start":false,"messages":[{"id":"mid.1","conversation":"1","sender":{"id":"7","name":"Lan"},"ts_ms":5,"content":{"type":"text","text":"chào"}},{"id":"mid.2","conversation":"1","sender":{"id":"100","name":"Me"},"from_me":true,"ts_ms":6,"content":{"type":"text","text":"của tôi"}},{"id":"mid.3","conversation":"1","sender":{"id":"7","name":"Lan"},"ts_ms":7,"content":{"type":"image","name":"a.png","mime":"image/png"}},{"id":"mid.4","conversation":"1","sender":{"id":"7","name":"Lan"},"ts_ms":8,"content":{"type":"unsupported","kind":"sticker"}}]}'
  echo '{"v":1,"event":"read_by","conversation":"1","reader":"7","up_to_ms":6}'
  echo '{"v":1,"event":"reaction","conversation":"1","message":"mid.1","actor":"a-messenger","emoji":"👍"}'
  echo '{"v":1,"event":"typing","conversation":"1","sender":"7","typing":true}' ;;
*'"cmd":"send"'*fail*)
  local=$(printf '%s' "$line" | sed -n 's/.*"local":\([0-9]*\).*/\1/p')
  echo "{\"v\":1,\"event\":\"send_failed\",\"conversation\":\"1\",\"local\":$local,\"error\":\"rate limited\"}" ;;
*'"cmd":"send"'*)
  local=$(printf '%s' "$line" | sed -n 's/.*"local":\([0-9]*\).*/\1/p')
  echo "{\"v\":1,\"event\":\"send_confirmed\",\"conversation\":\"1\",\"local\":$local,\"id\":\"srv.$local\",\"ts_ms\":50}" ;;"#;
        let body = format!(
            r#"echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","participants":[{{"id":"7","name":"Lan"}},{{"id":"100","name":"Me"}}],"last_activity_ms":10,"capabilities":{CAPS}}},{{"id":"2","title":"Nhóm","participants":[{{"id":"7","name":"Lan"}},{{"id":"8","name":"Minh"}},{{"id":"100","name":"Me"}}],"last_activity_ms":20,"unread":3,"capabilities":{CAPS}}}]}}'
{}"#,
            command_loop(log, cases)
        );
        script(Platform::Messenger, &body)
    }

    fn bridge(d: Direct, pins: Option<PathBuf>) -> Bridge {
        Bridge::with_pins_path(
            Connectors {
                list: vec![(Platform::Messenger, d)],
            },
            pins,
        )
    }

    /// Polls until a message `done` accepts arrives; returns all that came.
    fn pump(b: &mut Bridge, what: &str, done: impl Fn(&ServerMsg) -> bool) -> Vec<ServerMsg> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        loop {
            let got = b.poll();
            let hit = got.iter().any(&done);
            seen.extend(got);
            if hit {
                return seen;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_log(log: &Path, cmd: &str, n: usize) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let got = commands(log, cmd);
            if got.len() >= n {
                return got;
            }
            assert!(
                Instant::now() < deadline,
                "{cmd} never reached the connector"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn messages_of<'a>(msgs: &'a [ServerMsg], chat: &str) -> Option<&'a Vec<Msg>> {
        msgs.iter().rev().find_map(|m| match m {
            ServerMsg::Messages {
                chat: c, messages, ..
            } if c == chat => Some(messages),
            _ => None,
        })
    }

    fn is_chat(m: &ServerMsg, id: &str) -> bool {
        matches!(m, ServerMsg::Chat { chat } if chat.id == id)
    }

    /// A bridge on the rich fake, chat "1" open with its history loaded.
    fn ready(tag: &str) -> (Bridge, PathBuf) {
        let log = temp(&format!("web-{tag}"));
        let mut b = bridge(rich(&log), None);
        pump(&mut b, "the chat list", |m| is_chat(m, "messenger:1"));
        let mut got = b.handle(ClientMsg::Open {
            chat: "messenger:1".into(),
        });
        if !messages_of(&got, "messenger:1").is_some_and(|m| m.len() >= 4) {
            got = pump(
                &mut b,
                "the history",
                |m| matches!(m, ServerMsg::Messages { messages, .. } if messages.len() >= 4),
            );
        }
        assert!(messages_of(&got, "messenger:1").is_some());
        (b, log)
    }

    fn refusal(msgs: &[ServerMsg]) -> Option<(Code, String, Option<String>)> {
        msgs.iter().find_map(|m| match m {
            ServerMsg::Error {
                code, text, chat, ..
            } => Some((*code, text.clone(), chat.clone())),
            _ => None,
        })
    }

    fn status(m: &ServerMsg) -> Option<(Conn, Option<Code>, Option<String>)> {
        match m {
            ServerMsg::Status {
                connection,
                code,
                text,
            } => Some((*connection, *code, text.clone())),
            _ => None,
        }
    }

    #[test]
    fn can_send_follows_capabilities() {
        use crate::aio_core::{AccountId, Capabilities, Conversation, ConversationId};
        let log = temp("web-can-send");
        let b = bridge(rich(&log), None);
        let conv = |encrypted: bool, send_text: bool| Conversation {
            id: ConversationId("9".into()),
            account_id: AccountId("100".into()),
            platform: Platform::Messenger,
            title: "Lan".into(),
            participants: vec![],
            last_activity_ms: 1,
            unread_count: 0,
            unread_known: false,
            end_to_end_encrypted: encrypted,
            muted_until_ms: 0,
            capabilities: Capabilities {
                send_text,
                ..Capabilities::FULL
            },
        };
        let sendable = b.chat(Platform::Messenger, &conv(true, true));
        assert!(sendable.e2ee && sendable.can_send);
        assert!(!b.chat(Platform::Messenger, &conv(true, false)).can_send);
        assert!(!b.chat(Platform::Messenger, &conv(false, false)).can_send);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn snapshot_lists_chats_with_pins() {
        let log = temp("web-snap");
        let pins = temp("web-snap-pins");
        let mut b = bridge(rich(&log), Some(pins.clone()));
        pump(&mut b, "the chat list", |m| is_chat(m, "messenger:1"));
        b.handle(ClientMsg::Pin {
            chat: "messenger:1".into(),
        });
        let ServerMsg::Snapshot {
            self_id,
            chats,
            pins: pinned,
            connection,
            has_more_chats,
        } = b.snapshot()
        else {
            panic!("not a snapshot");
        };
        assert_eq!(self_id, crate::view::ME);
        assert_eq!(pinned, ["messenger:1"]);
        assert_eq!(connection, Conn::Connected);
        assert!(has_more_chats);
        let ids: Vec<&str> = chats.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["messenger:1", "messenger:2"], "pinned first");
        let lan = &chats[0];
        assert!(lan.pinned);
        assert_eq!(lan.title, "Lan");
        assert!(!lan.is_group);
        assert!(lan.can_send);
        assert_eq!(lan.participants[0].name, "Lan");
        let group = &chats[1];
        assert!(group.is_group);
        assert!(!group.pinned);
        assert_eq!(group.unread, 3);
        drop(b);
        let _ = (std::fs::remove_file(log), std::fs::remove_file(pins));
    }

    #[test]
    fn opening_a_chat_maps_its_messages() {
        let (mut b, log) = ready("open-map");
        let got = b.handle(ClientMsg::Open {
            chat: "messenger:1".into(),
        });
        let msgs = messages_of(&got, "messenger:1").unwrap();
        let by = |id: &str| msgs.iter().find(|m| m.id == id).unwrap();
        let lan = by("mid.1");
        assert_eq!(
            (lan.kind, lan.text.as_str(), lan.sender_name.as_str()),
            (Kind::Text, "chào", "Lan")
        );
        assert!(!lan.from_me);
        assert!(lan.seen_by.is_empty());
        assert_eq!(lan.reactions.len(), 1, "my own reaction");
        assert_eq!(lan.reactions[0].who, crate::view::ME);
        assert_eq!(lan.reactions[0].emoji, "👍");
        let mine = by("mid.2");
        assert!(mine.from_me);
        assert_eq!(mine.sender_id, crate::view::ME);
        assert_eq!(mine.delivery, Delivery::Sent);
        assert_eq!(mine.seen_by, ["Lan"]);
        let img = by("mid.3");
        assert_eq!(img.kind, Kind::Image);
        assert_eq!(img.text, "a.png");
        assert_eq!(img.name.as_deref(), Some("a.png"));
        let st = by("mid.4");
        assert_eq!(st.kind, Kind::Unsupported);
        assert_eq!(st.text, "[sticker]");
        assert!(got.iter().any(|m| matches!(m,
            ServerMsg::Typing { chat, names } if chat == "messenger:1" && names == &["Lan"])));
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_open() {
        let (b, log) = ready("cmd-open");
        let l = wait_log(&log, "load_history", 1);
        assert!(l[0].contains(r#""conversation":"1""#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_send() {
        let (mut b, log) = ready("cmd-send");
        let got = b.handle(ClientMsg::Send {
            chat: "messenger:1".into(),
            local: "c1".into(),
            text: "xin chào".into(),
            reply_to: Some("mid.1".into()),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "send", 1);
        assert!(l[0].contains(r#""conversation":"1""#), "{}", l[0]);
        assert!(l[0].contains("xin chào"), "{}", l[0]);
        assert!(l[0].contains(r#""reply_to":"mid.1""#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_retry() {
        let (mut b, log) = ready("cmd-retry");
        b.handle(ClientMsg::Send {
            chat: "messenger:1".into(),
            local: "c1".into(),
            text: "please fail".into(),
            reply_to: None,
        });
        let got = pump(&mut b, "the failure", |m| {
            matches!(m, ServerMsg::Messages { messages, .. }
                if messages.iter().any(|x| x.delivery == Delivery::Failed))
        });
        let (code, text, chat) = refusal(&got).expect("a send_failed error");
        assert_eq!(code, Code::SendFailed);
        assert_eq!(text, "rate limited");
        assert_eq!(chat.as_deref(), Some("messenger:1"));
        let failed = messages_of(&got, "messenger:1")
            .unwrap()
            .iter()
            .find(|m| m.delivery == Delivery::Failed)
            .unwrap()
            .clone();
        assert_eq!(failed.error.as_deref(), Some("rate limited"));
        let got = b.handle(ClientMsg::Retry {
            chat: "messenger:1".into(),
            message: failed.id,
        });
        assert_eq!(refusal(&got), None);
        assert_eq!(wait_log(&log, "send", 2).len(), 2);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_react() {
        let (mut b, log) = ready("cmd-react");
        let got = b.handle(ClientMsg::React {
            chat: "messenger:1".into(),
            message: "mid.1".into(),
            emoji: "👍".into(),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "react", 1);
        assert!(l[0].contains(r#""message":"mid.1""#), "{}", l[0]);
        assert!(l[0].contains("👍"), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_edit() {
        let (mut b, log) = ready("cmd-edit");
        let got = b.handle(ClientMsg::Edit {
            chat: "messenger:1".into(),
            message: "mid.2".into(),
            text: "sửa".into(),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "edit", 1);
        assert!(l[0].contains(r#""message":"mid.2""#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_unsend() {
        let (mut b, log) = ready("cmd-unsend");
        let got = b.handle(ClientMsg::Unsend {
            chat: "messenger:1".into(),
            message: "mid.2".into(),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "unsend", 1);
        assert!(l[0].contains(r#""message":"mid.2""#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_delete_for_me() {
        let (mut b, log) = ready("cmd-delete");
        let got = b.handle(ClientMsg::DeleteForMe {
            chat: "messenger:1".into(),
            message: "mid.1".into(),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "delete_for_me", 1);
        assert!(l[0].contains(r#""message":"mid.1""#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_mute() {
        let (mut b, log) = ready("cmd-mute");
        let got = b.handle(ClientMsg::Mute {
            chat: "messenger:1".into(),
            until_ms: -1,
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "mute", 1);
        assert!(l[0].contains(r#""until_ms":-1"#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_mark_read() {
        let (mut b, log) = ready("cmd-read");
        let got = b.handle(ClientMsg::MarkRead {
            chat: "messenger:1".into(),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "mark_read", 1);
        assert!(l[0].contains(r#""up_to_ms":8"#), "{}", l[0]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn typing_reaches_a_connector_that_lists_it() {
        let log = temp("web-typing");
        let body = format!(
            r#"echo '{{"v":1,"event":"hello","platform":"messenger","account":"a-messenger","commands":["typing","shutdown"]}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","last_activity_ms":10,"capabilities":{CAPS}}}]}}'
{}"#,
            command_loop(&log, "")
        );
        let mut b = bridge(script(Platform::Messenger, &body), None);
        pump(&mut b, "the chat list", |m| is_chat(m, "messenger:1"));
        for typing in [true, false] {
            let got = b.handle(ClientMsg::Typing {
                chat: "messenger:1".into(),
                typing,
            });
            assert_eq!(refusal(&got), None);
        }
        let l = wait_log(&log, "typing", 2);
        assert!(l[0].contains(r#""typing":true"#), "{}", l[0]);
        assert!(l[1].contains(r#""typing":false"#), "{}", l[1]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_load_older() {
        let (mut b, log) = ready("cmd-older");
        let got = b.handle(ClientMsg::LoadOlder {
            chat: "messenger:1".into(),
        });
        assert_eq!(refusal(&got), None);
        let l = wait_log(&log, "load_history", 2);
        assert!(l[1].contains(r#""before_ms":5"#), "{}", l[1]);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_command_reaches_the_connector_load_more_chats() {
        let (mut b, log) = ready("cmd-more");
        let got = b.handle(ClientMsg::LoadMoreChats);
        assert_eq!(refusal(&got), None);
        wait_log(&log, "load_more_conversations", 1);
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn send_shows_pending_then_sent() {
        let (mut b, log) = ready("pending");
        let got = b.handle(ClientMsg::Send {
            chat: "messenger:1".into(),
            local: "c1".into(),
            text: "đi ăn không".into(),
            reply_to: None,
        });
        let now = messages_of(&got, "messenger:1").expect("messages at once");
        let mine = now.iter().find(|m| m.text == "đi ăn không").unwrap();
        assert_eq!(mine.delivery, Delivery::Sending);
        assert!(mine.from_me);
        let got = pump(&mut b, "the confirmation", |m| {
            matches!(m, ServerMsg::Messages { messages, .. }
                if messages.iter().any(|x| x.text == "đi ăn không" && x.delivery == Delivery::Sent))
        });
        let sent = messages_of(&got, "messenger:1").unwrap();
        assert_eq!(
            sent.iter().filter(|m| m.text == "đi ăn không").count(),
            1,
            "the pending copy is replaced"
        );
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn a_refusal_is_an_error_with_code_refused_and_the_core_text() {
        let (mut b, log) = ready("refused");
        let got = b.handle(ClientMsg::Edit {
            chat: "messenger:1".into(),
            message: "mid.1".into(),
            text: "not mine".into(),
        });
        assert_eq!(
            refusal(&got),
            Some((
                Code::Refused,
                "only your own sent messages can be edited".into(),
                Some("messenger:1".into())
            ))
        );
        let got = b.handle(ClientMsg::React {
            chat: "messenger:1".into(),
            message: "mid.404".into(),
            emoji: "👍".into(),
        });
        assert_eq!(
            refusal(&got).map(|(c, t, _)| (c, t)),
            Some((
                Code::Refused,
                "that message is not loaded in this chat".into()
            ))
        );
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn a_chat_id_that_is_not_one_is_bad_request() {
        let mut b = bridge(silent(), None);
        let got = b.handle(ClientMsg::Open {
            chat: "nonsense".into(),
        });
        assert_eq!(refusal(&got).map(|(c, ..)| c), Some(Code::BadRequest));
        let got = b.handle(ClientMsg::Open {
            chat: "discord:1".into(),
        });
        assert_eq!(refusal(&got).map(|(c, ..)| c), Some(Code::Refused));
    }

    #[test]
    fn a_live_message_from_someone_else_is_incoming() {
        let log = temp("web-incoming");
        let body = format!(
            r#"echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"2","title":"Nhóm","participants":[{{"id":"8","name":"Minh"}}],"last_activity_ms":5,"capabilities":{CAPS}}}]}}'
echo '{{"v":1,"event":"received","message":{{"id":"mid.9","conversation":"2","sender":{{"id":"8","name":"Minh"}},"ts_ms":20,"content":{{"type":"text","text":"xin chào"}}}}}}'
{}"#,
            command_loop(&log, "")
        );
        let mut b = bridge(script(Platform::Messenger, &body), None);
        let got = pump(&mut b, "the incoming message", |m| {
            matches!(m, ServerMsg::Incoming { .. })
        });
        let (chat, msg) = got
            .iter()
            .find_map(|m| match m {
                ServerMsg::Incoming { chat, message } => Some((chat, message)),
                _ => None,
            })
            .unwrap();
        assert_eq!(chat, "messenger:2");
        assert_eq!(msg.text, "xin chào");
        assert_eq!(msg.sender_name, "Minh");
        assert!(
            messages_of(&got, "messenger:2").is_none(),
            "messages only for the open chat"
        );
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn each_incoming_frame_carries_the_message_that_arrived() {
        // A late message (older time) arriving after a newer one used to be reported as the
        // newer one again: the frame carried the chat's newest message from others.
        let log = temp("web-incoming-late");
        let body = format!(
            r#"echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"2","title":"Nhóm","participants":[{{"id":"8","name":"Minh"}}],"last_activity_ms":5,"capabilities":{CAPS}}}]}}'
echo '{{"v":1,"event":"received","message":{{"id":"mid.10","conversation":"2","sender":{{"id":"8","name":"Minh"}},"ts_ms":30,"content":{{"type":"text","text":"mới"}}}}}}'
echo '{{"v":1,"event":"received","message":{{"id":"mid.9","conversation":"2","sender":{{"id":"8","name":"Minh"}},"ts_ms":20,"content":{{"type":"text","text":"muộn"}}}}}}'
{}"#,
            command_loop(&log, "")
        );
        let mut b = bridge(script(Platform::Messenger, &body), None);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut incoming = Vec::new();
        while incoming.len() < 2 {
            for m in b.poll() {
                if let ServerMsg::Incoming { message, .. } = m {
                    incoming.push((message.id, message.text));
                }
            }
            assert!(
                Instant::now() < deadline,
                "two incoming frames: {incoming:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            incoming,
            vec![
                ("mid.10".to_string(), "mới".to_string()),
                ("mid.9".to_string(), "muộn".to_string())
            ]
        );
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    fn status_fake(log: &Path, events: &str) -> Direct {
        script(
            Platform::Messenger,
            &format!("{events}\n{}", command_loop(log, "")),
        )
    }

    #[test]
    fn lock_failure_maps_to_session_in_use() {
        let log = temp("web-lock");
        let d = status_fake(
            &log,
            &format!(r#"echo '{{"v":1,"event":"status","status":"failed","detail":"{LOCK}"}}'"#),
        );
        let mut b = bridge(d, None);
        let got = pump(&mut b, "the lock", |m| {
            status(m).is_some_and(|(_, c, _)| c.is_some())
        });
        let s = got.iter().filter_map(status).next_back().unwrap();
        assert_eq!(
            s,
            (Conn::Offline, Some(Code::SessionInUse), Some(LOCK.into()))
        );
        assert_eq!(status(&b.current_status()), Some(s));
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn connector_exit_after_lock_keeps_session_in_use() {
        let d = script(
            Platform::Messenger,
            &format!(
                r#"echo '{{"v":1,"event":"status","status":"failed","detail":"{LOCK}"}}'
exit 3"#
            ),
        );
        let mut b = bridge(d, None);
        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while b.connectors.list[0].1.running() {
            assert!(Instant::now() < deadline, "the connector never exited");
            got.extend(b.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
        got.extend(b.poll());
        let statuses: Vec<_> = got.iter().filter_map(status).collect();
        assert!(
            statuses
                .iter()
                .any(|(_, c, _)| *c == Some(Code::SessionInUse)),
            "{statuses:?}"
        );
        let after = statuses
            .iter()
            .skip_while(|(_, c, _)| *c != Some(Code::SessionInUse));
        for s in after {
            assert_eq!(s.1, Some(Code::SessionInUse), "{statuses:?}");
        }
        assert_eq!(
            status(&b.current_status()),
            Some((Conn::Offline, Some(Code::SessionInUse), Some(LOCK.into())))
        );
    }

    #[test]
    fn reconnect_clears_session_in_use() {
        let marker = temp("web-relock");
        let body = format!(
            r#"if [ -e '{m}' ]; then
  echo '{{"v":1,"event":"status","status":"connected"}}'
  sleep 30
else
  touch '{m}'
  echo '{{"v":1,"event":"status","status":"failed","detail":"{LOCK}"}}'
  exit 3
fi"#,
            m = marker.display()
        );
        let hello = r#"echo '{"v":1,"event":"hello","platform":"messenger","account":"a"}'"#;
        let d = Direct::start(
            Platform::Messenger,
            "sh",
            &["-c".into(), format!("{hello}\n{body}")],
        )
        .unwrap();
        let mut b = bridge(d, None);
        let deadline = Instant::now() + Duration::from_secs(5);
        while b.connectors.list[0].1.running()
            || status(&b.current_status()).map(|s| s.1) != Some(Some(Code::SessionInUse))
        {
            assert!(Instant::now() < deadline, "never locked out");
            b.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        let got = b.handle(ClientMsg::Reconnect);
        assert_eq!(refusal(&got), None);
        pump(&mut b, "connected", |m| {
            status(m).is_some_and(|s| s.0 == Conn::Connected)
        });
        assert_eq!(
            status(&b.current_status()),
            Some((Conn::Connected, None, None))
        );
        drop(b);
        let _ = std::fs::remove_file(marker);
    }

    #[test]
    fn auth_expired_maps_to_signed_out() {
        let log = temp("web-auth");
        let d = status_fake(
            &log,
            r#"echo '{"v":1,"event":"status","status":"auth_expired"}'"#,
        );
        let mut b = bridge(d, None);
        let got = pump(&mut b, "signed out", |m| {
            status(m).is_some_and(|(_, c, _)| c.is_some())
        });
        let (conn, code, _) = got.iter().filter_map(status).next_back().unwrap();
        assert_eq!((conn, code), (Conn::SignedOut, Some(Code::SignedOut)));
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    #[test]
    fn a_stopped_connector_is_offline() {
        let d = script(
            Platform::Messenger,
            r#"echo '{"v":1,"event":"status","status":"connected"}'
exit 0"#,
        );
        let mut b = bridge(d, None);
        let got = pump(&mut b, "offline", |m| {
            status(m).is_some_and(|(_, c, _)| c == Some(Code::Offline))
        });
        let (conn, ..) = got.iter().filter_map(status).next_back().unwrap();
        assert_eq!(conn, Conn::Offline);
    }

    #[test]
    fn pins_persist_through_save_pins() {
        let pins = temp("web-pins");
        let mut b = bridge(silent(), Some(pins.clone()));
        let got = b.handle(ClientMsg::Pin {
            chat: "messenger:1".into(),
        });
        assert_eq!(refusal(&got), None);
        assert_eq!(
            std::fs::read_to_string(&pins).unwrap(),
            r#"["messenger:1"]"#
        );
        drop(b);
        let b = bridge(silent(), Some(pins.clone()));
        let ServerMsg::Snapshot { pins: p, .. } = b.snapshot() else {
            panic!("not a snapshot");
        };
        assert_eq!(p, ["messenger:1"]);
        let mut b = b;
        b.handle(ClientMsg::Unpin {
            chat: "messenger:1".into(),
        });
        assert_eq!(std::fs::read_to_string(&pins).unwrap(), "[]");
        drop(b);
        let _ = std::fs::remove_file(pins);
    }

    #[test]
    fn bad_frame_is_bad_request() {
        let mut b = bridge(silent(), None);
        let got = b.handle_frame(r#"{"type":"send","chat":"messenger:1","text":"bí mật"}"#);
        let (code, text, _) = refusal(&got).expect("an error");
        assert_eq!(code, Code::BadRequest);
        assert!(!text.contains("bí mật"), "{text}");
        let got = b.handle_frame("{nope");
        assert_eq!(refusal(&got).map(|(c, ..)| c), Some(Code::BadRequest));
    }

    fn write_exec_script(tag: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = temp(tag);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        p
    }

    #[test]
    fn login_runs_connector_and_reconnects_on_success() {
        let marker = temp("web-login-marker");
        let _ = std::fs::remove_file(&marker);
        let prog = write_exec_script(
            "web-login",
            &format!(
                r#"if [ "$1" = "login" ]; then
  echo ok > '{}'
  exit 0
fi
if [ -f '{}' ]; then
  echo '{{"v":1,"event":"hello","platform":"messenger","account":"1"}}'
  echo '{{"v":1,"event":"status","status":"connected"}}'
else
  echo '{{"v":1,"event":"hello","platform":"messenger","account":"signed-out"}}'
  echo '{{"v":1,"event":"status","status":"auth_expired"}}'
fi
while IFS= read -r _; do :; done"#,
                marker.display(),
                marker.display()
            ),
        );
        let d =
            Direct::start(Platform::Messenger, prog.to_str().unwrap(), &["run".into()]).unwrap();
        let mut b = bridge(d, None);
        pump(&mut b, "initial signed out", |m| {
            status(m).is_some_and(|(c, ..)| c == Conn::SignedOut)
        });
        let got = b.handle(ClientMsg::Login);
        assert_eq!(refusal(&got), None);
        let after = pump(&mut b, "connected after login", |m| {
            status(m).is_some_and(|(c, ..)| c == Conn::Connected)
        });
        assert!(after
            .iter()
            .filter_map(status)
            .any(|(c, ..)| c == Conn::Connected));
        drop(b);
        let _ = std::fs::remove_file(marker);
        let _ = std::fs::remove_file(prog);
    }

    #[test]
    fn logout_clears_chats_and_marks_signed_out() {
        let log = temp("web-logout-log");
        let prog = write_exec_script(
            "web-logout",
            &format!(
                r#"if [ "$1" = "logout" ]; then
  echo logged_out > '{}'
  exit 0
fi
echo '{{"v":1,"event":"hello","platform":"messenger","account":"1"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","is_group":false,"last_activity_ms":5,"capabilities":{}}}]}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
while IFS= read -r _; do :; done"#,
                log.display(),
                crate::testkit::CAPS
            ),
        );
        let d =
            Direct::start(Platform::Messenger, prog.to_str().unwrap(), &["run".into()]).unwrap();
        let mut b = bridge(d, None);
        pump(&mut b, "chat listed", |m| {
            matches!(m, ServerMsg::Chat { .. })
        });
        let got = b.handle(ClientMsg::Logout);
        assert_eq!(refusal(&got), None);
        assert!(got
            .iter()
            .filter_map(status)
            .any(|(c, code, _)| c == Conn::SignedOut && code == Some(Code::SignedOut)));
        assert!(got
            .iter()
            .any(|m| matches!(m, ServerMsg::Snapshot { chats, .. } if chats.is_empty())));
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "logged_out");
        drop(b);
        let _ = std::fs::remove_file(log);
        let _ = std::fs::remove_file(prog);
    }

    #[test]
    fn a_failed_logout_is_shown_and_keeps_the_session() {
        let runs = temp("web-logout-fail-runs");
        let prog = write_exec_script(
            "web-logout-fail",
            &format!(
                r#"if [ "$1" = "logout" ]; then
  echo 'could not remove this app'"'"'s encrypted-chat device (offline); nothing was deleted.' >&2
  exit 1
fi
echo run >> '{}'
echo '{{"v":1,"event":"hello","platform":"messenger","account":"1"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","is_group":false,"last_activity_ms":5,"capabilities":{}}}]}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
while IFS= read -r _; do :; done"#,
                runs.display(),
                crate::testkit::CAPS
            ),
        );
        let d =
            Direct::start(Platform::Messenger, prog.to_str().unwrap(), &["run".into()]).unwrap();
        let mut b = bridge(d, None);
        pump(&mut b, "chat listed", |m| {
            matches!(m, ServerMsg::Chat { .. })
        });
        let got = b.handle(ClientMsg::Logout);
        let (code, text, _) = refusal(&got).expect("the failure is shown");
        assert_eq!(code, Code::ActionFailed);
        assert!(text.contains("nothing was deleted"), "{text}");
        assert!(!got
            .iter()
            .filter_map(status)
            .any(|(c, _, _)| c == Conn::SignedOut));
        assert!(!got
            .iter()
            .any(|m| matches!(m, ServerMsg::Snapshot { chats, .. } if chats.is_empty())));
        // The connector runs again and the chat is still there.
        pump(&mut b, "connected again", |m| {
            matches!(status(m), Some((Conn::Connected, _, _)))
        });
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 2);
        let snap = b.snapshot();
        assert!(
            matches!(&snap, ServerMsg::Snapshot { chats, .. } if !chats.is_empty()),
            "chats kept"
        );
        drop(b);
        let _ = std::fs::remove_file(runs);
        let _ = std::fs::remove_file(prog);
    }

    #[test]
    fn a_refused_send_names_its_local_id() {
        let (mut b, log) = ready("refused-send");
        let got = b.handle(ClientMsg::Send {
            chat: "messenger:1".into(),
            local: "web:7".into(),
            text: "   ".into(),
            reply_to: None,
        });
        let json: Vec<String> = got.iter().map(ServerMsg::to_json).collect();
        assert!(
            json.iter().any(|j| j.contains(r#""local":"web:7""#)),
            "{json:?}"
        );
        drop(b);
        let _ = std::fs::remove_file(log);
    }

    /// A connector on disk whose sign-in fails and whose session file is `session`.
    fn failing_login(tag: &str, session: &Path) -> (Bridge, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let runs = temp(&format!("web-{tag}-runs"));
        let program = temp(&format!("web-{tag}-connector"));
        std::fs::write(
            &program,
            format!(
                r#"#!/bin/sh
case "$1" in
path) echo '{session}' ;;
login) echo 'window closed' >&2; exit 1 ;;
logout) ;;
*) echo run >> '{runs}'
   echo '{{"v":1,"event":"hello","platform":"messenger","account":"a"}}'
   echo '{{"v":1,"event":"status","status":"connected"}}'
   while IFS= read -r line; do case "$line" in *'"cmd":"shutdown"'*) exit 0 ;; esac; done ;;
esac
"#,
                session = session.display(),
                runs = runs.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let d = Direct::start(Platform::Messenger, program.to_str().unwrap(), &[]).unwrap();
        let mut b = bridge(d, None);
        pump(&mut b, "the connection", |m| {
            matches!(status(m), Some((Conn::Connected, ..)))
        });
        (b, program, runs)
    }

    #[test]
    fn a_failed_sign_in_reconnects_when_the_session_is_still_there() {
        let session = temp("web-relogin-session");
        std::fs::write(&session, "[]").unwrap();
        let (mut b, program, runs) = failing_login("relogin", &session);
        b.handle(ClientMsg::Login);
        let got = pump(&mut b, "the reconnection", |m| {
            matches!(status(m), Some((Conn::Connected, ..)))
        });
        assert_eq!(refusal(&got).map(|r| r.1), Some("window closed".into()));
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 2);
        drop(b);
        for f in [session, program, runs] {
            let _ = std::fs::remove_file(f);
        }
    }

    #[test]
    fn a_failed_sign_in_with_no_session_stays_signed_out() {
        let session = temp("web-nologin-session");
        let (mut b, program, runs) = failing_login("nologin", &session);
        b.handle(ClientMsg::Login);
        pump(&mut b, "the failure", |m| {
            matches!(status(m), Some((Conn::SignedOut, ..)))
        });
        // Longer than the auto-restart wait: a stopped connector must stay stopped.
        let until = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < until {
            b.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
        drop(b);
        for f in [program, runs] {
            let _ = std::fs::remove_file(f);
        }
    }

    /// A connector on disk whose `setup-e2ee` succeeds or fails; it logs each run and setup.
    fn setup_connector(tag: &str, session: &Path, ok: bool) -> (Bridge, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let runs = temp(&format!("web-{tag}-runs"));
        let program = temp(&format!("web-{tag}-connector"));
        let setup = if ok {
            "echo 'registering' >&2; exit 0"
        } else {
            "echo 'registering' >&2; echo 'the server refused' >&2; exit 1"
        };
        std::fs::write(
            &program,
            format!(
                r#"#!/bin/sh
case "$1" in
path) echo '{session}' ;;
setup-e2ee) echo setup-e2ee >> '{runs}'; {setup} ;;
*) echo run >> '{runs}'
   echo '{{"v":1,"event":"hello","platform":"messenger","account":"a"}}'
   echo '{{"v":1,"event":"status","status":"connected"}}'
   while IFS= read -r line; do case "$line" in *'"cmd":"shutdown"'*) exit 0 ;; esac; done ;;
esac
"#,
                session = session.display(),
                runs = runs.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let d = Direct::start(Platform::Messenger, program.to_str().unwrap(), &[]).unwrap();
        let mut b = bridge(d, None);
        pump(&mut b, "the connection", |m| {
            matches!(status(m), Some((Conn::Connected, ..)))
        });
        (b, program, runs)
    }

    #[test]
    fn setup_encryption_stops_the_connector_runs_setup_and_restarts_it() {
        assert_eq!(
            ClientMsg::parse(r#"{"type":"setup_encryption"}"#).map(|m| m.kind()),
            Ok("setup_encryption")
        );
        for ok in [true, false] {
            let session = temp("web-setup-session");
            std::fs::write(&session, "[]").unwrap();
            let (mut b, program, runs) = setup_connector("setup", &session, ok);
            let got = b.handle(ClientMsg::SetupEncryption);
            assert_eq!(refusal(&got), None);
            assert!(got
                .iter()
                .filter_map(status)
                .any(|(c, _, text)| c == Conn::Connecting
                    && text.as_deref() == Some("Setting up encrypted chats")));
            let got = pump(&mut b, "the restart", |m| {
                matches!(status(m), Some((Conn::Connected, ..)))
            });
            let log = std::fs::read_to_string(&runs).unwrap();
            assert_eq!(
                log.lines().collect::<Vec<_>>(),
                ["run", "setup-e2ee", "run"],
                "ok {ok}"
            );
            if ok {
                assert_eq!(refusal(&got), None);
            } else {
                assert_eq!(
                    refusal(&got).map(|r| (r.0, r.1)),
                    Some((Code::ActionFailed, "the server refused".into()))
                );
            }
            drop(b);
            for f in [session, program, runs] {
                let _ = std::fs::remove_file(f);
            }
        }
    }
}
