//! The JSON the browser and the bridge send each other, one object per WebSocket text frame.
//!
//! `Debug` on these types names only the kind of message: they carry message text and the
//! key, which must never reach a log.

use serde::{Deserialize, Serialize};
use std::fmt;

/// What the browser asks for. `chat` is a room id (`messenger:<id>`).
#[derive(Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello {
        key: String,
    },
    Open {
        chat: String,
    },
    Send {
        chat: String,
        /// The browser's own id for the message; the bridge does not use it.
        local: String,
        text: String,
        #[serde(default)]
        reply_to: Option<String>,
    },
    Retry {
        chat: String,
        message: String,
    },
    /// An empty `emoji` removes yours.
    React {
        chat: String,
        message: String,
        emoji: String,
    },
    Edit {
        chat: String,
        message: String,
        text: String,
    },
    Unsend {
        chat: String,
        message: String,
    },
    DeleteForMe {
        chat: String,
        message: String,
    },
    Mute {
        chat: String,
        until_ms: i64,
    },
    MarkRead {
        chat: String,
    },
    /// The person started (`true`, again every few seconds while it lasts) or stopped
    /// typing in `chat`.
    Typing {
        chat: String,
        typing: bool,
    },
    LoadOlder {
        chat: String,
    },
    LoadMoreChats,
    Pin {
        chat: String,
    },
    Unpin {
        chat: String,
    },
    Reconnect,
    Login,
    Logout,
    /// Registers this app as an encrypted-chat device (`<connector> setup-e2ee`).
    SetupEncryption,
}

impl ClientMsg {
    /// One frame from the browser. The error says what was wrong with the frame's shape,
    /// never what was in it.
    pub fn parse(frame: &str) -> Result<ClientMsg, String> {
        serde_json::from_str(frame).map_err(|e| {
            let what = match e.classify() {
                serde_json::error::Category::Io => "unreadable",
                serde_json::error::Category::Syntax => "not JSON",
                serde_json::error::Category::Eof => "cut short",
                serde_json::error::Category::Data => "not a known command",
            };
            format!("bad frame: {what} (column {})", e.column())
        })
    }

    /// The `type` tag.
    pub fn kind(&self) -> &'static str {
        match self {
            ClientMsg::Hello { .. } => "hello",
            ClientMsg::Open { .. } => "open",
            ClientMsg::Send { .. } => "send",
            ClientMsg::Retry { .. } => "retry",
            ClientMsg::React { .. } => "react",
            ClientMsg::Edit { .. } => "edit",
            ClientMsg::Unsend { .. } => "unsend",
            ClientMsg::DeleteForMe { .. } => "delete_for_me",
            ClientMsg::Mute { .. } => "mute",
            ClientMsg::MarkRead { .. } => "mark_read",
            ClientMsg::Typing { .. } => "typing",
            ClientMsg::LoadOlder { .. } => "load_older",
            ClientMsg::LoadMoreChats => "load_more_chats",
            ClientMsg::Pin { .. } => "pin",
            ClientMsg::Unpin { .. } => "unpin",
            ClientMsg::Reconnect => "reconnect",
            ClientMsg::Login => "login",
            ClientMsg::Logout => "logout",
            ClientMsg::SetupEncryption => "setup_encryption",
        }
    }
}

impl fmt::Debug for ClientMsg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ClientMsg::{}", self.kind())
    }
}

/// What the bridge tells the browser.
#[derive(Serialize, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Snapshot {
        self_id: String,
        chats: Vec<Chat>,
        pins: Vec<String>,
        connection: Conn,
        has_more_chats: bool,
    },
    /// Adds the chat, or replaces it.
    Chat {
        chat: Chat,
    },
    ChatRemoved {
        chat: String,
    },
    /// Replaces that chat's loaded messages.
    Messages {
        chat: String,
        messages: Vec<Msg>,
        reached_start: bool,
    },
    /// A live message from someone else.
    Incoming {
        chat: String,
        message: Msg,
    },
    Typing {
        chat: String,
        names: Vec<String>,
    },
    Status {
        connection: Conn,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<Code>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Error {
        code: Code,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        chat: Option<String>,
        /// The browser's own id of the send this refuses.
        #[serde(skip_serializing_if = "Option::is_none")]
        local: Option<String>,
    },
    /// Another tab took over; the socket closes next.
    Replaced,
}

