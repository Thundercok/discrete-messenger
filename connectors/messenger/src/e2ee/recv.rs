//! Incoming `<message>` stanzas: Signal decryption, then the armadillo payload, and the replies
//! the server expects (a delivery receipt, or a retry receipt and an ack). Ported from the
//! spike's `handle_message` and whatsmeow's `message.go`, `receipt.go` and `retry.go`.

use wacore_libsignal::protocol::{
    CiphertextMessage, PreKeySignalMessage, PreKeyStore, ProtocolAddress,
    SenderKeyDistributionMessage, SenderKeyName, SignalMessage, SignalProtocolError, UsePQRatchet,
    group_decrypt, message_decrypt, process_sender_key_distribution_message,
};

use rand::SeedableRng;

use super::armadillo::{self, Content, Decoded};
use super::socket::{Jid, Node, NodeContent, NodeValue, attr, attr_jid, bytes_of, children, node};
use super::store::Store;
use super::{elog, h8};

/// whatsmeow stops at the fifth retry receipt for one message.
const MAX_RETRIES: u32 = 5;

#[derive(Debug, Clone)]
pub struct Meta {
    pub id: String,
    /// The conversation: the peer for a 1:1 chat (also when we sent it from another device).
    pub chat: Jid,
    /// The sending device.
    pub sender: Jid,
    pub from_me: bool,
    pub ts_ms: i64,
}

#[derive(Debug)]
pub struct Incoming {
    pub meta: Meta,
    pub decoded: Decoded,
}

#[derive(Debug)]
pub enum Inbound {
    Message(Incoming),
    /// Could not be decrypted or read; shown as a placeholder. A retry receipt asks the
    /// sender to send it again.
    Undecryptable(Meta),
    /// Someone else read these messages in `chat`.
    Read {
        chat: Jid,
        reader: Jid,
        ids: Vec<String>,
    },
    /// The sender's encryption key is not the one seen before (new phone, reinstall, or a
    /// substituted key). Shown as a notice in the chat; the message itself still shows.
    KeyChanged(Meta),
    /// Someone else started or stopped typing in `chat`.
    Typing {
        chat: Jid,
        sender: Jid,
        typing: bool,
    },
}

pub(crate) fn is_group(chat: &Jid) -> bool {
    !matches!(chat.server.as_str(), "msgr" | "s.whatsapp.net")
}

/// The chat and the person (non-AD) behind a receipt or chatstate; `None` when it is this
/// account.
fn chat_and_person(n: &Node, own_fbid: &str) -> Option<(Jid, Jid)> {
    let from = attr_jid(n, "from")?;
    let person = if is_group(&from) {
        attr_jid(n, "participant")?
    } else {
        from.clone()
    }
    .to_non_ad();
    (person.user.as_str() != own_fbid).then(|| (from.to_non_ad(), person))
}

/// A `<receipt type="read">` from someone else, with the first id and those in `<list>`
/// (whatsmeow `parseReceipt`).
pub fn read_receipt(n: &Node, own_fbid: &str) -> Option<Inbound> {
    if attr(n, "type").as_deref() != Some("read") {
        return None;
    }
    let (chat, reader) = chat_and_person(n, own_fbid)?;
    let mut ids: Vec<String> = attr(n, "id").into_iter().collect();
    for list in children(n).iter().filter(|c| c.tag == "list") {
        ids.extend(
            children(list)
                .iter()
                .filter(|i| i.tag == "item")
                .filter_map(|i| attr(i, "id")),
        );
    }
    (!ids.is_empty()).then_some(Inbound::Read { chat, reader, ids })
}

/// A `<chatstate>` from someone else: `<composing/>` or `<paused/>` (whatsmeow
/// `handleChatState`).
pub fn chatstate(n: &Node, own_fbid: &str) -> Option<Inbound> {
    let (chat, sender) = chat_and_person(n, own_fbid)?;
    let typing = match children(n).first()?.tag.as_ref() {
        "composing" => true,
        "paused" => false,
        _ => return None,
    };
    Some(Inbound::Typing {
        chat,
        sender,
        typing,
    })
}

/// Whatever the server sent from someone, with its routing attributes for the reply.
fn base_reply(
    n: &Node,
    tag: &str,
    extra: &[(&str, NodeValue)],
    content: Option<NodeContent>,
) -> Node {
    let mut attrs: Vec<(&str, NodeValue)> = Vec::new();
    for k in ["id", "to", "recipient", "participant"] {
        let from = if k == "to" { "from" } else { k };
        if let Some(v) = n.attrs.get(from) {
            attrs.push((k, v.clone()));
        }
    }
    attrs.extend(extra.iter().cloned());
    node(tag, &attrs, content)
}

