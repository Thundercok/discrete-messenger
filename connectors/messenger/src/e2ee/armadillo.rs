//! Messenger's encrypted message payload ("armadillo"): `MessageTransport` → `MessageApplication`
//! → `ConsumerApplication`, each wrapping the next as versioned bytes. Field numbers are those of
//! whatsmeow's protobufs (copied in `proto/`, MPL-2.0); decoding follows whatsmeow's
//! `armadillomessage.go`, encoding its `sendfb.go`, with only the fields used here. A oneof is
//! declared as its separate optional fields, which reads and writes the same bytes.

use prost::Message;

/// What a decrypted message says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text {
        text: String,
        reply_to: Option<String>,
    },
    /// An attachment or other non-text content, shown as a placeholder.
    Media {
        kind: &'static str,
        name: Option<String>,
        mime: Option<String>,
        caption: Option<String>,
        reply_to: Option<String>,
    },
    Edit {
        target: String,
        text: String,
    },
    /// Unsent for everyone.
    Revoke {
        target: String,
    },
    /// An empty emoji takes a reaction back.
    Reaction {
        target: String,
        emoji: String,
    },
    /// Nothing to show: a transport-only message, or content not ported. The text says which,
    /// for the log; it never quotes the message.
    Other(String),
}

#[derive(Debug)]
pub struct Decoded {
    pub content: Content,
    /// The chat's disappearing-message timer, when set: such messages are never stored.
    pub ephemeral_s: Option<u32>,
    /// A sender key for a group: (group id, axolotl SKDM bytes).
    pub skdm: Option<(String, Vec<u8>)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ArmadilloError {
    Decode(&'static str),
    Version(&'static str, i32),
}

impl std::fmt::Display for ArmadilloError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Decode(layer) => write!(f, "{layer} does not decode"),
            Self::Version(layer, v) => write!(f, "{layer} version {v} is not the one ported"),
        }
    }
}

/// The message a reply or reaction points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub id: String,
    pub sender: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outgoing {
    Text {
        text: String,
        reply_to: Option<Quote>,
    },
    Reaction {
        target: Quote,
        emoji: String,
    },
    Edit {
        target: String,
        text: String,
    },
    Revoke {
        target: String,
    },
}

/// `MessageApplication`'s version for Messenger (Instagram's is 3).
const FB_MESSAGE_APPLICATION: i32 = 2;
const CONSUMER_APPLICATION: i32 = 1;
/// Every media transport is at version 1.
const MEDIA_TRANSPORT: i32 = 1;
const BACKUP_UPSERT: i32 = 1;

#[derive(Clone, PartialEq, Message)]
struct SubProtocol {
    #[prost(bytes = "vec", optional, tag = "1")]
    payload: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "2")]
    version: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct MessageTransport {
    #[prost(message, optional, tag = "1")]
    payload: Option<TransportPayload>,
    #[prost(message, optional, tag = "2")]
    protocol: Option<Protocol>,
}

