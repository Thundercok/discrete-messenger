//! E2EE link events to the wire protocol: chat ids, own echoes, dedupe, the local message store
//! and the timers of disappearing messages.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use super::E2eeCmd;
use super::armadillo::{Content, Outgoing, Quote};
use super::msgstore::MsgStore;
use super::recv::{Inbound, Meta};
use super::socket::Jid;
use super::{elog, h8};
use crate::map::Directory;
use crate::wire::{WireCommand, WireContent, WireEvent, WireMedia, WireMessage, WireParticipant};

pub const NOT_PROVEN: &str = "this chat is not confirmed as encrypted yet: open it again in a moment, or reply in the Messenger app";
pub const CANT_QUOTE: &str = "that message can't be quoted from here: send without replying";
pub const ONLY_TEXT: &str = "only text can be sent to encrypted chats for now";
pub const LINK_DROPPED: &str = "encrypted chats disconnected before the server confirmed the message; it may still have been delivered";
pub const ONLY_OWN: &str = "only your own messages can be edited or unsent";
pub const NOT_STORED: &str = "that message is not stored here, so it can't be changed from here";
pub const NO_DELETE_FOR_ME: &str = "deleting for you only is not available in encrypted chats yet";
pub const NOT_CONFIRMED: &str = "Messenger did not confirm it in time; it may still apply";
pub const TOO_FAST_ACTION: &str = "too many changes at once: wait a few seconds, then try again";
/// When an action with no word from the link is given up.
/// The link reports every send by `SEND_TIMEOUT`; this only catches a lost report.
const ACTION_DEADLINE: Duration =
    Duration::from_secs(crate::e2ee::link::SEND_TIMEOUT.as_secs() + 5);

/// Locals of reactions, edits and unsends start here, far above the host's send locals.
const ACTION_LOCAL: u64 = 1 << 63;

/// Ids remembered to drop redeliveries; older ones are checked in the store.
const SEEN: usize = 5_000;
/// How many failed sends are kept in case the server confirms them late.
const FAILED_KEPT: usize = 32;

#[derive(Debug, Default)]
pub struct BridgeOut {
    pub events: Vec<WireEvent>,
    pub link: Vec<E2eeCmd>,
}

pub struct Bridge {
    me: String,
    store: MsgStore,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
    /// Disappearing messages on screen: when each goes, its chat and id.
    expiring: Vec<(Instant, String, String)>,
    /// Sends handed to the link and not yet confirmed or failed, by `local`.
    pending: HashMap<u64, Pending>,
    /// Sends reported failed that may still be confirmed late (the server took them).
    failed: VecDeque<(u64, Pending)>,
    /// When recent sends went out, for `engine::SEND_LIMITS`.
    recent_sends: VecDeque<Instant>,
    /// When recent reactions, edits and unsends went out: paced by the same limits.
    recent_actions: VecDeque<Instant>,
    /// Users whose devices were asked for this run.
    asked: HashSet<String>,
    /// Per chat, the time up to which read receipts went out this run.
    read_upto: HashMap<String, i64>,
    /// Reactions, edits and unsends handed to the link, by their local.
    actions: HashMap<u64, Action>,
    next_action: u64,
}

struct Pending {
    conversation: String,
    text: String,
    reply_to: Option<String>,
}

struct Action {
    conversation: String,
    message: String,
    kind: ActionKind,
    deadline: Instant,
}

enum ActionKind {
    React(String),
    Edit(String),
    Unsend,
}

impl ActionKind {
    fn name(&self) -> &'static str {
        match self {
            Self::React(_) => "react",
            Self::Edit(_) => "edit",
            Self::Unsend => "unsend",
        }
    }
}

fn action_failed(conversation: String, message: String, action: &str, error: &str) -> WireEvent {
    WireEvent::ActionFailed {
        conversation,
        message,
        action: action.into(),
        error: error.into(),
    }
}

fn is_group_jid(jid: &Jid) -> bool {
    !matches!(jid.server.as_str(), "msgr" | "s.whatsapp.net")
}

/// The thread a chat JID belongs to, if the directory has it.
fn known_conversation(jid: &Jid, dir: &Directory) -> Option<String> {
    let user = jid.user.as_str();
    if let Some((key, _)) = dir.peers.iter().find(|(_, p)| p.as_str() == user) {
        return Some(key.clone());
    }
    dir.threads.contains_key(user).then(|| user.to_owned())
}

/// The thread a chat JID belongs to, and whether it was just added to the directory.
pub fn conversation_for(jid: &Jid, dir: &mut Directory, ts_ms: i64) -> (String, bool) {
    if let Some(key) = known_conversation(jid, dir) {
        return (key, false);
    }
    let user = jid.user.as_str();
    let added = dir.ensure_e2ee_thread(user, is_group_jid(jid), ts_ms);
    (user.to_owned(), added)
}

/// The chat JID to send to for a thread.
pub fn jid_for(conversation: &str, dir: &Directory) -> Option<Jid> {
    let t = dir.threads.get(conversation)?;
    let jid = if t.is_group(dir) {
        format!("{conversation}@g.us")
    } else {
        let peer = dir
            .peers
            .get(conversation)
            .map_or(conversation, String::as_str);
        format!("{peer}@msgr")
    };
    jid.parse().ok()
}

fn wire_content(content: Content) -> Option<(WireContent, Option<String>)> {
    Some(match content {
        Content::Text { text, reply_to } => (WireContent::Text { text }, reply_to),
        Content::Media {
            kind,
            name,
            mime,
            reply_to,
            ..
        } => {
            let media = || WireMedia {
                name: name.clone().unwrap_or_else(|| kind.to_owned()),
                mime: mime
                    .clone()
                    .unwrap_or_else(|| "application/octet-stream".into()),
                size: None,
                remote_ref: None,
                path: None,
            };
            let c = match kind {
                "image" => WireContent::Image(media()),
                "video" => WireContent::Video(media()),
                "audio" => WireContent::Audio(media()),
                "file" => WireContent::File(media()),
                other => WireContent::Unsupported { kind: other.into() },
            };
            (c, reply_to)
        }
        Content::Other(_) => (
            WireContent::Unsupported {
                kind: "no_text".into(),
            },
            None,
        ),
        // Reactions, edits and unsends are not messages of their own.
        Content::Edit { .. } | Content::Revoke { .. } | Content::Reaction { .. } => return None,
    })
}

impl Bridge {
    pub fn new(me: String, store: MsgStore) -> Bridge {
        Bridge {
            me,
            store,
            seen: HashSet::new(),
            seen_order: VecDeque::new(),
            expiring: Vec::new(),
            pending: HashMap::new(),
            failed: VecDeque::new(),
            recent_sends: VecDeque::new(),
            recent_actions: VecDeque::new(),
            asked: HashSet::new(),
            read_upto: HashMap::new(),
            actions: HashMap::new(),
            next_action: 0,
        }
    }

    /// The link command for a text send, or why there is none.
    #[allow(clippy::too_many_arguments)]
    fn send_cmd(
        &mut self,
        conversation: &str,
        local: u64,
        content: WireContent,
        reply_to: Option<String>,
        dir: &Directory,
        note: Option<&'static str>,
        now: Instant,
    ) -> Result<E2eeCmd, String> {
        if let Some(why) = note {
            return Err(why.into());
        }
        if !dir.threads.contains_key(conversation) || !dir.e2ee_ready.contains(conversation) {
            return Err(NOT_PROVEN.into());
        }
        let WireContent::Text { text } = content else {
            return Err(ONLY_TEXT.into());
        };
        let chat = jid_for(conversation, dir).ok_or(NOT_PROVEN)?;
        if crate::engine::too_fast(&self.recent_sends, now) {
            return Err(crate::engine::SENDING_TOO_FAST.into());
        }
        let quote = match &reply_to {
            None => None,
            Some(id) => {
                let target = self.store.get(conversation, id).ok_or(CANT_QUOTE)?;
                Some(Quote {
                    id: id.clone(),
                    sender: format!("{}@msgr", target.sender.id),
                })
            }
        };
        crate::engine::note_send(&mut self.recent_sends, now);
        self.pending.insert(
            local,
            Pending {
                conversation: conversation.to_owned(),
                text: text.clone(),
                reply_to,
            },
        );
        Ok(E2eeCmd::Send {
            local,
            chat,
            out: Outgoing::Text {
                text,
                reply_to: quote,
            },
        })
    }

