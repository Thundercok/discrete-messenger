//! Outgoing 1:1 messages: the device lists of both sides, a Signal session per device, one
//! `<enc>` per device in a `<message>` stanza, and answers to retry receipts. Ported from
//! whatsmeow's `sendfb.go` (`SendFBMessage`, `sendDMV3`, `prepareMessageNodeV3`,
//! `encryptMessageForDeviceV3`), `user.go` (`getFBIDDevices`, `parseFBDeviceList`),
//! `prekeys.go` (`fetchPreKeys`, `nodeToPreKeyBundle`) and `retry.go` (`handleRetryReceipt`).

use std::collections::VecDeque;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD as B64_RAW;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use wacore_libsignal::protocol::{
    CiphertextMessage, IdentityKey, PreKeyBundle, PreKeyId, PublicKey, SignedPreKeyId,
    UsePQRatchet, create_sender_key_distribution_message, group_encrypt, message_encrypt,
    process_prekey_bundle,
};

use rand::SeedableRng;

use super::armadillo::{
    Outgoing, encode_application, encode_key_transport, encode_transport, stanza_kind,
};
use super::recv::{is_group, sender_key_name, signal_address};
use super::socket::{
    Frames, Jid, Node, NodeContent, NodeValue, NoiseConn, attr, attr_jid, bytes_of, children, node,
};
use super::store::Store;
use super::{elog, h8};
use crate::e2ee::link::IQ_TIMEOUT;

const SERVER: &str = "s.whatsapp.net";
/// whatsmeow asks for at most 15 users' devices per IQ.
const DEVICE_CHUNK: usize = 15;

fn s(v: &str) -> NodeValue {
    NodeValue::String(v.into())
}

fn bytes(tag: &str, b: Vec<u8>) -> Node {
    node(tag, &[], Some(NodeContent::Bytes(b)))
}

fn nodes(tag: &str, attrs: &[(&str, NodeValue)], kids: Vec<Node>) -> Node {
    node(tag, attrs, Some(NodeContent::Nodes(kids)))
}

fn iq(xmlns: &str, kids: Vec<Node>) -> Node {
    nodes(
        "iq",
        &[("xmlns", s(xmlns)), ("type", s("get")), ("to", s(SERVER))],
        kids,
    )
}

fn child<'a>(n: &'a Node, tag: &str) -> Option<&'a Node> {
    children(n).iter().find(|c| c.tag == tag)
}

/// A Messenger message id as whatsmeow makes one for a Messenger client
/// (`GenerateFacebookMessageID`): milliseconds shifted left 22 bits, 22 random bits.
pub fn message_id() -> String {
    let ms = chrono::Utc::now().timestamp_millis();
    let r = i64::from(rand::random::<u32>()) & ((1 << 22) - 1);
    ((ms << 22) | r).to_string()
}

/// `fbid:devices` for these users (non-AD jids).
pub fn devices_iq(users: &[Jid]) -> Node {
    let list = users
        .iter()
        .map(|u| node("user", &[("jid", NodeValue::Jid(u.clone()))], None))
        .collect();
    iq("fbid:devices", vec![nodes("users", &[], list)])
}

/// whatsmeow `parseFBDeviceList` over every `<user>` of a `fbid:devices` answer.
pub fn parse_devices(resp: &Node) -> Vec<Jid> {
    let Some(users) = child(resp, "users") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for user in children(users).iter().filter(|u| u.tag == "user") {
        let Some(jid) = attr_jid(user, "jid") else {
            continue;
        };
        let Some(list) = child(user, "devices") else {
            continue;
        };
        for d in children(list).iter().filter(|d| d.tag == "device") {
            if let Some(id) = attr(d, "id").and_then(|v| v.parse::<u16>().ok()) {
                out.push(jid.to_non_ad().with_device(id));
            }
        }
    }
    out
}

/// Every device of `users`, asked in chunks of 15.
pub async fn devices<F: Frames>(
    conn: &mut NoiseConn<F>,
    users: &[Jid],
    later: &mut VecDeque<Node>,
) -> Result<Vec<Jid>> {
    let mut out = Vec::new();
    for chunk in users.chunks(DEVICE_CHUNK) {
        let resp = conn
            .iq(devices_iq(chunk), IQ_TIMEOUT, later)
            .await
            .context("device list")?;
        out.extend(parse_devices(&resp));
    }
    Ok(out)
}

fn key_of(n: &Node) -> Result<(u32, PublicKey)> {
    let id = child(n, "id")
        .and_then(bytes_of)
        .ok_or(anyhow!("no key id"))?;
    if id.len() != 3 {
        bail!("a key id is not 3 bytes");
    }
    let id = u32::from_be_bytes([0, id[0], id[1], id[2]]);
    let value = child(n, "value")
        .and_then(bytes_of)
        .ok_or(anyhow!("no key value"))?;
    let key = PublicKey::from_djb_public_key_bytes(value).map_err(|_| anyhow!("bad key"))?;
    Ok((id, key))
}

