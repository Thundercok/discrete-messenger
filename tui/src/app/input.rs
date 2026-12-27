//! Editing the input line, @-completion and scrolling.

use super::*;
use unicode_segmentation::UnicodeSegmentation;

impl App {
    // --- Input editing (with readline shortcuts) ---

    /// Tab after `@` and the start of a member's name, in a group: one fitting
    /// member completes to `@` and their whole name; several are listed on the status line.
    /// False when there is no `@` word at the cursor, so Tab keeps its other meaning.
    pub fn complete_mention(&mut self) -> bool {
        let Some(cur) = self.current_room.clone() else {
            return false;
        };
        let before = &self.input[..self.cursor_byte];
        let Some(at) = before.rfind('@') else {
            return false;
        };
        let starts = before[..at]
            .chars()
            .last()
            .is_none_or(|c| c.is_whitespace() || c == '(');
        let typed = &before[at + 1..];
        if !starts || typed.chars().any(|c| !c.is_alphanumeric()) {
            return false;
        }
        let names: Vec<String> = self
            .connectors
            .route_ref(&cur)
            .and_then(|(d, id)| {
                d.store
                    .conversation(&id)
                    .map(|c| mention_candidates(&c.participants, typed))
            })
            .unwrap_or_default();
        match names.as_slice() {
            [] => {
                self.status = format!("Nobody in this chat has a name starting “{typed}”");
            }
            [one] => {
                let done = format!("@{one} ");
                self.input.replace_range(at..self.cursor_byte, &done);
                self.cursor_byte = at + done.len();
            }
            many => {
                let shown: Vec<&str> = many.iter().take(5).map(String::as_str).collect();
                let more = many.len().saturating_sub(5);
                self.status = if more > 0 {
                    format!("Tab: type more of {} … and {more} more", shown.join(", "))
                } else {
                    format!("Tab: type more of {}", shown.join(", "))
                };
            }
        }
        true
    }

    /// Scrolls toward older messages. At the top of a chat the next older page
    /// is asked for, so reading back needs no `/older`.
    /// After a key or paste: tells each connector whether this account is typing in the
    /// open chat (`Direct::sync_typing`). A command being written is not typing.
    pub fn sync_typing(&mut self, now: std::time::Instant) {
        let text = self.input.trim();
        let key = self
            .current_room
            .as_deref()
            .filter(|_| !text.is_empty() && !text.starts_with('/'))
            .and_then(super::connectors::ChatKey::parse);
        for (p, d) in &mut self.connectors.list {
            let active = key.as_ref().filter(|k| k.platform == *p).map(|k| &k.id);
            d.sync_typing(active, now);
        }
    }

    pub fn scroll_up(&mut self, n: u16) {
        let max = self.max_scroll.get();
        let at_top = self.scroll_from_bottom >= max;
        self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(n).min(max);
        if !at_top {
            return;
        }
        let rid = self.current_room.clone();
        if let Some((d, id)) = rid.and_then(|r| self.connectors.route(&r)) {
            if let Ok(true) = d.load_older(&id) {
                self.status = "Loading older messages…".into();
            }
        }
    }

    pub fn scroll_down(&mut self, n: u16) {
        self.scroll_from_bottom = self
            .scroll_from_bottom
            .min(self.max_scroll.get())
            .saturating_sub(n);
    }

    /// A pasted block keeps its line breaks, so a multi-line message goes out
    /// as one message with its lines. Login cookies and slash commands stay on
    /// one line.
    pub fn handle_paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let one_line =
            self.input.starts_with('/') || (self.input.is_empty() && text.starts_with('/'));
        let text = if one_line {
            text.replace("\\\n", " ").replace('\n', " ")
        } else {
            text.trim_end_matches('\n').to_string()
        };
        for c in text.chars() {
            self.insert_char(c);
        }
    }

    /// Inserts a line break (^J or Alt+Enter), except in login or a slash command.
    pub fn insert_newline(&mut self) {
        if !self.input.starts_with('/') {
            self.insert_char('\n');
        }
    }

    /// The input as shown in its one-line box: each line break is drawn as ↵,
    /// one column wide, so cursor columns stay the same as char counts.
    pub fn input_display(&self) -> String {
        self.input
            .chars()
            .map(|c| if c == '\n' { '↵' } else { c })
            .collect()
    }

    pub fn insert_char(&mut self, c: char) {
        self.input.insert(self.cursor_byte, c);
        self.cursor_byte += c.len_utf8();
    }

    pub fn backspace(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        let prev = self.input[..self.cursor_byte]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.input.drain(prev..self.cursor_byte);
        self.cursor_byte = prev;
    }

    pub fn delete_forward(&mut self) {
        if self.cursor_byte >= self.input.len() {
            return;
        }
        if let Some(c) = self.input[self.cursor_byte..].chars().next() {
            self.input
                .drain(self.cursor_byte..self.cursor_byte + c.len_utf8());
        }
    }

    /// One letter or emoji back: a grapheme ("👍🏽", "e" with its marks), not one char.
    pub fn move_cursor_left(&mut self) {
        self.cursor_byte = self.input[..self.cursor_byte]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
    }

    pub fn move_cursor_right(&mut self) {
        if let Some(g) = self.input[self.cursor_byte..].graphemes(true).next() {
            self.cursor_byte += g.len();
        }
    }

    pub fn move_cursor_home(&mut self) {
        self.cursor_byte = 0;
    }

    pub fn move_cursor_end(&mut self) {
        self.cursor_byte = self.input.len();
    }

    pub fn delete_word_back(&mut self) {
        if self.cursor_byte == 0 {
            return;
        }
        let before = &self.input[..self.cursor_byte];
        let trimmed_end = before.trim_end_matches(|c: char| c.is_whitespace()).len();
        let word_start = before[..trimmed_end]
            .rfind(|c: char| c.is_whitespace())
            .map(|i| i + before[i..].chars().next().map_or(1, |c| c.len_utf8()))
            .unwrap_or(0);
        self.input.drain(word_start..self.cursor_byte);
        self.cursor_byte = word_start;
    }

    pub fn kill_to_end(&mut self) {
        self.input.truncate(self.cursor_byte);
    }

    pub fn kill_to_start(&mut self) {
        self.input.drain(..self.cursor_byte);
        self.cursor_byte = 0;
    }
}

