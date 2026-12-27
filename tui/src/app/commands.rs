//! Slash commands typed in the input.

use super::*;

impl App {
    /// Execute one submitted input line (slash commands, login cookies, files, or text).
    pub fn execute_input(&mut self, msg: String, is_fullscreen: bool) -> CommandAction {
        if self.help.take().is_some() && self.status.ends_with("Enter closes it") {
            self.status.clear();
        }
        if self.direct_command(&msg) {
            return CommandAction::None;
        }
        if msg.is_empty() {
            return CommandAction::None;
        }
        if let Some(n_str) = msg.strip_prefix("/lines ") {
            if let Ok(n) = n_str.trim().parse::<u16>() {
                let clamped = n.clamp(MIN_INLINE_LINES, MAX_INLINE_LINES);
                self.inline_lines = clamped;
                self.status = if clamped == n {
                    format!("Dock height: {clamped} lines")
                } else {
                    format!(
                        "Dock height: {clamped} lines ({MIN_INLINE_LINES} to {MAX_INLINE_LINES})"
                    )
                };
                return CommandAction::ResizeInline(clamped);
            }
            self.status = format!("Usage: /lines {MIN_INLINE_LINES}..{MAX_INLINE_LINES}");
            return CommandAction::None;
        }

        match msg.as_str() {
            "/q" | "/quit" => CommandAction::Quit,
            "/full" | "/sidebar" => {
                if is_fullscreen {
                    CommandAction::None
                } else {
                    CommandAction::SwitchMode
                }
            }
            "/quick" | "/zen" | "/inline" => {
                if is_fullscreen {
                    CommandAction::SwitchMode
                } else {
                    CommandAction::None
                }
            }
            "/chats" => CommandAction::OpenPicker,
            "/all" => {
                self.set_platform_filter(PlatformFilter::All);
                CommandAction::None
            }
            "/m" | "/messenger" | "/fb" => {
                self.set_platform_filter(PlatformFilter::Messenger);
                CommandAction::None
            }
            "/d" | "/discord" => {
                self.set_platform_filter(PlatformFilter::Discord);
                CommandAction::None
            }
            "/tall" => {
                self.inline_lines = 16;
                self.status = "Dock height: 16 lines".into();
                CommandAction::ResizeInline(16)
            }
            "/short" => {
                self.inline_lines = DEFAULT_INLINE_LINES;
                self.status = format!("Dock height: {DEFAULT_INLINE_LINES} lines");
                CommandAction::ResizeInline(DEFAULT_INLINE_LINES)
            }
            "/r" | "/refresh" => {
                self.refresh();
                CommandAction::None
            }
            _ => {
                self.submit(msg);
                CommandAction::None
            }
        }
    }

