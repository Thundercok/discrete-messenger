//! The encrypted link's socket: a WebSocket to web-chat-e2ee.facebook.com, the Noise XX
//! handshake with the Messenger client payload, and binary nodes over it.

use std::collections::VecDeque;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::{
    Message as WsMessage, client::IntoClientRequest, http::HeaderValue,
};
use wacore_binary::consts::WA_CONN_HEADER;
pub use wacore_binary::{Attrs, Jid, Node, NodeContent, NodeValue};
use wacore_libsignal::protocol::KeyPair;
pub use wacore_noise::NoiseCertPolicy;
use wacore_noise::framing::{FrameDecoder, encode_frame};
use wacore_noise::{NoiseCipher, XxHandshakeState};
use waproto::whatsapp as wa;

use super::auth::E2eeAuth;

pub const WS_URL: &str = "wss://web-chat-e2ee.facebook.com/ws/chat";
pub const ORIGIN: &str = "https://www.messenger.com";
pub const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// One binary WebSocket message each way.
#[async_trait]
pub trait Frames: Send {
    async fn send(&mut self, frame: Vec<u8>) -> Result<()>;
    async fn recv(&mut self) -> Result<Vec<u8>>;
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub struct WsFrames(Ws);

#[async_trait]
impl Frames for WsFrames {
    async fn send(&mut self, frame: Vec<u8>) -> Result<()> {
        self.0
            .send(WsMessage::Binary(frame.into()))
            .await
            .map_err(|e| anyhow!("websocket: {e}"))
    }
    async fn recv(&mut self) -> Result<Vec<u8>> {
        loop {
            match self.0.next().await {
                Some(Ok(WsMessage::Binary(b))) => return Ok(b.to_vec()),
                Some(Ok(WsMessage::Close(c))) => {
                    bail!("websocket closed ({})", c.map_or(0, |c| u16::from(c.code)))
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => bail!("websocket: {e}"),
                None => bail!("websocket ended"),
            }
        }
    }
}

/// Opens the socket the way the web client does (its Origin and User-Agent).
pub async fn dial(url: &str) -> Result<WsFrames> {
    let mut req = url.into_client_request().context("websocket request")?;
    req.headers_mut()
        .insert("Origin", HeaderValue::from_static(ORIGIN));
    req.headers_mut()
        .insert("User-Agent", HeaderValue::from_static(UA));
    let (ws, _) = tokio_tungstenite::connect_async(req)
        .await
        .map_err(|e| anyhow!("websocket connect: {e}"))?;
    Ok(WsFrames(ws))
}

/// The Messenger web `ClientPayload`. Carries the CAT: never log it.
pub fn client_payload(auth: &E2eeAuth, wa_device_id: u32) -> Vec<u8> {
    use wa::client_payload::{ConnectReason, ConnectType, Product, UserAgent, user_agent};
    let mut ver = user_agent::AppVersion::default();
    ver.primary = Some(302);
    ver.secondary = Some(0);
    ver.tertiary = Some(auth.revision);
    let mut ua = UserAgent::default();
    ua.platform = Some(user_agent::Platform::BLUE_WEB);
    ua.release_channel = Some(user_agent::ReleaseChannel::RELEASE);
    ua.app_version = waproto::protobuf::MessageField::some(ver);
    ua.mcc = Some("000".into());
    ua.mnc = Some("000".into());
    ua.os_version = Some(String::new());
    ua.manufacturer = Some("Linux".into());
    ua.device = Some("Chrome".into());
    ua.os_build_number = Some(String::new());
    ua.locale_language_iso6391 = Some("en".into());
    ua.locale_country_iso31661_alpha2 = Some("en".into());

    let mut p = wa::ClientPayload::default();
    p.username = auth.fbid.parse().ok();
    p.passive = Some(false);
    p.user_agent = waproto::protobuf::MessageField::some(ua);
    p.connect_type = Some(ConnectType::WIFI_UNKNOWN);
    p.connect_reason = Some(ConnectReason::USER_ACTIVATED);
    p.device = Some(wa_device_id);
    p.product = Some(Product::MESSENGER);
    p.fb_cat = Some(auth.cat.as_bytes().to_vec());
    p.fb_user_agent = Some(UA.as_bytes().to_vec());
    p.pull = Some(true);
    waproto::codec::client_payload_to_vec(&p)
}

async fn next_frame<F: Frames>(frames: &mut F, dec: &mut FrameDecoder) -> Result<bytes::BytesMut> {
    loop {
        if let Some(f) = dec.decode_frame() {
            return Ok(f);
        }
        let chunk = frames.recv().await?;
        dec.feed(&chunk);
    }
}

pub struct NoiseConn<F: Frames> {
    frames: F,
    dec: FrameDecoder,
    write: NoiseCipher,
    read: NoiseCipher,
    wctr: u32,
    rctr: u32,
    next_id: u64,
}

/// Noise XX over `frames`; `Strict` in production, the skip only for the test server.
pub async fn handshake<F: Frames>(
    mut frames: F,
    noise: KeyPair,
    payload: Vec<u8>,
    policy: NoiseCertPolicy,
) -> Result<NoiseConn<F>> {
    let hs = XxHandshakeState::new_with_cert_policy(noise, payload, &WA_CONN_HEADER, policy)
        .map_err(|e| anyhow!("noise init: {e}"))?;
    let hello = hs
        .build_client_hello()
        .map_err(|e| anyhow!("client hello: {e}"))?;
    frames
        .send(encode_frame(&hello, Some(&WA_CONN_HEADER)).map_err(|e| anyhow!("frame: {e}"))?)
        .await?;
    let mut dec = FrameDecoder::new();
    let reply = next_frame(&mut frames, &mut dec)
        .await
        .context("waiting for the server hello")?;
    let finish = hs
        .into_client_finish(&reply)
        .map_err(|e| anyhow!("server hello: {e}"))?;
    frames
        .send(encode_frame(finish.message(), None).map_err(|e| anyhow!("frame: {e}"))?)
        .await?;
    let out = finish.finish().map_err(|e| anyhow!("noise finish: {e}"))?;
    Ok(NoiseConn {
        frames,
        dec,
        write: out.write_cipher,
        read: out.read_cipher,
        wctr: 0,
        rctr: 0,
        next_id: 0,
    })
}

impl<F: Frames> NoiseConn<F> {
    pub async fn send(&mut self, node: &Node) -> Result<()> {
        let plain = marshal(node)?;
        let ct = self
            .write
            .encrypt_with_counter(self.wctr, &plain)
            .map_err(|e| anyhow!("encrypt: {e}"))?;
        self.wctr += 1;
        self.frames
            .send(encode_frame(&ct, None).map_err(|e| anyhow!("frame: {e}"))?)
            .await
    }