impl ServerMsg {
    /// What a frame that does not parse gets back.
    pub fn bad_request(text: String) -> ServerMsg {
        ServerMsg::Error {
            code: Code::BadRequest,
            text,
            chat: None,
            local: None,
        }
    }

    /// The `type` tag.
    pub fn kind(&self) -> &'static str {
        match self {
            ServerMsg::Snapshot { .. } => "snapshot",
            ServerMsg::Chat { .. } => "chat",
            ServerMsg::ChatRemoved { .. } => "chat_removed",
            ServerMsg::Messages { .. } => "messages",
            ServerMsg::Incoming { .. } => "incoming",
            ServerMsg::Typing { .. } => "typing",
            ServerMsg::Status { .. } => "status",
            ServerMsg::Error { .. } => "error",
            ServerMsg::Replaced => "replaced",
        }
    }

    /// The frame to send.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("wire messages always serialize")
    }
}

impl fmt::Debug for ServerMsg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ServerMsg::{}", self.kind())
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Conn {
    Connecting,
    Connected,
    Reconnecting,
    Offline,
    SignedOut,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    SessionInUse,
    SignedOut,
    Offline,
    Refused,
    SendFailed,
    ActionFailed,
    BadRequest,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub is_group: bool,
    pub participants: Vec<Person>,
    pub last_activity_ms: i64,
    pub unread: usize,
    pub muted_until_ms: i64,
    pub e2ee: bool,
    pub can_send: bool,
    pub pinned: bool,
}

impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Chat({})", self.id)
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Image,
    File,
    Video,
    Audio,
    Unsupported,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Sending,
    Sent,
    Failed,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub who: String,
    pub emoji: String,
}

#[derive(Serialize, Clone, PartialEq, Eq)]
pub struct Msg {
    pub id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub from_me: bool,
    pub ts_ms: i64,
    pub kind: Kind,
    /// Text; a file's name for media; `[kind]` for what cannot be shown.
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub delivery: Delivery,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    pub edited: bool,
    pub reactions: Vec<Reaction>,
    pub seen_by: Vec<String>,
}

