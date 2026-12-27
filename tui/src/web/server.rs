//! Serving the web app: its files, and one WebSocket client at a time.
//!
//! Threads, no async. An accept thread hands each connection to its own short-lived
//! thread, which serves one file or upgrades `/ws` and waits for the hello. Only an
//! authenticated socket reaches the main loop, which owns the `Bridge` and the client.
//! Nothing here logs the key, a frame or message text.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use super::auth;
use super::state::Bridge;
use super::wire::{Code, ServerMsg};
use crate::app::Connectors;
use crate::cli::CliOptions;
use crate::platform::Platform;

/// Timings; tests shorten them.
#[derive(Clone, Copy, Debug)]
pub struct ServerConfig {
    /// How long a new connection has to send its request, and a new socket its hello.
    pub hello_timeout: Duration,
    /// How often the bridge is polled and the client read.
    pub tick: Duration,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            hello_timeout: Duration::from_secs(5),
            tick: Duration::from_millis(30),
        }
    }
}

/// Connections being served or authenticated at once; more are dropped.
const MAX_PENDING: usize = 64;
/// The largest frame or message a client may send.
const MAX_MESSAGE: usize = 4 << 20;
/// The largest request head a file request may have.
const MAX_HEAD: usize = 8 << 10;

/// Serves the web app until SIGINT or SIGTERM, then stops the connectors and returns.
pub fn run(
    opts: &CliOptions,
    connectors: Connectors,
    start_errors: Vec<(Platform, String)>,
) -> io::Result<()> {
    let root = opts
        .web_root
        .as_deref()
        .ok_or_else(|| io::Error::other("--web needs --web-root DIR"))?;
    let root = fs::canonicalize(root)
        .map_err(|e| io::Error::new(e.kind(), format!("web root {}: {e}", root.display())))?;
    let listener = bind(opts.port)?;
    // With --port 0 the OS picks: the bound port is the one that counts.
    let port = listener.local_addr()?.port();
    let key = auth::new_key()?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        ctrlc::set_handler(move || stop.store(true, Ordering::SeqCst)).map_err(io::Error::other)?;
    }
    let mut out = io::stdout().lock();
    writeln!(out, "{}", url_line(port, &key))?;
    out.flush()?;
    drop(out);
    let errors = start_errors
        .into_iter()
        .map(|(_, text)| ServerMsg::Error {
            code: Code::Offline,
            text,
            chat: None,
            local: None,
        })
        .collect();
    serve(
        listener,
        key,
        &root,
        Bridge::new(connectors),
        errors,
        ServerConfig::default(),
        stop,
    )
}

/// The one line printed on stdout.
pub fn url_line(port: u16, key: &str) -> String {
    format!("http://127.0.0.1:{port}/#k={key}")
}

/// Listens on 127.0.0.1:`port` (0: any free port).
pub fn bind(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
        if e.kind() == io::ErrorKind::AddrInUse {
            io::Error::new(
                e.kind(),
                format!("port {port} is in use (is the web app already running?)"),
            )
        } else {
            e
        }
    })
}

/// What every connection thread needs.
struct Ctx {
    key: String,
    root: PathBuf,
    port: u16,
    cfg: ServerConfig,
    clients: Sender<WebSocket<TcpStream>>,
    pending: AtomicUsize,
}

/// Serves until `stop` is set, then drops the bridge (and so its connectors).
pub fn serve(
    listener: TcpListener,
    key: String,
    root: &Path,
    mut bridge: Bridge,
    start_errors: Vec<ServerMsg>,
    cfg: ServerConfig,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let root = fs::canonicalize(root)?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let (tx, rx) = mpsc::channel();
    let ctx = Arc::new(Ctx {
        key,
        root,
        port,
        cfg,
        clients: tx,
        pending: AtomicUsize::new(0),
    });
    let acceptor = {
        let stop = stop.clone();
        thread::spawn(move || accept_loop(listener, ctx, &stop))
    };
    main_loop(&mut bridge, &rx, &start_errors, cfg, &stop);
    stop.store(true, Ordering::SeqCst);
    let _ = acceptor.join();
    // Dropping the bridge stops the connectors (shutdown, then kill after 2 s).
    drop(bridge);
    Ok(())
}

