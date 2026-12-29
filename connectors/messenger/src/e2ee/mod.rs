//! Encrypted Messenger chats: a second link beside the LightSpeed socket. See
//! docs/superpowers/specs/2026-12-24-messenger-e2ee-design.md and
//! docs/messenger-e2ee-spike-report.md.
//!
//! Rules for everything in here: keys, the CAT, cookies and message text never reach a log
//! line, an error text or stderr; ids in logs are `h8` hashes.

#![allow(dead_code)]

pub mod armadillo;
pub mod auth;
pub mod bridge;
pub mod link;
pub mod msgstore;
pub mod recv;
pub mod register;
pub mod send;
pub mod socket;
pub mod store;

#[cfg(test)]
mod edge_tests;

use std::path::PathBuf;

use armadillo::Outgoing;
use auth::E2eeAuth;
use recv::Inbound;
use socket::Jid;

use sha2::{Digest, Sha256};

macro_rules! elog {
    ($($arg:tt)*) => { eprintln!("dm-messenger-connector: e2ee: {}", crate::run::one_line(&format!($($arg)*))) };
}
pub(crate) use elog;

/// To the link task.
#[derive(Debug)]
pub enum E2eeCmd {
    /// A fresh page's CAT, after `E2eeEvent::NeedAuth` or a page reload.
    Auth(E2eeAuth),
    /// Send `out` to the 1:1 chat or group `chat` (a non-AD jid). `local` comes back in
    /// `Sent` or `SendFailed`.
    Send {
        local: u64,
        chat: Jid,
        out: Outgoing,
    },
    /// Ask how many encrypted devices these users (fbids) have; answered with `Devices`.
    Devices {
        users: Vec<String>,
    },
    /// Ask who is in `group`; answered with `Devices`, the group's id as `user` and its
    /// member count as `count`.
    Members {
        group: Jid,
    },
    /// A read receipt for `ids` in `chat`; `sender` (non-AD) in a group, where each
    /// sender's messages get their own receipt.
    Read {
        chat: Jid,
        sender: Option<Jid>,
        ids: Vec<String>,
        ts_s: i64,
    },
    /// This account is typing in `chat`, or stopped.
    Typing {
        chat: Jid,
        typing: bool,
    },
    Shutdown,
}

/// From the link task.
#[derive(Debug)]
pub enum E2eeEvent {
    /// The status line: `None` when the link is up, else why encrypted chats are off.
    Note(Option<&'static str>),
    Inbound(Box<Inbound>),
    /// The CAT is old or was refused: the run loop should load the page and send `Auth`.
    NeedAuth,
    /// The server took the message `id` sent for `local`.
    Sent {
        local: u64,
        id: String,
        ts_ms: i64,
    },
    /// `error` is shown to the person; it never quotes the message.
    SendFailed {
        local: u64,
        error: String,
    },
    Devices {
        user: String,
        count: usize,
    },
}

pub const RECONNECTING: &str = "encrypted chats reconnecting…";
pub const CONNECTING: &str = "encrypted chats connecting…";
pub const NO_AUTH: &str = "encrypted chats are unavailable: the Messenger page did not offer them";
pub const STOPPED: &str = "encrypted chats stopped: restart discreet-messenger";
pub const NOT_CONNECTED: &str = "encrypted chats are not connected; the message was not sent";
pub const NO_ANSWER: &str =
    "the server did not confirm the message; it may still have been delivered";

fn hash_hex(s: &str, n: usize) -> String {
    Sha256::digest(s.as_bytes())[..n]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// An id as it may appear in a log line: the first 4 bytes of its sha256, in hex.
pub fn h8(s: &str) -> String {
    hash_hex(s, 4)
}

/// An id as it may appear in a file name: the first 8 bytes of its sha256, in hex.
pub fn h16(s: &str) -> String {
    hash_hex(s, 8)
}

/// `$XDG_DATA_HOME/discreet-messenger/messenger`, else `~/.local/share/discreet-messenger/messenger`.
pub fn data_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x),
        None => {
            PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?).join(".local/share")
        }
    };
    Some(base.join("discreet-messenger/messenger"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_short_hex_and_stable() {
        assert_eq!(h8("abc"), "ba7816bf");
        assert_eq!(h16("abc"), "ba7816bf8f01cfea");
    }
}
