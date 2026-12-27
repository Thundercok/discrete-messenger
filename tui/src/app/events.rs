//! What the connector sends: applied to the App once per frame.

use super::*;

impl App {
    /// Applies what arrived since the last frame; true if anything did.
    pub fn handle_events(&mut self) -> bool {
        let mut changed = self.poll_direct();
        changed |= self.open_first_chat();
        if self.scroll_from_bottom == 0 {
            self.new_below = false;
        }
        if let (true, Some(cur)) = (self.focused, self.current_room.as_deref()) {
            if let Some((d, id)) = self.connectors.route(cur) {
                d.mark_read(&id);
            }
        }
        while let Ok(ev) = self.rx.try_recv() {
            changed = true;
            match ev {
                UiEvent::ThumbReady { mxc, lines } => {
                    self.thumb_pending.remove(&mxc);
                    self.thumbs.insert(mxc, lines);
                }
                UiEvent::Status(s) => self.status = s,
            }
        }
        changed
    }

    // --- Connectors ---

    pub(super) fn open_direct(&mut self, rid: String) {
        let Some((d, id)) = self.connectors.route(&rid) else {
            self.status = NO_CONNECTOR.into();
            return;
        };
        if let Some(AppEvent::Error(e)) = d.open(&id) {
            let p = ChatKey::parse(&rid).map_or(Platform::Other, |k| k.platform);
            self.status = direct_error_text(p, &e);
        } else if d
            .store
            .conversation(&id)
            .is_some_and(|c| c.end_to_end_encrypted && !c.capabilities.full_history)
        {
            self.status = E2EE_STATUS.into();
        } else if self.status == E2EE_STATUS {
            self.status.clear();
        }
        self.project_messages(&rid);
        self.project_unread();
        if let Some((d, id)) = self.connectors.route(&rid) {
            d.switch_shown(&id);
        }
    }

    /// Opens the first chat once there are chats: the one named on the command line (once
    /// every connector has listed its chats, or after a wait), else the newest.
    fn open_first_chat(&mut self) -> bool {
        if self.first_opened || self.rooms.is_empty() {
            return false;
        }
        let Some(q) = self.initial_chat.clone() else {
            self.first_opened = true;
            self.select_index(0);
            return true;
        };
        // A chat picked by hand while waiting wins over the one named on the command line.
        if self.current_room.is_some() {
            self.first_opened = true;
            self.initial_chat = None;
            return false;
        }
        let since = *self
            .first_list_at
            .get_or_insert_with(std::time::Instant::now);
        if !self.connectors.all_listed() && since.elapsed() < INITIAL_CHAT_WAIT {
            return false;
        }
        self.first_opened = true;
        self.initial_chat = None;
        let needle = q.to_lowercase();
        self.focus = Focus::Input;
        let vis = self.visible_indices();
        // The list is sorted pins first, then by activity: the first match is the most recent.
        let idx = match vis
            .iter()
            .position(|&ri| search_form(&q, &self.rooms[ri].name).contains(&needle))
        {
            Some(i) => i,
            None => {
                self.status = format!("No chat name contains “{q}”; opened the newest");
                0
            }
        };
        self.select_index(idx);
        true
    }

    /// Puts `p`'s connection news in the status line.
    pub(super) fn show_connection(&mut self, p: Platform, s: &ConnectionStatus) {
        self.status = connection_text(p, s);
        self.link_status = Some((p, self.status.clone()));
    }