/// whatsmeow `sendAck`: `<ack class=<tag> id to [participant] [recipient] [type]>`; `type` only
/// for stanzas other than a message.
pub fn ack_for(n: &Node) -> Node {
    let mut extra = vec![("class", NodeValue::String(n.tag.as_ref().into()))];
    if n.tag != "message"
        && let Some(t) = n.attrs.get("type")
    {
        extra.push(("type", t.clone()));
    }
    base_reply(n, "ack", &extra, None)
}

/// A key as uploads and retry receipts carry it: a 3-byte id, the 32-byte public key, and the
/// signature for a signed prekey (whatsmeow `preKeyToNode`).
pub fn key_node(id: u32, public: &[u8; 32], signature: Option<&[u8]>) -> Node {
    let mut kids = vec![
        node(
            "id",
            &[],
            Some(NodeContent::Bytes(id.to_be_bytes()[1..].to_vec())),
        ),
        node("value", &[], Some(NodeContent::Bytes(public.to_vec()))),
    ];
    let tag = match signature {
        Some(sig) => {
            kids.push(node(
                "signature",
                &[],
                Some(NodeContent::Bytes(sig.to_vec())),
            ));
            "skey"
        }
        None => "key",
    };
    node(tag, &[], Some(NodeContent::Nodes(kids)))
}

/// whatsmeow `sendRetryReceipt`. From the second try it carries our keys, so a sender whose
/// session broke can start a new one. A Messenger device has no signed device identity:
/// `device-identity` is empty, as whatsmeow sends it then. The prekey is one we already
/// published and still hold.
pub fn retry_receipt(n: &Node, store: &Store, count: u32) -> Node {
    let s = |v: String| NodeValue::String(v.into());
    let mut retry = vec![
        ("count", s(count.to_string())),
        ("id", s(attr(n, "id").unwrap_or_default())),
        ("v", s("1".into())),
    ];
    if let Some(t) = n.attrs.get("t") {
        retry.push(("t", t.clone()));
    }
    let mut kids = vec![
        node("retry", &retry, None),
        node(
            "registration",
            &[],
            Some(NodeContent::Bytes(
                store.registration_id().to_be_bytes().to_vec(),
            )),
        ),
    ];
    if count > 1 {
        let (spk_id, spk, sig) = store.signed_prekey();
        let mut keys = vec![
            node("type", &[], Some(NodeContent::Bytes(vec![5]))),
            node(
                "identity",
                &[],
                Some(NodeContent::Bytes(store.identity_public().to_vec())),
            ),
        ];
        if let Some((id, public)) = store.prekeys_public().first() {
            keys.push(key_node(*id, public, None));
        }
        keys.push(key_node(spk_id, &spk, Some(&sig)));
        keys.push(node(
            "device-identity",
            &[],
            Some(NodeContent::Bytes(Vec::new())),
        ));
        kids.push(node("keys", &[], Some(NodeContent::Nodes(keys))));
    }
    let mut extra = vec![("type", NodeValue::String("retry".into()))];
    let own_peer = attr(n, "type").as_deref() == Some("peer_msg");
    if own_peer {
        extra.push(("category", NodeValue::String("peer".into())));
    }
    base_reply(n, "receipt", &extra, Some(NodeContent::Nodes(kids)))
}

/// whatsmeow `SignalAddress`: `user[_agent]`, device.
pub(crate) fn signal_address(j: &Jid) -> ProtocolAddress {
    let name = if j.agent != 0 {
        format!("{}_{}", j.user, j.agent)
    } else {
        j.user.to_string()
    };
    ProtocolAddress::new(&name, u32::from(j.device).into())
}

/// whatsmeow `NewSenderKeyName(chat, from.SignalAddress())`: one sender device's key in
/// one group.
pub(crate) fn sender_key_name(group: &Jid, sender: &Jid) -> SenderKeyName {
    let addr = signal_address(sender);
    SenderKeyName::new(
        group.to_non_ad().to_string(),
        format!("{}:{}", addr.name(), u32::from(addr.device_id())),
    )
}

fn meta_of(n: &Node, own_fbid: &str) -> Option<Meta> {
    let from = attr_jid(n, "from")?;
    let group = is_group(&from);
    let sender = if group {
        attr_jid(n, "participant").unwrap_or_else(|| from.clone())
    } else {
        from.clone()
    };
    let from_me = sender.user.as_str() == own_fbid;
    let chat = if from_me && !group {
        attr_jid(n, "recipient")
            .unwrap_or_else(|| from.clone())
            .to_non_ad()
    } else {
        from.to_non_ad()
    };
    let ts_ms = attr(n, "t")
        .and_then(|t| t.parse::<i64>().ok())
        .map_or(0, |t| t * 1000);
    Some(Meta {
        id: attr(n, "id").unwrap_or_default(),
        chat,
        sender,
        from_me,
        ts_ms,
    })
}