    /// Slash commands that talk to the connector. Returns true when the command was
    /// handled here.
    pub(super) fn direct_command(&mut self, msg: &str) -> bool {
        let cmd = msg.split_whitespace().next().unwrap_or("");
        self.status = match cmd {
            // Never echo what follows /login: it may be a cookie someone pasted.
            "/login" => "Direct mode signs in outside the chat: quit, run \
                         `./discreet-messenger login --replace`, then start again"
                .into(),
            "/o" | "/open" | "/img" | "/s" | "/save" => {
                let open = matches!(cmd, "/o" | "/open" | "/img");
                let n = msg.split_whitespace().nth(1).map(str::parse::<usize>);
                let ev = match n {
                    Some(Ok(n)) if n >= 1 => self.nth_media(false, n),
                    Some(_) => {
                        self.status = format!("{cmd} N picks the N-th newest attachment: 1, 2, 3…");
                        return true;
                    }
                    // The newest attachment of any kind, as the chat numbers them.
                    None => self.latest_media(false),
                };
                match ev.and_then(|e| e.url.clone().map(|u| (u, e.body.clone()))) {
                    None if n.is_some() => {
                        "Not that many attachments with a link in this chat".into()
                    }
                    None => "No media with a link in this chat".into(),
                    Some((url, name)) => {
                        let tx = self.tx.clone();
                        std::thread::spawn(move || {
                            let msg = match direct::fetch_media(&url, &name) {
                                Ok(path) => {
                                    if open && !open_download(&path) {
                                        format!(
                                            "Saved {} (shown in its folder, not opened: open it \
                                             yourself if you trust it)",
                                            path.display()
                                        )
                                    } else {
                                        format!("Saved {}", path.display())
                                    }
                                }
                                Err(e) => format!("Not saved: {e}"),
                            };
                            let _ = tx.send(UiEvent::Status(msg));
                        });
                        "Downloading…".into()
                    }
                }
            }
            "/retry" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                let Some((d, id)) = self.connectors.route(&rid) else {
                    self.status = NO_CONNECTOR.into();
                    return true;
                };
                let res = d.retry(&id);
                self.project_messages(&rid);
                match res {
                    Ok(()) => {
                        self.record_send(&rid);
                        "Sending again…".into()
                    }
                    Err(e) => format!("Not sent: {e}"),
                }
            }
            "/more" => {
                let mut asked = Vec::new();
                let mut errors = Vec::new();
                for (p, d) in &mut self.connectors.list {
                    match d.load_more_conversations() {
                        Ok(()) => asked.push(*p),
                        Err(e) => errors.push(format!("{}: {e}", p.label())),
                    }
                }
                match (asked.is_empty(), errors.is_empty()) {
                    (false, true) => "Loading older chats…".into(),
                    (false, false) => format!(
                        "Loading older {} chats… ({})",
                        platform_names(&asked),
                        errors.join("; ")
                    ),
                    (true, _) => format!("Cannot load more chats: {}", errors.join("; ")),
                }
            }
            "/reconnect" => self.reconnect(msg.split_whitespace().nth(1)),
            "/p" | "/paste" | "/send" => "Sending files is not available in direct mode yet".into(),
            "/find" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                let query = msg.trim_start()["/find".len()..].trim();
                let Some((d, id)) = self.connectors.route_ref(&rid) else {
                    self.status = NO_CONNECTOR.into();
                    return true;
                };
                let msgs = d.store.messages(&id);
                let hits = direct::find(msgs, query);
                if query.is_empty() {
                    "/find TEXT looks through the loaded messages of this chat".into()
                } else if hits.is_empty() {
                    format!(
                        "Nothing with “{query}” in the {} loaded messages; /older loads more",
                        msgs.len()
                    )
                } else {
                    let shown: Vec<String> = hits
                        .iter()
                        .take(3)
                        .map(|(n, m)| format!("{n}: {}", direct::preview(m)))
                        .collect();
                    let more = hits.len().saturating_sub(3);
                    format!(
                        "{} found (number = how far back, for /copy N /react N): {}{}",
                        hits.len(),
                        shown.join(" · "),
                        if more > 0 {
                            format!(" · {more} more")
                        } else {
                            String::new()
                        }
                    )
                }
            }
            "/link" | "/copy" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                let n = match msg.split_whitespace().nth(1).map(str::parse::<usize>) {
                    None => 1,
                    Some(Ok(n)) if n >= 1 => n,
                    Some(_) => {
                        self.status = format!("{cmd} N counts back from the newest: 1, 2, 3…");
                        return true;
                    }
                };
                let Some((d, id)) = self.connectors.route_ref(&rid) else {
                    self.status = NO_CONNECTOR.into();
                    return true;
                };
                if cmd == "/link" {
                    let found = d
                        .store
                        .messages(&id)
                        .iter()
                        .rev()
                        .filter_map(|m| match &m.content {
                            crate::aio_core::MessageContent::Text(t) => Some(direct::links(t)),
                            _ => None,
                        })
                        .flat_map(|l| l.into_iter().rev())
                        .nth(n - 1);
                    match found {
                        Some(url) => {
                            open_path(std::path::Path::new(&url));
                            format!("Opening {url}")
                        }
                        None if n == 1 => "No link in the loaded messages of this chat".into(),
                        None => "Not that many links in the loaded messages of this chat".into(),
                    }
                } else {
                    match d.target(&id, Target::Nth(n)) {
                        Ok(m) => match &m.content {
                            crate::aio_core::MessageContent::Text(t) if t.len() <= 64 * 1024 => {
                                let what = direct::preview(m);
                                // Terminal.app ignores OSC 52, so the system clipboard tool goes
                                // first where there is one on this machine.
                                let local = copy_locally(t);
                                self.clipboard = Some(t.clone());
                                if local {
                                    format!("Copied {what}")
                                } else {
                                    format!("Copied {what} (through the terminal; some terminals ask first or do not allow it)")
                                }
                            }
                            crate::aio_core::MessageContent::Text(_) => {
                                "Too long for the terminal clipboard".into()
                            }
                            _ => "Only text can be copied; /s saves attachments".into(),
                        },
                        Err(e) => format!("Nothing copied: {e}"),
                    }
                }
            }
            "/react" | "/unreact" | "/reply" | "/edit" | "/unsend" | "/delete" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                self.message_action(cmd, rid, msg)
            }
            "/pin" | "/unpin" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                let pin = cmd == "/pin";
                let changed = if pin {
                    self.pinned.insert(rid.clone())
                } else {
                    self.pinned.remove(&rid)
                };
                self.project_rooms();
                let kept = match &self.pins_path {
                    _ if !changed => String::new(),
                    Some(p) => match direct::save_pins(p, &self.pinned) {
                        Ok(()) => String::new(),
                        Err(e) => format!(" (not saved: {e}; kept until you quit)"),
                    },
                    None => " (kept until you quit)".into(),
                };
                match (pin, changed) {
                    (true, true) => format!("Pinned: this chat stays at the top{kept}"),
                    (true, false) => "Already pinned (/unpin to undo)".into(),
                    (false, true) => format!("Unpinned{kept}"),
                    (false, false) => "This chat is not pinned".into(),
                }
            }
            "/mute" | "/unmute" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                let arg = msg.split_whitespace().nth(1).unwrap_or("");
                let until = if cmd == "/unmute" {
                    Ok(0)
                } else {
                    mute_until(arg, now_ms())
                };
                let name = self
                    .rooms
                    .iter()
                    .find(|r| r.id == rid)
                    .map_or_else(|| "this chat".to_owned(), |r| r.name.clone());
                let Some((d, id)) = self.connectors.route(&rid) else {
                    self.status = NO_CONNECTOR.into();
                    return true;
                };
                let muted = d
                    .store
                    .conversation(&id)
                    .is_some_and(|c| c.muted_until_ms < 0 || c.muted_until_ms > now_ms());
                match until {
                    Err(e) => e,
                    Ok(0) if !muted => format!("Notifications for {name} are already on"),
                    Ok(until) => {
                        use chrono::TimeZone;
                        match d.mute(&id, until) {
                            Err(e) => format!("Not done: {e}"),
                            Ok(()) if until == 0 => {
                                format!("Turning notifications for {name} back on…")
                            }
                            Ok(()) if until < 0 => {
                                format!("Muting {name} until you turn it back on (/unmute)…")
                            }
                            Ok(()) => format!(
                                "Muting {name} until {}…",
                                chrono::Local
                                    .timestamp_millis_opt(until)
                                    .single()
                                    .map_or_else(String::new, |t| t.format("%a %H:%M").to_string())
                            ),
                        }
                    }
                }
            }
            "/status" | "/metrics" => {
                // The whole report, one figure per line: the status line cuts it off.
                self.help = Some(self.status_report());
                "Status is shown above the input; Enter closes it".into()
            }
            "/older" => {
                let Some(rid) = self.current_room.clone() else {
                    self.status = NO_CHAT_OPEN.into();
                    return true;
                };
                let Some((d, id)) = self.connectors.route(&rid) else {
                    self.status = NO_CONNECTOR.into();
                    return true;
                };
                match d.load_older(&id) {
                    Ok(true) => "Loading older messages…".into(),
                    Ok(false) => "No older messages to load".into(),
                    Err(e) => direct_error_text(
                        ChatKey::parse(&rid).map_or(Platform::Other, |k| k.platform),
                        &e,
                    ),
                }
            }
            "/help" | "/?" => {
                self.help = Some(DIRECT_HELP.iter().map(|l| l.to_string()).collect());
                "Help is shown above the input; Enter closes it".into()
            }
            _ => return false,
        };
        true
    }

    /// `/reply TEXT` answers the newest message from someone else; `/react EMOJI [N]` and
    /// `/unreact [N]` act on that message, or on the N-th newest; `/edit TEXT` and
    /// `/unsend` act on your newest sent message, `/unsend` only when typed twice.
    pub(super) fn message_action(&mut self, cmd: &str, rid: String, msg: &str) -> String {
        let rest = msg[cmd.len()..].trim();
        let Some((d, id)) = self.connectors.route(&rid) else {
            return NO_CONNECTOR.into();
        };
        if cmd != "/unsend" {
            self.unsend_armed = None;
        }
        if cmd != "/delete" {
            self.delete_armed = None;
        }
        let res = match cmd {
            "/reply" if rest.is_empty() => Err("type the reply after /reply".into()),
            "/reply" => {
                let r = d.reply(&id, rest.to_owned());
                if r.is_ok() {
                    self.record_send(&rid);
                }
                r.map(|to| format!("Sending your reply to {to}…"))
            }
            "/react" | "/unreact" => {
                let mut words = rest.split_whitespace();
                let (word, n) = if cmd == "/react" {
                    match (words.next().unwrap_or(""), words.next()) {
                        // `/react 2 👍` means the same as `/react 👍 2`.
                        (a, Some(b)) if a.parse::<usize>().is_ok() => (b, Some(a)),
                        pair => pair,
                    }
                } else {
                    ("", words.next())
                };
                let named = reaction_emoji(word);
                let emoji = named.as_deref().unwrap_or("");
                let which = match n.map(str::parse::<usize>) {
                    None => Ok(Target::NewestFromOthers),
                    Some(Ok(n)) if n >= 1 => Ok(Target::Nth(n)),
                    Some(_) => Err("N counts back from the newest message: 1, 2, 3…".to_string()),
                };
                if named.is_none() {
                    Err(format!(
                        "“{word}” is not an emoji: /react 👍, or like, love, haha, wow, sad, angry"
                    ))
                } else if cmd == "/react" && emoji.is_empty() {
                    Err("type an emoji after /react, like /react 👍".into())
                } else {
                    which.and_then(|w| d.react(&id, w, emoji)).map(|to| {
                        if emoji.is_empty() {
                            format!("Removing your reaction on {to}…")
                        } else {
                            format!("Reacting {emoji} to {to}…")
                        }
                    })
                }
            }
            "/edit" if rest.is_empty() => Err("type the new text after /edit".into()),
            "/edit" => d.edit_last(&id, rest).map(|m| format!("Changing {m}…")),
            "/delete" => {
                let now = std::time::Instant::now();
                match self.delete_armed.take() {
                    Some((r, m, until)) if r == rid && now < until => d
                        .delete_for_me(&id, m)
                        .map(|()| "Removing it from your view; the others still see it…".into()),
                    _ => {
                        let which = match rest {
                            "" => Ok(Target::Nth(1)),
                            n => match n.parse::<usize>() {
                                Ok(n) if n >= 1 => Ok(Target::Nth(n)),
                                _ => Err("N counts back from the newest message: 1, 2, 3…".into()),
                            },
                        };
                        which.and_then(|w| d.target(&id, w)).map(|m| {
                            let what = direct::preview(m);
                            self.delete_armed = Some((
                                rid.clone(),
                                m.id.clone(),
                                now + std::time::Duration::from_secs(10),
                            ));
                            format!(
                                "Type /delete again within 10 s to remove {what} from your view \
                                 (the others keep it; /unsend removes your own for everyone)"
                            )
                        })
                    }
                }
            }
            _ => {
                let now = std::time::Instant::now();
                match self.unsend_armed.take() {
                    Some((r, m, until)) if r == rid && now < until => d
                        .unsend(&id, m)
                        .map(|()| "Removing it for everyone…".into()),
                    _ => match d.target(&id, Target::MyNewest) {
                        Ok(m) => {
                            let what = direct::preview(m);
                            self.unsend_armed = Some((
                                rid.clone(),
                                m.id.clone(),
                                now + std::time::Duration::from_secs(10),
                            ));
                            Ok(format!(
                                "Type /unsend again within 10 s to remove {what} for everyone"
                            ))
                        }
                        Err(e) => Err(e),
                    },
                }
            }
        };
        if cmd == "/reply" {
            self.project_messages(&rid);
        }
        res.unwrap_or_else(|e| format!("Not done: {e}"))
    }
}

