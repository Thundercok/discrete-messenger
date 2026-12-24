//! The encrypted link: keeps one Noise socket to web-chat-e2ee.facebook.com up, logs in,
//! keeps prekeys stocked, answers pings, and turns incoming messages into events. Its own
//! task; the run loop talks to it over two channels.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, sleep_until};

use super::auth::E2eeAuth;
use super::recv;
use super::register::{Icdc, Off, StorePaths, prepare};
use super::send::{self, Sent};
use super::socket::{
    Frames, Jid, Node, NodeContent, NodeValue, NoiseCertPolicy, NoiseConn, WS_URL, attr, children,
    client_payload, dial, handshake, node,
};
use super::store::{Registration, Store};
use super::{E2eeCmd, E2eeEvent, NO_ANSWER, NOT_CONNECTED, RECONNECTING, elog, h8};
use crate::run::{attempt_after_loss, backoff_for};

/// Upload more prekeys when the server holds fewer than this.
pub const PREKEY_LOW: u32 = 10;
pub const PREKEY_BATCH: u32 = 50;
/// The least time between two prekey uploads on one connection: the server repeats its
/// low-count notice until it has counted the last upload.
const PREKEY_COOLDOWN: Duration = Duration::from_secs(600);
pub const KEEPALIVE: Duration = Duration::from_secs(25);
pub const PONG_TIMEOUT: Duration = Duration::from_secs(20);
pub const IQ_TIMEOUT: Duration = Duration::from_secs(20);
/// A sent message the server has not acked by then is reported as failed.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// Sent messages kept to answer retry receipts.
pub const SENT_KEPT: usize = 50;
/// Retry receipts past this count are not answered.
pub const RETRY_MAX: u32 = 5;

const SERVER: &str = "s.whatsapp.net";

pub struct LinkConfig {
    pub paths: StorePaths,
    pub account: String,
    pub auth: E2eeAuth,
}

pub struct LinkHandle {
    pub cmds: UnboundedSender<E2eeCmd>,
    pub events: UnboundedReceiver<E2eeEvent>,
}

/// Why one connection ended. The texts in `Lost` never quote what the server sent.
#[derive(Debug)]
pub enum Ended {
    Shutdown,
    Lost(String),
    AuthFailed,
    /// The server removed this device.
    Rejected,
}

fn s(v: &str) -> NodeValue {
    NodeValue::String(v.into())
}

/// Messages this device sent: the last `SENT_KEPT` for retry receipts, and those still
/// waiting for the server's ack.
#[derive(Default)]
pub struct Outbox {
    sent: VecDeque<Sent>,
    /// Message id, the run loop's `local`, and when to give up on the ack.
    waiting: Vec<(String, u64, Instant)>,
    /// Sends reported failed for want of an ack: an ack arriving later still confirms them.
    late: VecDeque<(String, u64)>,
}

/// How many timed-out sends wait for a late ack.
const LATE_KEPT: usize = 32;

impl Outbox {
    fn keep(&mut self, sent: Sent) {
        if self.sent.len() == SENT_KEPT {
            self.sent.pop_front();
        }
        self.sent.push_back(sent);
    }

    fn find(&self, id: &str) -> Option<&Sent> {
        self.sent.iter().rev().find(|s| s.id == id)
    }

    fn take_waiting(&mut self, id: &str) -> Option<u64> {
        if let Some(at) = self.waiting.iter().position(|w| w.0 == id) {
            return Some(self.waiting.remove(at).1);
        }
        let at = self.late.iter().position(|w| w.0 == id)?;
        self.late.remove(at).map(|w| w.1)
    }

    fn timed_out(&mut self, id: String, local: u64) {
        if self.late.len() == LATE_KEPT {
            self.late.pop_front();
        }
        self.late.push_back((id, local));
    }
}

/// What one connection works with: the key store, this device's jid and what it sent.
pub struct Ctx<'a> {
    pub store: &'a mut Store,
    pub own: Jid,
    pub outbox: Outbox,
    /// When prekeys were last uploaded on this connection.
    uploaded_at: Option<Instant>,
}