/// whatsmeow `nodeToPreKeyBundle`: a `<user>` of a prekey answer, or a retry receipt.
pub fn bundle_from(n: &Node, device: u32) -> Result<PreKeyBundle> {
    if child(n, "error").is_some() {
        bail!("the server had no prekeys for this device");
    }
    let reg = child(n, "registration")
        .and_then(bytes_of)
        .filter(|b| b.len() == 4)
        .ok_or(anyhow!("no registration id"))?;
    let reg = u32::from_be_bytes([reg[0], reg[1], reg[2], reg[3]]);
    let keys = child(n, "keys").unwrap_or(n);
    let identity = child(keys, "identity")
        .and_then(bytes_of)
        .filter(|b| b.len() == 32)
        .ok_or(anyhow!("no identity key"))?;
    let identity = IdentityKey::new(
        PublicKey::from_djb_public_key_bytes(identity).map_err(|_| anyhow!("bad identity"))?,
    );
    let prekey = match child(keys, "key") {
        Some(k) => {
            let (id, key) = key_of(k)?;
            Some((PreKeyId::from(id), key))
        }
        None => None,
    };
    let skey = child(keys, "skey").ok_or(anyhow!("no signed prekey"))?;
    let (sid, spub) = key_of(skey)?;
    let sig = child(skey, "signature")
        .and_then(bytes_of)
        .ok_or(anyhow!("no signature"))?
        .to_vec();
    PreKeyBundle::new(
        reg,
        device.into(),
        prekey,
        SignedPreKeyId::from(sid),
        spub,
        sig,
        identity,
    )
    .map_err(|e| anyhow!("the bundle is malformed: {e}"))
}

fn rng() -> rand::rngs::StdRng {
    // The thread-local generator cannot be held across an await in a spawned task.
    rand::rngs::StdRng::from_rng(&mut rand::rng())
}

async fn take_bundle(store: &mut Store, jid: &Jid, bundle: &PreKeyBundle) -> Result<()> {
    let addr = signal_address(jid);
    let st = store.stores();
    process_prekey_bundle(
        &addr,
        st.sessions,
        st.identities,
        bundle,
        &mut rng(),
        UsePQRatchet::No,
    )
    .await
    .map_err(|e| anyhow!("the prekey bundle was refused: {e}"))?;
    Ok(())
}

/// Fetches bundles for `devices` and starts sessions (whatsmeow `fetchPreKeys`). A device the
/// server has no keys for is skipped and logged.
pub async fn fetch_sessions<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &mut Store,
    devices: &[Jid],
    later: &mut VecDeque<Node>,
) -> Result<()> {
    if devices.is_empty() {
        return Ok(());
    }
    let list = devices
        .iter()
        .map(|d| {
            node(
                "user",
                &[
                    ("jid", NodeValue::Jid(d.clone())),
                    ("reason", s("identity")),
                ],
                None,
            )
        })
        .collect();
    let resp = conn
        .iq(
            iq("encrypt", vec![nodes("key", &[], list)]),
            IQ_TIMEOUT,
            later,
        )
        .await
        .context("prekey bundles")?;
    let users = child(&resp, "list").ok_or(anyhow!("the prekey answer has no list"))?;
    for user in children(users).iter().filter(|u| u.tag == "user") {
        let Some(jid) = attr_jid(user, "jid") else {
            continue;
        };
        let got = match bundle_from(user, u32::from(jid.device)) {
            Ok(b) => take_bundle(store, &jid, &b).await,
            Err(e) => Err(e),
        };
        if let Err(e) = got {
            elog!("device {}: {e}", h8(&jid.to_string()));
        }
    }
    Ok(())
}

/// Starts a session with every device in `devices` that has none.
pub async fn ensure_sessions<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &mut Store,
    devices: &[Jid],
    later: &mut VecDeque<Node>,
) -> Result<()> {
    let missing: Vec<Jid> = devices
        .iter()
        .filter(|d| !store.has_session(&signal_address(d)))
        .cloned()
        .collect();
    fetch_sessions(conn, store, &missing, later).await
}

/// One message's application bytes and their franking tag (HMAC-SHA256 under a fresh key
/// that travels inside the application).
#[derive(Debug, Clone)]
pub struct Prepared {
    pub app: Vec<u8>,
    pub tag: Vec<u8>,
}

pub fn prepare(out: &Outgoing) -> Prepared {
    let key: [u8; 32] = rand::random();
    let app = encode_application(out, &key);
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&key).expect("any key length");
    mac.update(&app);
    Prepared {
        tag: mac.finalize().into_bytes().to_vec(),
        app,
    }
}

/// `decrypt-fail="hide"`: reactions, edits and unsends are not shown as a failed message.
fn hidden(out: &Outgoing) -> bool {
    !matches!(out, Outgoing::Text { .. })
}

/// One `<enc>` for one device (whatsmeow `encryptMessageForDeviceV3`).
async fn encrypt_for(
    store: &mut Store,
    to: &Jid,
    plain: &[u8],
    extra: &[(&str, NodeValue)],
) -> Result<Node> {
    let addr = signal_address(to);
    if !store.has_session(&addr) {
        bail!("no session");
    }
    let st = store.stores();
    let ct = message_encrypt(plain, &addr, st.sessions, st.identities)
        .await
        .map_err(|e| anyhow!("encrypt: {e}"))?;
    let (kind, body) = match ct {
        CiphertextMessage::PreKeySignalMessage(m) => ("pkmsg", m.serialized().to_vec()),
        CiphertextMessage::SignalMessage(m) => ("msg", m.serialized().to_vec()),
        _ => bail!("an unexpected ciphertext type"),
    };
    let mut attrs = vec![("v", s("3")), ("type", s(kind))];
    attrs.extend(extra.iter().cloned());
    Ok(node("enc", &attrs, Some(NodeContent::Bytes(body))))
}

fn same_device(a: &Jid, b: &Jid) -> bool {
    a.user == b.user && a.device == b.device
}