    /// Applies what the connectors sent since the last frame. Never blocks.
    pub(super) fn poll_direct(&mut self) -> bool {
        let events = self.connectors.poll();
        if events.is_empty() {
            return false;
        }
        let mut rooms_changed = false;
        let mut first_list = false;
        let mut touched: Vec<String> = Vec::new();
        let rid = |p: Platform, c: &ConversationId| ChatKey::new(p, c.clone()).to_room_id();
        for (p, _, ev) in events {
            match ev {
                AppEvent::ConnectionChanged(s) => {
                    self.set_link(
                        p,
                        match &s {
                            ConnectionStatus::Connected => LinkState::Connected,
                            ConnectionStatus::Connecting
                            | ConnectionStatus::Reconnecting { .. } => LinkState::Checking,
                            ConnectionStatus::AuthExpired => {
                                LinkState::LoggedOut("sign in again".into())
                            }
                            ConnectionStatus::Disconnected | ConnectionStatus::Failed(_) => {
                                LinkState::Offline
                            }
                        },
                    );
                    if matches!(s, ConnectionStatus::Reconnecting { .. }) {
                        self.reconnecting.insert(p);
                    } else {
                        self.reconnecting.remove(&p);
                    }
                    self.show_connection(p, &s);
                }
                AppEvent::ConversationsLoaded => {
                    first_list |= !self.chats_listed;
                    self.chats_listed = true;
                    rooms_changed = true;
                }
                AppEvent::ConversationUpdated(_) => rooms_changed = true,
                AppEvent::MessageReceived(c) | AppEvent::MessageSent(SendResult::Confirmed(c)) => {
                    touched.push(rid(p, &c));
                }
                AppEvent::ActionFailed { action, error } => {
                    let what = match action.as_str() {
                        "react" => "Reaction",
                        "edit" => "Edit",
                        "unsend" => "Unsend",
                        "delete_for_me" => "Delete",
                        "mute" => "Mute change",
                        _ => "Action",
                    };
                    self.status = format!("{what} not done: {error}");
                }
                AppEvent::MessageSent(SendResult::Failed {
                    conversation,
                    error,
                }) => {
                    self.status = format!("Not sent: {error}");
                    touched.push(rid(p, &conversation));
                }
                AppEvent::Incoming(c, _) => {
                    let c = rid(p, &c);
                    let here = self.current_room.as_deref() == Some(c.as_str());
                    if here && self.scroll_from_bottom > 0 {
                        self.new_below = true;
                    }
                    if !here || !self.focused {
                        self.bell = bell_enabled();
                        if notify_enabled() {
                            let name = self
                                .rooms
                                .iter()
                                .find(|r| r.id == c)
                                .map_or("a chat", |r| r.name.as_str());
                            self.notification = Some(notification_text(name));
                        }
                    }
                }
                AppEvent::Restarting(wait) => {
                    self.status = format!(
                        "{} connector stopped; starting it again in {} s (/reconnect now)",
                        p.label(),
                        wait.as_secs().max(1)
                    );
                }
                AppEvent::Error(e) => {
                    if e == AppError::ConnectorExited {
                        self.set_link(p, LinkState::Offline);
                        self.reconnecting.remove(&p);
                    }
                    self.status = direct_error_text(p, &e);
                }
            }
        }
        touched.sort();
        touched.dedup();
        for c in &touched {
            self.project_messages(c);
        }
        if rooms_changed || !touched.is_empty() {
            self.project_rooms();
        }
        if first_list && self.rooms.is_empty() {
            self.status = self.no_chat_text().into();
        } else if first_list {
            self.status = format!("{} chats", self.rooms.len());
        }
        self.open_first_chat();
        for (_, d) in &mut self.connectors.list {
            d.projected();
        }
        if let Some(cur) = self.current_room.clone() {
            if let Some((d, id)) = self.connectors.route(&cur) {
                d.switch_shown(&id);
            }
        }
        true
    }

    /// Puts the chat `rid`'s messages, as its connector has them, into the view model.
    pub(super) fn project_messages(&mut self, rid: &str) {
        let Some((d, id)) = self.connectors.route_ref(rid) else {
            return;
        };
        let msgs = d.store.messages(&id);
        for m in msgs.iter().filter(|m| !m.from_me) {
            let p = &m.sender;
            if !p.display_name.is_empty() && p.display_name != p.id {
                self.member_names
                    .insert(p.id.clone(), p.display_name.clone());
            }
        }
        let mut events: Vec<MsgEvent> = direct::to_msg_events(msgs);
        // Under your newest sent message: who has read up to it.
        if let Some(i) = msgs
            .iter()
            .rposition(|m| m.from_me && m.delivery == crate::aio_core::Delivery::Sent)
        {
            let names = d.store.seen_by(&id, msgs[i].timestamp_ms);
            if let (Some(note), Some(e)) = (direct::seen_note(&names), events.get_mut(i)) {
                e.body.push('\n');
                e.body.push_str(&note);
            }
        }
        if let Some(latest) = events.last().map(|e| e.ts_ms) {
            if let Some(r) = self.rooms.iter_mut().find(|r| r.id == rid) {
                r.last_ts = r.last_ts.max(latest);
            }
        }
        for url in new_thumbs(&events, &self.thumbs, &mut self.thumb_pending) {
            spawn_fetch_url_thumb(url, self.tx.clone());
        }
        // The scroll position is left alone: someone reading older messages is not pulled
        // back to the bottom by a new one or by an older page arriving. Switching chats
        // resets it (select_index).
        self.messages.insert(rid.to_owned(), events);
    }
}