    /// A reaction, edit or unsend for the link, or why not. Edits and unsends only for our
    /// own stored messages; reactions to any stored one (its sender is quoted).
    fn action_cmd(
        &mut self,
        conversation: &str,
        message: &str,
        kind: ActionKind,
        dir: &Directory,
        note: Option<&'static str>,
        now: Instant,
    ) -> Result<E2eeCmd, &'static str> {
        if let Some(why) = note {
            return Err(why);
        }
        if !dir.threads.contains_key(conversation) || !dir.e2ee_ready.contains(conversation) {
            return Err(NOT_PROVEN);
        }
        let chat = jid_for(conversation, dir).ok_or(NOT_PROVEN)?;
        let target = self.store.get(conversation, message).ok_or(NOT_STORED)?;
        let out = match &kind {
            ActionKind::React(emoji) => Outgoing::Reaction {
                target: Quote {
                    id: message.to_owned(),
                    sender: format!("{}@msgr", target.sender.id),
                },
                emoji: emoji.clone(),
            },
            _ if !target.from_me => return Err(ONLY_OWN),
            ActionKind::Edit(text) => Outgoing::Edit {
                target: message.to_owned(),
                text: text.clone(),
            },
            ActionKind::Unsend => Outgoing::Revoke {
                target: message.to_owned(),
            },
        };
        if crate::engine::too_fast(&self.recent_actions, now) {
            return Err(TOO_FAST_ACTION);
        }
        crate::engine::note_send(&mut self.recent_actions, now);
        let local = ACTION_LOCAL + self.next_action;
        self.next_action += 1;
        self.actions.insert(
            local,
            Action {
                conversation: conversation.to_owned(),
                message: message.to_owned(),
                kind,
                deadline: now + ACTION_DEADLINE,
            },
        );
        Ok(E2eeCmd::Send { local, chat, out })
    }

    /// Our stored message `target`, changed by its own author (`meta`): edited text or
    /// unsent. `None` for a message not stored here or by someone else.
    fn change(
        &mut self,
        conversation: &str,
        target: &str,
        meta: &Meta,
        content: WireContent,
        edited: bool,
    ) -> Option<WireMessage> {
        let Some(mut m) = self.store.get(conversation, target) else {
            elog!(
                "an edit or unsend in chat {} names a message not stored here",
                h8(conversation)
            );
            return None;
        };
        let author = if meta.from_me {
            m.from_me
        } else {
            !m.from_me && m.sender.id == meta.sender.user.as_str()
        };
        if !author {
            elog!(
                "an edit or unsend in chat {} from someone other than the author was ignored",
                h8(conversation)
            );
            return None;
        }
        m.content = content;
        m.edited = edited;
        if let Err(e) = self.store.put(&m) {
            elog!(
                "a changed message in chat {} was not stored: {e}",
                h8(conversation)
            );
        }
        Some(m)
    }

    /// The server took a reaction, edit or unsend: it shows as done.
    fn settle(&mut self, a: Action) -> Option<WireEvent> {
        let (content, edited) = match a.kind {
            ActionKind::React(emoji) => {
                return Some(WireEvent::Reaction {
                    conversation: a.conversation,
                    message: a.message,
                    actor: self.me.clone(),
                    emoji,
                });
            }
            ActionKind::Edit(text) => (WireContent::Text { text }, true),
            ActionKind::Unsend => (
                WireContent::Unsupported {
                    kind: "unsent".into(),
                },
                false,
            ),
        };
        let mut m = self.store.get(&a.conversation, &a.message)?;
        m.content = content;
        m.edited = edited;
        if let Err(e) = self.store.put(&m) {
            elog!(
                "a changed message in chat {} was not stored: {e}",
                h8(&a.conversation)
            );
        }
        Some(WireEvent::Received { message: m })
    }

    /// Asks once per run for the devices of a 1:1 chat not yet proven encrypted.
    fn ask_devices(&mut self, conversation: &str, dir: &Directory, out: &mut BridgeOut) {
        if dir.e2ee_ready.contains(conversation) {
            return;
        }
        let Some(chat) = jid_for(conversation, dir) else {
            return;
        };
        let user = chat.user.to_string();
        if is_group_jid(&chat) {
            if self.asked.insert(format!("group {user}")) {
                out.link.push(E2eeCmd::Members { group: chat });
            }
        } else if self.asked.insert(user.clone()) {
            out.link.push(E2eeCmd::Devices { users: vec![user] });
        }
    }

    /// Every proven chat, as the host should now see it.
    fn proven_updates(dir: &Directory, out: &mut BridgeOut) {
        let mut keys: Vec<&String> = dir.e2ee_ready.iter().collect();
        keys.sort();
        for key in keys {
            if let Some(c) = dir.conversation(key) {
                out.events
                    .push(WireEvent::ConversationUpdated { conversation: c });
            }
        }
    }

    /// The link's status changed: `None` is up. Going down fails every unconfirmed send.
    pub fn on_note(&mut self, note: Option<&'static str>, dir: &mut Directory) -> BridgeOut {
        let mut out = BridgeOut::default();
        let up = note.is_none();
        if !up {
            let mut dropped: Vec<(u64, Pending)> = self.pending.drain().collect();
            dropped.sort_by_key(|d| d.0);
            for (local, p) in dropped {
                out.events.push(WireEvent::SendFailed {
                    conversation: p.conversation.clone(),
                    local,
                    error: LINK_DROPPED.into(),
                });
                self.keep_failed(local, p);
            }
            let mut actions: Vec<(u64, Action)> = self.actions.drain().collect();
            actions.sort_by_key(|a| a.0);
            for (_, a) in actions {
                let name = a.kind.name();
                out.events
                    .push(action_failed(a.conversation, a.message, name, LINK_DROPPED));
            }
        }
        if dir.e2ee_up != up {
            dir.e2ee_up = up;
            Self::proven_updates(dir, &mut out);
        }
        out
    }

    /// The server took message `id`, sent for `local`: confirmed, and kept as our own.
    pub fn on_sent(
        &mut self,
        local: u64,
        id: String,
        ts_ms: i64,
        dir: &mut Directory,
    ) -> BridgeOut {
        let mut out = BridgeOut::default();
        if let Some(a) = self.actions.remove(&local) {
            self.remember(&id);
            out.events.extend(self.settle(a));
            return out;
        }
        let late = || self.failed.iter().position(|f| f.0 == local);
        let p = match self.pending.remove(&local) {
            Some(p) => p,
            None => match late().and_then(|at| self.failed.remove(at)) {
                Some((_, p)) => p,
                None => return out,
            },
        };
        self.remember(&id);
        if let Some(t) = dir.threads.get_mut(&p.conversation) {
            t.last_activity_ms = t.last_activity_ms.max(ts_ms);
        }
        let msg = WireMessage {
            id: id.clone(),
            conversation: p.conversation.clone(),
            sender: WireParticipant {
                name: dir.names.get(&self.me).cloned(),
                id: self.me.clone(),
            },
            from_me: true,
            ts_ms,
            content: WireContent::Text { text: p.text },
            reply_to: p.reply_to,
            edited: false,
        };
        if let Err(e) = self.store.put(&msg) {
            elog!(
                "a sent message in chat {} was not stored: {e}",
                h8(&p.conversation)
            );
        }
        out.events.push(WireEvent::SendConfirmed {
            conversation: p.conversation,
            local,
            id,
            ts_ms,
        });
        out
    }

    pub fn on_send_failed(&mut self, local: u64, error: String) -> BridgeOut {
        let mut out = BridgeOut::default();
        if let Some(a) = self.actions.remove(&local) {
            let name = a.kind.name();
            out.events
                .push(action_failed(a.conversation, a.message, name, &error));
        }
        if let Some(p) = self.pending.remove(&local) {
            out.events.push(WireEvent::SendFailed {
                conversation: p.conversation.clone(),
                local,
                error,
            });
            self.keep_failed(local, p);
        }
        out
    }

    fn keep_failed(&mut self, local: u64, p: Pending) {
        if self.failed.len() == FAILED_KEPT {
            self.failed.pop_front();
        }
        self.failed.push_back((local, p));
    }

    /// The server lists `count` devices for `user`: any at all proves their chat encrypted.
    pub fn on_devices(&mut self, user: String, count: usize, dir: &mut Directory) -> BridgeOut {
        let mut out = BridgeOut::default();
        if count == 0 {
            return out;
        }
        let conversation = dir
            .peers
            .iter()
            .find(|(_, p)| **p == user)
            .map(|(k, _)| k.clone())
            .or_else(|| dir.threads.contains_key(&user).then(|| user.clone()));
        let Some(conversation) = conversation else {
            return out;
        };
        if dir.e2ee_ready.insert(conversation.clone())
            && let Some(c) = dir.conversation(&conversation)
        {
            out.events
                .push(WireEvent::ConversationUpdated { conversation: c });
        }
        out
    }

    fn remember(&mut self, id: &str) {
        if self.seen.insert(id.to_owned()) {
            self.seen_order.push_back(id.to_owned());
            if self.seen_order.len() > SEEN
                && let Some(old) = self.seen_order.pop_front()
            {
                self.seen.remove(&old);
            }
        }
    }

    fn wire(
        &self,
        meta: &Meta,
        conversation: String,
        content: WireContent,
        reply_to: Option<String>,
        dir: &Directory,
    ) -> WireMessage {
        let id = if meta.from_me {
            self.me.clone()
        } else {
            meta.sender.user.to_string()
        };
        WireMessage {
            id: meta.id.clone(),
            conversation,
            sender: WireParticipant {
                name: dir.names.get(&id).cloned(),
                id,
            },
            from_me: meta.from_me,
            ts_ms: meta.ts_ms,
            content,
            reply_to,
            edited: false,
        }
    }

    pub fn on_inbound(
        &mut self,
        ev: Inbound,
        dir: &mut Directory,
        now: Instant,
        wall_ms: i64,
    ) -> BridgeOut {
        let mut out = BridgeOut::default();
        let (meta, decoded) = match ev {
            Inbound::Message(m) => (m.meta, Some(m.decoded)),
            Inbound::Undecryptable(meta) => (meta, None),
            Inbound::KeyChanged(meta) => {
                let (conversation, _) = conversation_for(&meta.chat, dir, meta.ts_ms);
                let mut notice = meta.clone();
                notice.id = format!("{}~key", meta.id);
                let msg = self.wire(
                    &notice,
                    conversation,
                    WireContent::Unsupported {
                        kind: "key_changed".into(),
                    },
                    None,
                    dir,
                );
                out.events.push(WireEvent::Received { message: msg });
                return out;
            }
            Inbound::Read { chat, reader, ids } => {
                out.events.extend(self.read_by(&chat, &reader, &ids, dir));
                return out;
            }
            Inbound::Typing {
                chat,
                sender,
                typing,
            } => {
                if let Some(conversation) = known_conversation(&chat, dir) {
                    out.events.push(WireEvent::Typing {
                        conversation,
                        sender: sender.user.to_string(),
                        typing,
                    });
                }
                return out;
            }
        };
        let (conversation, added) = conversation_for(&meta.chat, dir, meta.ts_ms);
        let proven = dir.e2ee_ready.insert(conversation.clone());
        if let Some(t) = dir.threads.get_mut(&conversation) {
            t.last_activity_ms = t.last_activity_ms.max(meta.ts_ms);
        }
        if (added || proven)
            && let Some(c) = dir.conversation(&conversation)
        {
            out.events
                .push(WireEvent::ConversationUpdated { conversation: c });
        }
        if self.seen.contains(&meta.id) {
            return out;
        }
        // Placeholders are never stored, so a stored copy is the real message.
        if self.store.get(&conversation, &meta.id).is_some() {
            self.remember(&meta.id);
            return out;
        }
        let Some(decoded) = decoded else {
            // Not remembered: the retry may bring the real message under the same id.
            let msg = self.wire(
                &meta,
                conversation,
                WireContent::Unsupported {
                    kind: "undecryptable".into(),
                },
                None,
                dir,
            );
            out.events.push(WireEvent::Received { message: msg });
            return out;
        };
        let changed = match decoded.content {
            Content::Reaction { target, emoji } => {
                self.remember(&meta.id);
                let actor = if meta.from_me {
                    self.me.clone()
                } else {
                    meta.sender.user.to_string()
                };
                out.events.push(WireEvent::Reaction {
                    conversation,
                    message: target,
                    actor,
                    emoji,
                });
                return out;
            }
            Content::Edit { target, text } => self.change(
                &conversation,
                &target,
                &meta,
                WireContent::Text { text },
                true,
            ),
            Content::Revoke { target } => {
                let unsent = WireContent::Unsupported {
                    kind: "unsent".into(),
                };
                self.change(&conversation, &target, &meta, unsent, false)
            }
            other => {
                let Some((content, reply_to)) = wire_content(other) else {
                    return out;
                };
                self.remember(&meta.id);
                let msg = self.wire(&meta, conversation, content, reply_to, dir);
                return self.show(msg, decoded.ephemeral_s, now, wall_ms, out);
            }
        };
        self.remember(&meta.id);
        if let Some(message) = changed {
            out.events.push(WireEvent::Received { message });
        }
        out
    }

    /// A new message on screen: kept in the store, or timed out if it disappears.
    fn show(
        &mut self,
        msg: WireMessage,
        ephemeral_s: Option<u32>,
        now: Instant,
        wall_ms: i64,
        mut out: BridgeOut,
    ) -> BridgeOut {
        match ephemeral_s {
            Some(secs) => {
                let left_ms = (msg.ts_ms + i64::from(secs) * 1_000 - wall_ms).max(0);
                let at = now + Duration::from_millis(left_ms as u64);
                self.expiring
                    .push((at, msg.conversation.clone(), msg.id.clone()));
            }
            None => {
                if let Err(e) = self.store.put(&msg) {
                    elog!(
                        "a message in chat {} was not stored: {e}",
                        h8(&msg.conversation)
                    );
                }
            }
        }
        out.events.push(WireEvent::Received { message: msg });
        out
    }

    /// `reader` read up to the newest stored message among `ids`; nothing for messages not
    /// stored here, chats not on the list, or this account.
    fn read_by(
        &mut self,
        chat: &Jid,
        reader: &Jid,
        ids: &[String],
        dir: &Directory,
    ) -> Option<WireEvent> {
        let reader = reader.user.to_string();
        if reader == self.me {
            return None;
        }
        let conversation = known_conversation(chat, dir)?;
        let up_to_ms = ids
            .iter()
            .filter_map(|id| self.store.get(&conversation, id))
            .map(|m| m.ts_ms)
            .max()?;
        Some(WireEvent::ReadBy {
            conversation,
            reader,
            up_to_ms,
        })
    }

    /// Read receipts for the stored messages from others up to `up_to_ms` that were not
    /// marked yet: one per sender in a group, one in a 1:1 chat.
    fn mark_read(
        &mut self,
        conversation: &str,
        up_to_ms: i64,
        dir: &Directory,
        wall_us: i64,
        out: &mut BridgeOut,
    ) {
        let Some(chat) = jid_for(conversation, dir) else {
            return;
        };
        let after = self
            .read_upto
            .get(conversation)
            .copied()
            .unwrap_or(i64::MIN);
        if up_to_ms <= after {
            return;
        }
        let (msgs, _) = self
            .store
            .page(conversation, Some(up_to_ms.saturating_add(1)), 200);
        let group = is_group_jid(&chat);
        let mut by_sender: Vec<(Option<Jid>, Vec<String>)> = Vec::new();
        for m in msgs.iter().filter(|m| !m.from_me && m.ts_ms > after) {
            let sender = if group {
                format!("{}@msgr", m.sender.id).parse().ok()
            } else {
                None
            };
            match by_sender.iter_mut().find(|(s, _)| *s == sender) {
                Some((_, ids)) => ids.push(m.id.clone()),
                None => by_sender.push((sender, vec![m.id.clone()])),
            }
        }
        self.read_upto.insert(conversation.to_owned(), up_to_ms);
        for (sender, ids) in by_sender {
            out.link.push(E2eeCmd::Read {
                chat: chat.clone(),
                sender,
                ids,
                ts_s: wall_us / 1_000_000,
            });
        }
    }

    /// A command `engine::route` sent here. `note` says why the link is off, if it is.
    pub fn on_command(
        &mut self,
        cmd: WireCommand,
        dir: &Directory,
        note: Option<&'static str>,
        now: Instant,
        wall_us: i64,
    ) -> BridgeOut {
        let mut out = BridgeOut::default();
        let (conversation, message, kind) = match cmd {
            WireCommand::React {
                conversation,
                message,
                emoji,
            } => (conversation, message, ActionKind::React(emoji)),
            WireCommand::Edit {
                conversation,
                message,
                text,
            } => (conversation, message, ActionKind::Edit(text)),
            WireCommand::Unsend {
                conversation,
                message,
            } => (conversation, message, ActionKind::Unsend),
            other => return self.other_command(other, dir, note, now, wall_us),
        };
        let name = kind.name();
        match self.action_cmd(&conversation, &message, kind, dir, note, now) {
            Ok(cmd) => out.link.push(cmd),
            Err(why) => out
                .events
                .push(action_failed(conversation, message, name, why)),
        }
        out
    }

    fn other_command(
        &mut self,
        cmd: WireCommand,
        dir: &Directory,
        note: Option<&'static str>,
        now: Instant,
        wall_us: i64,
    ) -> BridgeOut {
        let mut out = BridgeOut::default();
        let ev = match cmd {
            WireCommand::LoadHistory {
                conversation,
                before_ms,
                limit,
            } => {
                if note.is_none() {
                    self.ask_devices(&conversation, dir, &mut out);
                }
                let (messages, reached_start) =
                    self.store
                        .page(&conversation, before_ms, limit.clamp(1, 200));
                WireEvent::History {
                    conversation,
                    messages,
                    reached_start,
                }
            }
            WireCommand::Send {
                conversation,
                local,
                content,
                reply_to,
                ..
            } => match self.send_cmd(&conversation, local, content, reply_to, dir, note, now) {
                Ok(cmd) => {
                    out.link.push(cmd);
                    return out;
                }
                Err(error) => WireEvent::SendFailed {
                    conversation,
                    local,
                    error,
                },
            },
            WireCommand::DeleteForMe {
                conversation,
                message,
            } => action_failed(conversation, message, "delete_for_me", NO_DELETE_FOR_ME),
            WireCommand::MarkRead {
                conversation,
                up_to_ms,
            } => {
                if note.is_none() {
                    self.mark_read(&conversation, up_to_ms, dir, wall_us, &mut out);
                }
                return out;
            }
            WireCommand::Typing {
                conversation,
                typing,
            } => {
                let sendable = dir
                    .conversation(&conversation)
                    .is_some_and(|c| c.capabilities.send_text);
                if note.is_none()
                    && sendable
                    && let Some(chat) = jid_for(&conversation, dir)
                {
                    out.link.push(E2eeCmd::Typing { chat, typing });
                }
                return out;
            }
            _ => return out,
        };
        out.events.push(ev);
        out
    }

    /// Removes the disappearing messages whose time is up.
    pub fn tick(&mut self, now: Instant, _wall_ms: i64) -> BridgeOut {
        let mut out = BridgeOut::default();
        let mut due: Vec<u64> = self
            .actions
            .iter()
            .filter(|(_, a)| a.deadline <= now)
            .map(|(l, _)| *l)
            .collect();
        due.sort_unstable();
        for local in due {
            if let Some(a) = self.actions.remove(&local) {
                let name = a.kind.name();
                out.events.push(action_failed(
                    a.conversation,
                    a.message,
                    name,
                    NOT_CONFIRMED,
                ));
            }
        }
        self.expiring.retain(|(at, conversation, message)| {
            if *at > now {
                return true;
            }
            out.events.push(WireEvent::Removed {
                conversation: conversation.clone(),
                message: message.clone(),
            });
            false
        });
        out
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        let actions = self.actions.values().map(|a| a.deadline);
        self.expiring
            .iter()
            .map(|(at, ..)| *at)
            .chain(actions)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::e2ee::RECONNECTING;
    use crate::e2ee::armadillo::{Content, Decoded, Quote};
    use crate::e2ee::recv::test_support::tempdir;
    use crate::e2ee::recv::{Incoming, Meta};
    use crate::map::ThreadInfo;
    use crate::wire::WireContent;

    const TS: i64 = 1_766_000_000_000;

    fn jid(s: &str) -> Jid {
        s.parse().unwrap()
    }

    fn meta(id: &str, chat: &str, sender: &str, from_me: bool) -> Meta {
        Meta {
            id: id.into(),
            chat: jid(chat),
            sender: jid(sender),
            from_me,
            ts_ms: TS,
        }
    }

    fn text(id: &str, t: &str) -> Inbound {
        message(
            meta(id, "200@msgr", "200.0:1@msgr", false),
            Content::Text {
                text: t.into(),
                reply_to: None,
            },
            None,
        )
    }

    fn message(meta: Meta, content: Content, ephemeral_s: Option<u32>) -> Inbound {
        Inbound::Message(Incoming {
            meta,
            decoded: Decoded {
                content,
                ephemeral_s,
                skdm: None,
            },
        })
    }

    /// A directory that lists thread 7 as the 1:1 chat with 200.
    fn dir() -> Directory {
        let mut d = Directory {
            me: "100".into(),
            ..Directory::default()
        };
        d.threads.insert(
            "7".into(),
            ThreadInfo {
                key: "7".into(),
                sync_group: crate::map::INBOX,
                title: None,
                is_group: false,
                last_activity_ms: 0,
                muted_until_ms: 0,
            },
        );
        d.peers.insert("7".into(), "200".into());
        d
    }

    fn bridge(tag: &str) -> (Bridge, std::path::PathBuf) {
        let root = tempdir(tag);
        (
            Bridge::new("100".into(), MsgStore::open(&root, "100")),
            root,
        )
    }

    fn received(out: &BridgeOut) -> Vec<&WireMessage> {
        out.events
            .iter()
            .filter_map(|e| match e {
                WireEvent::Received { message } => Some(message),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_text_becomes_received_and_is_stored() {
        let (mut b, root) = bridge("bridge");
        let mut d = dir();
        let out = b.on_inbound(text("m1", "hi"), &mut d, Instant::now(), TS);
        let got = received(&out);
        assert_eq!(got.len(), 1);
        let m = got[0];
        assert_eq!(
            (m.id.as_str(), m.conversation.as_str(), m.sender.id.as_str()),
            ("m1", "7", "200")
        );
        assert!(!m.from_me);
        assert_eq!(m.ts_ms, TS);
        assert_eq!(m.content, WireContent::Text { text: "hi".into() });
        assert_eq!(
            MsgStore::open(&root, "100").get("7", "m1").as_ref(),
            Some(m)
        );
    }

    #[test]
    fn own_echo_is_from_me_in_the_peer_chat() {
        let (mut b, _root) = bridge("bridge");
        let mut d = dir();
        let echo = message(
            meta("m2", "200@msgr", "100.0:3@msgr", true),
            Content::Text {
                text: "mine".into(),
                reply_to: Some("m1".into()),
            },
            None,
        );
        let out = b.on_inbound(echo, &mut d, Instant::now(), TS);
        let m = received(&out)[0];
        assert_eq!(
            (m.conversation.as_str(), m.sender.id.as_str()),
            ("7", "100")
        );
        assert!(m.from_me);
        assert_eq!(m.reply_to.as_deref(), Some("m1"));
    }

    #[test]
    fn a_redelivered_message_is_shown_and_stored_once() {
        let (mut b, root) = bridge("bridge");
        let mut d = dir();
        assert_eq!(
            received(&b.on_inbound(text("m1", "hi"), &mut d, Instant::now(), TS)).len(),
            1
        );
        assert!(
            b.on_inbound(text("m1", "hi"), &mut d, Instant::now(), TS)
                .events
                .is_empty()
        );
        let mut again = Bridge::new("100".into(), MsgStore::open(&root, "100"));
        assert!(
            again
                .on_inbound(text("m1", "hi"), &mut d, Instant::now(), TS)
                .events
                .is_empty()
        );
    }

    #[test]
    fn a_message_from_an_unlisted_chat_lists_the_chat_first() {
        let (mut b, _root) = bridge("bridge");
        let mut d = dir();
        let m = message(
            meta("m3", "555@msgr", "555.0:1@msgr", false),
            Content::Text {
                text: "yo".into(),
                reply_to: None,
            },
            None,
        );
        let out = b.on_inbound(m, &mut d, Instant::now(), TS);
        assert_eq!(out.events.len(), 2);
        match &out.events[0] {
            WireEvent::ConversationUpdated { conversation } => {
                assert_eq!(conversation.id, "555");
                assert!(conversation.e2ee);
                assert!(!conversation.is_group);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(received(&out)[0].conversation, "555");
        assert_eq!(jid_for("555", &d), Some(jid("555@msgr")));
        assert_eq!(jid_for("7", &d), Some(jid("200@msgr")));
    }

    #[test]
    fn a_group_message_maps_to_a_group_thread() {
        let mut d = dir();
        let (conv, new) = conversation_for(&jid("4242@g.us"), &mut d, TS);
        assert_eq!((conv.as_str(), new), ("4242", true));
        assert!(d.threads["4242"].is_group(&d));
        assert_eq!(
            conversation_for(&jid("4242@g.us"), &mut d, TS),
            ("4242".into(), false)
        );
        assert_eq!(jid_for("4242", &d), Some(jid("4242@g.us")));
    }

    #[test]
    fn evidence_is_recorded() {
        let (mut b, _root) = bridge("bridge");
        let mut d = dir();
        assert!(d.e2ee_ready.is_empty());
        b.on_inbound(
            Inbound::Undecryptable(meta("m4", "200@msgr", "200.0:1@msgr", false)),
            &mut d,
            Instant::now(),
            TS,
        );
        assert!(d.e2ee_ready.contains("7"));
    }

    #[test]
    fn a_disappearing_message_is_shown_never_stored_and_removed_on_time() {
        let (mut b, root) = bridge("bridge");
        let mut d = dir();
        let now = Instant::now();
        let m = message(
            meta("m5", "200@msgr", "200.0:1@msgr", false),
            Content::Text {
                text: "poof".into(),
                reply_to: None,
            },
            Some(60),
        );
        assert_eq!(received(&b.on_inbound(m, &mut d, now, TS)).len(), 1);
        assert_eq!(MsgStore::open(&root, "100").get("7", "m5"), None);
        assert_eq!(b.next_deadline(), Some(now + Duration::from_secs(60)));
        assert!(
            b.tick(now + Duration::from_secs(59), TS + 59_000)
                .events
                .is_empty()
        );
        let out = b.tick(now + Duration::from_secs(60), TS + 60_000);
        assert_eq!(
            out.events,
            vec![WireEvent::Removed {
                conversation: "7".into(),
                message: "m5".into()
            }]
        );
        assert_eq!(b.next_deadline(), None);
    }

    #[test]
    fn a_contacts_key_change_is_a_notice_in_their_chat() {
        let (mut b, root) = bridge("bridge");
        let mut d = dir();
        let out = b.on_inbound(
            Inbound::KeyChanged(meta("m9", "200@msgr", "200.0:1@msgr", false)),
            &mut d,
            Instant::now(),
            TS,
        );
        let shown = received(&out);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id, "m9~key");
        assert_eq!(shown[0].conversation, "7");
        assert_eq!(
            shown[0].content,
            WireContent::Unsupported {
                kind: "key_changed".into()
            }
        );
        // A notice, not a message: never stored, so never read-receipted.
        assert_eq!(MsgStore::open(&root, "100").get("7", "m9~key"), None);
    }

    #[test]
    fn undecryptable_and_media_become_placeholders() {
        let (mut b, root) = bridge("bridge");
        let mut d = dir();
        let out = b.on_inbound(
            Inbound::Undecryptable(meta("m6", "200@msgr", "200.0:1@msgr", false)),
            &mut d,
            Instant::now(),
            TS,
        );
        assert_eq!(
            received(&out)[0].content,
            WireContent::Unsupported {
                kind: "undecryptable".into()
            }
        );

        // The retry brings the real message under the same id: shown and stored.
        let out = b.on_inbound(text("m6", "now readable"), &mut d, Instant::now(), TS);
        assert_eq!(
            received(&out)[0].content,
            WireContent::Text {
                text: "now readable".into()
            }
        );
        assert!(MsgStore::open(&root, "100").get("7", "m6").is_some());

        let media = |id: &str, kind: &'static str| {
            message(
                meta(id, "200@msgr", "200.0:1@msgr", false),
                Content::Media {
                    kind,
                    name: None,
                    mime: Some("image/jpeg".into()),
                    caption: None,
                    reply_to: None,
                },
                None,
            )
        };
        let out = b.on_inbound(media("m7", "image"), &mut d, Instant::now(), TS);
        match &received(&out)[0].content {
            WireContent::Image(m) => {
                assert_eq!(m.mime, "image/jpeg");
                assert_eq!((m.size, &m.remote_ref, &m.path), (None, &None, &None));
            }
            other => panic!("{other:?}"),
        }
        let out = b.on_inbound(media("m8", "sticker"), &mut d, Instant::now(), TS);
        assert_eq!(
            received(&out)[0].content,
            WireContent::Unsupported {
                kind: "sticker".into()
            }
        );

        let other = message(
            meta("m9", "200@msgr", "200.0:1@msgr", false),
            Content::Other("x".into()),
            None,
        );
        let out = b.on_inbound(other, &mut d, Instant::now(), TS);
        assert_eq!(
            received(&out)[0].content,
            WireContent::Unsupported {
                kind: "no_text".into()
            }
        );
    }

    #[test]
    fn history_of_an_encrypted_chat_comes_from_the_store() {
        let (mut b, root) = bridge("bridge");
        let mut d = dir();
        for id in ["m1", "m2", "m3"] {
            b.on_inbound(text(id, "hi"), &mut d, Instant::now(), TS);
        }
        let mut b = Bridge::new("100".into(), MsgStore::open(&root, "100"));
        let load = WireCommand::LoadHistory {
            conversation: "7".into(),
            before_ms: None,
            limit: 50,
        };
        let out = b.on_command(load, &d, None, Instant::now(), TS * 1000);
        match &out.events[..] {
            [
                WireEvent::History {
                    conversation,
                    messages,
                    reached_start,
                },
            ] => {
                assert_eq!(conversation, "7");
                assert_eq!(
                    messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
                    ["m1", "m2", "m3"]
                );
                assert!(reached_start);
            }
            other => panic!("{other:?}"),
        }
    }

    fn send(local: u64, text: &str, reply_to: Option<&str>) -> WireCommand {
        WireCommand::Send {
            conversation: "7".into(),
            local,
            content: WireContent::Text { text: text.into() },
            reply_to: reply_to.map(Into::into),
            mentions: vec![],
        }
    }

    /// `dir()` with chat 7 proven encrypted and the link up.
    fn ready() -> Directory {
        let mut d = dir();
        d.e2ee_ready.insert("7".into());
        d.e2ee_up = true;
        d
    }

    fn link_send(out: &BridgeOut) -> (u64, String, Outgoing) {
        match &out.link[..] {
            [E2eeCmd::Send { local, chat, out }] => (*local, chat.to_string(), out.clone()),
            other => panic!("{other:?} / {:?}", out.events),
        }
    }

    fn mine(id: &str, ts_ms: i64) -> Inbound {
        let mut m = meta(id, "200@msgr", "100.0:2@msgr", true);
        m.ts_ms = ts_ms;
        message(
            m,
            Content::Text {
                text: "x".into(),
                reply_to: None,
            },
            None,
        )
    }

    fn action(id: &str, from: &str, from_me: bool, content: Content) -> Inbound {
        let chat = "200@msgr";
        message(meta(id, chat, from, from_me), content, None)
    }

    #[test]
    fn inbound_reaction_edit_and_revoke_reach_the_host_and_the_store() {
        let (mut b, _root) = bridge("bridge-actions-in");
        let mut d = ready();
        let now = Instant::now();
        b.on_inbound(text("t1", "chào"), &mut d, now, TS);
        b.on_inbound(text("t2", "lô"), &mut d, now, TS);
        let peer = "200.0:1@msgr";
        let out = b.on_inbound(
            action(
                "a1",
                peer,
                false,
                Content::Reaction {
                    target: "t1".into(),
                    emoji: "❤".into(),
                },
            ),
            &mut d,
            now,
            TS,
        );
        assert_eq!(
            out.events,
            vec![WireEvent::Reaction {
                conversation: "7".into(),
                message: "t1".into(),
                actor: "200".into(),
                emoji: "❤".into()
            }]
        );
        let out = b.on_inbound(
            action(
                "a2",
                peer,
                false,
                Content::Edit {
                    target: "t1".into(),
                    text: "chào!".into(),
                },
            ),
            &mut d,
            now,
            TS,
        );
        let got = received(&out);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].id.as_str(), got[0].edited), ("t1", true));
        assert_eq!(
            got[0].content,
            WireContent::Text {
                text: "chào!".into()
            }
        );
        assert_eq!(b.store.get("7", "t1").unwrap().content, got[0].content);
        let out = b.on_inbound(
            action(
                "a3",
                peer,
                false,
                Content::Revoke {
                    target: "t2".into(),
                },
            ),
            &mut d,
            now,
            TS,
        );
        let unsent = WireContent::Unsupported {
            kind: "unsent".into(),
        };
        assert_eq!(received(&out)[0].content, unsent);
        assert_eq!(b.store.get("7", "t2").unwrap().content, unsent);
        // A redelivery changes nothing; an edit of an unknown message is ignored.
        let again = action(
            "a2",
            peer,
            false,
            Content::Edit {
                target: "t1".into(),
                text: "x".into(),
            },
        );
        assert!(b.on_inbound(again, &mut d, now, TS).events.is_empty());
        let unknown = action(
            "a4",
            peer,
            false,
            Content::Edit {
                target: "zz".into(),
                text: "x".into(),
            },
        );
        assert!(b.on_inbound(unknown, &mut d, now, TS).events.is_empty());
        // Our own reaction from another device names this account.
        let mine = action(
            "a5",
            "100.0:2@msgr",
            true,
            Content::Reaction {
                target: "t1".into(),
                emoji: "".into(),
            },
        );
        assert!(matches!(&b.on_inbound(mine, &mut d, now, TS).events[..],
            [WireEvent::Reaction { actor, emoji, .. }] if actor == "100" && emoji.is_empty()));
    }

    #[test]
    fn edit_and_unsend_only_touch_our_own_stored_messages() {
        let (mut b, _root) = bridge("bridge-actions-out");
        let mut d = ready();
        let now = Instant::now();
        b.on_inbound(text("theirs", "a"), &mut d, now, TS);
        b.on_inbound(mine("ours", TS), &mut d, now, TS);
        let edit = |m: &str| WireCommand::Edit {
            conversation: "7".into(),
            message: m.into(),
            text: "b".into(),
        };
        let unsend = |m: &str| WireCommand::Unsend {
            conversation: "7".into(),
            message: m.into(),
        };
        let refused = |out: BridgeOut| match &out.events[..] {
            [WireEvent::ActionFailed { error, .. }] if out.link.is_empty() => error.clone(),
            other => panic!("{other:?} / {:?}", out.link),
        };
        let go = |b: &mut Bridge, c| b.on_command(c, &d, None, now, TS * 1000);
        assert_eq!(refused(go(&mut b, edit("theirs"))), ONLY_OWN);
        assert_eq!(refused(go(&mut b, unsend("theirs"))), ONLY_OWN);
        assert_eq!(refused(go(&mut b, edit("zz"))), NOT_STORED);
        let delete = WireCommand::DeleteForMe {
            conversation: "7".into(),
            message: "ours".into(),
        };
        assert_eq!(refused(go(&mut b, delete)), NO_DELETE_FOR_ME);
        assert_eq!(
            refused(b.on_command(edit("ours"), &d, Some(RECONNECTING), now, TS * 1000)),
            RECONNECTING
        );
        let (_, chat, out) = link_send(&go(&mut b, edit("ours")));
        assert_eq!(chat, "200@msgr");
        assert_eq!(
            out,
            Outgoing::Edit {
                target: "ours".into(),
                text: "b".into()
            }
        );
        let (_, _, out) = link_send(&go(&mut b, unsend("ours")));
        assert_eq!(
            out,
            Outgoing::Revoke {
                target: "ours".into()
            }
        );
        let react = WireCommand::React {
            conversation: "7".into(),
            message: "theirs".into(),
            emoji: "👍".into(),
        };
        let (_, _, out) = link_send(&go(&mut b, react));
        assert_eq!(
            out,
            Outgoing::Reaction {
                target: Quote {
                    id: "theirs".into(),
                    sender: "200@msgr".into()
                },
                emoji: "👍".into()
            }
        );
        // Someone else's edit of our message is not applied.
        let forged = action(
            "f1",
            "200.0:1@msgr",
            false,
            Content::Edit {
                target: "ours".into(),
                text: "x".into(),
            },
        );
        assert!(b.on_inbound(forged, &mut d, now, TS).events.is_empty());
        assert_eq!(
            b.store.get("7", "ours").unwrap().content,
            WireContent::Text { text: "x".into() }
        );
    }

    #[test]
    fn an_action_settles_on_ack_and_fails_only_after_the_link_gives_up() {
        let (mut b, _root) = bridge("bridge-actions-ack");
        let mut d = ready();
        let now = Instant::now();
        b.on_inbound(text("theirs", "a"), &mut d, now, TS);
        b.on_inbound(mine("ours", TS), &mut d, now, TS);
        let cmd = |b: &mut Bridge, c| link_send(&b.on_command(c, &d, None, now, TS * 1000)).0;
        let react = cmd(
            &mut b,
            WireCommand::React {
                conversation: "7".into(),
                message: "theirs".into(),
                emoji: "👍".into(),
            },
        );
        let edit = cmd(
            &mut b,
            WireCommand::Edit {
                conversation: "7".into(),
                message: "ours".into(),
                text: "sửa".into(),
            },
        );
        let unsend = cmd(
            &mut b,
            WireCommand::Unsend {
                conversation: "7".into(),
                message: "ours".into(),
            },
        );
        let late = cmd(
            &mut b,
            WireCommand::React {
                conversation: "7".into(),
                message: "theirs".into(),
                emoji: "😮".into(),
            },
        );
        assert_eq!(b.next_deadline(), Some(now + ACTION_DEADLINE));
        assert_eq!(
            b.on_sent(react, "r1".into(), TS, &mut d).events,
            vec![WireEvent::Reaction {
                conversation: "7".into(),
                message: "theirs".into(),
                actor: "100".into(),
                emoji: "👍".into()
            }]
        );
        let out = b.on_sent(edit, "e1".into(), TS, &mut d);
        let got = received(&out);
        assert_eq!((got[0].id.as_str(), got[0].edited), ("ours", true));
        assert_eq!(
            b.store.get("7", "ours").unwrap().content,
            WireContent::Text {
                text: "sửa".into()
            }
        );
        let out = b.on_send_failed(unsend, "the server refused the message (406)".into());
        assert!(matches!(&out.events[..],
            [WireEvent::ActionFailed { action, message, .. }] if action == "unsend" && message == "ours"));
        // The link waits SEND_TIMEOUT for an ack: the bridge never fails it sooner.
        assert!(
            b.tick(now + crate::e2ee::link::SEND_TIMEOUT, TS)
                .events
                .is_empty()
        );
        let out = b.tick(now + ACTION_DEADLINE, TS);
        assert!(matches!(&out.events[..],
            [WireEvent::ActionFailed { action, error, .. }] if action == "react" && error == NOT_CONFIRMED));
        assert!(b.on_sent(late, "r2".into(), TS, &mut d).events.is_empty());
        assert_eq!(b.next_deadline(), None);
        // A host send keeps its own local; action locals never collide with it.
        assert!(react >= ACTION_LOCAL && edit > react);
    }

    #[test]
    fn a_burst_of_actions_is_paced_like_sends() {
        let (mut b, _root) = bridge("bridge-actions-pace");
        let mut d = ready();
        let now = Instant::now();
        b.on_inbound(text("theirs", "a"), &mut d, now, TS);
        let react = |b: &mut Bridge, at: Instant, emoji: &str| {
            b.on_command(
                WireCommand::React {
                    conversation: "7".into(),
                    message: "theirs".into(),
                    emoji: emoji.into(),
                },
                &d,
                None,
                at,
                TS * 1000,
            )
        };
        for e in ["1", "2", "3", "4", "5"] {
            assert_eq!(react(&mut b, now, e).link.len(), 1, "{e}");
        }
        let out = react(&mut b, now, "6");
        assert!(out.link.is_empty());
        assert!(
            matches!(&out.events[..],
            [WireEvent::ActionFailed { error, .. }] if error == TOO_FAST_ACTION),
            "{:?}",
            out.events
        );
        assert_eq!(
            react(&mut b, now + Duration::from_secs(5), "7").link.len(),
            1
        );
    }

    #[test]
    fn mark_read_sends_one_receipt_for_unread_ids_from_others() {
        let (mut b, _root) = bridge("bridge-read");
        let mut d = ready();
        let now = Instant::now();
        b.on_inbound(text("m1", "a"), &mut d, now, TS);
        b.on_inbound(text("m2", "b"), &mut d, now, TS);
        b.on_inbound(mine("m3", TS), &mut d, now, TS);
        let read = |up_to_ms| WireCommand::MarkRead {
            conversation: "7".into(),
            up_to_ms,
        };
        // Not while the link is off.
        let off = b.on_command(read(TS), &d, Some(RECONNECTING), now, TS * 1000);
        assert!(off.link.is_empty() && off.events.is_empty());
        let out = b.on_command(read(TS), &d, None, now, TS * 1000);
        assert!(out.events.is_empty(), "{:?}", out.events);
        match &out.link[..] {
            [
                E2eeCmd::Read {
                    chat,
                    sender: None,
                    ids,
                    ts_s,
                },
            ] => {
                assert_eq!(chat.to_string(), "200@msgr");
                assert_eq!(ids, &["m1", "m2"]);
                assert_eq!(*ts_s, TS / 1000);
            }
            other => panic!("{other:?}"),
        }
        assert!(
            b.on_command(read(TS), &d, None, now, TS * 1000)
                .link
                .is_empty()
        );
        // A later message is read on its own.
        let mut later = meta("m4", "200@msgr", "200.0:1@msgr", false);
        later.ts_ms = TS + 9;
        b.on_inbound(
            message(
                later,
                Content::Text {
                    text: "c".into(),
                    reply_to: None,
                },
                None,
            ),
            &mut d,
            now,
            TS,
        );
        let out = b.on_command(read(TS + 9), &d, None, now, TS * 1000);
        assert!(matches!(&out.link[..], [E2eeCmd::Read { ids, .. }] if ids == &["m4"]));
    }

    #[test]
    fn a_peer_read_receipt_becomes_read_by_their_newest_message() {
        let (mut b, _root) = bridge("bridge-read-by");
        let mut d = ready();
        let now = Instant::now();
        b.on_inbound(mine("s1", TS), &mut d, now, TS);
        b.on_inbound(mine("s2", TS + 5), &mut d, now, TS);
        let read = |chat: &str, reader: &str, ids: &[&str]| Inbound::Read {
            chat: jid(chat),
            reader: jid(reader),
            ids: ids.iter().map(|i| (*i).to_owned()).collect(),
        };
        let out = b.on_inbound(
            read("200@msgr", "200@msgr", &["s1", "s2", "zz"]),
            &mut d,
            now,
            TS,
        );
        assert_eq!(
            out.events,
            vec![WireEvent::ReadBy {
                conversation: "7".into(),
                reader: "200".into(),
                up_to_ms: TS + 5
            }]
        );
        // Nothing for unknown messages, unknown chats or this account.
        let threads = d.threads.len();
        for r in [
            read("200@msgr", "200@msgr", &["zz"]),
            read("999@msgr", "999@msgr", &["s1"]),
            read("200@msgr", "100@msgr", &["s1"]),
        ] {
            assert!(b.on_inbound(r, &mut d, now, TS).events.is_empty());
        }
        assert_eq!(d.threads.len(), threads, "a receipt adds no chat");
    }

    #[test]
    fn typing_goes_both_ways_in_sendable_chats() {
        let (mut b, _root) = bridge("bridge-typing");
        let mut d = ready();
        let now = Instant::now();
        let typing = Inbound::Typing {
            chat: jid("200@msgr"),
            sender: jid("200@msgr"),
            typing: true,
        };
        assert_eq!(
            b.on_inbound(typing, &mut d, now, TS).events,
            vec![WireEvent::Typing {
                conversation: "7".into(),
                sender: "200".into(),
                typing: true
            }]
        );
        let cmd = |typing| WireCommand::Typing {
            conversation: "7".into(),
            typing,
        };
        let out = b.on_command(cmd(false), &d, None, now, TS * 1000);
        assert!(
            matches!(&out.link[..], [E2eeCmd::Typing { chat, typing: false }] if chat.to_string() == "200@msgr")
        );
        assert!(
            b.on_command(cmd(true), &d, Some(RECONNECTING), now, TS * 1000)
                .link
                .is_empty()
        );
        let unproven = dir();
        let out = b.on_command(cmd(true), &unproven, None, now, TS * 1000);
        assert!(out.link.is_empty() && out.events.is_empty());
    }

    #[test]
    fn a_send_goes_to_the_link_and_the_ack_confirms_and_stores_it() {
        let (mut b, _root) = bridge("bridge-send");
        let mut d = ready();
        let out = b.on_command(
            send(9, "xin chào", None),
            &d,
            None,
            Instant::now(),
            TS * 1000,
        );
        assert!(out.events.is_empty(), "{:?}", out.events);
        let (local, chat, sent) = link_send(&out);
        assert_eq!((local, chat.as_str()), (9, "200@msgr"));
        assert_eq!(
            sent,
            Outgoing::Text {
                text: "xin chào".into(),
                reply_to: None
            }
        );
        let out = b.on_sent(9, "m9".into(), TS + 5, &mut d);
        assert_eq!(
            out.events,
            vec![WireEvent::SendConfirmed {
                conversation: "7".into(),
                local: 9,
                id: "m9".into(),
                ts_ms: TS + 5
            }]
        );
        let stored = b.store.get("7", "m9").unwrap();
        assert!(stored.from_me);
        assert_eq!(stored.sender.id, "100");
        assert_eq!(
            stored.content,
            WireContent::Text {
                text: "xin chào".into()
            }
        );
        // An ack for nothing pending is ignored.
        assert!(b.on_sent(9, "m9".into(), TS, &mut d).events.is_empty());
    }

    #[test]
    fn a_send_confirmed_after_it_timed_out_is_stored_and_confirmed() {
        let (mut b, _root) = bridge("bridge-late-sent");
        let mut d = ready();
        b.on_command(send(9, "muộn", None), &d, None, Instant::now(), TS * 1000);
        let out = b.on_send_failed(9, crate::e2ee::NO_ANSWER.into());
        assert!(matches!(
            &out.events[..],
            [WireEvent::SendFailed { local: 9, .. }]
        ));
        let out = b.on_sent(9, "m9".into(), TS, &mut d);
        assert!(
            matches!(&out.events[..], [WireEvent::SendConfirmed { local: 9, id, .. }] if id == "m9"),
            "{:?}",
            out.events
        );
        assert!(b.store.get("7", "m9").is_some(), "kept in history");
        assert!(b.on_sent(9, "m9".into(), TS, &mut d).events.is_empty());
    }

    #[test]
    fn a_reply_quotes_the_stored_message() {
        let (mut b, _root) = bridge("bridge-reply");
        let mut d = ready();
        b.on_inbound(text("q1", "hỏi"), &mut d, Instant::now(), TS);
        let out = b.on_command(
            send(1, "đáp", Some("q1")),
            &d,
            None,
            Instant::now(),
            TS * 1000,
        );
        let (_, _, sent) = link_send(&out);
        assert_eq!(
            sent,
            Outgoing::Text {
                text: "đáp".into(),
                reply_to: Some(Quote {
                    id: "q1".into(),
                    sender: "200@msgr".into()
                })
            }
        );
        let out = b.on_sent(1, "m1".into(), TS, &mut d);
        assert_eq!(out.events.len(), 1);
        assert_eq!(
            b.store.get("7", "m1").unwrap().reply_to.as_deref(),
            Some("q1")
        );
        // A message the store does not hold cannot be quoted: refused, not sent bare.
        let out = b.on_command(
            send(2, "x", Some("gone")),
            &d,
            None,
            Instant::now(),
            TS * 1000,
        );
        assert!(out.link.is_empty());
        assert!(
            matches!(&out.events[..], [WireEvent::SendFailed { local: 2, error, .. }] if error == CANT_QUOTE)
        );
    }

    #[test]
    fn sendable_only_with_evidence_and_the_link_up() {
        let (mut b, _root) = bridge("bridge-evidence");
        let mut d = dir();
        let can_send = |d: &Directory| {
            let c = d.conversation("7").unwrap().capabilities;
            assert_eq!(c.react, c.send_text, "reactions follow sending");
            c.send_text
        };
        assert!(!can_send(&d));
        let out = b.on_command(send(1, "x", None), &d, None, Instant::now(), TS * 1000);
        assert!(out.link.is_empty());
        assert!(
            matches!(&out.events[..], [WireEvent::SendFailed { error, .. }] if error == NOT_PROVEN)
        );
        d.e2ee_ready.insert("7".into());
        assert!(!can_send(&d), "the link is still down");
        // The link coming up turns every proven chat sendable, and says so.
        let out = b.on_note(None, &mut d);
        assert!(can_send(&d));
        assert!(matches!(
            &out.events[..],
            [WireEvent::ConversationUpdated { conversation }] if conversation.capabilities.send_text
        ));
        let caps = d.conversation("7").unwrap().capabilities;
        assert!(!caps.send_attachment && !caps.full_history);
        assert!(
            b.on_note(None, &mut d).events.is_empty(),
            "no change, no update"
        );
        b.on_note(Some(crate::e2ee::RECONNECTING), &mut d);
        assert!(!can_send(&d));
    }

    #[test]
    fn a_group_is_sendable_with_evidence_and_sends_to_the_group() {
        let (mut b, _root) = bridge("bridge-group");
        let mut d = dir();
        d.e2ee_up = true;
        d.ensure_e2ee_thread("4242", true, TS);
        let caps = |d: &Directory| d.conversation("4242").unwrap().capabilities;
        assert!(!caps(&d).send_text);
        let open = || WireCommand::LoadHistory {
            conversation: "4242".into(),
            before_ms: None,
            limit: 20,
        };
        let out = b.on_command(open(), &d, None, Instant::now(), TS * 1000);
        assert!(
            matches!(&out.link[..], [E2eeCmd::Members { group }] if group.to_string() == "4242@g.us"),
            "{:?}",
            out.link
        );
        let out = b.on_command(open(), &d, None, Instant::now(), TS * 1000);
        assert!(out.link.is_empty(), "asked once per run");
        // Its member list is evidence.
        let out = b.on_devices("4242".into(), 3, &mut d);
        assert!(matches!(
            &out.events[..],
            [WireEvent::ConversationUpdated { .. }]
        ));
        let c = caps(&d);
        assert!(c.send_text && c.react && c.open_marks_read);
        let cmd = WireCommand::Send {
            conversation: "4242".into(),
            local: 1,
            content: WireContent::Text {
                text: "chào".into(),
            },
            reply_to: None,
            mentions: vec![],
        };
        let (_, chat, _) = link_send(&b.on_command(cmd, &d, None, Instant::now(), TS * 1000));
        assert_eq!(chat, "4242@g.us");
        // A member's message there is named after its sender.
        d.names.insert("300".into(), "Minh".into());
        let m = message(
            meta("g1", "4242@g.us", "300.0:2@msgr", false),
            Content::Text {
                text: "ừ".into(),
                reply_to: None,
            },
            None,
        );
        let out = b.on_inbound(m, &mut d, Instant::now(), TS);
        let got = received(&out);
        assert_eq!(got[0].conversation, "4242");
        assert_eq!(got[0].sender.id, "300");
        assert_eq!(got[0].sender.name.as_deref(), Some("Minh"));
    }

    #[test]
    fn a_placeholder_is_not_shown_for_a_message_already_stored() {
        let (mut b, root) = bridge("bridge-dup-restart");
        let mut d = dir();
        b.on_inbound(text("m1", "hi"), &mut d, Instant::now(), TS);
        // A restart forgets what was seen; the redelivery fails to decrypt.
        let mut again = Bridge::new("100".into(), MsgStore::open(&root, "100"));
        let dup = Inbound::Undecryptable(meta("m1", "200@msgr", "200.0:1@msgr", false));
        let out = again.on_inbound(dup, &mut d, Instant::now(), TS);
        assert!(received(&out).is_empty(), "{:?}", out.events);
    }

    #[test]
    fn a_listed_chat_proven_by_its_first_message_gets_its_capabilities() {
        let (mut b, _root) = bridge("bridge-proven");
        let mut d = dir();
        d.e2ee_up = true;
        assert!(!d.conversation("7").unwrap().capabilities.send_text);
        let out = b.on_inbound(text("m1", "hi"), &mut d, Instant::now(), TS);
        assert!(
            out.events.iter().any(|e| matches!(e,
                WireEvent::ConversationUpdated { conversation }
                    if conversation.id == "7" && conversation.capabilities.send_text)),
            "{:?}",
            out.events
        );
        // Only once.
        let out = b.on_inbound(text("m2", "again"), &mut d, Instant::now(), TS);
        assert!(
            !out.events
                .iter()
                .any(|e| matches!(e, WireEvent::ConversationUpdated { .. }))
        );
    }

    #[test]
    fn device_lists_are_evidence_and_asked_once() {
        let (mut b, _root) = bridge("bridge-devices");
        let mut d = dir();
        d.e2ee_up = true;
        let open = || WireCommand::LoadHistory {
            conversation: "7".into(),
            before_ms: None,
            limit: 20,
        };
        let out = b.on_command(open(), &d, None, Instant::now(), TS * 1000);
        assert!(matches!(
            &out.link[..],
            [E2eeCmd::Devices { users }] if users == &["200".to_string()]
        ));
        let out = b.on_command(open(), &d, None, Instant::now(), TS * 1000);
        assert!(out.link.is_empty(), "asked once per run");
        assert!(b.on_devices("200".into(), 0, &mut d).events.is_empty());
        assert!(!d.e2ee_ready.contains("7"));
        let out = b.on_devices("200".into(), 2, &mut d);
        assert!(d.e2ee_ready.contains("7"));
        assert!(matches!(
            &out.events[..],
            [WireEvent::ConversationUpdated { conversation }] if conversation.capabilities.send_text
        ));
    }

    #[test]
    fn sends_fail_loudly_when_the_link_is_down_or_drops() {
        let (mut b, _root) = bridge("bridge-drop");
        let mut d = ready();
        let out = b.on_command(send(1, "x", None), &d, None, Instant::now(), TS * 1000);
        assert_eq!(out.link.len(), 1);
        let out = b.on_command(send(2, "y", None), &d, None, Instant::now(), TS * 1000);
        assert_eq!(out.link.len(), 1);
        // The link refuses one: the error reaches the host with its chat.
        let out = b.on_send_failed(2, "could not send: device list".into());
        assert_eq!(
            out.events,
            vec![WireEvent::SendFailed {
                conversation: "7".into(),
                local: 2,
                error: "could not send: device list".into()
            }]
        );
        // The link drops with one unconfirmed.
        let out = b.on_note(Some(crate::e2ee::RECONNECTING), &mut d);
        let failed: Vec<_> = out
            .events
            .iter()
            .filter_map(|e| match e {
                WireEvent::SendFailed { local, error, .. } => Some((*local, error.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, 1);
        assert!(failed[0].1.contains("may still have been delivered"));
        // It was delivered after all: confirmed then.
        assert!(matches!(
            &b.on_sent(1, "late".into(), TS, &mut d).events[..],
            [WireEvent::SendConfirmed { local: 1, .. }]
        ));
        // While it is down, a send fails at once with the note.
        let out = b.on_command(
            send(3, "z", None),
            &d,
            Some(crate::e2ee::RECONNECTING),
            Instant::now(),
            TS * 1000,
        );
        assert!(out.link.is_empty());
        assert!(matches!(
            &out.events[..],
            [WireEvent::SendFailed { local: 3, error, .. }] if error == crate::e2ee::RECONNECTING
        ));
    }

    #[test]
    fn sends_are_paced() {
        let (mut b, _root) = bridge("bridge-pace");
        let d = ready();
        let now = Instant::now();
        for i in 0..5 {
            assert_eq!(
                b.on_command(send(i, "x", None), &d, None, now, TS * 1000)
                    .link
                    .len(),
                1
            );
        }
        let out = b.on_command(send(5, "x", None), &d, None, now, TS * 1000);
        assert!(out.link.is_empty());
        assert!(matches!(
            &out.events[..],
            [WireEvent::SendFailed { error, .. }] if error == crate::engine::SENDING_TOO_FAST
        ));
        let later = now + Duration::from_secs(6);
        assert_eq!(
            b.on_command(send(6, "x", None), &d, None, later, TS * 1000)
                .link
                .len(),
            1
        );
    }

    #[test]
    fn sends_and_actions_fail_with_the_note_while_the_link_is_off() {
        let (mut b, _root) = bridge("bridge");
        let d = dir();
        let send = || WireCommand::Send {
            conversation: "7".into(),
            local: 9,
            content: WireContent::Text { text: "x".into() },
            reply_to: None,
            mentions: vec![],
        };
        let off = crate::e2ee::register::Off::NeedsSetup.note();
        let out = b.on_command(send(), &d, Some(off), Instant::now(), TS * 1000);
        assert_eq!(
            out.events,
            vec![WireEvent::SendFailed {
                conversation: "7".into(),
                local: 9,
                error: off.into()
            }]
        );
        let out = b.on_command(send(), &d, None, Instant::now(), TS * 1000);
        assert!(
            matches!(&out.events[..], [WireEvent::SendFailed { error, .. }] if error == NOT_PROVEN)
        );

        let react = WireCommand::React {
            conversation: "7".into(),
            message: "m1".into(),
            emoji: "👍".into(),
        };
        let out = b.on_command(react, &d, None, Instant::now(), TS * 1000);
        assert!(
            matches!(&out.events[..], [WireEvent::ActionFailed { action, .. }] if action == "react")
        );
        let read = WireCommand::MarkRead {
            conversation: "7".into(),
            up_to_ms: TS,
        };
        assert!(
            b.on_command(read, &d, None, Instant::now(), TS * 1000)
                .events
                .is_empty()
        );
    }
}