fn franking_and_trace(tag: &[u8]) -> Vec<Node> {
    vec![
        nodes("franking", &[], vec![bytes("franking_tag", tag.to_vec())]),
        nodes(
            "trace",
            &[],
            vec![bytes(
                "request_id",
                uuid::Uuid::new_v4().as_bytes().to_vec(),
            )],
        ),
    ]
}

/// Sends `out` to the 1:1 chat `to` (a non-AD jid) from this device `own` (an AD jid): one
/// `<enc>` for every device of the peer and every other device of ours, which also learn
/// the destination. Returns how many devices it was encrypted for and what was sent, kept
/// for retry receipts. The server's `<ack>` comes later, on the link.
pub async fn send_dm<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &mut Store,
    own: &Jid,
    to: &Jid,
    id: &str,
    out: &Outgoing,
    later: &mut VecDeque<Node>,
) -> Result<(usize, Prepared)> {
    let all = devices(conn, &[to.to_non_ad(), own.to_non_ad()], later).await?;
    let targets: Vec<Jid> = all.into_iter().filter(|d| !same_device(d, own)).collect();
    ensure_sessions(conn, store, &targets, later).await?;
    let prepared = prepare(out);
    let extra: Vec<(&str, NodeValue)> = if hidden(out) {
        vec![("decrypt-fail", s("hide"))]
    } else {
        Vec::new()
    };
    let destination = to.to_non_ad().to_string();
    let to_self = to.user == own.user;
    let mut participants = Vec::new();
    let mut peer_reached = 0;
    for d in &targets {
        let dsm = (d.user == own.user).then_some(destination.as_str());
        let plain = encode_transport(&prepared.app, dsm, None, id);
        match encrypt_for(store, d, &plain, &extra).await {
            Ok(enc) => {
                peer_reached += usize::from(d.user == to.user);
                participants.push(nodes(
                    "to",
                    &[("jid", NodeValue::Jid(d.clone()))],
                    vec![enc],
                ))
            }
            Err(e) => elog!("message {} for device {}: {e}", h8(id), h8(&d.to_string())),
        }
    }
    if let Err(e) = store.save() {
        elog!("the key store was not saved after a send: {e}");
    }
    let reached = participants.len();
    // Our own other devices only would look sent while the other person never gets it.
    if reached == 0 || (!to_self && peer_reached == 0) {
        bail!("no device of this chat could be reached");
    }
    let (kind, edit) = stanza_kind(out);
    let mut attrs = vec![
        ("id", s(id)),
        ("type", s(kind)),
        ("to", NodeValue::Jid(to.to_non_ad())),
    ];
    if let Some(e) = edit {
        attrs.push(("edit", s(e)));
    }
    let mut content = vec![nodes("participants", &[], participants)];
    if hidden(out) {
        content.push(node("meta", &[("decrypt-fail", s("hide"))], None));
    }
    content.extend(franking_and_trace(&prepared.tag));
    conn.send(&nodes("message", &attrs, content)).await?;
    Ok((reached, prepared))
}

/// whatsmeow `getGroupInfo`: `<iq xmlns="w:g2" type="get" to=<group>><query
/// request="interactive"/></iq>`.
pub fn group_info_iq(group: &Jid) -> Node {
    nodes(
        "iq",
        &[
            ("xmlns", s("w:g2")),
            ("type", s("get")),
            ("to", NodeValue::Jid(group.to_non_ad())),
        ],
        vec![node("query", &[("request", s("interactive"))], None)],
    )
}

/// The fbids of a group's members, this account included (whatsmeow `parseGroupNode`).
pub async fn group_members<F: Frames>(
    conn: &mut NoiseConn<F>,
    group: &Jid,
    later: &mut VecDeque<Node>,
) -> Result<Vec<String>> {
    let resp = conn
        .iq(group_info_iq(group), IQ_TIMEOUT, later)
        .await
        .context("group members")?;
    let info = child(&resp, "group").ok_or(anyhow!("the group answer has no group"))?;
    let mut out: Vec<String> = Vec::new();
    for p in children(info).iter().filter(|c| c.tag == "participant") {
        if let Some(j) = attr_jid(p, "jid") {
            let user = j.user.to_string();
            if !out.contains(&user) {
                out.push(user);
            }
        }
    }
    Ok(out)
}

/// whatsmeow `participantListHashV2`: `2:` and the base64 of the first 6 bytes of the
/// SHA-256 of every device's `user.agent:device@server`, sorted and joined.
pub fn participant_hash(devices: &[Jid]) -> String {
    use sha2::Digest;
    let mut all: Vec<String> = devices
        .iter()
        .map(|d| format!("{}.{}:{}@{}", d.user, d.agent, d.device, d.server))
        .collect();
    all.sort();
    let hash = Sha256::digest(all.concat().as_bytes());
    format!("2:{}", B64_RAW.encode(&hash[..6]))
}

/// Our sender key for `group`, as a distribution message (made on first use).
async fn own_sender_key(store: &mut Store, group: &Jid, own: &Jid) -> Result<Vec<u8>> {
    let st = store.stores();
    let skdm = create_sender_key_distribution_message(
        &sender_key_name(group, own),
        st.sender_keys,
        &mut rng(),
    )
    .await
    .map_err(|e| anyhow!("our sender key: {e}"))?;
    Ok(skdm.serialized().to_vec())
}

