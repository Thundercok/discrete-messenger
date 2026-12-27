//! Local message store: encrypted chats have no server history, so decrypted messages are kept
//! here, the newest `KEEP` per chat, one JSON line each, 0600, under a directory per account.
//! File names are hashes: no chat or account id appears on disk.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::{elog, h8, h16};
use crate::session::atomic_write;
use crate::wire::WireMessage;

/// Messages kept per chat.
pub const KEEP: usize = 500;

pub struct MsgStore {
    /// This account's directory; `None` keeps nothing.
    dir: Option<PathBuf>,
    /// Chats read so far, oldest message first.
    chats: HashMap<String, Vec<WireMessage>>,
}

impl MsgStore {
    pub fn open(root: &Path, account: &str) -> MsgStore {
        MsgStore {
            dir: Some(root.join(h16(account))),
            chats: HashMap::new(),
        }
    }

    /// No data directory: messages are shown but not kept.
    pub fn disabled() -> MsgStore {
        MsgStore {
            dir: None,
            chats: HashMap::new(),
        }
    }

    fn file(dir: &Path, conversation: &str) -> PathBuf {
        dir.join(format!("{}.jsonl", h16(conversation)))
    }

    /// The chat's messages, read from disk the first time. Unreadable lines (bad JSON, bytes
    /// that are not UTF-8) are skipped. `None` when the file exists but cannot be read now:
    /// nothing is cached, so a later call tries again, and nothing may overwrite it.
    fn chat(&mut self, conversation: &str) -> Option<&mut Vec<WireMessage>> {
        if !self.chats.contains_key(conversation) {
            let msgs = match &self.dir {
                None => Vec::new(),
                Some(dir) => match fs::read(Self::file(dir, conversation)) {
                    Ok(raw) => parse(&String::from_utf8_lossy(&raw), conversation),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                    Err(e) => {
                        elog!(
                            "cannot read stored messages of chat {}: {}",
                            h8(conversation),
                            e.kind()
                        );
                        return None;
                    }
                },
            };
            self.chats.insert(conversation.to_owned(), msgs);
        }
        self.chats.get_mut(conversation)
    }

    /// Adds or replaces (same id) a message, keeps the newest `KEEP` and rewrites the chat's
    /// file. The error never quotes the message.
    pub fn put(&mut self, msg: &WireMessage) -> Result<(), String> {
        let Some(dir) = self.dir.clone() else {
            return Ok(());
        };
        let Some(chat) = self.chat(&msg.conversation) else {
            return Err("stored messages of this chat cannot be read; not overwritten".into());
        };
        match chat.iter_mut().find(|m| m.id == msg.id) {
            Some(old) => *old = msg.clone(),
            None => chat.push(msg.clone()),
        }
        sort(chat);
        if chat.len() > KEEP {
            chat.drain(..chat.len() - KEEP);
        }
        let mut out = String::new();
        for m in chat.iter() {
            out.push_str(&serde_json::to_string(m).map_err(|e| e.to_string())?);
            out.push('\n');
        }
        for d in [dir.parent(), Some(dir.as_path())].into_iter().flatten() {
            fs::create_dir_all(d).map_err(|e| e.kind().to_string())?;
            let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700));
        }
        atomic_write(&Self::file(&dir, &msg.conversation), out.as_bytes())
            .map_err(|e| e.to_string())
    }

    pub fn get(&mut self, conversation: &str, id: &str) -> Option<WireMessage> {
        self.dir.as_ref()?;
        self.chat(conversation)?
            .iter()
            .find(|m| m.id == id)
            .cloned()
    }

    /// Up to `limit` messages older than `before_ms` (all when `None`), oldest first, and
    /// whether nothing older is left. A page never starts inside a run of messages with the
    /// same time (it may then hold more than `limit`): the next page is asked for by its
    /// oldest time, exclusive, and would skip the rest of that run.
    pub fn page(
        &mut self,
        conversation: &str,
        before_ms: Option<i64>,
        limit: usize,
    ) -> (Vec<WireMessage>, bool) {
        let Some(chat) = self.chat(conversation) else {
            return (Vec::new(), true);
        };
        let end = before_ms.map_or(chat.len(), |b| chat.partition_point(|m| m.ts_ms < b));
        let mut start = end.saturating_sub(limit);
        while start > 0 && start < end && chat[start - 1].ts_ms == chat[start].ts_ms {
            start -= 1;
        }
        (chat[start..end].to_vec(), start == 0)
    }
}

/// Stored lines, oldest first; lines that do not parse are skipped and counted in the log.
fn parse(raw: &str, conversation: &str) -> Vec<WireMessage> {
    let mut skipped = 0;
    let mut msgs: Vec<WireMessage> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let m = serde_json::from_str(l).ok();
            skipped += usize::from(m.is_none());
            m
        })
        .collect();
    if skipped > 0 {
        elog!(
            "skipped {skipped} unreadable stored messages in chat {}",
            h8(conversation)
        );
    }
    sort(&mut msgs);
    msgs
}