/// Why an `enc` gave no plaintext.
enum Undone {
    /// Its counter was used already: a redelivery of a message decrypted before.
    Duplicate,
    Failed(String),
}

impl From<String> for Undone {
    fn from(s: String) -> Undone {
        Undone::Failed(s)
    }
}

fn undone(what: &str, e: SignalProtocolError) -> Undone {
    match e {
        SignalProtocolError::DuplicatedMessage(..) => Undone::Duplicate,
        e => Undone::Failed(format!("{what} does not decrypt: {e}")),
    }
}

async fn decrypt(
    store: &mut Store,
    addr: &ProtocolAddress,
    kind: &str,
    ct: &[u8],
) -> Result<Vec<u8>, Undone> {
    let msg = match kind {
        "pkmsg" => PreKeySignalMessage::try_from(ct).map(CiphertextMessage::PreKeySignalMessage),
        "msg" => SignalMessage::try_from(ct).map(CiphertextMessage::SignalMessage),
        other => return Err(format!("enc type {other} is not handled").into()),
    }
    .map_err(|e| format!("{kind} does not parse: {e}"))?;
    // A seeded generator: the thread-local one cannot be held across an await in a spawned task.
    let mut rng = rand::rngs::StdRng::from_rng(&mut rand::rng());
    let st = store.stores();
    let r = message_decrypt(
        &msg,
        addr,
        st.sessions,
        st.identities,
        st.prekeys,
        st.signed,
        &mut rng,
        UsePQRatchet::No,
    )
    .await
    .map_err(|e| undone(kind, e))?;
    if let Some(id) = r.consumed_prekey_id {
        st.prekeys
            .remove_pre_key(id)
            .await
            .map_err(|e| format!("prekey removal: {e}"))?;
    }
    if let Err(e) = store.save() {
        elog!("the key store was not saved after a decrypt: {e}");
    }
    Ok(r.plaintext)
}

/// A group `skmsg` under the sender's key.
async fn decrypt_group(
    store: &mut Store,
    group: &Jid,
    sender: &Jid,
    ct: &[u8],
) -> Result<Vec<u8>, Undone> {
    let st = store.stores();
    let plain = group_decrypt(ct, st.sender_keys, &sender_key_name(group, sender))
        .await
        .map_err(|e| undone("skmsg", e))?;
    if let Err(e) = store.save() {
        elog!("the key store was not saved after a group decrypt: {e}");
    }
    Ok(plain)
}

/// whatsmeow `handleSenderKeyDistributionMessage`: the sender's key for `group`, kept.
async fn take_sender_key(store: &mut Store, group: &Jid, sender: &Jid, skdm: &[u8]) {
    let got = match SenderKeyDistributionMessage::try_from(skdm) {
        Ok(msg) => {
            let st = store.stores();
            process_sender_key_distribution_message(
                &sender_key_name(group, sender),
                &msg,
                st.sender_keys,
            )
            .await
            .map_err(|e| e.to_string())
        }
        Err(e) => Err(e.to_string()),
    };
    match got {
        Ok(()) => {
            if let Err(e) = store.save() {
                elog!("the key store was not saved after a sender key: {e}");
            }
        }
        Err(e) => elog!(
            "a sender key in group {} was refused: {e}",
            h8(&group.to_string())
        ),
    }
}