fn accept_loop(listener: TcpListener, ctx: Arc<Ctx>, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if ctx.pending.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING {
                    ctx.pending.fetch_sub(1, Ordering::SeqCst);
                    continue;
                }
                let ctx = ctx.clone();
                thread::spawn(move || {
                    connection(stream, &ctx);
                    ctx.pending.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20))
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// One accepted connection: a file, or a socket that must authenticate.
fn connection(stream: TcpStream, ctx: &Ctx) {
    // Accepted sockets can inherit the listener's non-blocking mode (BSD, macOS).
    let ready = stream.set_nonblocking(false).is_ok()
        && stream.set_read_timeout(Some(ctx.cfg.hello_timeout)).is_ok()
        && stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .is_ok();
    if !ready {
        return;
    }
    let deadline = Instant::now() + ctx.cfg.hello_timeout;
    match wants_socket(&stream, deadline) {
        Some(true) => {
            if let Some(ws) = authenticate(stream, ctx, deadline) {
                let _ = ctx.clients.send(ws);
            }
        }
        Some(false) => {
            let _ = serve_file(stream, &ctx.root);
        }
        None => {}
    }
}

/// Whether the request is `GET /ws`, from its first bytes; None if they never come.
fn wants_socket(stream: &TcpStream, deadline: Instant) -> Option<bool> {
    let mut buf = [0u8; 16];
    loop {
        let n = stream.peek(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        let seen = &buf[..n];
        if n == buf.len() || seen.contains(&b'\n') {
            return Some(seen.starts_with(b"GET /ws ") || seen.starts_with(b"GET /ws?"));
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn forbidden() -> ErrorResponse {
    let mut r = ErrorResponse::new(None);
    *r.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
    r
}

/// Close code for a hello whose key is not this run's (a page from an earlier start of the
/// bridge): the page stops reconnecting and asks for the new link. Says nothing of the key.
pub const KEY_REFUSED: u16 = 4001;

/// Upgrades the connection if it comes from the page this bridge served, then waits for
/// the hello until `deadline`. The socket comes back non-blocking.
fn authenticate(stream: TcpStream, ctx: &Ctx, deadline: Instant) -> Option<WebSocket<TcpStream>> {
    let port = ctx.port;
    let check = move |req: &Request, resp: Response| {
        let origin = req.headers().get("origin").and_then(|v| v.to_str().ok());
        if req.uri().path() == "/ws" && auth::origin_ok(origin, port) {
            Ok(resp)
        } else {
            Err(forbidden())
        }
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let mut ws = tungstenite::accept_hdr_with_config(stream, check, Some(config)).ok()?;
    let mut ok = false;
    let mut wrong_key = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || ws.get_mut().set_read_timeout(Some(left)).is_err() {
            break;
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                let key = auth::hello_key(t.as_str());
                ok = key.as_ref().is_some_and(|k| auth::key_ok(k, &ctx.key));
                wrong_key = key.is_some() && !ok;
                break;
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => continue,
            _ => break,
        }
    }
    let stream = ws.get_mut();
    if !ok || stream.set_read_timeout(None).is_err() || stream.set_nonblocking(true).is_err() {
        let frame = wrong_key.then(|| CloseFrame {
            code: CloseCode::from(KEY_REFUSED),
            reason: "key".into(),
        });
        let _ = ws.close(frame);
        let _ = ws.flush();
        return None;
    }
    Some(ws)
}

/// Owns the bridge and the current client until `stop`.
fn main_loop(
    bridge: &mut Bridge,
    clients: &Receiver<WebSocket<TcpStream>>,
    start_errors: &[ServerMsg],
    cfg: ServerConfig,
    stop: &AtomicBool,
) {
    let mut client: Option<WebSocket<TcpStream>> = None;
    while !stop.load(Ordering::SeqCst) {
        while let Ok(mut ws) = clients.try_recv() {
            if let Some(old) = client.take() {
                retire(old);
            }
            let first = [bridge.snapshot(), bridge.current_status()];
            let ok = first.iter().chain(start_errors).all(|m| send(&mut ws, m));
            client = ok.then_some(ws);
        }
        let mut out = Vec::new();
        if let Some(ws) = client.as_mut() {
            if !read_frames(ws, bridge, &mut out) {
                client = None;
            }
        }
        out.extend(bridge.poll());
        if let Some(ws) = client.as_mut() {
            let ok = out.iter().all(|m| send(ws, m)) && flushed(ws);
            if !ok {
                client = None;
            }
        }
        thread::sleep(cfg.tick);
    }
    if let Some(mut ws) = client {
        let _ = ws.close(None);
        let _ = ws.flush();
    }
}

/// Hands every waiting text frame to the bridge; false once the client is gone.
fn read_frames(
    ws: &mut WebSocket<TcpStream>,
    bridge: &mut Bridge,
    out: &mut Vec<ServerMsg>,
) -> bool {
    loop {
        match ws.read() {
            Ok(Message::Text(t)) => out.extend(bridge.handle_frame(t.as_str())),
            Ok(Message::Close(_)) => return false,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        }
    }
}

/// Queues `msg`; a full socket buffer is not an error, the rest goes out on a later flush.
fn send(ws: &mut WebSocket<TcpStream>, msg: &ServerMsg) -> bool {
    match ws.send(Message::text(msg.to_json())) {
        Ok(()) => true,
        Err(tungstenite::Error::Io(e)) => e.kind() == io::ErrorKind::WouldBlock,
        Err(_) => false,
    }
}

fn flushed(ws: &mut WebSocket<TcpStream>) -> bool {
    match ws.flush() {
        Ok(()) => true,
        Err(tungstenite::Error::Io(e)) => e.kind() == io::ErrorKind::WouldBlock,
        Err(_) => false,
    }
}

/// Tells a client another tab took over, and closes it, off the main loop.
fn retire(mut ws: WebSocket<TcpStream>) {
    thread::spawn(move || {
        let s = ws.get_mut();
        let ready = s.set_nonblocking(false).is_ok()
            && s.set_read_timeout(Some(Duration::from_secs(1))).is_ok()
            && s.set_write_timeout(Some(Duration::from_secs(1))).is_ok();
        if !ready {
            return;
        }
        let _ = ws.send(Message::text(ServerMsg::Replaced.to_json()));
        let _ = ws.close(None);
        // Wait for the close reply: closing with unread data would reset the connection
        // and could lose the `replaced` frame.
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until && ws.read().is_ok() {}
    });
}

/// A file response.
struct Reply {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    no_store: bool,
}

impl Reply {
    fn status(status: u16) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: reason(status).as_bytes().to_vec(),
            no_store: false,
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    }
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" | "map" => "application/json",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// The file under `root` (canonical) that `target` names.
fn resolve(target: &str, root: &Path) -> Result<PathBuf, u16> {
    let path = target.split(['?', '#']).next().unwrap_or("");
    if !path.starts_with('/') {
        return Err(400);
    }
    if path.contains("..") || path.contains('\0') || path.contains("%00") {
        return Err(403);
    }
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let file = fs::canonicalize(root.join(rel)).map_err(|_| 404u16)?;
    if !file.starts_with(root) {
        return Err(403);
    }
    if !file.is_file() {
        return Err(404);
    }
    Ok(file)
}

fn respond(method: &str, target: &str, root: &Path) -> Reply {
    if method != "GET" && method != "HEAD" {
        return Reply::status(405);
    }
    match resolve(target, root).and_then(|f| fs::read(&f).map(|b| (f, b)).map_err(|_| 404)) {
        Ok((file, body)) => Reply {
            status: 200,
            content_type: content_type(&file),
            body,
            no_store: file.file_name().is_some_and(|n| n == "index.html"),
        },
        Err(status) => Reply::status(status),
    }
}

/// Reads one request, answers it, and closes the connection.
fn serve_file(mut stream: TcpStream, root: &Path) -> io::Result<()> {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > MAX_HEAD {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut parts = head.lines().next().unwrap_or("").split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let reply = if target.is_empty() {
        Reply::status(400)
    } else {
        respond(method, target, root)
    };
    let mut out = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: frame-ancestors 'none'\r\nReferrer-Policy: no-referrer\r\n",
        reply.status,
        reason(reply.status),
        reply.content_type,
        reply.body.len()
    );
    if reply.no_store {
        out.push_str("Cache-Control: no-store\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    stream.write_all(out.as_bytes())?;
    if method != "HEAD" {
        stream.write_all(&reply.body)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;
    use serde_json::Value;
    use std::thread::JoinHandle;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::{Message, WebSocket};

    const HELLO_TIMEOUT: Duration = Duration::from_millis(300);

    /// A server on a free port with a fake Messenger connector, stopped on drop.
    struct Running {
        port: u16,
        key: String,
        root: PathBuf,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<io::Result<()>>>,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(h) = self.handle.take() {
                h.join().unwrap().unwrap();
            }
            let _ = std::fs::remove_dir_all(self.root.parent().unwrap());
        }
    }

    fn start(tag: &str) -> Running {
        let base = testkit::temp(&format!("web-{tag}"));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("dist");
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("index.html"), "<h1>sheet</h1>").unwrap();
        std::fs::write(root.join("assets/app.js"), "let a = 1;").unwrap();
        std::fs::write(base.join("secret.txt"), "SECRET").unwrap();
        let log = base.join("commands.log");
        let d = testkit::fake(Platform::Messenger, 1000, &log, false);
        let bridge = Bridge::with_pins_path(
            Connectors {
                list: vec![(Platform::Messenger, d)],
            },
            None,
        );
        let listener = bind(0).unwrap();
        let port = listener.local_addr().unwrap().port();
        let key = auth::new_key().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let cfg = ServerConfig {
            hello_timeout: HELLO_TIMEOUT,
            tick: Duration::from_millis(10),
        };
        let start_errors = vec![ServerMsg::Error {
            code: Code::Offline,
            text: "cannot start".into(),
            chat: None,
            local: None,
        }];
        let handle = {
            let (key, root, stop) = (key.clone(), root.clone(), stop.clone());
            thread::spawn(move || serve(listener, key, &root, bridge, start_errors, cfg, stop))
        };
        Running {
            port,
            key,
            root,
            stop,
            handle: Some(handle),
        }
    }

    /// A raw HTTP request; the status code and the body.
    fn http(port: u16, request: &str) -> (u16, String, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        let text = String::from_utf8_lossy(&out).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .split(' ')
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (status, head.to_string(), body.to_string())
    }

    fn get(port: u16, path: &str) -> (u16, String, String) {
        http(
            port,
            &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        )
    }

    type Client = WebSocket<TcpStream>;

    fn connect(port: u16, origin: Option<&str>) -> tungstenite::Result<Client> {
        let mut req = format!("ws://127.0.0.1:{port}/ws")
            .into_client_request()
            .unwrap();
        if let Some(o) = origin {
            req.headers_mut().insert("Origin", o.parse().unwrap());
        }
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        tungstenite::client(req, stream)
            .map(|(ws, _)| ws)
            .map_err(|e| match e {
                tungstenite::HandshakeError::Failure(e) => e,
                tungstenite::HandshakeError::Interrupted(_) => tungstenite::Error::ConnectionClosed,
            })
    }

    fn own_origin(port: u16) -> String {
        format!("http://127.0.0.1:{port}")
    }

    fn hello(ws: &mut Client, key: &str) {
        let frame = serde_json::json!({"type": "hello", "key": key}).to_string();
        ws.send(Message::text(frame)).unwrap();
    }

    /// The next text frame, or None once the socket closes (or 2 s pass).
    fn next(ws: &mut Client) -> Option<Value> {
        loop {
            match ws.read() {
                Ok(Message::Text(t)) => return Some(serde_json::from_str(t.as_str()).unwrap()),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => continue,
            }
        }
    }

    fn kind(v: &Option<Value>) -> &str {
        v.as_ref()
            .and_then(|v| v["type"].as_str())
            .unwrap_or("<closed>")
    }

    /// An authenticated client, past its snapshot, status and start error.
    fn signed_in(r: &Running) -> Client {
        let mut ws = connect(r.port, Some(&own_origin(r.port))).unwrap();
        hello(&mut ws, &r.key);
        assert_eq!(kind(&next(&mut ws)), "snapshot");
        assert_eq!(kind(&next(&mut ws)), "status");
        assert_eq!(kind(&next(&mut ws)), "error");
        ws
    }

    #[test]
    fn serves_index_and_refuses_dotdot() {
        let r = start("files");
        let (status, head, body) = get(r.port, "/");
        assert_eq!(status, 200, "{head}");
        assert_eq!(body, "<h1>sheet</h1>");
        assert!(head.contains("Content-Type: text/html"), "{head}");
        assert!(head.contains("Cache-Control: no-store"), "{head}");
        assert!(head.contains("X-Frame-Options: DENY"), "{head}");
        assert!(head.contains("frame-ancestors 'none'"), "{head}");
        let (status, head, body) = get(r.port, "/assets/app.js?v=2");
        assert_eq!(status, 200, "{head}");
        assert_eq!(body, "let a = 1;");
        assert!(head.contains("Content-Type: text/javascript"), "{head}");
        assert!(!head.contains("no-store"), "{head}");
        for bad in [
            "/../secret.txt",
            "/assets/../../secret.txt",
            "/..",
            "/a%00b",
        ] {
            let (status, _, body) = get(r.port, bad);
            assert!(status == 403 || status == 404, "{bad}: {status}");
            assert!(!body.contains("SECRET"), "{bad}");
        }
        assert_eq!(get(r.port, "/missing.js").0, 404);
        assert_eq!(get(r.port, "/assets").0, 404);
        let (status, _, body) = http(r.port, "HEAD / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert_eq!((status, body.as_str()), (200, ""));
        assert_eq!(
            http(r.port, "POST / HTTP/1.1\r\nContent-Length: 0\r\n\r\n").0,
            405
        );
    }

    #[test]
    fn a_symlink_out_of_the_root_is_refused() {
        let r = start("symlink");
        let secret = r.root.parent().unwrap().join("secret.txt");
        std::os::unix::fs::symlink(&secret, r.root.join("link.txt")).unwrap();
        let (status, _, body) = get(r.port, "/link.txt");
        assert!(status == 403 || status == 404, "{status}");
        assert!(!body.contains("SECRET"));
    }

    #[test]
    fn rejects_foreign_origin() {
        let r = start("origin");
        let wrong_port = format!("http://127.0.0.1:{}", r.port.wrapping_add(1));
        let localhost = format!("http://localhost:{}", r.port);
        for origin in [
            Some("http://evil.example"),
            Some(wrong_port.as_str()),
            Some(localhost.as_str()),
            Some("null"),
            None,
        ] {
            match connect(r.port, origin) {
                Err(_) => {}
                Ok(mut ws) => {
                    // Even with the right key, nothing comes back.
                    let _ = ws.send(Message::text(
                        serde_json::json!({"type": "hello", "key": r.key}).to_string(),
                    ));
                    assert_eq!(kind(&next(&mut ws)), "<closed>", "{origin:?}");
                }
            }
        }
        // A path other than /ws is never upgraded.
        let mut req = format!("ws://127.0.0.1:{}/wsx", r.port)
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("Origin", own_origin(r.port).parse().unwrap());
        let stream = TcpStream::connect(("127.0.0.1", r.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert!(tungstenite::client(req, stream).is_err());
    }

    #[test]
    fn rejects_wrong_key_and_slow_hello() {
        let r = start("key");
        let origin = own_origin(r.port);
        // Wrong key: closed with the code that tells the page its link is stale.
        let mut ws = connect(r.port, Some(&origin)).unwrap();
        hello(&mut ws, &"0".repeat(64));
        let code = loop {
            match ws.read() {
                Ok(Message::Close(f)) => break f.map(|f| u16::from(f.code)),
                Ok(_) => continue,
                Err(_) => break None,
            }
        };
        assert_eq!(code, Some(KEY_REFUSED));
        // Not a hello first.
        let mut ws = connect(r.port, Some(&origin)).unwrap();
        ws.send(Message::text(r#"{"type":"load_more_chats"}"#))
            .unwrap();
        assert_eq!(kind(&next(&mut ws)), "<closed>");
        // The right key, too late.
        let mut ws = connect(r.port, Some(&origin)).unwrap();
        thread::sleep(HELLO_TIMEOUT + Duration::from_millis(200));
        let _ = ws.send(Message::text(
            serde_json::json!({"type": "hello", "key": r.key}).to_string(),
        ));
        assert_eq!(kind(&next(&mut ws)), "<closed>");
    }

    #[test]
    fn hello_gets_snapshot() {
        let r = start("hello");
        let mut ws = connect(r.port, Some(&own_origin(r.port))).unwrap();
        hello(&mut ws, &r.key);
        let snap = next(&mut ws).unwrap();
        assert_eq!(snap["type"], "snapshot");
        assert_eq!(snap["self_id"], crate::view::ME);
        assert_eq!(kind(&next(&mut ws)), "status");
        let err = next(&mut ws).unwrap();
        assert_eq!(err["type"], "error");
        assert_eq!(err["text"], "cannot start");
        // Frames reach the bridge.
        ws.send(Message::text("nope")).unwrap();
        let reply = loop {
            let v = next(&mut ws).unwrap();
            if v["type"] == "error" {
                break v;
            }
        };
        assert_eq!(reply["code"], "bad_request");
    }

    #[test]
    fn second_client_replaces_first() {
        let r = start("replace");
        let mut first = signed_in(&r);
        let mut second = signed_in(&r);
        let got = loop {
            let v = next(&mut first);
            if kind(&v) != "chat" && kind(&v) != "status" {
                break v;
            }
        };
        assert_eq!(kind(&got), "replaced");
        assert_eq!(kind(&next(&mut first)), "<closed>");
        // The second one keeps working.
        second.send(Message::text("nope")).unwrap();
        let reply = loop {
            let v = next(&mut second).unwrap();
            if v["type"] == "error" {
                break v;
            }
        };
        assert_eq!(reply["code"], "bad_request");
    }

    #[test]
    fn a_client_that_leaves_can_come_back() {
        let r = start("again");
        drop(signed_in(&r));
        let _again = signed_in(&r);
    }

    #[test]
    fn prints_one_url_line() {
        assert_eq!(url_line(47913, "ab12"), "http://127.0.0.1:47913/#k=ab12");
    }

    #[test]
    fn a_taken_port_says_so() {
        let taken = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let e = bind(port).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AddrInUse);
        assert_eq!(
            e.to_string(),
            format!("port {port} is in use (is the web app already running?)")
        );
    }
}