/// Display names of members whose name, or a word of it, starts with `typed` (any case),
/// named members only, sorted and without repeats. Typed without accents it matches
/// Vietnamese names with them ("duc" finds "Đức"); typed with accents it matches only
/// those accents, so "Lân" can still be told from "Lan".
pub(super) fn mention_candidates(
    people: &[crate::aio_core::Participant],
    typed: &str,
) -> Vec<String> {
    let lower = typed.to_lowercase();
    let key = |s: &str| search_form(typed, s);
    let mut out: Vec<String> = people
        .iter()
        .filter(|p| !p.display_name.trim().is_empty() && p.display_name != p.id)
        .filter(|p| {
            key(&p.display_name).starts_with(&lower)
                || p.display_name
                    .split_whitespace()
                    .any(|w| key(w).starts_with(&lower))
        })
        .map(|p| p.display_name.clone())
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn tags_complete_with_or_without_vietnamese_accents() {
        let p = |id: &str, name: &str| crate::aio_core::Participant {
            id: id.into(),
            display_name: name.into(),
        };
        let people = [p("1", "Đức Anh"), p("2", "Lân"), p("3", "Lan"), p("4", "4")];
        assert_eq!(mention_candidates(&people, "duc"), ["Đức Anh"]);
        assert_eq!(mention_candidates(&people, "Đức"), ["Đức Anh"]);
        assert_eq!(mention_candidates(&people, "lan"), ["Lan", "Lân"]);
        assert_eq!(mention_candidates(&people, "lân"), ["Lân"]);
        assert_eq!(mention_candidates(&people, "anh"), ["Đức Anh"]);
        assert!(mention_candidates(&people, "4").is_empty());
    }

    #[test]
    fn readline_editing_handles_vietnamese_utf8() {
        let mut app = test_app();
        app.handle_paste("xin chào thế giới");
        app.delete_word_back();
        assert_eq!(app.input, "xin chào thế ");
        app.move_cursor_home();
        assert_eq!(app.cursor_byte, 0);
        app.move_cursor_right();
        app.delete_forward();
        assert_eq!(app.input, "xn chào thế ");
        app.move_cursor_end();
        app.move_cursor_left();
        app.kill_to_end();
        assert_eq!(app.input, "xn chào thế");
        app.move_cursor_left();
        app.kill_to_start();
        assert_eq!(app.input, "ế");
    }

    /// ← and → step over a whole emoji ("👍🏽" is two chars, a ZWJ family five), so the
    /// cursor never stops inside one and typing never splits it.
    #[test]
    fn arrows_step_over_whole_emoji() {
        let mut app = test_app();
        app.handle_paste("a👍🏽👨‍👩‍👧b");
        app.move_cursor_left();
        app.move_cursor_left();
        assert_eq!(&app.input[app.cursor_byte..], "👨‍👩‍👧b");
        app.move_cursor_left();
        assert_eq!(&app.input[app.cursor_byte..], "👍🏽👨‍👩‍👧b");
        app.move_cursor_right();
        assert_eq!(&app.input[app.cursor_byte..], "👨‍👩‍👧b");
        app.insert_char('x');
        assert_eq!(app.input, "a👍🏽x👨‍👩‍👧b");
        // A decomposed Vietnamese letter is one step too.
        let mut app = test_app();
        app.handle_paste("Nguye\u{302}\u{303}n");
        app.move_cursor_left();
        app.move_cursor_left();
        assert_eq!(&app.input[app.cursor_byte..], "e\u{302}\u{303}n");
    }

    #[test]
    fn a_pasted_block_keeps_its_lines_but_commands_and_login_stay_flat() {
        let mut app = test_app();
        app.handle_paste("dòng một\r\ndòng hai\n");
        assert_eq!(app.input, "dòng một\ndòng hai");
        assert_eq!(app.input_display(), "dòng một↵dòng hai");
        assert_eq!(
            app.input_display().chars().count(),
            app.input.chars().count()
        );
        app.insert_newline();
        app.insert_char('3');
        assert_eq!(app.input, "dòng một\ndòng hai\n3");

        let mut app = test_app();
        app.handle_paste("/send a\nb");
        assert_eq!(app.input, "/send a b");
        app.insert_newline();
        assert_eq!(app.input, "/send a b");
    }
}