    pub async fn recv(&mut self) -> Result<Node> {
        let mut frame = next_frame(&mut self.frames, &mut self.dec).await?;
        self.read
            .decrypt_in_place_with_counter(self.rctr, &mut frame)
            .map_err(|e| anyhow!("decrypt frame: {e}"))?;
        self.rctr += 1;
        let data = wacore_binary::util::unpack(&frame).map_err(|e| anyhow!("unpack: {e}"))?;
        let node =
            wacore_binary::marshal::unmarshal_ref(&data).map_err(|e| anyhow!("unmarshal: {e}"))?;
        Ok(node.to_owned())
    }

    pub fn next_id(&mut self) -> String {
        self.next_id += 1;
        format!("dm-{}", self.next_id)
    }

    /// Sends `node` with a fresh id and waits for its `result` or `error`; anything else that
    /// arrives meanwhile goes to `later`. An error names its code, never its content.
    pub async fn iq(
        &mut self,
        mut node: Node,
        timeout: Duration,
        later: &mut VecDeque<Node>,
    ) -> Result<Node> {
        let id = self.next_id();
        node.attrs
            .insert("id", NodeValue::String(id.as_str().into()));
        self.send(&node).await?;
        let wait = async {
            loop {
                let n = self.recv().await?;
                if n.tag == "iq" && attr(&n, "id").as_deref() == Some(id.as_str()) {
                    match attr(&n, "type").as_deref() {
                        Some("result") => return Ok(n),
                        Some("error") => {
                            let code = children(&n)
                                .iter()
                                .find(|c| c.tag == "error")
                                .and_then(|c| attr(c, "code"))
                                .or_else(|| attr(&n, "code"))
                                .unwrap_or_else(|| "?".into());
                            bail!("the server answered with error {code}");
                        }
                        _ => {}
                    }
                }
                later.push_back(n);
            }
        };
        tokio::time::timeout(timeout, wait)
            .await
            .map_err(|_| anyhow!("the server's answer timed out"))?
    }
}

/// `[BINARY_8, len, bytes]`: a string as raw bytes, which every reader accepts.
fn raw_string(b: &[u8]) -> Vec<u8> {
    let mut out = vec![wacore_binary::token::BINARY_8, b.len() as u8];
    out.extend_from_slice(b);
    out
}

/// Swaps every `@msgr` JID with a device in `n` for a placeholder string, noting the
/// placeholder's encoded bytes and the FB_JID bytes that replace them.
fn placeholders(n: &mut Node, tag: &str, swaps: &mut Vec<(Vec<u8>, Vec<u8>)>) {
    for (_, v) in n.attrs.0.iter_mut() {
        let j = match v {
            NodeValue::Jid(j) => j.clone(),
            NodeValue::String(t) if t.ends_with("@msgr") => match t.parse::<Jid>() {
                Ok(j) => j,
                Err(_) => continue,
            },
            NodeValue::String(_) => continue,
        };
        if j.server != wacore_binary::Server::Messenger || j.device == 0 {
            continue;
        }
        let stand_in = format!("{tag}{}", swaps.len());
        let mut fb = vec![wacore_binary::token::FB_JID];
        fb.extend(raw_string(j.user.as_bytes()));
        fb.extend(j.device.to_be_bytes());
        fb.extend(raw_string(b"msgr"));
        swaps.push((raw_string(stand_in.as_bytes()), fb));
        *v = NodeValue::String(stand_in.into());
    }
    if let Some(NodeContent::Nodes(kids)) = &mut n.content {
        for k in kids {
            placeholders(k, tag, swaps);
        }
    }
}

/// `wacore_binary::marshal`, except for `@msgr` JIDs with a device. wacore-binary 0.9.0 reads
/// the FB_JID token but never writes it: it writes such a JID as a plain pair and the device
/// is lost, so a message to one device would go to none. whatsmeow writes FB_JID (token,
/// user, u16 device, server); here each such JID is encoded as a unique placeholder string
/// and its bytes are replaced with that form.
pub fn marshal(n: &Node) -> Result<Vec<u8>> {
    let tag = format!("\u{0}fbjid-{}-", uuid::Uuid::new_v4().simple());
    let mut swaps = Vec::new();
    let mut n = n.clone();
    placeholders(&mut n, &tag, &mut swaps);
    let mut out = wacore_binary::marshal(&n).map_err(|e| anyhow!("marshal: {e}"))?;
    for (from, to) in swaps {
        let at = out
            .windows(from.len())
            .position(|w| w == from.as_slice())
            .ok_or_else(|| anyhow!("marshal: a messenger device id was not encoded as expected"))?;
        out.splice(at..at + from.len(), to);
    }
    Ok(out)
}

pub fn node(tag: &str, attrs: &[(&str, NodeValue)], content: Option<NodeContent>) -> Node {
    let mut a = Attrs::new();
    for (k, v) in attrs {
        a.insert(k.to_string(), v.clone());
    }
    Node::new(tag.to_owned(), a, content)
}

pub fn attr(n: &Node, k: &str) -> Option<String> {
    n.attrs.get(k).map(|v| v.as_str().into_owned())
}

pub fn attr_jid(n: &Node, k: &str) -> Option<Jid> {
    n.attrs.get(k).and_then(NodeValue::to_jid)
}

pub fn children(n: &Node) -> &[Node] {
    n.children().unwrap_or(&[])
}

pub fn bytes_of(n: &Node) -> Option<&[u8]> {
    match &n.content {
        Some(NodeContent::Bytes(b)) => Some(b),
        _ => None,
    }
}

#[cfg(test)]
pub mod fake {
    //! An in-memory socket and a Noise responder that plays the server (port of wacore-noise's
    //! own `TestResponder`), with a test certificate chain the client accepts only under
    //! `DangerSkipCertChainVerify`.