/// Sends `out` to the group `group` from this device `own` (whatsmeow `sendGroupV3`): every
/// other device of every member gets our sender key over its own session, and the message
/// goes once, as an `skmsg` under that key. Returns how many devices got the key, and what
/// was sent, kept for retry receipts.
#[allow(clippy::too_many_arguments)]
pub async fn send_group<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &mut Store,
    own: &Jid,
    group: &Jid,
    id: &str,
    out: &Outgoing,
    later: &mut VecDeque<Node>,
) -> Result<(usize, Prepared)> {
    let group = group.to_non_ad();
    let mut members = group_members(conn, &group, later).await?;
    if members.is_empty() {
        bail!("the group lists no members");
    }
    if !members.iter().any(|m| m == own.user.as_str()) {
        members.push(own.user.to_string());
    }
    let users: Vec<Jid> = members
        .iter()
        .map(|u| Jid::new(u.as_str(), wacore_binary::Server::Messenger))
        .collect();
    let all = devices(conn, &users, later).await?;
    let targets: Vec<Jid> = all
        .iter()
        .filter(|d| !same_device(d, own))
        .cloned()
        .collect();
    ensure_sessions(conn, store, &targets, later).await?;
    let key = own_sender_key(store, &group, own).await?;
    let extra: Vec<(&str, NodeValue)> = if hidden(out) {
        vec![("decrypt-fail", s("hide"))]
    } else {
        Vec::new()
    };
    let destination = group.to_string();
    let mut participants = Vec::new();
    for d in &targets {
        let dsm = (d.user == own.user).then_some(destination.as_str());
        let plain = encode_key_transport(dsm, &destination, &key);
        match encrypt_for(store, d, &plain, &extra).await {
            Ok(enc) => participants.push(nodes(
                "to",
                &[("jid", NodeValue::Jid(d.clone()))],
                vec![enc],
            )),
            Err(e) => elog!("message {} for device {}: {e}", h8(id), h8(&d.to_string())),
        }
    }
    let reached = participants.len();
    if reached == 0 && !targets.is_empty() {
        bail!("no device of this group could be reached");
    }
    let prepared = prepare(out);
    let plain = encode_transport(&prepared.app, None, None, id);
    let skmsg = {
        let st = store.stores();
        group_encrypt(
            st.sender_keys,
            &sender_key_name(&group, own),
            &plain,
            &mut rng(),
        )
        .await
        .map_err(|e| anyhow!("group encrypt: {e}"))?
        .serialized()
        .to_vec()
    };
    if let Err(e) = store.save() {
        elog!("the key store was not saved after a group send: {e}");
    }
    let (kind, edit) = stanza_kind(out);
    let mut attrs = vec![
        ("id", s(id)),
        ("type", s(kind)),
        ("to", NodeValue::Jid(group.clone())),
        ("phash", s(&participant_hash(&all))),
    ];
    if let Some(e) = edit {
        attrs.push(("edit", s(e)));
    }
    let mut content = vec![nodes("participants", &[], participants)];
    if hidden(out) {
        content.push(node("meta", &[("decrypt-fail", s("hide"))], None));
    }
    content.extend(franking_and_trace(&prepared.tag));
    content.push(node(
        "enc",
        &[("v", s("3")), ("type", s("skmsg"))],
        Some(NodeContent::Bytes(skmsg)),
    ));
    conn.send(&nodes("message", &attrs, content)).await?;
    Ok((reached, prepared))
}

/// whatsmeow `MarkRead`: `<receipt id=<first> type=read to=<chat> t [participant]>` with the
/// other ids as `<list><item id/></list>`. `None` without ids.
pub fn read_receipt_node(
    chat: &Jid,
    sender: Option<&Jid>,
    ids: &[String],
    ts_s: i64,
) -> Option<Node> {
    let (first, rest) = ids.split_first()?;
    let mut attrs = vec![
        ("id", NodeValue::String(first.as_str().into())),
        ("type", NodeValue::String("read".into())),
        ("to", NodeValue::Jid(chat.clone())),
        ("t", NodeValue::String(ts_s.to_string().into())),
    ];
    if let Some(p) = sender {
        attrs.push(("participant", NodeValue::Jid(p.to_non_ad())));
    }
    let content = (!rest.is_empty()).then(|| {
        let items = rest
            .iter()
            .map(|id| {
                node(
                    "item",
                    &[("id", NodeValue::String(id.as_str().into()))],
                    None,
                )
            })
            .collect();
        NodeContent::Nodes(vec![node("list", &[], Some(NodeContent::Nodes(items)))])
    });
    Some(node("receipt", &attrs, content))
}

/// whatsmeow `SendChatPresence`: `<chatstate to><composing/></chatstate>` or `<paused/>`.
pub fn chatstate_node(chat: &Jid, typing: bool) -> Node {
    let state = if typing { "composing" } else { "paused" };
    node(
        "chatstate",
        &[("to", NodeValue::Jid(chat.clone()))],
        Some(NodeContent::Nodes(vec![node(state, &[], None)])),
    )
}

/// A message this device sent, kept to answer retry receipts.
#[derive(Debug, Clone)]
pub struct Sent {
    pub id: String,
    /// The chat (non-AD).
    pub to: Jid,
    pub out: Outgoing,
    pub prepared: Prepared,
    pub ts_s: i64,
}

