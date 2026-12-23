//! The chat list: what is shown, selection, filters, drafts and sort order.

use super::*;

impl App {
    pub fn visible_indices(&self) -> Vec<usize> {
        if self.filter.is_empty() {
            return (0..self.rooms.len())
                .filter(|&i| self.platform_filter.matches(self.rooms[i].source))
                .collect();
        }
        let q = self.filter.to_lowercase();
        let mut prefix = Vec::new();
        let mut substr = Vec::new();
        for (i, r) in self.rooms.iter().enumerate() {
            if !self.platform_filter.matches(r.source) {
                continue;
            }
            let name = search_form(&self.filter, &r.name);
            if name.starts_with(&q) {
                prefix.push(i);
            } else if name.contains(&q) {
                substr.push(i);
            }
        }
        prefix.extend(substr);
        prefix
    }

    pub fn select_index(&mut self, idx: usize) {
        let vis = self.visible_indices();
        if vis.is_empty() {
            self.list_state.select(None);
            self.park_draft();
            self.current_room = None;
            return;
        }
        let idx = idx.min(vis.len() - 1);
        self.list_state.select(Some(idx));
        let rid = self.rooms[vis[idx]].id.clone();
        let switched = self.current_room.as_deref() != Some(rid.as_str());
        if switched {
            self.swap_draft(&rid);
        }
        self.current_room = Some(rid.clone());
        self.scroll_from_bottom = 0;
        self.new_below = false;
        if switched {
            self.open_direct(rid);
        }
    }

    /// Keeps what was typed with the chat it was typed in, so half a message never
    /// follows you into another chat. Text typed before any chat was open stays.
    pub(super) fn swap_draft(&mut self, to: &str) {
        let had_chat = self.current_room.is_some();
        self.park_draft();
        if had_chat || self.input.is_empty() {
            self.input = self.drafts.remove(to).unwrap_or_default();
            self.cursor_byte = self.input.len();
        }
    }