    use super::*;
    use tokio::sync::mpsc;
    use wacore_noise::NoiseHandshake;
    use waproto::protobuf::Message;
    use waproto::whatsapp::HandshakeMessage;

    pub struct PipeFrames {
        tx: mpsc::UnboundedSender<Vec<u8>>,
        rx: mpsc::UnboundedReceiver<Vec<u8>>,
    }

    pub fn pipe() -> (PipeFrames, PipeFrames) {
        let (a_tx, a_rx) = mpsc::unbounded_channel();
        let (b_tx, b_rx) = mpsc::unbounded_channel();
        (
            PipeFrames { tx: a_tx, rx: b_rx },
            PipeFrames { tx: b_tx, rx: a_rx },
        )
    }

    #[async_trait]
    impl Frames for PipeFrames {
        async fn send(&mut self, frame: Vec<u8>) -> Result<()> {
            self.tx.send(frame).map_err(|_| anyhow!("pipe closed"))
        }
        async fn recv(&mut self) -> Result<Vec<u8>> {
            self.rx.recv().await.ok_or_else(|| anyhow!("pipe closed"))
        }
    }

    pub struct FakeServer {
        frames: PipeFrames,
        dec: FrameDecoder,
        write: NoiseCipher,
        read: NoiseCipher,
        wctr: u32,
        rctr: u32,
    }