/// The notification names the chat and nothing from the message; control characters,
/// which could end the escape sequence early, are dropped.
pub(super) fn notification_text(chat: &str) -> String {
    let clean: String = chat.chars().filter(|c| !c.is_control()).take(60).collect();
    format!("New message in {clean}")
}

pub(crate) fn connection_text(p: Platform, s: &ConnectionStatus) -> String {
    let l = p.label();
    match s {
        ConnectionStatus::Disconnected => format!("{l}: disconnected"),
        ConnectionStatus::Connecting => format!("Connecting to {l}…"),
        ConnectionStatus::Connected => format!("{l} connected"),
        ConnectionStatus::Reconnecting {
            attempt,
            detail: None,
        } => format!("{l} connection lost, reconnecting (attempt {attempt})…"),
        ConnectionStatus::Reconnecting {
            attempt,
            detail: Some(why),
        } => format!("{l} connection lost ({why}), reconnecting (attempt {attempt})…"),
        ConnectionStatus::AuthExpired => {
            let login = match p {
                Platform::Messenger => "login --replace".to_string(),
                _ => format!("login {} --replace", p.name()),
            };
            format!("{l} needs you to sign in: quit, run `./discreet-messenger {login}`, then start again")
        }
        ConnectionStatus::Failed(why) => format!("{l}: {why}"),
    }
}

pub(crate) fn direct_error_text(p: Platform, e: &AppError) -> String {
    let l = p.label();
    match e {
        AppError::Protocol(why) => format!("{l} connector error: {why}"),
        AppError::ConnectorExited => match direct::log_path(p) {
            Some(path) => match log_tail(&path).as_deref().and_then(last_log_line) {
                Some(why) => format!("{l} connector stopped: {why} (log: {})", path.display()),
                None => format!("{l} connector stopped; its log is {}", path.display()),
            },
            None => format!("{l} connector stopped"),
        },
        AppError::Core(why) => format!("Error: {why}"),
    }
}

/// The end of the connector's log: enough for its last line, without reading a large file.
pub(super) fn log_tail(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(4096))).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// The connector's last words, so a stop says why without opening the log.
pub(super) fn last_log_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    // "dm-<platform>-connector: " is the log's prefix, not news.
    let line = match line.split_once("-connector: ") {
        Some((who, rest)) if who.starts_with("dm-") && !who.contains(' ') => rest,
        _ => line,
    };
    let mut out: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        out.push('…');
    }
    Some(out)
}

/// Image links among `events` with no thumbnail yet and none being fetched; each one
/// returned is marked as being fetched, so it is asked for once.
pub(super) fn new_thumbs(
    events: &[MsgEvent],
    have: &HashMap<String, Vec<Line<'static>>>,
    pending: &mut HashSet<String>,
) -> Vec<String> {
    events
        .iter()
        .filter(|e| e.msgtype == "m.image")
        .filter_map(|e| e.url.clone())
        .filter(|u| !have.contains_key(u) && pending.insert(u.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_names_the_chat_and_cannot_end_its_escape_early() {
        assert_eq!(notification_text("Team 🔕"), "New message in Team 🔕");
        assert_eq!(
            notification_text("evil\x07\x1b]52;c;aGk=\x07"),
            "New message in evil]52;c;aGk="
        );
        assert_eq!(
            notification_text(&"x".repeat(100)).len(),
            "New message in ".len() + 60
        );
    }
    #[test]
    fn a_lost_connection_says_why_when_the_connector_does() {
        let with = connection_text(
            Platform::Messenger,
            &ConnectionStatus::Reconnecting {
                attempt: 2,
                detail: Some("gateway: end of stream".into()),
            },
        );
        assert_eq!(
            with,
            "Messenger connection lost (gateway: end of stream), reconnecting (attempt 2)…"
        );
        let without = connection_text(
            Platform::Messenger,
            &ConnectionStatus::Reconnecting {
                attempt: 1,
                detail: None,
            },
        );
        assert_eq!(
            without,
            "Messenger connection lost, reconnecting (attempt 1)…"
        );
    }

    #[test]
    fn a_stopped_connector_is_explained_by_its_last_log_line() {
        assert_eq!(
            last_log_line("starting\nlogin failed: no session\n\n").as_deref(),
            Some("login failed: no session")
        );
        assert_eq!(last_log_line("\n  \n"), None);
        assert_eq!(
            last_log_line("dm-messenger-connector: signed out by Messenger\n").as_deref(),
            Some("signed out by Messenger")
        );
        let long = "x".repeat(200);
        assert_eq!(last_log_line(&long).unwrap().chars().count(), 121);
    }
}