    /// Puts the open chat's unsent text aside (or forgets it when empty).
    pub(super) fn park_draft(&mut self) {
        let Some(from) = self.current_room.clone() else {
            return;
        };
        let draft = std::mem::take(&mut self.input);
        self.cursor_byte = 0;
        if draft.trim().is_empty() || draft.starts_with("/login") {
            self.drafts.remove(&from);
        } else {
            self.drafts.insert(from, draft);
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.visible_indices().len();
        if len == 0 {
            return;
        }
        let cur = self.list_state.selected().unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
        if Some(next) != self.list_state.selected() {
            self.select_index(next);
        }
    }

    pub fn cycle_platform_filter(&mut self) {
        if !self.multi_platform() {
            self.status = self.only_here();
            return;
        }
        self.set_platform_filter(self.platform_filter.next());
    }

    pub fn set_platform_filter(&mut self, filter: PlatformFilter) {
        // A filter for a platform without a connector would show nothing.
        if !self.platforms().iter().any(|&p| filter.matches(p)) {
            self.status = self.only_here();
            return;
        }
        self.platform_filter = filter;
        self.select_index(0);
        let count = self.visible_indices().len();
        self.status = format!("Showing: {} ({count})", filter.label());
    }

    fn only_here(&self) -> String {
        format!("Only {} chats are here", platform_names(&self.platforms()))
    }

    pub fn refresh(&mut self) {
        let stopped: Vec<Platform> = self
            .connectors
            .list
            .iter_mut()
            .filter_map(|(p, d)| d.refresh().map(|_| *p))
            .collect();
        self.status = if stopped.is_empty() {
            "Refreshing chats…".into()
        } else {
            format!("{} connector is not running", platform_names(&stopped))
        };
    }

    pub fn jump_unread(&mut self) {
        self.filter.clear();
        let vis = self.visible_indices();
        if let Some(pos) = vis
            .iter()
            .position(|&ri| self.unread.get(&self.rooms[ri].id).copied().unwrap_or(0) > 0)
        {
            self.select_index(pos);
        } else {
            self.status = "No unread chats".into();
        }
    }

    pub fn record_send(&mut self, room_id: &str) {
        let entry = self.frecency.entry(room_id.to_string()).or_default();
        entry.sends = entry.sends.saturating_add(1);
        entry.last_interacted_ms = now_ms();
        self.sort_rooms();
    }

    pub fn record_open(&mut self, room_id: &str) {
        let entry = self.frecency.entry(room_id.to_string()).or_default();
        entry.opens = entry.opens.saturating_add(1);
        entry.last_interacted_ms = entry.last_interacted_ms.max(now_ms());
        self.sort_rooms();
    }

    pub fn sort_rooms(&mut self) {
        let now = now_ms();
        let frecency = &self.frecency;
        let unread = &self.unread;
        let pinned = &self.pinned;
        self.rooms.sort_by(|a, b| {
            let pa = pinned.contains(&a.id);
            let pb = pinned.contains(&b.id);
            let ua = unread.get(&a.id).copied().unwrap_or(0) > 0;
            let ub = unread.get(&b.id).copied().unwrap_or(0) > 0;
            let sa = frecency_score(a, frecency.get(&a.id), now);
            let sb = frecency_score(b, frecency.get(&b.id), now);
            pb.cmp(&pa)
                .then_with(|| ub.cmp(&ua))
                .then_with(|| sb.total_cmp(&sa))
                .then_with(|| b.last_ts.cmp(&a.last_ts))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        if let Some(cur) = &self.current_room {
            let vis = self.visible_indices();
            if let Some(pos) = vis.iter().position(|&ri| self.rooms[ri].id == *cur) {
                self.list_state.select(Some(pos));
            }
        }
    }

    pub fn latest_media(&self, images_only: bool) -> Option<MsgEvent> {
        self.nth_media(images_only, 1)
    }

    /// The n-th newest attachment shown in the current chat (1 = newest).
    pub fn nth_media(&self, images_only: bool, n: usize) -> Option<MsgEvent> {
        let rid = self.current_room.as_ref()?;
        let evs = self.messages.get(rid)?;
        evs.iter()
            .rev()
            .filter(|e| {
                if images_only {
                    e.msgtype == "m.image"
                } else {
                    matches!(
                        e.msgtype.as_str(),
                        "m.image" | "m.file" | "m.video" | "m.audio"
                    )
                }
            })
            .nth(n.max(1) - 1)
            .cloned()
    }

    /// The chat list of every connector, as one list.
    pub(super) fn project_rooms(&mut self) {
        let now = now_ms();
        let mut names = Vec::new();
        let mut rooms = Vec::new();
        for (platform, d) in &self.connectors.list {
            for c in d.store.conversation_list() {
                for p in &c.participants {
                    names.push((p.id.clone(), p.display_name.clone()));
                }
                let id = ChatKey::new(*platform, c.id.clone()).to_room_id();
                rooms.push(Room {
                    name: format!(
                        "{}{}{}{}",
                        if self.pinned.contains(&id) {
                            "📌 "
                        } else {
                            ""
                        },
                        c.title,
                        if c.end_to_end_encrypted { " 🔒" } else { "" },
                        if c.muted_at(now) { " 🔕" } else { "" }
                    ),
                    id,
                    last_ts: c.last_activity_ms,
                    source: *platform,
                });
            }
        }
        self.rooms = rooms;
        for (id, name) in names {
            if !name.is_empty() && name != id {
                self.member_names.insert(id, name);
            }
        }
        self.project_unread();
        self.sort_rooms();
    }

    pub(super) fn project_unread(&mut self) {
        self.unread = self
            .connectors
            .list
            .iter()
            .flat_map(|(p, d)| {
                d.store
                    .conversation_list()
                    .into_iter()
                    .filter(|c| c.unread_count > 0)
                    .map(|c| (ChatKey::new(*p, c.id.clone()).to_room_id(), c.unread_count))
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn attachments_are_picked_by_how_far_back_they_are() {
        let mut app = test_app();
        app.current_room = Some("!room:localhost".into());
        let ev = |msgtype: &str, body: &str| MsgEvent {
            sender: "x".into(),
            ts_ms: 1,
            msgtype: msgtype.into(),
            body: body.into(),
            url: Some(format!("https://cdn.example/{body}")),
        };
        app.messages.insert(
            "!room:localhost".into(),
            vec![
                ev("m.image", "a"),
                ev("m.text", "t"),
                ev("m.file", "b"),
                ev("m.image", "c"),
            ],
        );
        let pick = |app: &App, images: bool, n| app.nth_media(images, n).map(|e| e.body);
        assert_eq!(pick(&app, false, 1).as_deref(), Some("c"));
        assert_eq!(pick(&app, false, 2).as_deref(), Some("b"));
        assert_eq!(pick(&app, false, 3).as_deref(), Some("a"));
        assert_eq!(pick(&app, false, 4), None);
        assert_eq!(pick(&app, true, 2).as_deref(), Some("a"));
        assert_eq!(
            pick(&app, false, 0).as_deref(),
            Some("c"),
            "0 reads as the newest"
        );
        assert_eq!(
            app.latest_media(false).map(|e| e.body).as_deref(),
            Some("c")
        );
    }
}