impl<'a> Ctx<'a> {
    pub fn new(store: &'a mut Store, fbid: &str, device: u32) -> Ctx<'a> {
        let own = Jid::new(fbid, wacore_binary::Server::Messenger).with_device(device as u16);
        Ctx {
            store,
            own,
            outbox: Outbox::default(),
            uploaded_at: None,
        }
    }
}

fn bytes(tag: &str, b: Vec<u8>) -> Node {
    node(tag, &[], Some(NodeContent::Bytes(b)))
}

fn iq(xmlns: &str, kind: &str, kids: Vec<Node>) -> Node {
    let content = (!kids.is_empty()).then_some(NodeContent::Nodes(kids));
    node(
        "iq",
        &[("xmlns", s(xmlns)), ("type", s(kind)), ("to", s(SERVER))],
        content,
    )
}

fn count_of(n: &Node) -> u32 {
    children(n)
        .iter()
        .find(|c| c.tag == "count")
        .and_then(|c| attr(c, "value"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `PREKEY_BATCH` new prekeys, saved before they are offered, and the IQ that uploads them
/// with the signed prekey (whatsmeow `uploadPreKeys`). `None` when they could not be saved.
fn upload_iq(store: &mut Store) -> Option<Node> {
    let fresh = store.add_prekeys(PREKEY_BATCH);
    if let Err(e) = store.save() {
        elog!("new prekeys were not saved, so none are uploaded: {e}");
        return None;
    }
    let (spk_id, spk, sig) = store.signed_prekey();
    let list = fresh
        .iter()
        .map(|(id, k)| recv::key_node(*id, k, None))
        .collect();
    Some(iq(
        "encrypt",
        "set",
        vec![
            bytes(
                "registration",
                store.registration_id().to_be_bytes().to_vec(),
            ),
            bytes("type", vec![5]),
            bytes("identity", store.identity_public().to_vec()),
            node("list", &[], Some(NodeContent::Nodes(list))),
            recv::key_node(spk_id, &spk, Some(&sig)),
        ],
    ))
}

/// The server's answer to the handshake, then whatsmeow's `handleConnectSuccess`: prekey count,
/// an upload when low, and `passive` off so messages start to flow.
pub async fn login<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &mut Store,
    later: &mut VecDeque<Node>,
) -> Result<(), Ended> {
    let first = match tokio::time::timeout(IQ_TIMEOUT, conn.recv()).await {
        Err(_) => return Err(Ended::Lost("no answer to the login".into())),
        Ok(Err(e)) => return Err(Ended::Lost(e.to_string())),
        Ok(Ok(n)) => n,
    };
    match first.tag.as_ref() {
        "success" => {}
        "failure" => {
            let reason = attr(&first, "reason").unwrap_or_default();
            return Err(match reason.as_str() {
                "401" | "403" => Ended::AuthFailed,
                _ => Ended::Lost(format!("the login was refused ({reason})")),
            });
        }
        "stream:error" => return Err(stream_error(&first)),
        other => return Err(Ended::Lost(format!("unexpected {other} at login"))),
    }
    let lost = |e: anyhow::Error| Ended::Lost(e.to_string());
    let count = iq("encrypt", "get", vec![node("count", &[], None)]);
    let on_server = count_of(&conn.iq(count, IQ_TIMEOUT, later).await.map_err(lost)?);
    elog!("{on_server} prekeys on the server");
    if on_server < PREKEY_LOW
        && let Some(up) = upload_iq(store)
    {
        conn.iq(up, IQ_TIMEOUT, later).await.map_err(lost)?;
        elog!("uploaded {PREKEY_BATCH} prekeys");
    }
    let active = iq("passive", "set", vec![node("active", &[], None)]);
    conn.iq(active, IQ_TIMEOUT, later).await.map_err(lost)?;
    Ok(())
}

/// whatsmeow `Logout` (Messenger): asks the server to forget this device. Only a registered
/// store has one.
pub async fn remove_device<F: Frames>(
    conn: &mut NoiseConn<F>,
    store: &Store,
    later: &mut VecDeque<Node>,
) -> anyhow::Result<()> {
    let Registration::Registered { wa_device_id, .. } = store.registration() else {
        anyhow::bail!("this app has no encrypted-chat device to remove");
    };
    let remove = node(
        "remove",
        &[("id", s(&wa_device_id.to_string()))],
        Some(NodeContent::Nodes(vec![bytes(
            "identity",
            store.identity_public().to_vec(),
        )])),
    );
    conn.iq(iq("fbid:devices", "set", vec![remove]), IQ_TIMEOUT, later)
        .await?;
    Ok(())
}

/// For `logout`: connects as this device and asks the server to forget it. A device the
/// server already removed counts as removed.
pub async fn remove_this_device(
    auth: &E2eeAuth,
    store: &mut Store,
) -> Result<(), crate::logout::Unremoved> {
    use crate::logout::Unremoved;
    let Registration::Registered { wa_device_id, .. } = store.registration().clone() else {
        return Err(Unremoved::Refused);
    };
    let frames = dial(WS_URL).await.map_err(|_| Unremoved::Offline)?;
    let payload = client_payload(auth, wa_device_id);
    let mut conn = handshake(
        frames,
        store.noise_keypair(),
        payload,
        NoiseCertPolicy::Strict,
    )
    .await
    .map_err(|_| Unremoved::Offline)?;
    let mut later = VecDeque::new();
    match login(&mut conn, store, &mut later).await {
        Ok(()) => {}
        Err(Ended::Rejected) => return Ok(()),
        Err(Ended::AuthFailed) => return Err(Unremoved::SignedOut),
        Err(_) => return Err(Unremoved::Offline),
    }
    match remove_device(&mut conn, store, &mut later).await {
        Ok(()) => Ok(()),
        Err(e) => {
            elog!("device removal: {e:#}");
            if e.to_string().contains("answered with error") {
                Err(Unremoved::Refused)
            } else {
                Err(Unremoved::Offline)
            }
        }
    }
}

/// `<stream:error>`: a removed device, a refused login, or anything else (reconnect).
pub fn stream_error(n: &Node) -> Ended {
    let code = attr(n, "code").unwrap_or_default();
    let conflict = children(n)
        .iter()
        .find(|c| c.tag == "conflict")
        .and_then(|c| attr(c, "type"));
    match (code.as_str(), conflict.as_deref()) {
        (_, Some("device_removed")) => Ended::Rejected,
        ("401", _) => Ended::AuthFailed,
        (_, Some(kind)) => Ended::Lost(format!("stream error {code} ({kind})")),
        _ => Ended::Lost(format!("stream error {code}")),
    }
}

/// One node from the server. `Some` ends the connection.
async fn on_node<F: Frames>(
    conn: &mut NoiseConn<F>,
    ctx: &mut Ctx<'_>,
    n: Node,
    pong: &mut Option<(String, Instant)>,
    later: &mut VecDeque<Node>,
    events: &UnboundedSender<E2eeEvent>,
) -> Option<Ended> {
    let send = |r: anyhow::Result<()>| r.err().map(|e| Ended::Lost(e.to_string()));
    match n.tag.as_ref() {
        "iq" => {
            let id = attr(&n, "id").unwrap_or_default();
            if attr(&n, "type").as_deref() == Some("get")
                && attr(&n, "xmlns").as_deref() == Some("urn:xmpp:ping")
            {
                let to = n.attrs.get("from").cloned().unwrap_or_else(|| s(SERVER));
                let pong_back = node(
                    "iq",
                    &[("id", s(&id)), ("type", s("result")), ("to", to)],
                    None,
                );
                return send(conn.send(&pong_back).await);
            }
            if pong.as_ref().is_some_and(|(p, _)| *p == id) {
                *pong = None;
            }
            None
        }
        "message" => {
            let own_fbid = ctx.own.user.to_string();
            let (inbound, replies) = recv::handle_message(&n, ctx.store, &own_fbid).await;
            // The keys already moved past this message: hand it on before the receipts, so a
            // receipt that cannot go out does not lose it (the redelivery is a duplicate).
            for i in inbound {
                if events.send(E2eeEvent::Inbound(Box::new(i))).is_err() {
                    return Some(Ended::Shutdown);
                }
            }
            for r in &replies {
                if let Some(end) = send(conn.send(r).await) {
                    return Some(end);
                }
            }
            None
        }
        "notification" => {
            if let Some(end) = send(conn.send(&recv::ack_for(&n)).await) {
                return Some(end);
            }
            if attr(&n, "type").as_deref() == Some("encrypt") {
                let left = count_of(&n);
                let recent = ctx
                    .uploaded_at
                    .is_some_and(|at| at.elapsed() < PREKEY_COOLDOWN);
                if children(&n).iter().any(|c| c.tag == "count") && left < PREKEY_LOW && !recent {
                    elog!("the server is down to {left} prekeys; uploading more");
                    if let Some(mut up) = upload_iq(ctx.store) {
                        ctx.uploaded_at = Some(Instant::now());
                        let id = conn.next_id();
                        up.attrs.insert("id", s(&id));
                        return send(conn.send(&up).await);
                    }
                }
            }
            None
        }
        "receipt" => {
            if let Some(end) = send(conn.send(&recv::ack_for(&n)).await) {
                return Some(end);
            }
            if attr(&n, "type").as_deref() == Some("retry") {
                answer_retry(conn, ctx, &n, later).await;
            }
            let own_fbid = ctx.own.user.to_string();
            forward(recv::read_receipt(&n, &own_fbid), events)
        }
        // No ack: whatsmeow sends none for chatstates.
        "chatstate" => {
            let own_fbid = ctx.own.user.to_string();
            forward(recv::chatstate(&n, &own_fbid), events)
        }
        "call" => send(conn.send(&recv::ack_for(&n)).await),
        "ack" => {
            on_ack(ctx, &n, events);
            None
        }
        "stream:error" => Some(stream_error(&n)),
        "xmlstreamend" => Some(Ended::Lost("the server closed the stream".into())),
        "failure" => Some(Ended::AuthFailed),
        _ => None,
    }
}

/// Runs one logged-in connection until it ends. A fresh CAT that arrives meanwhile is kept in
/// `new_auth` for the next connect.
pub async fn serve<F: Frames>(
    conn: &mut NoiseConn<F>,
    ctx: &mut Ctx<'_>,
    later: &mut VecDeque<Node>,
    cmds: &mut UnboundedReceiver<E2eeCmd>,
    events: &UnboundedSender<E2eeEvent>,
    new_auth: &mut Option<E2eeAuth>,
) -> Ended {
    // Acks for an earlier connection will not come: the run loop failed those sends when
    // the link went down.
    ctx.outbox.waiting.clear();
    let mut next_ping = Instant::now() + KEEPALIVE;
    let mut pong: Option<(String, Instant)> = None;
    loop {
        let n = match later.pop_front() {
            Some(n) => n,
            None => {
                let pong_by = pong.as_ref().map_or(next_ping, |p| p.1);
                let give_up = ctx.outbox.waiting.iter().map(|w| w.2).min();
                tokio::select! {
                    // Commands first: a shutdown wins over whatever the socket has.
                    biased;
                    c = cmds.recv() => match c {
                        Some(E2eeCmd::Auth(a)) => {
                            *new_auth = Some(a);
                            continue;
                        }
                        Some(E2eeCmd::Shutdown) | None => return Ended::Shutdown,
                        Some(E2eeCmd::Send { local, chat, out }) => {
                            send_one(conn, ctx, local, chat, out, later, events).await;
                            continue;
                        }
                        Some(E2eeCmd::Devices { users }) => {
                            count_devices(conn, users, later, events).await;
                            continue;
                        }
                        Some(E2eeCmd::Members { group }) => {
                            count_members(conn, group, later, events).await;
                            continue;
                        }
                        Some(E2eeCmd::Read { chat, sender, ids, ts_s }) => {
                            let Some(r) = send::read_receipt_node(&chat, sender.as_ref(), &ids, ts_s) else {
                                continue;
                            };
                            if let Err(e) = conn.send(&r).await {
                                return Ended::Lost(e.to_string());
                            }
                            continue;
                        }
                        Some(E2eeCmd::Typing { chat, typing }) => {
                            if let Err(e) = conn.send(&send::chatstate_node(&chat, typing)).await {
                                return Ended::Lost(e.to_string());
                            }
                            continue;
                        }
                    },
                    r = conn.recv() => match r {
                        Ok(n) => n,
                        Err(e) => return Ended::Lost(e.to_string()),
                    },
                    _ = sleep_until(next_ping), if pong.is_none() => {
                        let id = conn.next_id();
                        let mut ping = iq("w:p", "get", Vec::new());
                        ping.attrs.insert("id", s(&id));
                        if let Err(e) = conn.send(&ping).await {
                            return Ended::Lost(e.to_string());
                        }
                        let now = Instant::now();
                        pong = Some((id, now + PONG_TIMEOUT));
                        next_ping = now + KEEPALIVE;
                        continue;
                    }
                    _ = sleep_until(pong_by), if pong.is_some() => {
                        return Ended::Lost("the server stopped answering pings".into());
                    }
                    _ = sleep_until(give_up.unwrap_or(next_ping)), if give_up.is_some() => {
                        expire(ctx, events);
                        continue;
                    }
                }
            }
        };
        if let Some(end) = on_node(conn, ctx, n, &mut pong, later, events).await {
            return end;
        }
    }
}

/// Encrypts and sends one message; the ack comes later, through `on_ack`.
async fn send_one<F: Frames>(
    conn: &mut NoiseConn<F>,
    ctx: &mut Ctx<'_>,
    local: u64,
    chat: Jid,
    out: super::armadillo::Outgoing,
    later: &mut VecDeque<Node>,
    events: &UnboundedSender<E2eeEvent>,
) {
    let id = send::message_id();
    let sent = if recv::is_group(&chat) {
        send::send_group(conn, ctx.store, &ctx.own, &chat, &id, &out, later).await
    } else {
        send::send_dm(conn, ctx.store, &ctx.own, &chat, &id, &out, later).await
    };
    match sent {
        Ok((reached, prepared)) => {
            elog!("message {} sent to {reached} devices", h8(&id));
            ctx.outbox.keep(Sent {
                id: id.clone(),
                to: chat.to_non_ad(),
                out,
                prepared,
                ts_s: chrono::Utc::now().timestamp(),
            });
            ctx.outbox
                .waiting
                .push((id, local, Instant::now() + SEND_TIMEOUT));
        }
        Err(e) => {
            elog!("message {} was not sent: {e:#}", h8(&id));
            let _ = events.send(E2eeEvent::SendFailed {
                local,
                error: send_error_text(&e),
            });
        }
    }
}

pub const NOBODY_REACHABLE: &str =
    "nobody in this chat can get encrypted messages right now; it was not sent";
pub const SERVER_SLOW: &str =
    "the encrypted-chat server did not answer in time; it was not sent, try again";
pub const NOT_PREPARED: &str =
    "the encrypted message could not be prepared; it was not sent, try again";

/// What the person sees when a send fails; the full chain stays in the log.
fn send_error_text(e: &anyhow::Error) -> String {
    let said = |what: &str| e.chain().any(|c| c.to_string().contains(what));
    if said("could be reached") || said("lists no members") {
        NOBODY_REACHABLE
    } else if said("timed out") || said("websocket") {
        SERVER_SLOW
    } else {
        NOT_PREPARED
    }
    .to_owned()
}

/// `<ack class="message" id>`: the server took (or refused) a message this device sent.
fn on_ack(ctx: &mut Ctx<'_>, n: &Node, events: &UnboundedSender<E2eeEvent>) {
    if attr(n, "class").as_deref() != Some("message") {
        return;
    }
    let Some(id) = attr(n, "id") else { return };
    let Some(local) = ctx.outbox.take_waiting(&id) else {
        return;
    };
    let ev = match attr(n, "error") {
        Some(code) => {
            elog!("message {} refused ({code})", h8(&id));
            E2eeEvent::SendFailed {
                local,
                error: format!("the server refused the message ({code})"),
            }
        }
        None => {
            let ts_ms = attr(n, "t")
                .and_then(|t| t.parse::<i64>().ok())
                .map_or_else(|| chrono::Utc::now().timestamp_millis(), |t| t * 1000);
            E2eeEvent::Sent { local, id, ts_ms }
        }
    };
    let _ = events.send(ev);
}

/// Fails every send whose ack is overdue.
fn expire(ctx: &mut Ctx<'_>, events: &UnboundedSender<E2eeEvent>) {
    let now = Instant::now();
    let (late, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut ctx.outbox.waiting)
        .into_iter()
        .partition(|w| w.2 <= now);
    ctx.outbox.waiting = kept;
    for (id, local, _) in late {
        elog!("no ack for message {}", h8(&id));
        let _ = events.send(E2eeEvent::SendFailed {
            local,
            error: NO_ANSWER.into(),
        });
        ctx.outbox.timed_out(id, local);
    }
}

/// `<receipt type="retry">` for a message this device sent: once more, for that device.
async fn answer_retry<F: Frames>(
    conn: &mut NoiseConn<F>,
    ctx: &mut Ctx<'_>,
    n: &Node,
    later: &mut VecDeque<Node>,
) {
    let Some(id) = attr(n, "id") else { return };
    let Some(sent) = ctx.outbox.find(&id).cloned() else {
        return;
    };
    let count = children(n)
        .iter()
        .find(|c| c.tag == "retry")
        .and_then(|r| attr(r, "count"))
        .and_then(|c| c.parse::<u32>().ok())
        .unwrap_or(1);
    if count > RETRY_MAX {
        elog!("message {}: retry {count} is not answered", h8(&id));
        return;
    }
    if let Err(e) = send::answer_retry(conn, ctx.store, &ctx.own, n, &sent, later).await {
        elog!("message {}: the retry was not answered: {e:#}", h8(&id));
    }
}

/// `Devices` for each user: how many devices the server lists for them.
async fn count_devices<F: Frames>(
    conn: &mut NoiseConn<F>,
    users: Vec<String>,
    later: &mut VecDeque<Node>,
    events: &UnboundedSender<E2eeEvent>,
) {
    let jids: Vec<Jid> = users
        .iter()
        .map(|u| Jid::new(u.as_str(), wacore_binary::Server::Messenger))
        .collect();
    match send::devices(conn, &jids, later).await {
        Ok(list) => {
            for user in users {
                let count = list.iter().filter(|d| d.user == user.as_str()).count();
                let _ = events.send(E2eeEvent::Devices { user, count });
            }
        }
        Err(e) => elog!("device lists: {e:#}"),
    }
}

/// A group's member count, as `Devices` for its id.
async fn count_members<F: Frames>(
    conn: &mut NoiseConn<F>,
    group: Jid,
    later: &mut VecDeque<Node>,
    events: &UnboundedSender<E2eeEvent>,
) {
    match send::group_members(conn, &group, later).await {
        Ok(members) => {
            let _ = events.send(E2eeEvent::Devices {
                user: group.user.to_string(),
                count: members.len(),
            });
        }
        Err(e) => elog!("group {} members: {e:#}", h8(&group.to_string())),
    }
}

/// A command that arrives while there is no connection.
/// Passes a peer's read receipt or typing on; ends the link when the run loop is gone.
fn forward(i: Option<recv::Inbound>, events: &UnboundedSender<E2eeEvent>) -> Option<Ended> {
    let i = i?;
    events
        .send(E2eeEvent::Inbound(Box::new(i)))
        .is_err()
        .then_some(Ended::Shutdown)
}

fn refuse(c: &E2eeCmd, events: &UnboundedSender<E2eeEvent>) {
    if let E2eeCmd::Send { local, .. } = c {
        let _ = events.send(E2eeEvent::SendFailed {
            local: *local,
            error: NOT_CONNECTED.into(),
        });
    }
}

pub fn spawn(cfg: LinkConfig) -> LinkHandle {
    let (cmd_tx, cmd_rx) = unbounded_channel();
    let (ev_tx, ev_rx) = unbounded_channel();
    tokio::spawn(run(cfg, cmd_rx, ev_tx));
    LinkHandle {
        cmds: cmd_tx,
        events: ev_rx,
    }
}

/// Encrypted chats are off: wait for the run loop to shut the link down.
async fn idle(cmds: &mut UnboundedReceiver<E2eeCmd>, events: &UnboundedSender<E2eeEvent>) {
    while let Some(c) = cmds.recv().await {
        if matches!(c, E2eeCmd::Shutdown) {
            return;
        }
        refuse(&c, events);
    }
}

/// `None` on shutdown.
async fn wait_auth(
    cmds: &mut UnboundedReceiver<E2eeCmd>,
    events: &UnboundedSender<E2eeEvent>,
) -> Option<E2eeAuth> {
    loop {
        match cmds.recv().await {
            Some(E2eeCmd::Auth(a)) => return Some(a),
            Some(E2eeCmd::Shutdown) | None => return None,
            Some(c) => refuse(&c, events),
        }
    }
}

/// Waits `d`, taking any fresh CAT; `false` on shutdown.
async fn pause(
    d: Duration,
    cmds: &mut UnboundedReceiver<E2eeCmd>,
    events: &UnboundedSender<E2eeEvent>,
    auth: &mut E2eeAuth,
) -> bool {
    let until = Instant::now() + d;
    loop {
        tokio::select! {
            _ = sleep_until(until) => return true,
            c = cmds.recv() => match c {
                Some(E2eeCmd::Auth(a)) => *auth = a,
                Some(E2eeCmd::Shutdown) | None => return false,
                Some(c) => refuse(&c, events),
            },
        }
    }
}

/// Dial, handshake, login, serve. The flag says whether the login went through.
async fn connect_once(
    auth: &E2eeAuth,
    ctx: &mut Ctx<'_>,
    cmds: &mut UnboundedReceiver<E2eeCmd>,
    events: &UnboundedSender<E2eeEvent>,
    new_auth: &mut Option<E2eeAuth>,
) -> (Ended, bool) {
    let frames = match dial(WS_URL).await {
        Ok(f) => f,
        Err(e) => return (Ended::Lost(format!("{e:#}")), false),
    };
    let wa_device_id = u32::from(ctx.own.device);
    let payload = client_payload(auth, wa_device_id);
    let mut conn = match handshake(
        frames,
        ctx.store.noise_keypair(),
        payload,
        NoiseCertPolicy::Strict,
    )
    .await
    {
        Ok(c) => c,
        Err(e) => return (Ended::Lost(format!("{e:#}")), false),
    };
    let mut later = VecDeque::new();
    if let Err(end) = login(&mut conn, ctx.store, &mut later).await {
        return (end, false);
    }
    elog!("link up (device {wa_device_id})");
    if events.send(E2eeEvent::Note(None)).is_err() {
        return (Ended::Shutdown, true);
    }
    let end = serve(&mut conn, ctx, &mut later, cmds, events, new_auth).await;
    (end, true)
}

async fn run(
    cfg: LinkConfig,
    mut cmds: UnboundedReceiver<E2eeCmd>,
    events: UnboundedSender<E2eeEvent>,
) {
    let LinkConfig {
        paths,
        account,
        mut auth,
    } = cfg;
    let off = |o: Off| {
        let _ = events.send(E2eeEvent::Note(Some(o.note())));
    };
    let icdc = match Icdc::new() {
        Ok(i) => i,
        Err(e) => {
            elog!("{e:#}");
            off(Off::NeedsSetup);
            return idle(&mut cmds, &events).await;
        }
    };
    let mut store = match prepare(&paths, &account, &auth, &icdc).await {
        Ok(s) => s,
        Err(o) => {
            off(o);
            return idle(&mut cmds, &events).await;
        }
    };
    let mut attempt = 0u32;
    let mut outbox = Outbox::default();
    // A login refused right after a fresh CAT means the device is gone.
    let mut fresh_auth = false;
    loop {
        let (device_uuid, wa_device_id) = match store.registration() {
            Registration::Registered {
                device_uuid,
                wa_device_id,
            } => (device_uuid.clone(), *wa_device_id),
            _ => {
                off(Off::NeedsSetup);
                return idle(&mut cmds, &events).await;
            }
        };
        if !fresh_auth && auth.needs_refresh(chrono::Utc::now().timestamp()) {
            if events.send(E2eeEvent::NeedAuth).is_err() {
                return;
            }
            match wait_auth(&mut cmds, &events).await {
                Some(a) => auth = a,
                None => return,
            }
            fresh_auth = true;
        }
        let started = Instant::now();
        let mut new_auth = None;
        let mut ctx = Ctx::new(&mut store, &auth.fbid, wa_device_id);
        ctx.outbox = std::mem::take(&mut outbox);
        let (end, logged_in) =
            connect_once(&auth, &mut ctx, &mut cmds, &events, &mut new_auth).await;
        outbox = ctx.outbox;
        if logged_in {
            fresh_auth = false;
        }
        if let Some(a) = new_auth {
            auth = a;
            fresh_auth = true;
        }
        match end {
            Ended::Shutdown => return,
            Ended::Lost(why) => {
                elog!("link lost: {why}");
                if events.send(E2eeEvent::Note(Some(RECONNECTING))).is_err() {
                    return;
                }
                attempt = attempt_after_loss(attempt, started.elapsed());
                if !pause(backoff_for(attempt), &mut cmds, &events, &mut auth).await {
                    return;
                }
            }
            Ended::AuthFailed if !fresh_auth => {
                elog!("the login was refused; asking for a fresh page");
                if events.send(E2eeEvent::NeedAuth).is_err() {
                    return;
                }
                match wait_auth(&mut cmds, &events).await {
                    Some(a) => auth = a,
                    None => return,
                }
                fresh_auth = true;
            }
            end @ (Ended::AuthFailed | Ended::Rejected) => {
                let stop = stops_for(&end, fresh_auth).unwrap_or(Off::Refused);
                if matches!(stop, Off::Removed) {
                    elog!("the server removed device {wa_device_id}");
                    if let Err(e) = store.set_registration(Registration::Rejected {
                        device_uuid,
                        wa_device_id,
                    }) {
                        elog!("the key store was not saved: {e}");
                    }
                } else {
                    elog!("the login was refused again; device {wa_device_id} is kept");
                }
                off(stop);
                return idle(&mut cmds, &events).await;
            }
        }
    }
}

/// Whether an ended connection stops encrypted chats, and with which note. `None`: try again.
fn stops_for(end: &Ended, fresh_auth: bool) -> Option<Off> {
    match end {
        Ended::Rejected => Some(Off::Removed),
        Ended::AuthFailed if fresh_auth => Some(Off::Refused),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2ee::recv::Inbound;
    use crate::e2ee::recv::test_support::{Peer, stanza, tempdir};
    use crate::e2ee::socket::fake::{FakeServer, pipe};
    use crate::e2ee::socket::{
        NodeContent, NoiseCertPolicy, attr, children, client_payload, handshake, node,
    };
    use tokio::sync::mpsc::unbounded_channel;
    use wacore_libsignal::protocol::KeyPair;

    fn auth() -> E2eeAuth {
        E2eeAuth {
            fbid: "100".into(),
            app_id: "1".into(),
            cat: "CAT".into(),
            cat_expires_s: 0,
            revision: 1,
        }
    }

    async fn connected() -> (NoiseConn<crate::e2ee::socket::fake::PipeFrames>, FakeServer) {
        let (client, server) = pipe();
        let srv = tokio::spawn(FakeServer::accept(server));
        let conn = handshake(
            client,
            KeyPair::generate(&mut rand::rng()),
            client_payload(&auth(), 7),
            NoiseCertPolicy::DangerSkipCertChainVerify,
        )
        .await
        .unwrap();
        (conn, srv.await.unwrap().0)
    }

    fn s(v: &str) -> NodeValue {
        NodeValue::String(v.into())
    }

    fn result(q: &Node, kids: Vec<Node>) -> Node {
        let id = attr(q, "id").unwrap();
        let content = (!kids.is_empty()).then_some(NodeContent::Nodes(kids));
        node("iq", &[("id", s(&id)), ("type", s("result"))], content)
    }

    /// A peer's retry receipt for message `id`, carrying its keys.
    fn retry_receipt_for(id: &str, peer: &crate::e2ee::send::test_support::Party) -> Node {
        let bundle = peer.bundle_node();
        let kids = children(&bundle);
        let keys: Vec<Node> = kids
            .iter()
            .filter(|c| c.tag != "registration")
            .cloned()
            .collect();
        node(
            "receipt",
            &[
                ("id", s(id)),
                ("type", s("retry")),
                ("from", NodeValue::Jid(peer.jid.clone())),
            ],
            Some(NodeContent::Nodes(vec![
                node("retry", &[("count", s("1")), ("id", s(id))], None),
                kids[0].clone(),
                node("keys", &[], Some(NodeContent::Nodes(keys))),
            ])),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn the_server_ack_confirms_a_retry_is_answered_and_silence_fails() {
        use crate::e2ee::armadillo::Outgoing;
        use crate::e2ee::send::test_support::{Party, device_answer};
        let (mut conn, mut srv) = connected().await;
        let d = tempdir("send-ack");
        let mut st = Store::create_pending(&d.join("e.json"), "100").unwrap();
        let peer = Party::new(&d, "200:3@msgr");
        let devices = vec![peer.jid.clone(), "100:7@msgr".parse().unwrap()];
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, mut events) = unbounded_channel();
        let send = |local: u64, t: &str| E2eeCmd::Send {
            local,
            chat: "200@msgr".parse().unwrap(),
            out: Outgoing::Text {
                text: t.into(),
                reply_to: None,
            },
        };
        cmd_tx.send(send(1, "a")).unwrap();
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            srv.send(&device_answer(&q, &devices)).await;
            let q = srv.recv().await;
            let list = node(
                "list",
                &[],
                Some(NodeContent::Nodes(vec![peer.bundle_node()])),
            );
            srv.send(&result(&q, vec![list])).await;
            let m1 = srv.recv().await;
            assert_eq!(m1.tag, "message");
            let id = attr(&m1, "id").unwrap();
            // The peer could not read it: the link sends it again, to that device only.
            srv.send(&retry_receipt_for(&id, &peer)).await;
            let ack = srv.recv().await;
            assert_eq!(
                (ack.tag.as_ref(), attr(&ack, "class").as_deref()),
                ("ack", Some("receipt"))
            );
            let again = srv.recv().await;
            assert_eq!(again.tag, "message");
            assert_eq!(attr(&again, "id"), Some(id.clone()));
            assert_eq!(attr(&again, "to").as_deref(), Some("200:3@msgr"));
            assert_eq!(attr(&again, "device_fanout").as_deref(), Some("false"));
            let ack = node(
                "ack",
                &[
                    ("class", s("message")),
                    ("id", s(&id)),
                    ("t", s("1766000000")),
                ],
                None,
            );
            srv.send(&ack).await;
            // The second send gets no ack; pings go unanswered too.
            let q = srv.recv().await;
            srv.send(&device_answer(&q, &devices)).await;
            let m2 = srv.recv().await;
            assert_eq!(m2.tag, "message");
            loop {
                srv.recv().await;
            }
        });
        let watcher = tokio::spawn(async move {
            let first = events.recv().await.unwrap();
            cmd_tx.send(send(2, "b")).unwrap();
            let second = events.recv().await.unwrap();
            cmd_tx.send(E2eeCmd::Shutdown).unwrap();
            (first, second)
        });
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut st, "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut None,
        )
        .await;
        assert!(matches!(ended, Ended::Shutdown));
        server.abort();
        let (first, second) = watcher.await.unwrap();
        assert!(
            matches!(
                &first,
                E2eeEvent::Sent {
                    local: 1,
                    ts_ms: 1_766_000_000_000,
                    ..
                }
            ),
            "{first:?}"
        );
        assert!(
            matches!(&second, E2eeEvent::SendFailed { local: 2, error } if error == NO_ANSWER),
            "{second:?}"
        );
    }

    #[test]
    fn send_errors_read_as_plain_sentences() {
        use anyhow::{Context, anyhow};
        let nobody = anyhow!("no device of this chat could be reached");
        assert_eq!(send_error_text(&nobody), NOBODY_REACHABLE);
        let slow: anyhow::Error = Err::<(), _>(anyhow!("the server's answer timed out"))
            .context("prekey bundles")
            .unwrap_err();
        assert_eq!(send_error_text(&slow), SERVER_SLOW);
        let other: anyhow::Error = Err::<(), _>(anyhow!("bad key"))
            .context("prekey bundles")
            .unwrap_err();
        let text = send_error_text(&other);
        assert_eq!(text, NOT_PREPARED);
        assert!(!text.contains("prekey") && !text.contains("bad key"));
    }

    #[test]
    fn an_ack_after_the_timeout_still_confirms_the_send() {
        let mut st = store("late-ack");
        let mut ctx = Ctx::new(&mut st, "100", 7);
        let (tx, mut rx) = unbounded_channel();
        ctx.outbox
            .waiting
            .push(("M1".into(), 5, Instant::now() - Duration::from_secs(1)));
        expire(&mut ctx, &tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(E2eeEvent::SendFailed { local: 5, .. })
        ));
        let ack = node(
            "ack",
            &[
                ("class", s("message")),
                ("id", s("M1")),
                ("t", s("1766000000")),
            ],
            None,
        );
        on_ack(&mut ctx, &ack, &tx);
        assert!(
            matches!(rx.try_recv(), Ok(E2eeEvent::Sent { local: 5, ref id, .. }) if id == "M1"),
            "a late ack confirms"
        );
        on_ack(&mut ctx, &ack, &tx);
        assert!(rx.try_recv().is_err(), "only once");
    }

    #[tokio::test]
    async fn chatstates_and_reads_go_both_ways() {
        let (mut conn, mut srv) = connected().await;
        let mut st = store("chatstate");
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, mut events) = unbounded_channel();
        let peer: Jid = "200@msgr".parse().unwrap();
        cmd_tx
            .send(E2eeCmd::Typing {
                chat: peer.clone(),
                typing: true,
            })
            .unwrap();
        cmd_tx
            .send(E2eeCmd::Read {
                chat: peer.clone(),
                sender: None,
                ids: vec!["m1".into(), "m2".into()],
                ts_s: 1_766_000_000,
            })
            .unwrap();
        let server = tokio::spawn(async move {
            let state = srv.recv().await;
            assert_eq!(state.tag, "chatstate");
            assert_eq!(attr(&state, "to").as_deref(), Some("200@msgr"));
            assert_eq!(children(&state)[0].tag, "composing");
            let read = srv.recv().await;
            assert_eq!(read.tag, "receipt");
            for (k, v) in [
                ("id", "m1"),
                ("type", "read"),
                ("to", "200@msgr"),
                ("t", "1766000000"),
            ] {
                assert_eq!(attr(&read, k).as_deref(), Some(v), "{k}");
            }
            assert!(attr(&read, "participant").is_none());
            let items = children(&children(&read)[0]);
            assert_eq!(items.len(), 1);
            assert_eq!(attr(&items[0], "id").as_deref(), Some("m2"));
            let typing = node(
                "chatstate",
                &[("from", s("200.0:3@msgr"))],
                Some(NodeContent::Nodes(vec![node("composing", &[], None)])),
            );
            srv.send(&typing).await;
            let read = node(
                "receipt",
                &[
                    ("id", s("s1")),
                    ("from", s("200.0:3@msgr")),
                    ("type", s("read")),
                ],
                None,
            );
            srv.send(&read).await;
            let ack = srv.recv().await;
            assert_eq!(attr(&ack, "class").as_deref(), Some("receipt"));
            loop {
                srv.recv().await;
            }
        });
        let watcher = tokio::spawn(async move {
            let a = events.recv().await.unwrap();
            let b = events.recv().await.unwrap();
            cmd_tx.send(E2eeCmd::Shutdown).unwrap();
            (a, b)
        });
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut st, "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut None,
        )
        .await;
        assert!(matches!(ended, Ended::Shutdown));
        server.abort();
        let (a, b) = watcher.await.unwrap();
        assert!(
            matches!(&a, E2eeEvent::Inbound(i) if matches!(**i, Inbound::Typing { typing: true, .. })),
            "{a:?}"
        );
        assert!(
            matches!(&b, E2eeEvent::Inbound(i) if matches!(&**i, Inbound::Read { ids, .. } if ids == &["s1"])),
            "{b:?}"
        );
    }

    #[tokio::test]
    async fn commands_while_offline_fail_sends_at_once() {
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, mut events) = unbounded_channel();
        cmd_tx
            .send(E2eeCmd::Send {
                local: 4,
                chat: "200@msgr".parse().unwrap(),
                out: crate::e2ee::armadillo::Outgoing::Text {
                    text: "x".into(),
                    reply_to: None,
                },
            })
            .unwrap();
        cmd_tx
            .send(E2eeCmd::Devices {
                users: vec!["200".into()],
            })
            .unwrap();
        cmd_tx
            .send(E2eeCmd::Typing {
                chat: "200@msgr".parse().unwrap(),
                typing: true,
            })
            .unwrap();
        cmd_tx.send(E2eeCmd::Shutdown).unwrap();
        idle(&mut cmds, &ev_tx).await;
        assert!(matches!(
            events.try_recv(),
            Ok(E2eeEvent::SendFailed { local: 4, error }) if error == NOT_CONNECTED
        ));
        assert!(events.try_recv().is_err());
    }

    fn count(n: u32) -> Node {
        node("count", &[("value", s(&n.to_string()))], None)
    }

    fn store(tag: &str) -> Store {
        Store::create_pending(&tempdir(tag).join("e.json"), "100").unwrap()
    }

    #[tokio::test]
    async fn remove_device_sends_the_fbid_devices_iq() {
        let (mut conn, mut srv) = connected().await;
        let mut st = store("remove");
        let uuid = st.device_uuid().to_owned();
        st.set_registration(Registration::Registered {
            device_uuid: uuid,
            wa_device_id: 122,
        })
        .unwrap();
        let ident = st.identity_public().to_vec();
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            assert_eq!(
                (
                    attr(&q, "xmlns").as_deref(),
                    attr(&q, "type").as_deref(),
                    attr(&q, "to").as_deref()
                ),
                (Some("fbid:devices"), Some("set"), Some("s.whatsapp.net"))
            );
            let remove = &children(&q)[0];
            assert_eq!(remove.tag, "remove");
            assert_eq!(attr(remove, "id").as_deref(), Some("122"));
            let id = &children(remove)[0];
            assert_eq!(id.tag, "identity");
            assert_eq!(
                id.content,
                Some(NodeContent::Bytes(ident)),
                "our identity key"
            );
            srv.send(&result(&q, vec![])).await;
            // A refusal is an error.
            let q = srv.recv().await;
            let id = attr(&q, "id").unwrap();
            srv.send(&node("iq", &[("id", s(&id)), ("type", s("error"))], None))
                .await;
        });
        let mut later = VecDeque::new();
        remove_device(&mut conn, &st, &mut later).await.unwrap();
        assert!(remove_device(&mut conn, &st, &mut later).await.is_err());
        server.await.unwrap();
        // Not registered: nothing to remove, no request.
        assert!(
            remove_device(&mut conn, &store("remove-pending"), &mut later)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn login_uploads_prekeys_when_low_then_goes_active() {
        for (on_server, uploads) in [(3, true), (40, false)] {
            let (mut conn, mut srv) = connected().await;
            let mut st = store("login");
            let server = tokio::spawn(async move {
                srv.send(&node("success", &[], None)).await;
                let q = srv.recv().await;
                assert_eq!(
                    (attr(&q, "xmlns").as_deref(), attr(&q, "type").as_deref()),
                    (Some("encrypt"), Some("get"))
                );
                srv.send(&result(&q, vec![count(on_server)])).await;
                let mut q = srv.recv().await;
                let mut uploaded = None;
                if attr(&q, "xmlns").as_deref() == Some("encrypt") {
                    assert_eq!(attr(&q, "type").as_deref(), Some("set"));
                    let tags: Vec<&str> = children(&q).iter().map(|c| c.tag.as_ref()).collect();
                    assert_eq!(tags, ["registration", "type", "identity", "list", "skey"]);
                    uploaded = Some(children(&children(&q)[3]).len());
                    srv.send(&result(&q, vec![])).await;
                    q = srv.recv().await;
                }
                assert_eq!(attr(&q, "xmlns").as_deref(), Some("passive"));
                assert_eq!(children(&q)[0].tag, "active");
                srv.send(&result(&q, vec![])).await;
                uploaded
            });
            let before = st.prekeys_public().len();
            let mut later = VecDeque::new();
            login(&mut conn, &mut st, &mut later).await.unwrap();
            let uploaded = server.await.unwrap();
            if uploads {
                assert_eq!(uploaded, Some(PREKEY_BATCH as usize));
                assert_eq!(st.prekeys_public().len(), before + PREKEY_BATCH as usize);
            } else {
                assert_eq!(uploaded, None);
            }
        }
    }

    #[tokio::test]
    async fn failure_401_is_auth_failed() {
        let (mut conn, mut srv) = connected().await;
        srv.send(&node("failure", &[("reason", s("401"))], None))
            .await;
        let r = login(&mut conn, &mut store("fail"), &mut VecDeque::new()).await;
        assert!(matches!(r, Err(Ended::AuthFailed)));
    }

    #[tokio::test]
    async fn a_removed_device_at_login_is_rejected() {
        let (mut conn, mut srv) = connected().await;
        let removed = node(
            "stream:error",
            &[],
            Some(NodeContent::Nodes(vec![node(
                "conflict",
                &[("type", s("device_removed"))],
                None,
            )])),
        );
        srv.send(&removed).await;
        let r = login(&mut conn, &mut store("removed"), &mut VecDeque::new()).await;
        assert!(matches!(r, Err(Ended::Rejected)), "{r:?}");
    }

    #[tokio::test]
    async fn messages_become_events_and_get_receipts() {
        let (mut conn, mut srv) = connected().await;
        let d = tempdir("msg");
        let mut st = Store::create_pending(&d.join("e.json"), "100").unwrap();
        let mut peer = Peer::new(&d, "peer.json", "200", &st).await;
        let enc = peer.enc("hi there").await;
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, mut events) = unbounded_channel();
        srv.send(&stanza("M1", "200.0:3@msgr", None, enc)).await;
        let server = tokio::spawn(async move {
            let r = srv.recv().await;
            cmd_tx.send(E2eeCmd::Shutdown).unwrap();
            (r, srv)
        });
        let mut new_auth = None;
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut st, "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut new_auth,
        )
        .await;
        assert!(matches!(ended, Ended::Shutdown));
        let (receipt, _srv) = server.await.unwrap();
        assert_eq!(receipt.tag, "receipt");
        assert_eq!(attr(&receipt, "type").as_deref(), Some("inactive"));
        assert!(matches!(
            events.try_recv(),
            Ok(E2eeEvent::Inbound(b)) if matches!(*b, Inbound::Message(_))
        ));
    }

    #[tokio::test]
    async fn a_decrypted_message_reaches_the_host_even_when_its_receipt_cannot_go_out() {
        let (mut conn, srv) = connected().await;
        drop(srv);
        let d = tempdir("msg-lost");
        let mut st = Store::create_pending(&d.join("e.json"), "100").unwrap();
        let mut peer = Peer::new(&d, "peer.json", "200", &st).await;
        let n = stanza("M9", "200.0:3@msgr", None, peer.enc("giữ lại").await);
        let (ev_tx, mut events) = unbounded_channel();
        let ended = on_node(
            &mut conn,
            &mut Ctx::new(&mut st, "100", 7),
            n,
            &mut None,
            &mut VecDeque::new(),
            &ev_tx,
        )
        .await;
        assert!(matches!(ended, Some(Ended::Lost(_))), "{ended:?}");
        assert!(matches!(
            events.try_recv(),
            Ok(E2eeEvent::Inbound(b)) if matches!(*b, Inbound::Message(_))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn keepalive_pings_and_a_missing_pong_ends_the_link() {
        let (mut conn, mut srv) = connected().await;
        let (_cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, _events) = unbounded_channel();
        let start = tokio::time::Instant::now();
        let server = tokio::spawn(async move {
            let ping = srv.recv().await;
            let at = tokio::time::Instant::now();
            // Keep the server alive (and silent) until the client gives up.
            let _ = tokio::time::timeout(Duration::from_secs(120), srv.recv()).await;
            (ping, at)
        });
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut store("ka"), "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut None,
        )
        .await;
        let gone = tokio::time::Instant::now();
        let (ping, at) = server.await.unwrap();
        assert_eq!(attr(&ping, "xmlns").as_deref(), Some("w:p"));
        assert_eq!(at - start, KEEPALIVE);
        assert!(matches!(ended, Ended::Lost(_)));
        assert_eq!(gone - at, PONG_TIMEOUT);
    }

    #[tokio::test]
    async fn server_ping_is_answered_and_low_prekey_notification_refills() {
        let (mut conn, mut srv) = connected().await;
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, _events) = unbounded_channel();
        let server = tokio::spawn(async move {
            srv.send(&node(
                "iq",
                &[
                    ("id", s("p1")),
                    ("type", s("get")),
                    ("xmlns", s("urn:xmpp:ping")),
                    ("from", s("s.whatsapp.net")),
                ],
                None,
            ))
            .await;
            let pong = srv.recv().await;
            let low = node(
                "notification",
                &[
                    ("id", s("n1")),
                    ("type", s("encrypt")),
                    ("from", s("s.whatsapp.net")),
                ],
                Some(NodeContent::Nodes(vec![count(2)])),
            );
            srv.send(&low).await;
            let a = srv.recv().await;
            let b = srv.recv().await;
            cmd_tx.send(E2eeCmd::Shutdown).unwrap();
            (pong, a, b, srv)
        });
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut store("ping"), "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut None,
        )
        .await;
        assert!(matches!(ended, Ended::Shutdown));
        let (pong, a, b, _srv) = server.await.unwrap();
        assert_eq!(
            (attr(&pong, "id").as_deref(), attr(&pong, "type").as_deref()),
            (Some("p1"), Some("result"))
        );
        let tags = [a.tag.to_string(), b.tag.to_string()];
        assert!(tags.contains(&"ack".to_string()));
        let upload = if a.tag == "iq" { a } else { b };
        assert_eq!(
            (
                attr(&upload, "xmlns").as_deref(),
                attr(&upload, "type").as_deref()
            ),
            (Some("encrypt"), Some("set"))
        );
    }

    #[tokio::test]
    async fn repeated_low_prekey_notifications_upload_once() {
        let (mut conn, mut srv) = connected().await;
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, _events) = unbounded_channel();
        let server = tokio::spawn(async move {
            let low = |id: &str| {
                node(
                    "notification",
                    &[
                        ("id", s(id)),
                        ("type", s("encrypt")),
                        ("from", s("s.whatsapp.net")),
                    ],
                    Some(NodeContent::Nodes(vec![count(2)])),
                )
            };
            let mut uploads = 0;
            for id in ["n1", "n2", "n3"] {
                srv.send(&low(id)).await;
            }
            // Three acks, and an upload for the first only.
            for _ in 0..3 {
                uploads += usize::from(srv.recv().await.tag == "iq");
            }
            let more = tokio::time::timeout(Duration::from_millis(200), srv.recv()).await;
            uploads += usize::from(more.is_ok_and(|n| n.tag == "iq"));
            cmd_tx.send(E2eeCmd::Shutdown).unwrap();
            (uploads, srv)
        });
        let mut st = store("prekey-cooldown");
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut st, "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut None,
        )
        .await;
        assert!(matches!(ended, Ended::Shutdown));
        assert_eq!(server.await.unwrap().0, 1);
    }

    #[tokio::test]
    async fn shutdown_ends_cleanly_and_auth_is_kept_for_the_next_connect() {
        let (mut conn, _srv) = connected().await;
        let (cmd_tx, mut cmds) = unbounded_channel();
        let (ev_tx, _events) = unbounded_channel();
        cmd_tx.send(E2eeCmd::Auth(auth())).unwrap();
        cmd_tx.send(E2eeCmd::Shutdown).unwrap();
        let mut new_auth = None;
        let ended = serve(
            &mut conn,
            &mut Ctx::new(&mut store("bye"), "100", 7),
            &mut VecDeque::new(),
            &mut cmds,
            &ev_tx,
            &mut new_auth,
        )
        .await;
        assert!(matches!(ended, Ended::Shutdown));
        assert_eq!(new_auth, Some(auth()));
    }

    #[test]
    fn only_a_removed_device_is_given_up_for_good() {
        assert!(matches!(
            stops_for(&Ended::Rejected, false),
            Some(Off::Removed)
        ));
        assert!(matches!(
            stops_for(&Ended::Rejected, true),
            Some(Off::Removed)
        ));
        // A refused login even with a fresh page may be the Facebook session, not the
        // device: stop for this run, but keep the device for the next start.
        assert!(matches!(
            stops_for(&Ended::AuthFailed, true),
            Some(Off::Refused)
        ));
        assert!(stops_for(&Ended::AuthFailed, false).is_none());
        assert!(stops_for(&Ended::Lost("x".into()), true).is_none());
    }

    #[test]
    fn device_removed_and_401_stream_errors_are_told_apart() {
        let removed = node(
            "stream:error",
            &[("code", s("401"))],
            Some(NodeContent::Nodes(vec![node(
                "conflict",
                &[("type", s("device_removed"))],
                None,
            )])),
        );
        assert!(matches!(stream_error(&removed), Ended::Rejected));
        assert!(matches!(
            stream_error(&node("stream:error", &[("code", s("401"))], None)),
            Ended::AuthFailed
        ));
        assert!(matches!(
            stream_error(&node("stream:error", &[("code", s("515"))], None)),
            Ended::Lost(_)
        ));
    }
}