/// whatsmeow `handleRetryReceipt` for a 1:1 message: a fresh session from the receipt's keys
/// (or fetched, when we have none), then the message again for that one device.
pub async fn answer_retry<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &mut Store,
    own: &Jid,
    receipt: &Node,
    sent: &Sent,
    later: &mut VecDeque<Node>,
) -> Result<()> {
    let from = attr_jid(receipt, "from").ok_or(anyhow!("a retry receipt with no sender"))?;
    let device = attr_jid(receipt, "participant").unwrap_or_else(|| from.clone());
    let count = child(receipt, "retry")
        .and_then(|r| attr(r, "count"))
        .unwrap_or_else(|| "1".into());
    if child(receipt, "keys").is_some() {
        let b = bundle_from(receipt, u32::from(device.device))?;
        take_bundle(store, &device, &b).await?;
    } else if !store.has_session(&signal_address(&device)) {
        fetch_sessions(conn, store, std::slice::from_ref(&device), later).await?;
    }
    let dsm_to = sent.to.to_string();
    let dsm = (device.user == own.user).then_some(dsm_to.as_str());
    let key = if is_group(&sent.to) {
        Some(own_sender_key(store, &sent.to, own).await?)
    } else {
        None
    };
    let skdm = key.as_deref().map(|k| (dsm_to.as_str(), k));
    let plain = encode_transport(&sent.prepared.app, dsm, skdm, &sent.id);
    let mut extra = vec![("count", s(&count))];
    if hidden(&sent.out) {
        extra.push(("decrypt-fail", s("hide")));
    }
    let enc = encrypt_for(store, &device, &plain, &extra).await?;
    if let Err(e) = store.save() {
        elog!("the key store was not saved after a retry: {e}");
    }
    let (kind, edit) = stanza_kind(&sent.out);
    let mut attrs = vec![
        (
            "to",
            receipt.attrs.get("from").cloned().unwrap_or(s(SERVER)),
        ),
        ("type", s(kind)),
        ("id", s(&sent.id)),
        ("t", s(&sent.ts_s.to_string())),
        ("device_fanout", s("false")),
    ];
    for k in ["participant", "recipient"] {
        if let Some(v) = receipt.attrs.get(k) {
            attrs.push((k, v.clone()));
        }
    }
    if let Some(e) = edit {
        attrs.push(("edit", s(e)));
    }
    let mut content = vec![enc];
    content.extend(franking_and_trace(&sent.prepared.tag));
    conn.send(&nodes("message", &attrs, content)).await
}

#[cfg(test)]
pub mod test_support {
    //! Parties that answer a sender's device and prekey questions and read what it sent.
    use super::*;
    use crate::e2ee::armadillo::{self, Content};
    use crate::e2ee::recv::test_support::tempdir;
    use wacore_libsignal::protocol::{PreKeySignalMessage, SignalMessage, message_decrypt};

    pub struct Party {
        pub jid: Jid,
        pub store: Store,
    }

    impl Party {
        pub fn new(dir: &std::path::Path, jid: &str) -> Party {
            let jid: Jid = jid.parse().unwrap();
            let store = Store::create_pending(
                &dir.join(format!("{}-{}.json", jid.user, jid.device)),
                &jid.user,
            )
            .unwrap();
            Party { jid, store }
        }

        /// This party as a `<user>` of a prekey answer.
        pub fn bundle_node(&self) -> Node {
            let (pid, ppub) = self.store.prekeys_public()[0];
            let (sid, spub, sig) = self.store.signed_prekey();
            let id3 = |i: u32| i.to_be_bytes()[1..].to_vec();
            nodes(
                "user",
                &[("jid", NodeValue::Jid(self.jid.clone()))],
                vec![
                    bytes(
                        "registration",
                        self.store.registration_id().to_be_bytes().to_vec(),
                    ),
                    bytes("identity", self.store.identity_public().to_vec()),
                    nodes(
                        "key",
                        &[],
                        vec![bytes("id", id3(pid)), bytes("value", ppub.to_vec())],
                    ),
                    nodes(
                        "skey",
                        &[],
                        vec![
                            bytes("id", id3(sid)),
                            bytes("value", spub.to_vec()),
                            bytes("signature", sig),
                        ],
                    ),
                ],
            )
        }

        /// Decrypts this party's `<enc>` from `from`: the transport plaintext.
        pub async fn open(&mut self, from: &Jid, enc: &Node) -> Vec<u8> {
            let ct = bytes_of(enc).unwrap();
            let msg = match attr(enc, "type").as_deref() {
                Some("pkmsg") => CiphertextMessage::PreKeySignalMessage(
                    PreKeySignalMessage::try_from(ct).unwrap(),
                ),
                _ => CiphertextMessage::SignalMessage(SignalMessage::try_from(ct).unwrap()),
            };
            let st = self.store.stores();
            message_decrypt(
                &msg,
                &signal_address(from),
                st.sessions,
                st.identities,
                st.prekeys,
                st.signed,
                &mut rng(),
                UsePQRatchet::No,
            )
            .await
            .unwrap()
            .plaintext
        }
    }

    pub fn text_of(plain: &[u8]) -> String {
        match armadillo::decode(plain).unwrap().content {
            Content::Text { text, .. } => text,
            other => panic!("not text: {other:?}"),
        }
    }

    /// A `fbid:devices` answer listing these devices.
    pub fn device_answer(q: &Node, devices: &[Jid]) -> Node {
        let mut by_user: Vec<(String, Vec<u16>)> = Vec::new();
        for j in devices {
            match by_user.iter_mut().find(|(u, _)| *u == j.user.as_str()) {
                Some((_, d)) => d.push(j.device),
                None => by_user.push((j.user.to_string(), vec![j.device])),
            }
        }
        let users = by_user
            .into_iter()
            .map(|(u, ds)| {
                let devs = ds
                    .into_iter()
                    .map(|d| node("device", &[("id", s(&d.to_string()))], None))
                    .collect();
                nodes(
                    "user",
                    &[("jid", NodeValue::Jid(format!("{u}@msgr").parse().unwrap()))],
                    vec![nodes("devices", &[("dhash", s("x"))], devs)],
                )
            })
            .collect();
        result(q, vec![nodes("users", &[], users)])
    }