    impl FakeServer {
        /// Answers the client's handshake; returns the client payload it carried.
        pub async fn accept(mut frames: PipeFrames) -> (FakeServer, Vec<u8>) {
            let mut dec = FrameDecoder::new();
            let first = frames.recv().await.unwrap();
            assert_eq!(&first[..WA_CONN_HEADER.len()], &WA_CONN_HEADER);
            dec.feed(&first[WA_CONN_HEADER.len()..]);
            let hello = next_frame(&mut frames, &mut dec).await.unwrap();

            let identity = KeyPair::generate(&mut rand::rng());
            let static_pub: [u8; 32] = *identity.public_key.public_key_bytes();
            let chain = wacore_noise::test_util::build_cert_chain_bytes(&static_pub);

            let msg = HandshakeMessage::decode_from_slice(&hello).unwrap();
            let client_eph: [u8; 32] = msg
                .client_hello
                .into_option()
                .unwrap()
                .ephemeral
                .unwrap()
                .try_into()
                .unwrap();
            let mut noise =
                NoiseHandshake::new(wacore_binary::consts::NOISE_PATTERN_XX, &WA_CONN_HEADER)
                    .unwrap();
            noise.authenticate(&client_eph);
            let eph = KeyPair::generate(&mut rand::rng());
            let eph_pub: [u8; 32] = *eph.public_key.public_key_bytes();
            noise.authenticate(&eph_pub);
            noise
                .mix_shared_secret(eph.private_key.serialize(), &client_eph)
                .unwrap();
            let enc_static = noise.encrypt(&static_pub).unwrap();
            noise
                .mix_shared_secret(identity.private_key.serialize(), &client_eph)
                .unwrap();
            let enc_chain = noise.encrypt(&chain).unwrap();
            let mut reply = HandshakeMessage::default();
            reply.server_hello = waproto::protobuf::MessageField::some({
                let mut h = wa::handshake_message::ServerHello::default();
                h.ephemeral = Some(eph_pub.to_vec());
                h.r#static = Some(enc_static);
                h.payload = Some(enc_chain);
                h
            });
            frames
                .send(encode_frame(&reply.encode_to_vec(), None).unwrap())
                .await
                .unwrap();

            let fin = next_frame(&mut frames, &mut dec).await.unwrap();
            let cf = HandshakeMessage::decode_from_slice(&fin)
                .unwrap()
                .client_finish
                .into_option()
                .unwrap();
            let client_static: [u8; 32] = noise
                .decrypt(&cf.r#static.unwrap())
                .unwrap()
                .try_into()
                .unwrap();
            noise
                .mix_shared_secret(eph.private_key.serialize(), &client_static)
                .unwrap();
            let payload = noise.decrypt(&cf.payload.unwrap()).unwrap();
            let (client_write, client_read) = noise.finish().unwrap();
            let server = FakeServer {
                frames,
                dec,
                write: client_read,
                read: client_write,
                wctr: 0,
                rctr: 0,
            };
            (server, payload)
        }

        pub async fn send(&mut self, n: &Node) {
            let plain = super::marshal(n).unwrap();
            let ct = self.write.encrypt_with_counter(self.wctr, &plain).unwrap();
            self.wctr += 1;
            self.frames
                .send(encode_frame(&ct, None).unwrap())
                .await
                .unwrap();
        }

        pub async fn recv(&mut self) -> Node {
            let mut frame = next_frame(&mut self.frames, &mut self.dec).await.unwrap();
            self.read
                .decrypt_in_place_with_counter(self.rctr, &mut frame)
                .unwrap();
            self.rctr += 1;
            let data = wacore_binary::util::unpack(&frame).unwrap();
            wacore_binary::marshal::unmarshal_ref(&data)
                .unwrap()
                .to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakeServer, pipe};
    use super::*;
    use std::collections::VecDeque;
    use std::time::Duration;
    use wacore_libsignal::protocol::KeyPair;

    fn auth() -> E2eeAuth {
        E2eeAuth {
            fbid: "100".into(),
            app_id: "1".into(),
            cat: "SECRETCAT".into(),
            cat_expires_s: 0,
            revision: 1031,
        }
    }

    async fn connected() -> (NoiseConn<fake::PipeFrames>, FakeServer, Vec<u8>) {
        let (client, server) = pipe();
        let payload = client_payload(&auth(), 122);
        let srv = tokio::spawn(FakeServer::accept(server));
        let conn = handshake(
            client,
            KeyPair::generate(&mut rand::rng()),
            payload,
            NoiseCertPolicy::DangerSkipCertChainVerify,
        )
        .await
        .unwrap();
        let (srv, seen) = srv.await.unwrap();
        (conn, srv, seen)
    }

    #[test]
    fn client_payload_is_messenger_web() {
        use waproto::whatsapp::client_payload::{Product, user_agent::Platform};
        let p = waproto::codec::client_payload_decode(&client_payload(&auth(), 122)).unwrap();
        assert_eq!(p.product, Some(Product::MESSENGER));
        assert_eq!(p.username, Some(100));
        assert_eq!(p.device, Some(122));
        assert_eq!(p.passive, Some(false));
        assert_eq!(p.pull, Some(true));
        assert_eq!(p.fb_cat.as_deref(), Some(&b"SECRETCAT"[..]));
        let ua = p.user_agent.into_option().unwrap();
        assert_eq!(ua.platform, Some(Platform::BLUE_WEB));
        let v = ua.app_version.into_option().unwrap();
        assert_eq!(
            (v.primary, v.secondary, v.tertiary),
            (Some(302), Some(0), Some(1031))
        );
    }

    #[tokio::test]
    async fn handshake_and_nodes_round_trip_with_a_fake_server() {
        let (mut conn, mut srv, seen) = connected().await;
        assert_eq!(seen, client_payload(&auth(), 122));
        conn.send(&node(
            "iq",
            &[("type", NodeValue::String("get".into()))],
            None,
        ))
        .await
        .unwrap();
        let got = srv.recv().await;
        assert_eq!(got.tag, "iq");
        assert_eq!(attr(&got, "type").as_deref(), Some("get"));
        srv.send(&node("success", &[], None)).await;
        assert_eq!(conn.recv().await.unwrap().tag, "success");
    }

    #[tokio::test]
    async fn iq_waits_for_its_answer_and_keeps_the_rest() {
        let (mut conn, mut srv, _) = connected().await;
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            let id = attr(&q, "id").unwrap();
            srv.send(&node(
                "message",
                &[("id", NodeValue::String("m1".into()))],
                None,
            ))
            .await;
            srv.send(&node(
                "iq",
                &[
                    ("id", NodeValue::String(id.into())),
                    ("type", NodeValue::String("result".into())),
                ],
                None,
            ))
            .await;
            srv
        });
        let mut later = VecDeque::new();
        let r = conn
            .iq(
                node("iq", &[("type", NodeValue::String("get".into()))], None),
                Duration::from_secs(5),
                &mut later,
            )
            .await
            .unwrap();
        assert_eq!(attr(&r, "type").as_deref(), Some("result"));
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].tag, "message");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn iq_error_and_timeout_are_errors_without_content() {
        let (mut conn, mut srv, _) = connected().await;
        let server = tokio::spawn(async move {
            let q = srv.recv().await;
            let id = attr(&q, "id").unwrap();
            let err = node(
                "error",
                &[
                    ("code", NodeValue::String("404".into())),
                    ("text", NodeValue::String("SECRET".into())),
                ],
                None,
            );
            srv.send(&node(
                "iq",
                &[
                    ("id", NodeValue::String(id.into())),
                    ("type", NodeValue::String("error".into())),
                ],
                Some(NodeContent::Nodes(vec![err])),
            ))
            .await;
            let _ = srv.recv().await; // the second iq, never answered
            srv
        });
        let mut later = VecDeque::new();
        let e = conn
            .iq(node("iq", &[], None), Duration::from_secs(5), &mut later)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("404") && !e.contains("SECRET"), "{e}");
        let e = conn
            .iq(
                node("iq", &[], None),
                Duration::from_millis(100),
                &mut later,
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("timed out"), "{e}");
        drop(server);
    }