impl App {
    /// `/reconnect`: starts every stopped connector now, or only `which` (`messenger`).
    pub(super) fn reconnect(&mut self, which: Option<&str>) -> String {
        let only = match which {
            None => None,
            Some(w) => match Platform::from_name(&w.to_lowercase()) {
                Some(p) if self.connectors.get(p).is_some() => Some(p),
                _ => {
                    return format!(
                        "/reconnect {w}: no such connector here (try {})",
                        self.platforms()
                            .iter()
                            .map(|p| p.name())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            },
        };
        let mut started = Vec::new();
        let mut refused = Vec::new();
        for (p, d) in &mut self.connectors.list {
            if only.is_some_and(|o| o != *p) {
                continue;
            }
            match d.reconnect() {
                Ok(_) => {
                    started.push(*p);
                    self.start_errors.retain(|(q, _)| q != p);
                }
                Err(e) => refused.push(format!("{}: {e}", p.label())),
            }
        }
        if started.is_empty() {
            format!("Not restarted: {}", refused.join("; "))
        } else {
            format!("Starting the {} connector again…", platform_names(&started))
        }
    }

    /// `/status`: how many chats, then one block per connector headed by its name.
    pub(super) fn status_report(&self) -> Vec<String> {
        let mut lines = vec![if self.chats_listed {
            format!("{} chats listed", self.rooms.len())
        } else {
            format!(
                "chat list not received yet ({} s)",
                self.started.elapsed().as_secs()
            )
        }];
        for (p, d) in &self.connectors.list {
            let state = if d.running() { "running" } else { "stopped" };
            let link = match self.link(*p) {
                LinkState::Connected => "connected",
                LinkState::Checking if self.reconnecting.contains(p) => {
                    "connection lost, reconnecting"
                }
                LinkState::Checking => "connecting",
                LinkState::LoggedOut(_) => "signed out (login --replace)",
                LinkState::Offline => "not connected (/reconnect)",
            };
            lines.push(format!("{} connector {state} · {link}", p.label()));
            if let Some(path) = direct::log_path(*p) {
                lines.push(format!("connector log: {}", path.display()));
            }
            lines.extend(d.metrics_report().split(" · ").map(String::from));
        }
        for (p, e) in &self.start_errors {
            lines.push(format!("{} did not start: {e}", p.label()));
        }
        lines
    }
}

/// `/mute` with nothing or `forever`: until turned back on (-1); `15m`, `8h`, `2d`: until
/// then, as milliseconds since the epoch. At most a year.
pub(super) fn mute_until(arg: &str, now_ms: i64) -> Result<i64, String> {
    let usage = "/mute [15m | 1h | 8h | 1d | forever], /unmute".to_string();
    let arg = arg.trim().to_lowercase();
    if arg.is_empty() || arg == "forever" {
        return Ok(-1);
    }
    let cut = arg.char_indices().last().map_or(0, |(i, _)| i);
    let (num, unit) = arg.split_at(cut);
    let unit_ms: i64 = match unit {
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return Err(usage),
    };
    match num.parse::<i64>().ok().and_then(|n| n.checked_mul(unit_ms)) {
        Some(ms) if (1..=365 * 86_400_000).contains(&ms) => Ok(now_ms + ms),
        _ => Err(usage),
    }
}

/// The `/word` a message starts with, when it looks like a command rather than text such as
/// a path (`/usr/bin`) or a lone slash.
pub(super) fn command_word(msg: &str) -> Option<&str> {
    let word = msg.split_whitespace().next()?;
    let name = word.strip_prefix('/')?;
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic())).then_some(word)
}