    pub fn result(q: &Node, kids: Vec<Node>) -> Node {
        let id = attr(q, "id").unwrap();
        let content = (!kids.is_empty()).then_some(NodeContent::Nodes(kids));
        node("iq", &[("id", s(&id)), ("type", s("result"))], content)
    }

    pub fn dir(tag: &str) -> std::path::PathBuf {
        tempdir(tag)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::e2ee::socket::fake::{FakeServer, pipe};
    use crate::e2ee::socket::{NoiseCertPolicy, client_payload, handshake};
    use wacore_libsignal::protocol::KeyPair;

    async fn connected() -> (NoiseConn<crate::e2ee::socket::fake::PipeFrames>, FakeServer) {
        let (client, server) = pipe();
        let srv = tokio::spawn(FakeServer::accept(server));
        let auth = crate::e2ee::auth::E2eeAuth {
            fbid: "100".into(),
            app_id: "1".into(),
            cat: "CAT".into(),
            cat_expires_s: 0,
            revision: 1,
        };
        let conn = handshake(
            client,
            KeyPair::generate(&mut rand::rng()),
            client_payload(&auth, 7),
            NoiseCertPolicy::DangerSkipCertChainVerify,
        )
        .await
        .unwrap();
        (conn, srv.await.unwrap().0)
    }

    #[test]
    fn message_ids_are_facebook_numbers_and_differ() {
        let a = message_id();
        let b = message_id();
        assert_ne!(a, b);
        let ms = a.parse::<i64>().unwrap() >> 22;
        let now = chrono::Utc::now().timestamp_millis();
        assert!((now - 1000..=now).contains(&ms), "{ms} vs {now}");
    }

    #[tokio::test]
    async fn a_dm_to_someone_without_devices_fails_and_sends_nothing() {
        let d = dir("send-dm-nobody");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let own: Jid = "100:7@msgr".parse().unwrap();
        let to: Jid = "200@msgr".parse().unwrap();
        let mine = Party::new(&d, "100:0@msgr");
        let (mut conn, mut srv) = connected().await;
        let bundles = vec![mine.bundle_node()];
        let listed = vec![mine.jid.clone(), own.clone()];
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            srv.send(&device_answer(&q, &listed)).await;
            let q = srv.recv().await;
            srv.send(&result(&q, vec![nodes("list", &[], bundles)]))
                .await;
            // Nothing more may arrive: the next frame would be a message.
            tokio::time::timeout(std::time::Duration::from_millis(200), srv.recv())
                .await
                .is_err()
        });
        let out = Outgoing::Text {
            text: "chào".into(),
            reply_to: None,
        };
        let Err(err) = send_dm(
            &mut conn,
            &mut ours,
            &own,
            &to,
            "78",
            &out,
            &mut VecDeque::new(),
        )
        .await
        else {
            panic!("a DM nobody can receive is not sent");
        };
        assert!(format!("{err}").contains("no device"), "{err}");
        assert!(server.await.unwrap(), "no message stanza went out");
        drop(conn);
    }

    #[tokio::test]
    async fn a_dm_reaches_every_peer_and_own_device_but_this_one() {
        let d = dir("send-dm");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let own: Jid = "100:7@msgr".parse().unwrap();
        let to: Jid = "200@msgr".parse().unwrap();
        let mut parties = [
            Party::new(&d, "200:0@msgr"),
            Party::new(&d, "200:5@msgr"),
            Party::new(&d, "100:0@msgr"),
            Party::new(&d, "100:104@msgr"),
        ];
        let (mut conn, mut srv) = connected().await;
        let bundles: Vec<Node> = parties.iter().map(Party::bundle_node).collect();
        let mut listed: Vec<Jid> = parties.iter().map(|p| p.jid.clone()).collect();
        listed.push(own.clone());
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            assert_eq!(attr(&q, "xmlns").as_deref(), Some("fbid:devices"));
            srv.send(&device_answer(&q, &listed)).await;
            let q = srv.recv().await;
            assert_eq!(attr(&q, "xmlns").as_deref(), Some("encrypt"));
            let asked = children(child(&q, "key").unwrap()).len();
            assert_eq!(asked, 4, "this device is not asked for");
            srv.send(&result(&q, vec![nodes("list", &[], bundles)]))
                .await;
            srv.recv().await
        });
        let out = Outgoing::Text {
            text: "chào".into(),
            reply_to: None,
        };
        let (reached, prepared) = send_dm(
            &mut conn,
            &mut ours,
            &own,
            &to,
            "77",
            &out,
            &mut VecDeque::new(),
        )
        .await
        .unwrap();
        assert_eq!(reached, 4);
        let msg = server.await.unwrap();
        assert_eq!(msg.tag, "message");
        assert_eq!(attr(&msg, "id").as_deref(), Some("77"));
        assert_eq!(attr(&msg, "type").as_deref(), Some("text"));
        assert_eq!(attr(&msg, "to").as_deref(), Some("200@msgr"));
        let tag = child(child(&msg, "franking").unwrap(), "franking_tag")
            .and_then(bytes_of)
            .unwrap();
        assert_eq!(tag, prepared.tag.as_slice());
        let tos = children(child(&msg, "participants").unwrap());
        assert_eq!(tos.len(), 4);
        for t in tos {
            let jid = attr_jid(t, "jid").unwrap();
            let p = parties
                .iter_mut()
                .find(|p| same_device(&p.jid, &jid))
                .unwrap();
            let enc = &children(t)[0];
            assert_eq!(attr(enc, "type").as_deref(), Some("pkmsg"));
            let plain = p.open(&own, enc).await;
            assert_eq!(text_of(&plain), "chào");
            let carries_dsm = plain.windows(8).any(|w| w == b"200@msgr");
            assert_eq!(carries_dsm, jid.user == "100", "{jid}");
        }
    }

    #[tokio::test]
    async fn a_group_send_distributes_our_sender_key_and_members_decrypt() {
        use wacore_libsignal::protocol::{
            SenderKeyDistributionMessage, group_decrypt, process_sender_key_distribution_message,
        };
        let d = dir("send-group");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let own: Jid = "100:7@msgr".parse().unwrap();
        let group: Jid = "555@g.us".parse().unwrap();
        let mut parties = [
            Party::new(&d, "200:0@msgr"),
            Party::new(&d, "300:2@msgr"),
            Party::new(&d, "100:104@msgr"),
        ];
        let (mut conn, mut srv) = connected().await;
        let bundles: Vec<Node> = parties.iter().map(Party::bundle_node).collect();
        let mut listed: Vec<Jid> = parties.iter().map(|p| p.jid.clone()).collect();
        listed.push(own.clone());
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            assert_eq!(attr(&q, "xmlns").as_deref(), Some("w:g2"));
            assert_eq!(attr(&q, "to").as_deref(), Some("555@g.us"));
            let member = |u: &str| {
                node(
                    "participant",
                    &[("jid", NodeValue::Jid(format!("{u}@msgr").parse().unwrap()))],
                    None,
                )
            };
            let info = nodes(
                "group",
                &[("id", s("555"))],
                vec![member("100"), member("200"), member("300")],
            );
            srv.send(&result(&q, vec![info])).await;
            let q = srv.recv().await;
            assert_eq!(attr(&q, "xmlns").as_deref(), Some("fbid:devices"));
            let users = children(child(&q, "users").unwrap()).len();
            assert_eq!(users, 3, "every member, us included");
            srv.send(&device_answer(&q, &listed)).await;
            let q = srv.recv().await;
            assert_eq!(attr(&q, "xmlns").as_deref(), Some("encrypt"));
            srv.send(&result(&q, vec![nodes("list", &[], bundles)]))
                .await;
            srv.recv().await
        });
        let out = Outgoing::Text {
            text: "chào cả nhóm".into(),
            reply_to: None,
        };
        let (reached, _) = send_group(
            &mut conn,
            &mut ours,
            &own,
            &group,
            "88",
            &out,
            &mut VecDeque::new(),
        )
        .await
        .unwrap();
        assert_eq!(reached, 3);
        let msg = server.await.unwrap();
        assert_eq!(msg.tag, "message");
        assert_eq!(attr(&msg, "to").as_deref(), Some("555@g.us"));
        assert_eq!(attr(&msg, "type").as_deref(), Some("text"));
        let phash = attr(&msg, "phash").unwrap();
        assert!(phash.starts_with("2:") && phash.len() == 10, "{phash}");
        let skmsg = children(&msg)
            .iter()
            .find(|c| c.tag == "enc")
            .expect("an skmsg");
        assert_eq!(attr(skmsg, "type").as_deref(), Some("skmsg"));
        assert_eq!(attr(skmsg, "v").as_deref(), Some("3"));
        let sk = bytes_of(skmsg).unwrap().to_vec();
        let tos = children(child(&msg, "participants").unwrap());
        assert_eq!(tos.len(), 3);
        for t in tos {
            let jid = attr_jid(t, "jid").unwrap();
            let p = parties
                .iter_mut()
                .find(|p| same_device(&p.jid, &jid))
                .unwrap();
            let plain = p.open(&own, &children(t)[0]).await;
            let decoded = crate::e2ee::armadillo::decode(&plain).unwrap();
            assert!(
                matches!(decoded.content, crate::e2ee::armadillo::Content::Other(_)),
                "only the key"
            );
            let (g, key) = decoded.skdm.expect("our sender key");
            assert_eq!(g, "555@g.us");
            let name = crate::e2ee::recv::sender_key_name(&group, &own);
            let st = p.store.stores();
            let key = SenderKeyDistributionMessage::try_from(key.as_slice()).unwrap();
            process_sender_key_distribution_message(&name, &key, st.sender_keys)
                .await
                .unwrap();
            let plain = group_decrypt(&sk, st.sender_keys, &name).await.unwrap();
            assert_eq!(text_of(&plain), "chào cả nhóm");
        }
    }

    #[test]
    fn the_participant_hash_ignores_order() {
        let a: Jid = "200:0@msgr".parse().unwrap();
        let b: Jid = "300:2@msgr".parse().unwrap();
        let h = participant_hash(&[a.clone(), b.clone()]);
        assert_eq!(h, participant_hash(&[b, a.clone()]));
        assert_ne!(h, participant_hash(&[a]));
    }

    #[tokio::test]
    async fn an_edit_goes_out_with_edit_attr_1_and_a_revoke_with_7() {
        let d = dir("send-actions");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let own: Jid = "100:7@msgr".parse().unwrap();
        let to: Jid = "200@msgr".parse().unwrap();
        let peer = Party::new(&d, "200:0@msgr");
        let (mut conn, mut srv) = connected().await;
        let bundle = peer.bundle_node();
        let listed = vec![peer.jid.clone(), own.clone()];
        let server = tokio::spawn(async move {
            let mut got = Vec::new();
            for i in 0..3 {
                let q = srv.recv().await;
                srv.send(&device_answer(&q, &listed)).await;
                if i == 0 {
                    let q = srv.recv().await;
                    srv.send(&result(&q, vec![nodes("list", &[], vec![bundle.clone()])]))
                        .await;
                }
                got.push(srv.recv().await);
            }
            got
        });
        let outs = [
            Outgoing::Edit {
                target: "m1".into(),
                text: "fixed".into(),
            },
            Outgoing::Revoke {
                target: "m1".into(),
            },
            Outgoing::Reaction {
                target: crate::e2ee::armadillo::Quote {
                    id: "m2".into(),
                    sender: "200@msgr".into(),
                },
                emoji: "❤".into(),
            },
        ];
        for (i, out) in outs.iter().enumerate() {
            send_dm(
                &mut conn,
                &mut ours,
                &own,
                &to,
                &i.to_string(),
                out,
                &mut VecDeque::new(),
            )
            .await
            .unwrap();
        }
        let got = server.await.unwrap();
        let kind = |m: &Node| (attr(m, "type"), attr(m, "edit"));
        let some = |v: &str| Some(v.to_owned());
        assert_eq!(kind(&got[0]), (some("text"), some("1")));
        assert_eq!(kind(&got[1]), (some("text"), some("7")));
        assert_eq!(kind(&got[2]), (some("reaction"), None));
        for m in &got {
            let hide = child(m, "meta").and_then(|x| attr(x, "decrypt-fail"));
            assert_eq!(hide.as_deref(), Some("hide"));
        }
    }

    #[tokio::test]
    async fn a_retry_receipt_resends_to_that_device_only() {
        let d = dir("send-retry");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let own: Jid = "100:7@msgr".parse().unwrap();
        let mut peer = Party::new(&d, "200:5@msgr");
        let out = Outgoing::Text {
            text: "again".into(),
            reply_to: None,
        };
        let sent = Sent {
            id: "88".into(),
            to: "200@msgr".parse().unwrap(),
            prepared: prepare(&out),
            out,
            ts_s: 1_766_000_000,
        };
        // The receipt carries the device's keys: no IQ is needed.
        let bundle = peer.bundle_node();
        let keys: Vec<Node> = children(&bundle)
            .iter()
            .filter(|c| c.tag != "registration")
            .cloned()
            .collect();
        let reg = children(&bundle)[0].clone();
        let receipt = nodes(
            "receipt",
            &[
                ("id", s("88")),
                ("type", s("retry")),
                ("from", NodeValue::Jid("200:5@msgr".parse().unwrap())),
            ],
            vec![
                node("retry", &[("count", s("2")), ("id", s("88"))], None),
                reg,
                nodes("keys", &[], keys),
            ],
        );
        let (mut conn, mut srv) = connected().await;
        answer_retry(
            &mut conn,
            &mut ours,
            &own,
            &receipt,
            &sent,
            &mut VecDeque::new(),
        )
        .await
        .unwrap();
        let msg = srv.recv().await;
        assert_eq!(attr(&msg, "to").as_deref(), Some("200:5@msgr"));
        assert_eq!(attr(&msg, "id").as_deref(), Some("88"));
        assert_eq!(attr(&msg, "device_fanout").as_deref(), Some("false"));
        let enc = child(&msg, "enc").unwrap();
        assert_eq!(attr(enc, "count").as_deref(), Some("2"));
        let plain = peer.open(&own, enc).await;
        assert_eq!(text_of(&plain), "again");
    }

    #[tokio::test]
    async fn a_group_retry_carries_the_message_and_our_sender_key() {
        let d = dir("send-group-retry");
        let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
        let own: Jid = "100:7@msgr".parse().unwrap();
        let mut peer = Party::new(&d, "200:5@msgr");
        let out = Outgoing::Text {
            text: "lại".into(),
            reply_to: None,
        };
        let sent = Sent {
            id: "89".into(),
            to: "555@g.us".parse().unwrap(),
            prepared: prepare(&out),
            out,
            ts_s: 1_766_000_000,
        };
        let bundle = peer.bundle_node();
        let keys: Vec<Node> = children(&bundle)
            .iter()
            .filter(|c| c.tag != "registration")
            .cloned()
            .collect();
        let reg = children(&bundle)[0].clone();
        let receipt = nodes(
            "receipt",
            &[
                ("id", s("89")),
                ("type", s("retry")),
                ("from", NodeValue::Jid("555@g.us".parse().unwrap())),
                ("participant", NodeValue::Jid("200:5@msgr".parse().unwrap())),
            ],
            vec![
                node("retry", &[("count", s("1")), ("id", s("89"))], None),
                reg,
                nodes("keys", &[], keys),
            ],
        );
        let (mut conn, mut srv) = connected().await;
        answer_retry(
            &mut conn,
            &mut ours,
            &own,
            &receipt,
            &sent,
            &mut VecDeque::new(),
        )
        .await
        .unwrap();
        let msg = srv.recv().await;
        let plain = peer.open(&own, child(&msg, "enc").unwrap()).await;
        assert_eq!(text_of(&plain), "lại");
        let decoded = crate::e2ee::armadillo::decode(&plain).unwrap();
        let (group, _) = decoded.skdm.expect("our sender key rides along");
        assert_eq!(group, "555@g.us");
    }

    #[test]
    fn a_bundle_without_a_registration_is_refused() {
        let n = node("user", &[], None);
        assert!(bundle_from(&n, 1).is_err());
    }
}
