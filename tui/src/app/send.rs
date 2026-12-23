//! Sending what was typed, and what is left unsent on quit.

use super::*;

impl App {
    /// ^C or ^D: quits only when nothing is typed. With text, ^C clears it and ^D says so,
    /// so a message being written is never lost to a stray key.
    pub fn quit_requested(&mut self, key: char) -> bool {
        if self.input.is_empty() {
            return true;
        }
        if key == 'c' {
            self.input.clear();
            self.cursor_byte = 0;
            if self.status == TYPED_QUIT_HINT {
                self.status.clear();
            }
        } else {
            self.status = TYPED_QUIT_HINT.into();
        }
        false
    }

    /// Send the input: `/paste` sends the clipboard image, `/send <path>` or a
    /// dragged-in file path sends that file, anything else is text.
    pub fn submit(&mut self, msg: String) {
        let Some(rid) = self.current_room.clone() else {
            // Nowhere to send it yet (chats still loading, or none open): hand the text
            // back instead of dropping it.
            let loading = self.rooms.is_empty() && !self.chats_listed;
            self.status = format!(
                "{}: your text is kept; Enter sends it once a chat is open (^O picks one)",
                if loading {
                    "Chats are still loading"
                } else {
                    "No chat is open"
                }
            );
            self.cursor_byte = msg.len();
            self.input = msg;
            return;
        };
        self.submit_direct(rid, msg);
    }

    /// On quit: gives messages on their way up to `wait` to be confirmed, then says what did
    /// not go out, to print once the screen is closed.
    pub fn quit_note(&mut self, wait: std::time::Duration) -> Option<String> {
        // Platforms with something unsent, and how much: (pending, failed).
        let unsent = |app: &App| -> Vec<(Platform, (usize, usize))> {
            app.connectors
                .list
                .iter()
                .map(|(p, d)| (*p, d.store.unsent()))
                .filter(|(_, (pending, failed))| pending + failed > 0)
                .collect()
        };
        let pending = |app: &App| unsent(app).iter().map(|(_, u)| u.0).sum::<usize>();
        let waiting_on = |app: &App| -> Vec<Platform> {
            unsent(app)
                .into_iter()
                .filter(|(_, u)| u.0 > 0)
                .map(|(p, _)| p)
                .collect()
        };
        if pending(self) > 0 {
            eprintln!(
                "discrete-messenger-tui: waiting for {} to confirm what you sent…",
                platform_names(&waiting_on(self))
            );
        }
        let deadline = std::time::Instant::now() + wait;
        while pending(self) > 0 && std::time::Instant::now() < deadline {
            self.handle_events();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let left = unsent(self);
        let platforms: Vec<Platform> = left.iter().map(|(p, _)| *p).collect();
        let (pending, failed) = left
            .iter()
            .fold((0, 0), |(a, b), (_, (p, f))| (a + p, b + f));
        quit_note_text(&platform_names(&platforms), pending, failed)
    }

    /// Puts text that could not go out back in the input, so nothing typed is lost.
    pub(super) fn hand_back(&mut self, text: String) {
        self.cursor_byte = text.len();
        self.input = text;
    }

    pub(super) fn submit_direct(&mut self, rid: String, msg: String) {
        if as_file_path(&msg).is_some() {
            self.status = "Sending files is not available in direct mode yet".into();
            self.hand_back(msg);
            return;
        }
        let typed = msg.clone();
        // Every command was handled before this point, so a `/word` here is a typo of one;
        // sending it would post the typo to the chat. `//` sends text that starts with `/`.
        let msg = match msg.strip_prefix("//") {
            Some(rest) => format!("/{rest}"),
            None => {
                if let Some(word) = command_word(&msg) {
                    self.status = if matches!(word, "/paste" | "/p" | "/send") {
                        "Sending files is not available in direct mode yet".into()
                    } else {
                        format!("Unknown command {word} (/help lists them; // sends text starting with /)")
                    };
                    self.hand_back(msg);
                    return;
                }
                msg
            }
        };
        let Some((d, id)) = self.connectors.route(&rid) else {
            self.status = NO_CONNECTOR.into();
            self.hand_back(typed);
            return;
        };
        let shown = d.store.messages(&id).len();
        let res = d.send_text(&id, msg);
        // A refusal that left no failed copy in the chat (read-only chat, nothing to send)
        // would otherwise lose the text; a failed copy is kept for /retry instead.
        let kept_in_chat = d.store.messages(&id).len() > shown;
        match res {
            Ok(()) => {
                self.record_send(&rid);
                self.project_messages(&rid);
            }
            Err(e) => {
                self.status = format!("Not sent: {e}");
                if kept_in_chat {
                    self.project_messages(&rid);
                } else {
                    self.hand_back(typed);
                }
            }
        }
    }
}

/// What did not go out, for the terminal after quitting; `place` is where to check.
pub fn quit_note_text(place: &str, pending: usize, failed: usize) -> Option<String> {
    let n = |k: usize| {
        if k == 1 {
            "1 message".to_string()
        } else {
            format!("{k} messages")
        }
    };
    let mut lines = Vec::new();
    if pending > 0 {
        lines.push(format!(
            "{} not confirmed when you quit: check in {place} that {} arrived",
            n(pending),
            if pending == 1 { "it" } else { "they" }
        ));
    }
    if failed > 0 {
        lines.push(format!(
            "{} marked \"not sent\" did not go out, and {} text is not kept",
            n(failed),
            if failed == 1 { "its" } else { "their" }
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_says_which_messages_did_not_go_out() {
        assert_eq!(quit_note_text("Messenger", 0, 0), None);
        assert_eq!(
            quit_note_text("Messenger", 2, 1).unwrap(),
            "2 messages not confirmed when you quit: check in Messenger that they arrived\n\
             1 message marked \"not sent\" did not go out, and its text is not kept"
        );
    }
}