fn sort(msgs: &mut [WireMessage]) {
    msgs.sort_by(|a, b| a.ts_ms.cmp(&b.ts_ms).then_with(|| a.id.cmp(&b.id)));
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::e2ee::recv::test_support::tempdir;
    use crate::wire::{WireContent, WireMessage, WireParticipant};

    fn msg(conv: &str, n: i64) -> WireMessage {
        WireMessage {
            id: format!("m{n}"),
            conversation: conv.into(),
            sender: WireParticipant {
                id: "200".into(),
                name: None,
            },
            from_me: false,
            ts_ms: 1_000 + n,
            content: WireContent::Text {
                text: format!("t{n}"),
            },
            reply_to: None,
            edited: false,
        }
    }

    #[test]
    fn store_keeps_the_newest_500_0600_and_pages_back() {
        let root = tempdir("msgstore");
        let mut s = MsgStore::open(&root, "100");
        for n in 0..510 {
            s.put(&msg("7", n)).unwrap();
        }
        let (page, start) = s.page("7", None, 50);
        assert_eq!(page.len(), 50);
        assert_eq!(page.first().unwrap().id, "m460");
        assert_eq!(page.last().unwrap().id, "m509");
        assert!(!start);

        // A fresh store reads the same file back, and paging reaches the start.
        let mut s = MsgStore::open(&root, "100");
        let mut before = None;
        let mut seen = 0;
        loop {
            let (page, start) = s.page("7", before, 120);
            seen += page.len();
            if start {
                assert_eq!(page.first().unwrap().id, "m10");
                break;
            }
            before = Some(page.first().unwrap().ts_ms);
        }
        assert_eq!(seen, KEEP);

        let file = std::fs::read_dir(root.join(crate::e2ee::h16("100")))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .unwrap();
        assert!(!file.to_string_lossy().contains("/7.jsonl"));
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
    }

    #[test]
    fn an_upsert_replaces_by_id() {
        let root = tempdir("msgstore");
        let mut s = MsgStore::open(&root, "100");
        s.put(&msg("7", 1)).unwrap();
        let mut edited = msg("7", 1);
        edited.content = WireContent::Text { text: "new".into() };
        edited.edited = true;
        s.put(&edited).unwrap();
        assert_eq!(s.page("7", None, 10).0, vec![edited.clone()]);
        assert_eq!(MsgStore::open(&root, "100").get("7", "m1"), Some(edited));
    }

    #[test]
    fn stores_of_two_accounts_never_mix() {
        let root = tempdir("msgstore");
        MsgStore::open(&root, "100").put(&msg("7", 1)).unwrap();
        let mut other = MsgStore::open(&root, "300");
        assert_eq!(other.get("7", "m1"), None);
        assert_eq!(other.page("7", None, 10), (Vec::new(), true));
    }

    #[test]
    fn paging_back_never_skips_messages_that_share_a_millisecond() {
        // The host asks for the page before its oldest message's time (exclusive): a page
        // that started inside a run of same-time messages lost the rest of that run.
        let root = tempdir("msgstore");
        let mut s = MsgStore::open(&root, "100");
        for n in 0..6 {
            let mut m = msg("7", n);
            m.ts_ms = if (1..=4).contains(&n) {
                2_000
            } else {
                1_000 + n
            };
            s.put(&m).unwrap();
        }
        let mut before = None;
        let mut seen = Vec::new();
        loop {
            let (page, start) = s.page("7", before, 2);
            assert!(
                !page.is_empty() || start,
                "an empty page that is not the start"
            );
            seen.extend(page.iter().map(|m| m.id.clone()));
            if start {
                break;
            }
            before = Some(page.first().unwrap().ts_ms);
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen, ["m0", "m1", "m2", "m3", "m4", "m5"]);
    }

    /// One line with bytes that are not UTF-8 (a damaged disk block, an editor) is skipped
    /// like any unreadable line; it used to make the whole file read as empty, and the next
    /// message then rewrote the file with itself alone.
    #[test]
    fn a_line_that_is_not_utf8_costs_only_that_line() {
        let root = tempdir("msgstore");
        let mut s = MsgStore::open(&root, "100");
        s.put(&msg("7", 1)).unwrap();
        s.put(&msg("7", 2)).unwrap();
        let file = MsgStore::file(&root.join(crate::e2ee::h16("100")), "7");
        let mut raw = std::fs::read(&file).unwrap();
        raw.extend_from_slice(b"{\"id\":\"m3\",\xff\xfe}\n");
        std::fs::write(&file, raw).unwrap();

        let mut s = MsgStore::open(&root, "100");
        s.put(&msg("7", 4)).unwrap();
        let ids: Vec<String> = s.page("7", None, 10).0.into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["m1", "m2", "m4"]);
        let ids: Vec<String> = MsgStore::open(&root, "100")
            .page("7", None, 10)
            .0
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["m1", "m2", "m4"], "kept on disk too");
    }

    #[test]
    fn a_disabled_store_keeps_nothing() {
        let mut s = MsgStore::disabled();
        s.put(&msg("7", 1)).unwrap();
        assert_eq!(s.get("7", "m1"), None);
    }
}