/// Decrypts every `pkmsg`/`msg` in a `<message>`, and in a group its `skmsg` (after any sender
/// key the others carried), and returns the events and the replies to send.
pub async fn handle_message(
    n: &Node,
    store: &mut Store,
    own_fbid: &str,
) -> (Vec<Inbound>, Vec<Node>) {
    let Some(meta) = meta_of(n, own_fbid) else {
        elog!("a message without a sender was acked and dropped");
        return (Vec::new(), vec![ack_for(n)]);
    };
    let addr = signal_address(&meta.sender);
    let mut events = Vec::new();
    let mut decrypted = false;
    let mut failed = false;
    let mut retry_in_msg = 0;
    for enc in children(n).iter().filter(|c| c.tag == "enc") {
        let kind = attr(enc, "type").unwrap_or_default();
        let group = kind == "skmsg" && is_group(&meta.chat);
        if !group && !matches!(kind.as_str(), "pkmsg" | "msg") {
            continue;
        }
        retry_in_msg =
            retry_in_msg.max(attr(enc, "count").and_then(|c| c.parse().ok()).unwrap_or(0));
        let Some(ct) = bytes_of(enc) else { continue };
        let plain = if group {
            decrypt_group(store, &meta.chat, &meta.sender, ct).await
        } else {
            decrypt(store, &addr, &kind, ct).await
        };
        match plain {
            Ok(plain) => {
                decrypted = true;
                match armadillo::decode(&plain) {
                    Ok(decoded) => {
                        let carrier =
                            decoded.skdm.is_some() && matches!(decoded.content, Content::Other(_));
                        match &decoded.skdm {
                            Some((_, key)) if is_group(&meta.chat) => {
                                take_sender_key(store, &meta.chat, &meta.sender, key).await;
                            }
                            Some(_) => elog!(
                                "a sender key outside a group was ignored (message {})",
                                h8(&meta.id)
                            ),
                            None => {}
                        }
                        if !carrier {
                            events.push(Inbound::Message(Incoming {
                                meta: meta.clone(),
                                decoded,
                            }));
                        }
                    }
                    Err(e) => {
                        elog!(
                            "message {} in chat {}: {e}",
                            h8(&meta.id),
                            h8(&meta.chat.to_string())
                        );
                        events.push(Inbound::Undecryptable(meta.clone()));
                    }
                }
            }
            Err(Undone::Duplicate) => {
                // Shown before; receipt it again so the server stops redelivering.
                decrypted = true;
                elog!(
                    "message {}: delivered again, already decrypted",
                    h8(&meta.id)
                );
            }
            Err(Undone::Failed(e)) => {
                failed = true;
                elog!(
                    "message {} in chat {}: {e}",
                    h8(&meta.id),
                    h8(&meta.chat.to_string())
                );
            }
        }
    }
    // A key replaced while handling this message is this sender's: shown in this chat.
    let key_changed = !store.take_identity_changes().is_empty();
    if failed && events.is_empty() {
        events.push(Inbound::Undecryptable(meta.clone()));
        if key_changed {
            events.push(Inbound::KeyChanged(meta.clone()));
        }
        let count = retry_in_msg + 1;
        let mut replies = Vec::new();
        if count < MAX_RETRIES {
            replies.push(retry_receipt(n, store, count));
        } else {
            elog!("message {}: no more retry receipts", h8(&meta.id));
        }
        replies.push(ack_for(n));
        return (events, replies);
    }
    if !decrypted {
        return (events, vec![ack_for(n)]);
    }
    if key_changed {
        events.push(Inbound::KeyChanged(meta.clone()));
    }
    let kind = if !meta.from_me {
        "inactive"
    } else if attr(n, "type").as_deref() == Some("peer_msg") {
        "peer_msg"
    } else {
        "sender"
    };
    let receipt = base_reply(
        n,
        "receipt",
        &[("type", NodeValue::String(kind.into()))],
        None,
    );
    (events, vec![receipt])
}

#[cfg(test)]
pub mod test_support {
    //! A second party for tests: its own store, encrypting to our device 7.
    use super::*;
    use crate::e2ee::armadillo::{Outgoing, encode_application, encode_transport};
    use wacore_libsignal::protocol::{
        CiphertextMessage, ProtocolAddress, SenderKeyName, UsePQRatchet,
        create_sender_key_distribution_message, group_encrypt, message_encrypt,
        process_prekey_bundle,
    };