#[derive(Clone, PartialEq, Message)]
struct TransportPayload {
    #[prost(message, optional, tag = "1")]
    application_payload: Option<SubProtocol>,
    #[prost(int32, optional, tag = "3")]
    future_proof: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct Protocol {
    #[prost(message, optional, tag = "1")]
    integral: Option<Integral>,
    #[prost(message, optional, tag = "2")]
    ancillary: Option<Ancillary>,
}

#[derive(Clone, PartialEq, Message)]
struct Integral {
    #[prost(bytes = "vec", optional, tag = "1")]
    padding: Option<Vec<u8>>,
    #[prost(message, optional, tag = "2")]
    dsm: Option<DeviceSentMessage>,
}

#[derive(Clone, PartialEq, Message)]
struct DeviceSentMessage {
    #[prost(string, optional, tag = "1")]
    destination_jid: Option<String>,
    #[prost(string, optional, tag = "2")]
    phash: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct Ancillary {
    #[prost(message, optional, tag = "2")]
    skdm: Option<Skdm>,
    #[prost(message, optional, tag = "5")]
    backup_directive: Option<BackupDirective>,
}

#[derive(Clone, PartialEq, Message)]
struct Skdm {
    #[prost(string, optional, tag = "1")]
    group_id: Option<String>,
    #[prost(bytes = "vec", optional, tag = "2")]
    axolotl: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
struct BackupDirective {
    #[prost(string, optional, tag = "1")]
    message_id: Option<String>,
    #[prost(int32, optional, tag = "2")]
    action_type: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
struct MessageApplication {
    #[prost(message, optional, tag = "1")]
    payload: Option<ApplicationPayload>,
    #[prost(message, optional, tag = "2")]
    metadata: Option<ApplicationMetadata>,
}

#[derive(Clone, PartialEq, Message)]
struct ApplicationPayload {
    #[prost(message, optional, tag = "4")]
    sub_protocol: Option<SubProtocolPayload>,
}

#[derive(Clone, PartialEq, Message)]
struct SubProtocolPayload {
    #[prost(message, optional, tag = "2")]
    consumer_message: Option<SubProtocol>,
    #[prost(message, optional, tag = "7")]
    armadillo: Option<SubProtocol>,
}

#[derive(Clone, PartialEq, Message)]
struct ApplicationMetadata {
    #[prost(message, optional, tag = "1")]
    chat_ephemeral_setting: Option<EphemeralSetting>,
    #[prost(bytes = "vec", optional, tag = "8")]
    franking_key: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "9")]
    franking_version: Option<i32>,
    #[prost(message, optional, tag = "10")]
    quoted_message: Option<QuotedMessage>,
}

#[derive(Clone, PartialEq, Message)]
struct EphemeralSetting {
    #[prost(uint32, optional, tag = "2")]
    ephemeral_expiration: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
struct QuotedMessage {
    #[prost(string, optional, tag = "1")]
    stanza_id: Option<String>,
    #[prost(string, optional, tag = "3")]
    participant: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ConsumerApplication {
    #[prost(message, optional, tag = "1")]
    payload: Option<ConsumerPayload>,
}

#[derive(Clone, PartialEq, Message)]
struct ConsumerPayload {
    #[prost(message, optional, tag = "1")]
    content: Option<ConsumerContent>,
    #[prost(message, optional, tag = "2")]
    application_data: Option<ApplicationData>,
}

#[derive(Clone, PartialEq, Message)]
struct ApplicationData {
    #[prost(message, optional, tag = "1")]
    revoke: Option<Keyed>,
}

#[derive(Clone, PartialEq, Message)]
struct Keyed {
    #[prost(message, optional, tag = "1")]
    key: Option<MessageKey>,
}

#[derive(Clone, PartialEq, Message)]
struct MessageKey {
    #[prost(bool, optional, tag = "2")]
    from_me: Option<bool>,
    #[prost(string, optional, tag = "3")]
    id: Option<String>,
    #[prost(string, optional, tag = "4")]
    participant: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct MessageText {
    #[prost(string, optional, tag = "1")]
    text: Option<String>,
}

/// `ExtendedTextMessage`: the text first.
#[derive(Clone, PartialEq, Message)]
struct Captioned1 {
    #[prost(message, optional, tag = "1")]
    text: Option<MessageText>,
}

/// `LiveLocationMessage`: a caption as field 5.
#[derive(Clone, PartialEq, Message)]
struct Captioned5 {
    #[prost(message, optional, tag = "5")]
    caption: Option<MessageText>,
}

#[derive(Clone, PartialEq, Message)]
struct Reaction {
    #[prost(message, optional, tag = "1")]
    key: Option<MessageKey>,
    #[prost(string, optional, tag = "2")]
    text: Option<String>,
    #[prost(int64, optional, tag = "4")]
    sender_timestamp_ms: Option<i64>,
}

#[derive(Clone, PartialEq, Message)]
struct Edit {
    #[prost(message, optional, tag = "1")]
    key: Option<MessageKey>,
    #[prost(message, optional, tag = "2")]
    message: Option<MessageText>,
    #[prost(int64, optional, tag = "3")]
    timestamp_ms: Option<i64>,
}

/// `ImageMessage` and `VideoMessage`: the transport, then a caption.
#[derive(Clone, PartialEq, Message)]
struct CaptionedMedia {
    #[prost(message, optional, tag = "1")]
    media: Option<SubProtocol>,
    #[prost(message, optional, tag = "2")]
    caption: Option<MessageText>,
}

/// `AudioMessage`, `StickerMessage` and `DocumentMessage`: the transport, then a file name
/// for a document (an audio's field 2 is a bool, read here as absent).
#[derive(Clone, PartialEq, Message)]
struct FileMedia {
    #[prost(message, optional, tag = "1")]
    media: Option<SubProtocol>,
}

#[derive(Clone, PartialEq, Message)]
struct DocumentMessage {
    #[prost(message, optional, tag = "1")]
    media: Option<SubProtocol>,
    #[prost(string, optional, tag = "2")]
    file_name: Option<String>,
}

/// Every `waMediaTransport.*Transport`: `integral.transport` → `WAMediaTransport`.
#[derive(Clone, PartialEq, Message)]
struct KindTransport {
    #[prost(message, optional, tag = "1")]
    integral: Option<KindIntegral>,
}

#[derive(Clone, PartialEq, Message)]
struct KindIntegral {
    #[prost(message, optional, tag = "1")]
    transport: Option<WaMediaTransport>,
}

#[derive(Clone, PartialEq, Message)]
struct WaMediaTransport {
    #[prost(message, optional, tag = "2")]
    ancillary: Option<WaAncillary>,
}

#[derive(Clone, PartialEq, Message)]
struct WaAncillary {
    #[prost(string, optional, tag = "2")]
    mimetype: Option<String>,
}

/// An empty message: only whether the field was there matters.
#[derive(Clone, PartialEq, Message)]
struct Present {}

#[derive(Clone, PartialEq, Message)]
struct ConsumerContent {
    #[prost(message, optional, tag = "1")]
    message_text: Option<MessageText>,
    #[prost(message, optional, tag = "2")]
    image: Option<CaptionedMedia>,
    #[prost(message, optional, tag = "3")]
    contact: Option<Present>,
    #[prost(message, optional, tag = "4")]
    location: Option<Present>,
    #[prost(message, optional, tag = "5")]
    extended_text: Option<Captioned1>,
    #[prost(message, optional, tag = "7")]
    document: Option<DocumentMessage>,
    #[prost(message, optional, tag = "8")]
    audio: Option<FileMedia>,
    #[prost(message, optional, tag = "9")]
    video: Option<CaptionedMedia>,
    #[prost(message, optional, tag = "10")]
    contacts: Option<Present>,
    #[prost(message, optional, tag = "11")]
    live_location: Option<Captioned5>,
    #[prost(message, optional, tag = "12")]
    sticker: Option<FileMedia>,
    #[prost(message, optional, tag = "14")]
    view_once: Option<Present>,
    #[prost(message, optional, tag = "16")]
    reaction: Option<Reaction>,
    #[prost(message, optional, tag = "17")]
    poll: Option<Present>,
    #[prost(message, optional, tag = "19")]
    edit: Option<Edit>,
}

fn sub_protocol<'a>(
    sub: &'a SubProtocol,
    what: &'static str,
    version: i32,
) -> Result<&'a [u8], ArmadilloError> {
    match sub.version {
        Some(v) if v == version => Ok(sub.payload.as_deref().unwrap_or_default()),
        other => Err(ArmadilloError::Version(what, other.unwrap_or(0))),
    }
}

fn text(message: Option<MessageText>) -> Option<String> {
    message.and_then(|m| m.text).filter(|t| !t.is_empty())
}

fn target(key: Option<MessageKey>) -> String {
    key.and_then(|k| k.id).unwrap_or_default()
}

/// The file's type, from the media transport, when it is there and reads.
fn mime(sub: Option<&SubProtocol>) -> Option<String> {
    let bytes = sub_protocol(sub?, "media transport", MEDIA_TRANSPORT).ok()?;
    KindTransport::decode(bytes)
        .ok()?
        .integral?
        .transport?
        .ancillary?
        .mimetype
}

/// Decodes a version-3 plaintext (a `<enc v="3">`, which carries no padding).
pub fn decode(plaintext: &[u8]) -> Result<Decoded, ArmadilloError> {
    let transport = MessageTransport::decode(plaintext)
        .map_err(|_| ArmadilloError::Decode("MessageTransport"))?;
    let skdm = transport
        .protocol
        .and_then(|p| p.ancillary)
        .and_then(|a| a.skdm)
        .and_then(|s| Some((s.group_id?, s.axolotl?)));
    let done = |content, ephemeral_s| {
        Ok(Decoded {
            content,
            ephemeral_s,
            skdm: skdm.clone(),
        })
    };
    let Some(application) = transport.payload.and_then(|p| p.application_payload) else {
        return done(Content::Other("transport only".into()), None);
    };
    let application = MessageApplication::decode(sub_protocol(
        &application,
        "MessageApplication",
        FB_MESSAGE_APPLICATION,
    )?)
    .map_err(|_| ArmadilloError::Decode("MessageApplication"))?;
    let metadata = application.metadata.unwrap_or_default();
    let ephemeral_s = metadata
        .chat_ephemeral_setting
        .and_then(|e| e.ephemeral_expiration)
        .filter(|s| *s > 0);
    let reply_to = metadata.quoted_message.and_then(|q| q.stanza_id);
    let Some(sub) = application.payload.and_then(|p| p.sub_protocol) else {
        return done(
            Content::Other("application without a sub-protocol".into()),
            ephemeral_s,
        );
    };
    let Some(consumer) = sub.consumer_message else {
        let which = if sub.armadillo.is_some() {
            "armadillo"
        } else {
            "another"
        };
        return done(Content::Other(format!("{which} sub-protocol")), ephemeral_s);
    };
    let consumer = ConsumerApplication::decode(sub_protocol(
        &consumer,
        "ConsumerApplication",
        CONSUMER_APPLICATION,
    )?)
    .map_err(|_| ArmadilloError::Decode("ConsumerApplication"))?;
    let Some(payload) = consumer.payload else {
        return done(
            Content::Other("consumer without a payload".into()),
            ephemeral_s,
        );
    };
    if let Some(revoke) = payload.application_data.and_then(|d| d.revoke) {
        return done(
            Content::Revoke {
                target: target(revoke.key),
            },
            ephemeral_s,
        );
    }
    let Some(c) = payload.content else {
        return done(
            Content::Other("consumer payload without content".into()),
            ephemeral_s,
        );
    };
    let media = |kind, name, mime, caption| Content::Media {
        kind,
        name,
        mime,
        caption,
        reply_to: reply_to.clone(),
    };
    let content = if let Some(t) = text(c.message_text) {
        Content::Text { text: t, reply_to }
    } else if let Some(t) = c.extended_text.and_then(|e| text(e.text)) {
        Content::Text { text: t, reply_to }
    } else if let Some(r) = c.reaction {
        Content::Reaction {
            target: target(r.key),
            emoji: r.text.unwrap_or_default(),
        }
    } else if let Some(e) = c.edit {
        Content::Edit {
            target: target(e.key),
            text: text(e.message).unwrap_or_default(),
        }
    } else if let Some(i) = c.image {
        media("image", None, mime(i.media.as_ref()), text(i.caption))
    } else if let Some(v) = c.video {
        media("video", None, mime(v.media.as_ref()), text(v.caption))
    } else if let Some(a) = c.audio {
        media("audio", None, mime(a.media.as_ref()), None)
    } else if let Some(d) = c.document {
        media(
            "file",
            d.file_name.filter(|n| !n.is_empty()),
            mime(d.media.as_ref()),
            None,
        )
    } else if let Some(s) = c.sticker {
        media("sticker", None, mime(s.media.as_ref()), None)
    } else if c.contact.is_some() || c.contacts.is_some() {
        media("contact", None, None, None)
    } else if c.location.is_some() {
        media("location", None, None, None)
    } else if let Some(l) = c.live_location {
        media("live location", None, None, text(l.caption))
    } else if c.view_once.is_some() {
        media("view once", None, None, None)
    } else if c.poll.is_some() {
        media("poll", None, None, None)
    } else {
        Content::Other("consumer content not ported".into())
    };
    done(content, ephemeral_s)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn own_key(id: &str) -> MessageKey {
    MessageKey {
        from_me: Some(true),
        id: Some(id.to_owned()),
        participant: None,
    }
}

/// `MessageApplication` bytes for one outgoing message. The caller keeps `franking_key` to
/// compute the franking tag over these bytes.
pub fn encode_application(out: &Outgoing, franking_key: &[u8; 32]) -> Vec<u8> {
    let mut content = ConsumerContent::default();
    let mut application_data = None;
    let mut quoted_message = None;
    match out {
        Outgoing::Text { text, reply_to } => {
            content.message_text = Some(MessageText {
                text: Some(text.clone()),
            });
            quoted_message = reply_to.as_ref().map(|q| QuotedMessage {
                stanza_id: Some(q.id.clone()),
                participant: Some(q.sender.clone()),
            });
        }
        Outgoing::Reaction { target, emoji } => {
            content.reaction = Some(Reaction {
                key: Some(MessageKey {
                    from_me: None,
                    id: Some(target.id.clone()),
                    participant: Some(target.sender.clone()),
                }),
                text: Some(emoji.clone()),
                sender_timestamp_ms: Some(now_ms()),
            });
        }
        Outgoing::Edit { target, text } => {
            content.edit = Some(Edit {
                key: Some(own_key(target)),
                message: Some(MessageText {
                    text: Some(text.clone()),
                }),
                timestamp_ms: Some(now_ms()),
            });
        }
        Outgoing::Revoke { target } => {
            application_data = Some(ApplicationData {
                revoke: Some(Keyed {
                    key: Some(own_key(target)),
                }),
            });
        }
    }
    let consumer = ConsumerApplication {
        payload: Some(ConsumerPayload {
            content: application_data.is_none().then_some(content),
            application_data,
        }),
    };
    MessageApplication {
        payload: Some(ApplicationPayload {
            sub_protocol: Some(SubProtocolPayload {
                consumer_message: Some(SubProtocol {
                    payload: Some(consumer.encode_to_vec()),
                    version: Some(CONSUMER_APPLICATION),
                }),
                armadillo: None,
            }),
        }),
        metadata: Some(ApplicationMetadata {
            chat_ephemeral_setting: None,
            franking_key: Some(franking_key.to_vec()),
            franking_version: Some(0),
            quoted_message,
        }),
    }
    .encode_to_vec()
}

/// whatsmeow's `padMessage`: 1..=15 bytes, each holding the count.
fn padding() -> Vec<u8> {
    let mut n = rand::random::<u8>() & 0x0f;
    if n == 0 {
        n = 0x0f;
    }
    vec![n; usize::from(n)]
}

/// The plaintext a Signal session encrypts: the application, padding, and for our own other
/// devices the destination (`dsm_destination`); `skdm` for a group's first message.
pub fn encode_transport(
    app: &[u8],
    dsm_destination: Option<&str>,
    skdm: Option<(&str, &[u8])>,
    message_id: &str,
) -> Vec<u8> {
    MessageTransport {
        payload: Some(TransportPayload {
            application_payload: Some(SubProtocol {
                payload: Some(app.to_vec()),
                version: Some(FB_MESSAGE_APPLICATION),
            }),
            future_proof: Some(0),
        }),
        protocol: Some(Protocol {
            integral: Some(Integral {
                padding: Some(padding()),
                dsm: dsm_destination.map(|d| DeviceSentMessage {
                    destination_jid: Some(d.to_owned()),
                    phash: None,
                }),
            }),
            ancillary: Some(Ancillary {
                skdm: skdm.map(|(g, b)| Skdm {
                    group_id: Some(g.to_owned()),
                    axolotl: Some(b.to_vec()),
                }),
                backup_directive: Some(BackupDirective {
                    message_id: Some(message_id.to_owned()),
                    action_type: Some(BACKUP_UPSERT),
                }),
            }),
        }),
    }
    .encode_to_vec()
}

/// A group's per-device plaintext: no application, only our sender key for `group` (and for
/// our own other devices the destination), as whatsmeow's `sendGroupV3` hands each member.
pub fn encode_key_transport(dsm_destination: Option<&str>, group: &str, skdm: &[u8]) -> Vec<u8> {
    MessageTransport {
        payload: None,
        protocol: Some(Protocol {
            integral: Some(Integral {
                padding: Some(padding()),
                dsm: dsm_destination.map(|d| DeviceSentMessage {
                    destination_jid: Some(d.to_owned()),
                    phash: None,
                }),
            }),
            ancillary: Some(Ancillary {
                skdm: Some(Skdm {
                    group_id: Some(group.to_owned()),
                    axolotl: Some(skdm.to_vec()),
                }),
                backup_directive: None,
            }),
        }),
    }
    .encode_to_vec()
}

/// The `<message>` stanza's `type` and `edit` attributes (whatsmeow
/// `getAttrsFromFBConsumerMessage`; our own unsend is a sender revoke, "7").
pub fn stanza_kind(out: &Outgoing) -> (&'static str, Option<&'static str>) {
    match out {
        Outgoing::Text { .. } => ("text", None),
        Outgoing::Reaction { .. } => ("reaction", None),
        Outgoing::Edit { .. } => ("text", Some("1")),
        Outgoing::Revoke { .. } => ("text", Some("7")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A tiny protobuf writer, independent of the prost structs above, so a wrong field number
    // in them fails these tests.
    fn varint(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }
    fn ld(field: u32, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        varint(u64::from(field << 3 | 2), &mut out);
        varint(body.len() as u64, &mut out);
        out.extend_from_slice(body);
        out
    }
    fn vi(field: u32, v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        varint(u64::from(field << 3), &mut out);
        varint(v, &mut out);
        out
    }
    fn sub(payload: &[u8], version: u64) -> Vec<u8> {
        [ld(1, payload), vi(2, version)].concat()
    }
    /// Transport{payload{applicationPayload}} around MessageApplication{payload{subProtocol{
    /// consumerMessage}}, metadata} around ConsumerApplication{payload: <consumer_payload>}.
    fn wrap(consumer_payload: &[u8], metadata: &[u8]) -> Vec<u8> {
        let consumer = ld(1, consumer_payload);
        let app = [ld(1, &ld(4, &ld(2, &sub(&consumer, 1)))), ld(2, metadata)].concat();
        ld(1, &ld(1, &sub(&app, 2)))
    }
    fn key(id: &str) -> Vec<u8> {
        ld(3, id.as_bytes())
    }

    fn round(out: Outgoing) -> Content {
        let app = encode_application(&out, &[7; 32]);
        decode(&encode_transport(&app, None, None, "m1"))
            .unwrap()
            .content
    }

    #[test]
    fn hand_assembled_bytes_decode() {
        let text = wrap(&ld(1, &ld(1, &ld(1, b"hi"))), &ld(10, &ld(1, b"q1")));
        assert_eq!(
            decode(&text).unwrap().content,
            Content::Text {
                text: "hi".into(),
                reply_to: Some("q1".into())
            }
        );
        let reaction = wrap(
            &ld(
                1,
                &ld(16, &[ld(1, &key("t1")), ld(2, "👍".as_bytes())].concat()),
            ),
            &[],
        );
        assert_eq!(
            decode(&reaction).unwrap().content,
            Content::Reaction {
                target: "t1".into(),
                emoji: "👍".into()
            }
        );
        let edit = wrap(
            &ld(
                1,
                &ld(19, &[ld(1, &key("t2")), ld(2, &ld(1, b"new"))].concat()),
            ),
            &[],
        );
        assert_eq!(
            decode(&edit).unwrap().content,
            Content::Edit {
                target: "t2".into(),
                text: "new".into()
            }
        );
        let revoke = wrap(&ld(2, &ld(1, &ld(1, &key("t3")))), &[]);
        assert_eq!(
            decode(&revoke).unwrap().content,
            Content::Revoke {
                target: "t3".into()
            }
        );
    }

    #[test]
    fn text_reply_reaction_edit_revoke_round_trip() {
        let q = || Quote {
            id: "q1".into(),
            sender: "200.0:0@msgr".into(),
        };
        assert_eq!(
            round(Outgoing::Text {
                text: "hi".into(),
                reply_to: Some(q())
            }),
            Content::Text {
                text: "hi".into(),
                reply_to: Some("q1".into())
            }
        );
        assert_eq!(
            round(Outgoing::Text {
                text: "plain".into(),
                reply_to: None
            }),
            Content::Text {
                text: "plain".into(),
                reply_to: None
            }
        );
        assert_eq!(
            round(Outgoing::Reaction {
                target: q(),
                emoji: "❤".into()
            }),
            Content::Reaction {
                target: "q1".into(),
                emoji: "❤".into()
            }
        );
        assert_eq!(
            round(Outgoing::Edit {
                target: "q1".into(),
                text: "fixed".into()
            }),
            Content::Edit {
                target: "q1".into(),
                text: "fixed".into()
            }
        );
        assert_eq!(
            round(Outgoing::Revoke {
                target: "q1".into()
            }),
            Content::Revoke {
                target: "q1".into()
            }
        );
    }

    #[test]
    fn encoded_layers_carry_franking_backup_and_padding() {
        let app = encode_application(
            &Outgoing::Text {
                text: "x".into(),
                reply_to: None,
            },
            &[7; 32],
        );
        let a = MessageApplication::decode(&app[..]).unwrap();
        let m = a.metadata.unwrap();
        assert_eq!(m.franking_key.as_deref(), Some(&[7u8; 32][..]));
        assert_eq!(m.franking_version, Some(0));
        let t = MessageTransport::decode(
            &encode_transport(&app, Some("200@msgr"), Some(("g", b"sk")), "m9")[..],
        )
        .unwrap();
        let p = t.protocol.unwrap();
        let integral = p.integral.unwrap();
        let pad = integral.padding.unwrap();
        assert!((1..=15).contains(&pad.len()) && pad.iter().all(|b| usize::from(*b) == pad.len()));
        assert_eq!(
            integral.dsm.unwrap().destination_jid.as_deref(),
            Some("200@msgr")
        );
        let anc = p.ancillary.unwrap();
        let bd = anc.backup_directive.unwrap();
        assert_eq!(
            (bd.message_id.as_deref(), bd.action_type),
            (Some("m9"), Some(1))
        );
        assert_eq!(anc.skdm.unwrap().group_id.as_deref(), Some("g"));
    }

    #[test]
    fn stanza_kinds_follow_whatsmeow() {
        let q = Quote {
            id: "q".into(),
            sender: "s".into(),
        };
        assert_eq!(
            stanza_kind(&Outgoing::Text {
                text: "x".into(),
                reply_to: None
            }),
            ("text", None)
        );
        assert_eq!(
            stanza_kind(&Outgoing::Reaction {
                target: q,
                emoji: "x".into()
            }),
            ("reaction", None)
        );
        assert_eq!(
            stanza_kind(&Outgoing::Edit {
                target: "q".into(),
                text: "x".into()
            }),
            ("text", Some("1"))
        );
        assert_eq!(
            stanza_kind(&Outgoing::Revoke { target: "q".into() }),
            ("text", Some("7"))
        );
    }

    #[test]
    fn media_becomes_a_named_placeholder() {
        let transport = sub(&ld(1, &ld(1, &ld(2, &ld(2, b"application/pdf")))), 1);
        let doc = wrap(
            &ld(1, &ld(7, &[ld(1, &transport), ld(2, b"a.pdf")].concat())),
            &[],
        );
        assert_eq!(
            decode(&doc).unwrap().content,
            Content::Media {
                kind: "file",
                name: Some("a.pdf".into()),
                mime: Some("application/pdf".into()),
                caption: None,
                reply_to: None
            }
        );
        let image = wrap(
            &ld(
                1,
                &ld(2, &[ld(1, &sub(&[], 1)), ld(2, &ld(1, b"look"))].concat()),
            ),
            &[],
        );
        assert!(matches!(
            decode(&image).unwrap().content,
            Content::Media { kind: "image", caption: Some(ref c), .. } if c == "look"
        ));
        for (field, kind) in [(8, "audio"), (9, "video"), (12, "sticker")] {
            let m = wrap(&ld(1, &ld(field, &ld(1, &sub(&[], 1)))), &[]);
            assert!(
                matches!(decode(&m).unwrap().content, Content::Media { kind: k, .. } if k == kind)
            );
        }
    }

    #[test]
    fn a_timer_is_reported_not_hidden() {
        let m = wrap(&ld(1, &ld(1, &ld(1, b"hi"))), &ld(1, &vi(2, 86_400)));
        let d = decode(&m).unwrap();
        assert_eq!(d.ephemeral_s, Some(86_400));
        assert!(matches!(d.content, Content::Text { .. }));
        assert_eq!(
            decode(&wrap(&ld(1, &ld(1, &ld(1, b"hi"))), &[]))
                .unwrap()
                .ephemeral_s,
            None
        );
    }

    #[test]
    fn skdm_is_extracted() {
        let skdm = ld(2, &ld(2, &[ld(1, b"g@g.us"), ld(2, &[1, 2, 3])].concat()));
        let only = ld(2, &skdm);
        let d = decode(&only).unwrap();
        assert_eq!(d.skdm, Some(("g@g.us".into(), vec![1, 2, 3])));
        assert!(matches!(d.content, Content::Other(_)));
    }

    #[test]
    fn calls_polls_and_unknown_are_other_not_errors() {
        let poll = wrap(&ld(1, &ld(17, &[])), &[]);
        assert!(matches!(
            decode(&poll).unwrap().content,
            Content::Media { kind: "poll", .. }
        ));
        let unknown = wrap(&ld(1, &ld(30, b"x")), &[]);
        assert!(matches!(
            decode(&unknown).unwrap().content,
            Content::Other(_)
        ));
        let bad = wrap(&ld(1, &ld(1, &ld(1, b"secret words"))), &[]);
        let e = decode(&bad[..bad.len() - 3]).unwrap_err().to_string();
        assert!(!e.contains("secret"), "{e}");
        assert!(e.contains("Message"), "{e}");
    }
}