impl fmt::Debug for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Msg({}, {:?})", self.id, self.delivery)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_parses() {
        let cases = [
            (r#"{"type":"hello","key":"k"}"#, "hello"),
            (r#"{"type":"open","chat":"messenger:1"}"#, "open"),
            (
                r#"{"type":"send","chat":"messenger:1","local":"c1","text":"hi"}"#,
                "send",
            ),
            (
                r#"{"type":"send","chat":"messenger:1","local":"c1","text":"hi","reply_to":"m1"}"#,
                "send",
            ),
            (
                r#"{"type":"retry","chat":"messenger:1","message":"local:1"}"#,
                "retry",
            ),
            (
                r#"{"type":"react","chat":"messenger:1","message":"m","emoji":""}"#,
                "react",
            ),
            (
                r#"{"type":"edit","chat":"messenger:1","message":"m","text":"x"}"#,
                "edit",
            ),
            (
                r#"{"type":"unsend","chat":"messenger:1","message":"m"}"#,
                "unsend",
            ),
            (
                r#"{"type":"delete_for_me","chat":"messenger:1","message":"m"}"#,
                "delete_for_me",
            ),
            (
                r#"{"type":"mute","chat":"messenger:1","until_ms":-1}"#,
                "mute",
            ),
            (r#"{"type":"mark_read","chat":"messenger:1"}"#, "mark_read"),
            (
                r#"{"type":"load_older","chat":"messenger:1"}"#,
                "load_older",
            ),
            (r#"{"type":"load_more_chats"}"#, "load_more_chats"),
            (r#"{"type":"pin","chat":"messenger:1"}"#, "pin"),
            (r#"{"type":"unpin","chat":"messenger:1"}"#, "unpin"),
            (r#"{"type":"reconnect"}"#, "reconnect"),
            (r#"{"type":"login"}"#, "login"),
            (r#"{"type":"logout"}"#, "logout"),
        ];
        for (frame, kind) in cases {
            let m = ClientMsg::parse(frame).unwrap_or_else(|e| panic!("{frame}: {e}"));
            assert_eq!(m.kind(), kind);
        }
        assert_eq!(
            ClientMsg::parse(
                r#"{"type":"send","chat":"messenger:1","local":"c1","text":"hi","reply_to":"m1"}"#
            )
            .unwrap(),
            ClientMsg::Send {
                chat: "messenger:1".into(),
                local: "c1".into(),
                text: "hi".into(),
                reply_to: Some("m1".into()),
            }
        );
    }

    #[test]
    fn a_bad_frame_never_echoes_what_was_in_it() {
        for frame in [
            "{nope",
            r#"{"type":"mute","chat":"messenger:1","until_ms":"bí mật"}"#,
            r#"{"type":"bí mật"}"#,
            r#"{"type":"send","chat":"messenger:1","text":"bí mật"}"#,
            "",
        ] {
            let e = ClientMsg::parse(frame).unwrap_err();
            assert!(e.starts_with("bad frame: "), "{e}");
            assert!(!e.contains("bí mật"), "{e}");
        }
    }

    #[test]
    fn debug_shows_only_the_kind() {
        let m = ClientMsg::parse(r#"{"type":"hello","key":"secretkey"}"#).unwrap();
        assert_eq!(format!("{m:?}"), "ClientMsg::hello");
        let s = ServerMsg::Error {
            code: Code::Refused,
            text: "no".into(),
            chat: None,
            local: None,
        };
        assert_eq!(format!("{s:?}"), "ServerMsg::error");
    }

    #[test]
    fn server_messages_have_the_wire_shape() {
        let s = ServerMsg::Status {
            connection: Conn::Offline,
            code: Some(Code::SessionInUse),
            text: None,
        };
        assert_eq!(
            s.to_json(),
            r#"{"type":"status","connection":"offline","code":"session_in_use"}"#
        );
        assert_eq!(ServerMsg::Replaced.to_json(), r#"{"type":"replaced"}"#);
        assert_eq!(
            ServerMsg::bad_request("x".into()).to_json(),
            r#"{"type":"error","code":"bad_request","text":"x"}"#
        );
        let m = Msg {
            id: "m1".into(),
            sender_id: "7".into(),
            sender_name: "Lan".into(),
            from_me: false,
            ts_ms: 5,
            kind: Kind::Image,
            text: "a.png".into(),
            name: Some("a.png".into()),
            delivery: Delivery::Sent,
            error: None,
            reply_to: None,
            edited: false,
            reactions: vec![Reaction {
                who: "Minh".into(),
                emoji: "👍".into(),
            }],
            seen_by: vec![],
        };
        let v: serde_json::Value = serde_json::from_str(
            &ServerMsg::Incoming {
                chat: "messenger:1".into(),
                message: m,
            }
            .to_json(),
        )
        .unwrap();
        assert_eq!(v["type"], "incoming");
        assert_eq!(v["message"]["kind"], "image");
        assert_eq!(v["message"]["delivery"], "sent");
        assert_eq!(v["message"]["reactions"][0]["who"], "Minh");
        assert!(v["message"].get("error").is_none());
        let c = Chat {
            id: "messenger:1".into(),
            title: "Lan".into(),
            is_group: false,
            participants: vec![Person {
                id: "7".into(),
                name: "Lan".into(),
            }],
            last_activity_ms: 1,
            unread: 2,
            muted_until_ms: 0,
            e2ee: false,
            can_send: true,
            pinned: true,
        };
        let v: serde_json::Value =
            serde_json::from_str(&ServerMsg::Chat { chat: c }.to_json()).unwrap();
        assert_eq!(v["type"], "chat");
        assert_eq!(v["chat"]["participants"][0]["name"], "Lan");
        assert_eq!(v["chat"]["pinned"], true);
    }
}