    pub fn tempdir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("dm-recv-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Another party: a store of its own that encrypts to our device 7.
    pub struct Peer {
        pub store: Store,
        to: ProtocolAddress,
    }

    impl Peer {
        pub async fn new(dir: &std::path::Path, name: &str, fbid: &str, ours: &Store) -> Peer {
            let mut store = Store::create_pending(&dir.join(name), fbid).unwrap();
            let to = ProtocolAddress::new("100", 7u32.into());
            let st = store.stores();
            process_prekey_bundle(
                &to,
                st.sessions,
                st.identities,
                &ours.bundle(7),
                &mut rand::rng(),
                UsePQRatchet::No,
            )
            .await
            .unwrap();
            Peer { store, to }
        }

        pub async fn enc(&mut self, text: &str) -> (&'static str, Vec<u8>) {
            let out = Outgoing::Text {
                text: text.into(),
                reply_to: None,
            };
            let plain = encode_transport(&encode_application(&out, &[1; 32]), None, None, "m");
            self.seal(&plain).await
        }

        /// A transport plaintext, encrypted over this party's session with our device 7.
        pub async fn seal(&mut self, plain: &[u8]) -> (&'static str, Vec<u8>) {
            let st = self.store.stores();
            let ct = message_encrypt(plain, &self.to, st.sessions, st.identities)
                .await
                .unwrap();
            match ct {
                CiphertextMessage::PreKeySignalMessage(m) => ("pkmsg", m.serialized().to_vec()),
                CiphertextMessage::SignalMessage(m) => ("msg", m.serialized().to_vec()),
                _ => unreachable!(),
            }
        }
    }

    impl Peer {
        fn own_chain(group: &str) -> SenderKeyName {
            SenderKeyName::new(group.into(), "self".into())
        }

        /// This party's sender key for `group`, as a distribution message.
        pub async fn group_key(&mut self, group: &str) -> Vec<u8> {
            let st = self.store.stores();
            create_sender_key_distribution_message(
                &Self::own_chain(group),
                st.sender_keys,
                &mut rand::rng(),
            )
            .await
            .unwrap()
            .serialized()
            .to_vec()
        }

        /// `text` under this party's sender key for `group`: an `skmsg`.
        pub async fn group_enc(&mut self, group: &str, text: &str) -> Vec<u8> {
            let out = Outgoing::Text {
                text: text.into(),
                reply_to: None,
            };
            let plain = encode_transport(&encode_application(&out, &[1; 32]), None, None, "g");
            let st = self.store.stores();
            group_encrypt(
                st.sender_keys,
                &Self::own_chain(group),
                &plain,
                &mut rand::rng(),
            )
            .await
            .unwrap()
            .serialized()
            .to_vec()
        }
    }

    /// A group `<message>` from `participant` carrying these `<enc>`s.
    pub fn group_stanza(
        id: &str,
        group: &str,
        participant: &str,
        encs: Vec<(&str, Vec<u8>)>,
    ) -> Node {
        let s = |v: &str| NodeValue::String(v.into());
        let j = |v: &str| NodeValue::Jid(v.parse().unwrap());
        let attrs = vec![
            ("id", s(id)),
            ("from", j(group)),
            ("participant", j(participant)),
            ("t", s("1766000000")),
            ("type", s("text")),
        ];
        let encs = encs
            .into_iter()
            .map(|(kind, b)| {
                node(
                    "enc",
                    &[("type", s(kind)), ("v", s("3"))],
                    Some(NodeContent::Bytes(b)),
                )
            })
            .collect();
        node("message", &attrs, Some(NodeContent::Nodes(encs)))
    }

    pub fn stanza(id: &str, from: &str, recipient: Option<&str>, enc: (&str, Vec<u8>)) -> Node {
        let s = |v: &str| NodeValue::String(v.into());
        let j = |v: &str| NodeValue::Jid(v.parse().unwrap());
        let mut attrs = vec![
            ("id", s(id)),
            ("from", j(from)),
            ("t", s("1766000000")),
            ("type", s("text")),
        ];
        if let Some(r) = recipient {
            attrs.push(("recipient", j(r)));
        }
        let e = node(
            "enc",
            &[("type", s(enc.0)), ("v", s("3"))],
            Some(NodeContent::Bytes(enc.1)),
        );
        node("message", &attrs, Some(NodeContent::Nodes(vec![e])))
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::e2ee::armadillo::Content;

    fn text_of(i: &Inbound) -> &str {
        match i {
            Inbound::Message(Incoming { decoded, .. }) => match &decoded.content {
                Content::Text { text, .. } => text,
                other => panic!("not text: {other:?}"),
            },
            other => panic!("not a message: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_pkmsg_then_msg_decrypt_to_text_and_get_inactive_receipts() {
        let d = tempdir("pk");
        let path = d.join("ours.json");
        let mut ours = Store::create_pending(&path, "100").unwrap();
        let mut peer = Peer::new(&d, "peer.json", "200", &ours).await;
        let before = ours.prekeys_public().len();

        let first = peer.enc("hello").await;
        assert_eq!(first.0, "pkmsg");
        let (events, replies) =
            handle_message(&stanza("A1", "200.0:3@msgr", None, first), &mut ours, "100").await;
        assert_eq!(events.len(), 1);
        assert_eq!(text_of(&events[0]), "hello");
        let Inbound::Message(m) = &events[0] else {
            unreachable!()
        };
        assert!(!m.meta.from_me);
        assert_eq!(m.meta.chat.to_string(), "200@msgr");
        assert_eq!(m.meta.ts_ms, 1_766_000_000_000);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].tag, "receipt");
        assert_eq!(attr(&replies[0], "type").as_deref(), Some("inactive"));
        assert_eq!(attr(&replies[0], "id").as_deref(), Some("A1"));
        assert_eq!(attr_jid(&replies[0], "to"), "200.0:3@msgr".parse().ok());

        assert_eq!(ours.prekeys_public().len(), before - 1);
        let saved = Store::load(&path, "100").unwrap().unwrap();
        assert_eq!(saved.prekeys_public().len(), before - 1);

        // The peer answers nothing back, so its next message is still a pkmsg; a reply from us
        // would turn it into a msg. Either decrypts.
        let second = peer.enc("again").await;
        let (events, _) = handle_message(
            &stanza("A2", "200.0:3@msgr", None, second),
            &mut ours,
            "100",
        )
        .await;
        assert_eq!(text_of(&events[0]), "again");
    }

    #[tokio::test]
    async fn a_group_message_decrypts_after_its_skdm() {
        let d = tempdir("grp");
        let path = d.join("ours.json");
        let mut ours = Store::create_pending(&path, "100").unwrap();
        let mut b = Peer::new(&d, "b.json", "200", &ours).await;
        let key = b.group_key("555@g.us").await;
        let carrier = b
            .seal(&armadillo::encode_key_transport(None, "555@g.us", &key))
            .await;
        let sk = b.group_enc("555@g.us", "chào nhóm").await;
        let n = group_stanza(
            "G1",
            "555@g.us",
            "200.0:3@msgr",
            vec![carrier, ("skmsg", sk)],
        );
        let (events, replies) = handle_message(&n, &mut ours, "100").await;
        assert_eq!(
            events.len(),
            1,
            "the key carrier is not a message: {events:?}"
        );
        assert_eq!(text_of(&events[0]), "chào nhóm");
        let Inbound::Message(m) = &events[0] else {
            unreachable!()
        };
        assert_eq!(m.meta.chat.to_string(), "555@g.us");
        assert_eq!(m.meta.sender.user.as_str(), "200");
        assert!(!m.meta.from_me);
        assert_eq!(replies.len(), 1);
        assert_eq!(attr(&replies[0], "type").as_deref(), Some("inactive"));
        assert_eq!(
            attr_jid(&replies[0], "participant"),
            "200.0:3@msgr".parse().ok()
        );

        // The sender key is kept: a later skmsg alone decrypts after a reload.
        let mut reloaded = Store::load(&path, "100").unwrap().unwrap();
        let sk = b.group_enc("555@g.us", "lần hai").await;
        let n = group_stanza("G2", "555@g.us", "200.0:3@msgr", vec![("skmsg", sk)]);
        let (events, _) = handle_message(&n, &mut reloaded, "100").await;
        assert_eq!(text_of(&events[0]), "lần hai");

        // Our phone in the same group: from us, in the group.
        let mut phone = Peer::new(&d, "phone.json", "100", &reloaded).await;
        let key = phone.group_key("555@g.us").await;
        let carrier = phone
            .seal(&armadillo::encode_key_transport(
                Some("555@g.us"),
                "555@g.us",
                &key,
            ))
            .await;
        let sk = phone.group_enc("555@g.us", "từ điện thoại").await;
        let n = group_stanza(
            "G3",
            "555@g.us",
            "100.0:104@msgr",
            vec![carrier, ("skmsg", sk)],
        );
        let (events, _) = handle_message(&n, &mut reloaded, "100").await;
        let Inbound::Message(m) = &events[0] else {
            panic!("{events:?}")
        };
        assert!(m.meta.from_me);
        assert_eq!(m.meta.chat.to_string(), "555@g.us");
    }

    #[tokio::test]
    async fn an_skmsg_without_a_sender_key_is_a_placeholder_with_retry() {
        let d = tempdir("nokey");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let mut b = Peer::new(&d, "b.json", "200", &ours).await;
        let _ = b.group_key("555@g.us").await;
        let sk = b.group_enc("555@g.us", "x").await;
        let n = group_stanza("G4", "555@g.us", "200.0:3@msgr", vec![("skmsg", sk)]);
        let (events, replies) = handle_message(&n, &mut ours, "100").await;
        assert!(
            matches!(&events[..], [Inbound::Undecryptable(m)] if m.id == "G4" && m.chat.to_string() == "555@g.us"),
            "{events:?}"
        );
        let retry = replies
            .iter()
            .find(|r| r.tag == "receipt")
            .expect("a retry receipt");
        assert_eq!(attr(retry, "type").as_deref(), Some("retry"));
        assert_eq!(attr_jid(retry, "participant"), "200.0:3@msgr".parse().ok());
        assert!(replies.iter().any(|r| r.tag == "ack"));
    }

    #[tokio::test]
    async fn our_own_other_device_is_from_me_in_the_recipient_chat() {
        let d = tempdir("own");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let mut phone = Peer::new(&d, "phone.json", "100", &ours).await;
        let enc = phone.enc("note to self").await;
        let n = stanza("B1", "100.0:104@msgr", Some("200@msgr"), enc);
        let (events, replies) = handle_message(&n, &mut ours, "100").await;
        let Inbound::Message(m) = &events[0] else {
            panic!("undecryptable")
        };
        assert!(m.meta.from_me);
        assert_eq!(m.meta.chat.to_string(), "200@msgr");
        assert_eq!(m.meta.sender.device, 104);
        assert_eq!(attr(&replies[0], "type").as_deref(), Some("sender"));
        assert_eq!(attr(&replies[0], "recipient").as_deref(), Some("200@msgr"));
    }

    #[tokio::test]
    async fn a_failed_decrypt_yields_a_placeholder_and_a_retry_receipt() {
        let d = tempdir("bad");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let n = stanza("C1", "200.0:3@msgr", None, ("msg", vec![0x33, 1, 2, 3, 4]));
        let (events, replies) = handle_message(&n, &mut ours, "100").await;
        assert!(matches!(&events[..], [Inbound::Undecryptable(m)] if m.id == "C1"));
        let retry = replies
            .iter()
            .find(|r| r.tag == "receipt")
            .expect("a retry receipt");
        assert_eq!(attr(retry, "type").as_deref(), Some("retry"));
        let kids: Vec<&str> = children(retry).iter().map(|c| c.tag.as_ref()).collect();
        assert_eq!(kids, ["retry", "registration"]);
        assert_eq!(attr(&children(retry)[0], "count").as_deref(), Some("1"));
        assert_eq!(
            bytes_of(&children(retry)[1]),
            Some(&ours.registration_id().to_be_bytes()[..])
        );
        assert!(
            replies
                .iter()
                .any(|r| r.tag == "ack" && attr(r, "class").as_deref() == Some("message"))
        );
    }

    #[tokio::test]
    async fn a_redelivery_after_the_keys_moved_on_is_receipted_not_retried() {
        let d = tempdir("dup");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let mut peer = Peer::new(&d, "peer.json", "200", &ours).await;
        let n = stanza("R1", "200.0:3@msgr", None, peer.enc("một lần").await);
        let (events, _) = handle_message(&n, &mut ours, "100").await;
        assert_eq!(events.len(), 1);
        let (events, replies) = handle_message(&n, &mut ours, "100").await;
        assert!(events.is_empty(), "{events:?}");
        assert!(
            replies
                .iter()
                .all(|r| attr(r, "type").as_deref() != Some("retry")),
            "no retry receipt for a duplicate"
        );
        assert!(
            replies.iter().any(|r| r.tag == "receipt"),
            "still receipted"
        );
        // A group skmsg delivered twice: the same.
        let mut b = Peer::new(&d, "b.json", "300", &ours).await;
        let key = b.group_key("555@g.us").await;
        let carrier = b
            .seal(&armadillo::encode_key_transport(None, "555@g.us", &key))
            .await;
        let sk = b.group_enc("555@g.us", "nhóm").await;
        let n = group_stanza(
            "R2",
            "555@g.us",
            "300.0:3@msgr",
            vec![carrier, ("skmsg", sk.clone())],
        );
        assert_eq!(handle_message(&n, &mut ours, "100").await.0.len(), 1);
        let again = group_stanza("R2", "555@g.us", "300.0:3@msgr", vec![("skmsg", sk)]);
        let (events, replies) = handle_message(&again, &mut ours, "100").await;
        assert!(events.is_empty(), "{events:?}");
        assert!(
            replies
                .iter()
                .all(|r| attr(r, "type").as_deref() != Some("retry"))
        );
    }

    #[tokio::test]
    async fn a_second_retry_carries_our_keys_and_the_fifth_is_not_sent() {
        let d = tempdir("retry");
        let ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let n = stanza("D1", "200.0:3@msgr", None, ("msg", vec![0]));
        let second = retry_receipt(&n, &ours, 2);
        let keys = children(&second)
            .iter()
            .find(|c| c.tag == "keys")
            .expect("keys");
        let tags: Vec<&str> = children(keys).iter().map(|c| c.tag.as_ref()).collect();
        assert_eq!(tags, ["type", "identity", "key", "skey", "device-identity"]);
        assert_eq!(
            bytes_of(&children(keys)[1]),
            Some(&ours.identity_public()[..])
        );

        let mut ours = ours;
        let s = |v: &str| NodeValue::String(v.into());
        let e = node(
            "enc",
            &[("type", s("msg")), ("v", s("3")), ("count", s("4"))],
            Some(NodeContent::Bytes(vec![0])),
        );
        let n = node(
            "message",
            &[
                ("id", s("D2")),
                ("from", NodeValue::Jid("200.0:3@msgr".parse().unwrap())),
            ],
            Some(NodeContent::Nodes(vec![e])),
        );
        let (_, replies) = handle_message(&n, &mut ours, "100").await;
        assert!(replies.iter().all(|r| r.tag == "ack"), "no fifth retry");
    }

    #[tokio::test]
    async fn a_changed_identity_is_accepted() {
        let d = tempdir("rekey");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let mut old = Peer::new(&d, "old.json", "200", &ours).await;
        let enc = old.enc("before").await;
        handle_message(&stanza("E1", "200.0:3@msgr", None, enc), &mut ours, "100").await;
        let mut new = Peer::new(&d, "new.json", "200", &ours).await;
        let enc = new.enc("after").await;
        let (events, _) =
            handle_message(&stanza("E2", "200.0:3@msgr", None, enc), &mut ours, "100").await;
        assert_eq!(text_of(&events[0]), "after");
        assert!(
            matches!(&events[1..], [Inbound::KeyChanged(m)] if m.id == "E2"),
            "the key change is shown: {events:?}"
        );
        assert!(ours.take_identity_changes().is_empty(), "reported once");
    }

    #[test]
    fn acks_copy_the_routing_attributes() {
        let s = |v: &str| NodeValue::String(v.into());
        let n = node(
            "notification",
            &[
                ("id", s("N1")),
                ("from", s("s.whatsapp.net")),
                ("type", s("devices")),
                ("participant", s("200@msgr")),
            ],
            None,
        );
        let a = ack_for(&n);
        assert_eq!(a.tag, "ack");
        for (k, v) in [
            ("class", "notification"),
            ("id", "N1"),
            ("to", "s.whatsapp.net"),
            ("type", "devices"),
            ("participant", "200@msgr"),
        ] {
            assert_eq!(attr(&a, k).as_deref(), Some(v), "{k}");
        }
    }

    fn s(v: &str) -> NodeValue {
        NodeValue::String(v.into())
    }

    fn jid(v: &str) -> Jid {
        v.parse().unwrap()
    }

    #[test]
    fn read_receipts_from_peers_name_every_id_and_skip_our_own() {
        let item = |id: &str| node("item", &[("id", s(id))], None);
        let list = node(
            "list",
            &[],
            Some(NodeContent::Nodes(vec![item("m2"), item("m3")])),
        );
        let n = node(
            "receipt",
            &[
                ("id", s("m1")),
                ("from", s("200.0:3@msgr")),
                ("type", s("read")),
                ("t", s("5")),
            ],
            Some(NodeContent::Nodes(vec![list])),
        );
        match read_receipt(&n, "100") {
            Some(Inbound::Read { chat, reader, ids }) => {
                assert_eq!((chat, reader), (jid("200@msgr"), jid("200@msgr")));
                assert_eq!(ids, ["m1", "m2", "m3"]);
            }
            other => panic!("{other:?}"),
        }
        // In a group the reader is the participant.
        let n = node(
            "receipt",
            &[
                ("id", s("g1")),
                ("from", s("55@g.us")),
                ("participant", s("300.0:1@msgr")),
                ("type", s("read")),
            ],
            None,
        );
        assert!(matches!(read_receipt(&n, "100"),
            Some(Inbound::Read { chat, reader, .. }) if chat == jid("55@g.us") && reader == jid("300@msgr")));
        // Our own devices' reads, delivery receipts and receipts without ids are not reads by others.
        for attrs in [
            vec![
                ("id", s("m1")),
                ("from", s("100.0:2@msgr")),
                ("type", s("read")),
            ],
            vec![("id", s("m1")), ("from", s("200@msgr"))],
            vec![
                ("id", s("m1")),
                ("from", s("200@msgr")),
                ("type", s("read-self")),
            ],
            vec![("from", s("200@msgr")), ("type", s("read"))],
        ] {
            assert!(
                read_receipt(&node("receipt", &attrs, None), "100").is_none(),
                "{attrs:?}"
            );
        }
    }

    #[test]
    fn chatstates_from_peers_become_typing() {
        let state = |from: &str, kid: &str| {
            node(
                "chatstate",
                &[("from", s(from))],
                Some(NodeContent::Nodes(vec![node(kid, &[], None)])),
            )
        };
        assert!(
            matches!(chatstate(&state("200.0:3@msgr", "composing"), "100"),
            Some(Inbound::Typing { chat, sender, typing: true }) if chat == jid("200@msgr") && sender == jid("200@msgr"))
        );
        assert!(matches!(
            chatstate(&state("200@msgr", "paused"), "100"),
            Some(Inbound::Typing { typing: false, .. })
        ));
        assert!(chatstate(&state("100.0:2@msgr", "composing"), "100").is_none());
        assert!(chatstate(&state("200@msgr", "recording"), "100").is_none());
    }
}