/// What `/react WORD` sends: an emoji as typed, or Messenger's own reaction for one of its
/// names (like, love, haha, wow, sad, angry), for terminals where an emoji is hard to type.
/// Empty stays empty (no emoji given); a plain word that is not one of those is refused, so
/// `/react xyz` never reaches Messenger as a "reaction".
pub(super) fn reaction_emoji(word: &str) -> Option<String> {
    let named = match word.to_lowercase().as_str() {
        "" => "",
        "like" | "+1" | ":+1:" => "👍",
        "love" | "heart" | "<3" => "❤️",
        "haha" | "lol" => "😆",
        "wow" => "😮",
        "sad" => "😢",
        "angry" => "😠",
        _ => {
            let emoji_like = !word.is_ascii() && !word.chars().any(|c| c.is_alphanumeric());
            return emoji_like.then(|| word.to_owned());
        }
    };
    Some(named.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn reactions_take_an_emoji_or_messengers_own_names() {
        assert_eq!(reaction_emoji("👍").as_deref(), Some("👍"));
        assert_eq!(reaction_emoji("❤").as_deref(), Some("❤"));
        assert_eq!(reaction_emoji("Like").as_deref(), Some("👍"));
        assert_eq!(reaction_emoji("haha").as_deref(), Some("😆"));
        assert_eq!(reaction_emoji("<3").as_deref(), Some("❤️"));
        assert_eq!(reaction_emoji("").as_deref(), Some(""));
        assert_eq!(reaction_emoji("xyz"), None);
        assert_eq!(reaction_emoji("2"), None);
        assert_eq!(
            reaction_emoji("đẹp"),
            None,
            "a Vietnamese word is not an emoji"
        );
    }

    #[test]
    fn mute_durations_are_read_and_bounded() {
        let now = 1_000_000;
        assert_eq!(mute_until("", now), Ok(-1));
        assert_eq!(mute_until("Forever", now), Ok(-1));
        assert_eq!(mute_until("15m", now), Ok(now + 15 * 60_000));
        assert_eq!(mute_until("8h", now), Ok(now + 8 * 3_600_000));
        assert_eq!(mute_until("1d", now), Ok(now + 86_400_000));
        for bad in [
            "0h",
            "-1h",
            "h",
            "2w",
            "366d",
            "1ờ",
            "abc",
            "9223372036854775807m",
        ] {
            assert!(mute_until(bad, now).is_err(), "{bad}");
        }
    }

    #[test]
    fn lines_command_clamps_height() {
        let mut app = test_app();
        assert_eq!(
            app.execute_input("/lines 14".into(), false),
            CommandAction::ResizeInline(14)
        );
        assert_eq!(app.inline_lines, 14);
        assert_eq!(
            app.execute_input("/lines 99".into(), false),
            CommandAction::ResizeInline(MAX_INLINE_LINES)
        );
        assert_eq!(
            app.execute_input("/lines 2".into(), false),
            CommandAction::ResizeInline(MIN_INLINE_LINES)
        );
        assert_eq!(
            app.status, "Dock height: 6 lines (6 to 24)",
            "says why not 2"
        );
        app.execute_input("/lines 10".into(), false);
        assert_eq!(app.status, "Dock height: 10 lines");
    }

    #[test]
    fn a_typo_of_a_command_is_caught_and_paths_are_not() {
        assert_eq!(command_word("/unsnd"), Some("/unsnd"));
        assert_eq!(command_word("/foo bar"), Some("/foo"));
        assert_eq!(command_word("/usr/bin/env"), None);
        assert_eq!(command_word("/ "), None);
        assert_eq!(command_word("hello /foo"), None);
        assert_eq!(command_word("/2"), None);
    }
}