    #[test]
    fn msgr_device_jids_survive_the_wire() {
        let j = |v: &str| NodeValue::Jid(v.parse().unwrap());
        let to = node("to", &[("jid", j("200:5@msgr"))], None);
        let n = node(
            "message",
            &[
                ("to", j("200@msgr")),
                ("participant", j("100:104@msgr")),
                ("x", j("300:3@s.whatsapp.net")),
                ("from", NodeValue::String("100:7@msgr".into())),
            ],
            Some(NodeContent::Nodes(vec![to])),
        );
        let bytes = marshal(&n).unwrap();
        let data = wacore_binary::util::unpack(&bytes).unwrap();
        let back = wacore_binary::marshal::unmarshal_ref(&data)
            .unwrap()
            .to_owned();
        assert_eq!(attr(&back, "to").as_deref(), Some("200@msgr"));
        assert_eq!(attr(&back, "participant").as_deref(), Some("100:104@msgr"));
        assert_eq!(attr(&back, "x").as_deref(), Some("300:3@s.whatsapp.net"));
        assert_eq!(attr(&back, "from").as_deref(), Some("100:7@msgr"));
        let kid = &children(&back)[0];
        let jid = attr_jid(kid, "jid").unwrap();
        assert_eq!((jid.user.as_str(), jid.device), ("200", 5));
    }
}
