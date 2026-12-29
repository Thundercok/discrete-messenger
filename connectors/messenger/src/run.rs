//! `run`: the connector process. One gateway socket per connection, kept open; on loss it
//! reconnects with backoff; on de-authorisation it reports `auth_expired` and stops trying.
//!
//! stdout carries protocol lines only. stderr carries short diagnostics: states, timings,
//! counts and error kinds, never cookies, page config or message text.

use std::path::Path;
use std::time::{Duration, Instant};

use messenger_client::cookies::Jar;
use messenger_client::gateway::{Gateway, GatewayError, Socket};
use messenger_client::ls;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender, error::TryRecvError};

use crate::e2ee::auth::E2eeAuth;
use crate::e2ee::bridge::{Bridge, BridgeOut};
use crate::e2ee::link::{self, LinkConfig, LinkHandle};
use crate::e2ee::msgstore::MsgStore;
use crate::e2ee::register::StorePaths;
use crate::e2ee::{self, E2eeCmd, E2eeEvent};
use crate::engine::{Engine, Output, Route, route};
use crate::map;
use crate::session::{self, Session};
use crate::web::{PageState, Web};
use crate::wire::{self, WireCommand, WireEvent, WireStatus};

const MAX_COMMAND_LINE: usize = 1024 * 1024;
/// How long the loop waits on the socket before looking at commands again.
const POLL: Duration = Duration::from_millis(25);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// A connection that ends sooner than this counts as a failed attempt, so a socket that
/// keeps dropping right after connecting backs off instead of reconnecting every second.
const STABLE_AFTER: Duration = Duration::from_secs(30);

/// The attempt number after a connection that was up for `lasted`.
pub fn attempt_after_loss(previous: u32, lasted: Duration) -> u32 {
    if lasted >= STABLE_AFTER {
        1
    } else {
        previous.saturating_add(1).max(1)
    }
}

/// How long to wait before attempt `attempt`: 1, 2, 4 … 60 s.
pub fn backoff_for(attempt: u32) -> Duration {
    let secs = 1u64 << attempt.saturating_sub(1).min(6);
    Duration::from_secs(secs).min(BACKOFF_MAX)
}

macro_rules! diag {
    ($($arg:tt)*) => { eprintln!("dm-messenger-connector: {}", one_line(&format!($($arg)*))) };
}

/// A log line as `doctor` and the TUI show it: errors can quote what a server sent, and a
/// control character (ESC, a line break) would act on the terminal or forge another line.
pub(crate) fn one_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn wall_us() -> i64 {
    chrono::Utc::now().timestamp_micros()
}

enum Exit {
    Shutdown,
    AuthExpired,
    Lost(String),
}

enum ConnectError {
    /// The session cannot be used without the user: signed out or a checkpoint.
    NeedsUser(WireStatus, String),
    Transient(String),
}

struct Io {
    out: UnboundedSender<WireEvent>,
    cmds: UnboundedReceiver<WireCommand>,
}

impl Io {
    fn emit(&self, e: WireEvent) {
        let _ = self.out.send(e);
    }
    fn emit_all(&self, out: Output) -> Vec<crate::engine::Task> {
        for e in out.events {
            self.emit(e);
        }
        out.tasks
    }
    fn status(&self, status: WireStatus, attempt: u32, detail: Option<String>) {
        self.emit(WireEvent::Status {
            status,
            attempt,
            detail,
        });
    }
}

/// How long a page load for a fresh encrypted-chat key may take, and the wait before retrying.
const AUTH_TIMEOUT: Duration = Duration::from_secs(30);
const AUTH_RETRY: Duration = Duration::from_secs(60);

/// What starting the encrypted link needs; absent when there is no session.
struct LinkStart {
    session_path: std::path::PathBuf,
    account: String,
    web: Web,
    /// The session's cookies as of the last connect, for reloading the page.
    jar: Jar,
}

/// The encrypted link beside the LightSpeed socket, and what turns its events into wire events.
struct Encrypted {
    link: Option<LinkHandle>,
    bridge: Bridge,
    /// The status detail: `None` while the link is up, else why encrypted chats are off.
    note: Option<&'static str>,
    start: Option<LinkStart>,
}

impl Encrypted {
    fn new(session: &Session, web: &Web) -> Self {
        let store = match e2ee::data_dir() {
            Some(d) => MsgStore::open(&d.join("e2ee-messages"), &session.account),
            None => MsgStore::disabled(),
        };
        Self {
            link: None,
            bridge: Bridge::new(session.account.clone(), store),
            note: Some(e2ee::CONNECTING),
            start: Some(LinkStart {
                session_path: session.path.clone(),
                account: session.account.clone(),
                web: web.clone(),
                jar: session.jar.clone(),
            }),
        }
    }

    /// No session: nothing to start.
    fn off() -> Self {
        Self {
            link: None,
            bridge: Bridge::new(String::new(), MsgStore::disabled()),
            note: None,
            start: None,
        }
    }

    /// The page of a fresh connect: starts the link the first time, then hands it the new key.
    fn on_page(&mut self, jar: &Jar, auth: Option<E2eeAuth>) {
        let Some(start) = &mut self.start else {
            return;
        };
        start.jar = jar.clone();
        match (&self.link, auth) {
            (Some(link), Some(auth)) => {
                let _ = link.cmds.send(E2eeCmd::Auth(auth));
            }
            (None, Some(auth)) => {
                self.link = Some(link::spawn(LinkConfig {
                    paths: StorePaths::for_session(&start.session_path, &start.account),
                    account: start.account.clone(),
                    auth,
                }));
            }
            (Some(_), None) => {}
            (None, None) => self.note = Some(e2ee::NO_AUTH),
        }
    }

    fn emit(&self, out: BridgeOut, io: &Io) {
        for e in out.events {
            io.emit(e);
        }
        if let Some(link) = &self.link {
            for c in out.link {
                let _ = link.cmds.send(c);
            }
        }
    }

    /// The link's task is gone: encrypted chats stay off until a restart.
    fn died(&mut self) {
        diag!("the encrypted link stopped");
        self.link = None;
        self.note = Some(e2ee::STOPPED);
    }

    /// A link event without waiting.
    fn try_event(&mut self) -> Option<E2eeEvent> {
        let link = self.link.as_mut()?;
        match link.events.try_recv() {
            Ok(ev) => Some(ev),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.died();
                None
            }
        }
    }

    /// The next link event; never resolves while there is no link.
    async fn event(&mut self) -> Option<E2eeEvent> {
        match &mut self.link {
            Some(link) => link.events.recv().await,
            None => std::future::pending().await,
        }
    }

    /// When the bridge next needs a tick (a disappearing message), or far away.
    fn deadline(&self) -> tokio::time::Instant {
        match self.bridge.next_deadline() {
            Some(d) => tokio::time::Instant::from_std(d),
            None => tokio::time::Instant::now() + Duration::from_secs(3600),
        }
    }

    fn tick(&mut self, io: &Io) {
        let out = self.bridge.tick(Instant::now(), wall_us() / 1000);
        self.emit(out, io);
    }

    /// `up`: LightSpeed is connected, so a new note goes out as a `connected` status now;
    /// otherwise the next `connected` status carries it.
    fn handle(&mut self, ev: Option<E2eeEvent>, engine: &mut Engine, io: &Io, up: bool) {
        match ev {
            None => self.died(),
            Some(E2eeEvent::Note(note)) => {
                self.note = note;
                let out = self.bridge.on_note(note, &mut engine.dir);
                self.emit(out, io);
                if up {
                    io.status(WireStatus::Connected, 0, note.map(Into::into));
                }
            }
            Some(E2eeEvent::Sent { local, id, ts_ms }) => {
                let out = self.bridge.on_sent(local, id, ts_ms, &mut engine.dir);
                self.emit(out, io);
            }
            Some(E2eeEvent::SendFailed { local, error }) => {
                let out = self.bridge.on_send_failed(local, error);
                self.emit(out, io);
            }
            Some(E2eeEvent::Devices { user, count }) => {
                let out = self.bridge.on_devices(user, count, &mut engine.dir);
                self.emit(out, io);
            }
            Some(E2eeEvent::Inbound(inbound)) => {
                let out = self.bridge.on_inbound(
                    *inbound,
                    &mut engine.dir,
                    Instant::now(),
                    wall_us() / 1000,
                );
                self.emit(out, io);
            }
            Some(E2eeEvent::NeedAuth) => self.refresh(),
        }
    }

    /// Loads the page again for a fresh key and hands it to the link, retrying until that
    /// works or the link is gone. Cookies this page load rotates are not saved here (it runs
    /// beside the connection and holds a copy of the jar); the next reconnect's load saves them.
    fn refresh(&self) {
        let (Some(link), Some(start)) = (&self.link, &self.start) else {
            return;
        };
        let tx = link.cmds.clone();
        let web = start.web.clone();
        let mut jar = start.jar.clone();
        tokio::spawn(async move {
            loop {
                match tokio::time::timeout(AUTH_TIMEOUT, web.home(&mut jar)).await {
                    Ok(Ok(crate::web::Home {
                        e2ee: Some(auth), ..
                    })) => {
                        let _ = tx.send(E2eeCmd::Auth(auth));
                        return;
                    }
                    Ok(Ok(_)) => diag!("the page carried no encrypted-chat key"),
                    Ok(Err(e)) => diag!("{e}"),
                    Err(_) => diag!("the page did not load in {} s", AUTH_TIMEOUT.as_secs()),
                }
                if tx.is_closed() {
                    return;
                }
                tokio::time::sleep(AUTH_RETRY).await;
            }
        });
    }

    fn shutdown(&self) {
        if let Some(link) = &self.link {
            let _ = link.cmds.send(E2eeCmd::Shutdown);
        }
    }
}

/// A command from AIO: encrypted chats go to the bridge, the rest to the engine.
fn command(
    cmd: WireCommand,
    engine: &mut Engine,
    enc: &mut Encrypted,
    io: &Io,
) -> Vec<crate::engine::Task> {
    match route(&cmd, &engine.dir) {
        Route::E2ee => {
            let out = enc
                .bridge
                .on_command(cmd, &engine.dir, enc.note, Instant::now(), wall_us());
            enc.emit(out, io);
            Vec::new()
        }
        Route::LightSpeed => io.emit_all(engine.on_command(cmd, Instant::now(), wall_us())),
    }
}

pub async fn run(path: &Path) -> i32 {
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<WireEvent>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(e) = out_rx.recv().await {
            let mut line = wire::encode(&e);
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                // The host is gone.
                std::process::exit(0);
            }
        }
    });
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<WireCommand>();
    tokio::spawn(read_commands(cmd_tx));
    let mut io = Io {
        out: out_tx,
        cmds: cmd_rx,
    };

    let code = match session::load(path) {
        // `_lock` is held until the arm ends, that is for the whole run.
        Ok(s) => match session::lock(path) {
            Ok(_lock) => supervise(s, &mut io).await,
            Err(e) => {
                diag!("{e}");
                io.emit(signed_out_hello());
                io.status(WireStatus::Failed, 0, Some(e.to_string()));
                3
            }
        },
        Err(e) => {
            diag!("{e}");
            io.emit(signed_out_hello());
            io.status(
                WireStatus::AuthExpired,
                0,
                Some(format!("{e}. Sign in with: ./discreet-messenger login")),
            );
            idle(
                &mut io,
                &mut Engine::new(String::new()),
                &mut Encrypted::off(),
            )
            .await;
            2
        }
    };
    drop(io);
    let _ = writer.await;
    code
}

/// The greeting when no session is in use: the host expects one before any status.
fn signed_out_hello() -> WireEvent {
    WireEvent::Hello {
        platform: "messenger".into(),
        account: "signed-out".into(),
        display_name: None,
        commands: wire::command_list(),
    }
}

async fn read_commands(tx: UnboundedSender<WireCommand>) {
    let mut stdin = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut too_long = false;
        loop {
            let buf = match stdin.fill_buf().await {
                Ok(b) => b,
                Err(_) => return drop(tx.send(WireCommand::Shutdown)),
            };
            if buf.is_empty() {
                // EOF: the host closed our stdin.
                return drop(tx.send(WireCommand::Shutdown));
            }
            let (chunk, done) = match buf.iter().position(|&b| b == b'\n') {
                Some(i) => (&buf[..i], i + 1),
                None => (buf, buf.len()),
            };
            if line.len() + chunk.len() > MAX_COMMAND_LINE {
                too_long = true;
            } else {
                line.extend_from_slice(chunk);
            }
            let ended = done <= buf.len() && buf.get(done - 1) == Some(&b'\n');
            stdin.consume(done);
            if ended {
                break;
            }
        }
        if too_long {
            diag!("dropped a command line over {MAX_COMMAND_LINE} bytes");
            continue;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            diag!("dropped a command line that is not UTF-8");
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        match wire::decode(text) {
            Ok(cmd) => {
                if tx.send(cmd).is_err() {
                    return;
                }
            }
            Err(e) => diag!("{e}"),
        }
    }
}

async fn supervise(mut session: Session, io: &mut Io) -> i32 {
    io.emit(WireEvent::Hello {
        platform: "messenger".into(),
        account: session.account.clone(),
        display_name: None,
        commands: wire::command_list(),
    });
    let web = match Web::new() {
        Ok(w) => w,
        Err(e) => {
            io.status(WireStatus::Failed, 0, Some(e.to_string()));
            return 1;
        }
    };
    let mut engine = Engine::new(session.account.clone());
    let mut enc = Encrypted::new(&session, &web);
    let code = keep_connected(&mut session, io, &web, &mut engine, &mut enc).await;
    enc.shutdown();
    code
}

async fn keep_connected(
    session: &mut Session,
    io: &mut Io,
    web: &Web,
    engine: &mut Engine,
    enc: &mut Encrypted,
) -> i32 {
    let mut attempt: u32 = 0;
    loop {
        if attempt == 0 {
            io.status(WireStatus::Connecting, 0, None);
        } else {
            io.status(WireStatus::Reconnecting, attempt, None);
        }
        let started = Instant::now();
        match connect(web, session, engine).await {
            Ok((mut socket, auth)) => {
                enc.on_page(&session.jar, auth);
                io.emit(engine.conversations());
                io.status(WireStatus::Connected, 0, enc.note.map(Into::into));
                diag!(
                    "connected in {} ms with {} conversations",
                    started.elapsed().as_millis(),
                    engine.dir.threads.len()
                );
                let up_since = Instant::now();
                let tasks = io.emit_all(engine.on_connected(Instant::now(), wall_us() / 1000));
                let exit = match send_tasks(&mut socket, tasks).await {
                    Ok(()) => drive(&mut socket, engine, io, enc).await,
                    Err(e) => exit_for(e),
                };
                io.emit_all(engine.on_disconnected());
                match exit {
                    Exit::Shutdown => {
                        socket.close().await;
                        io.status(WireStatus::Disconnected, 0, None);
                        return 0;
                    }
                    Exit::AuthExpired => {
                        io.status(
                            WireStatus::AuthExpired,
                            0,
                            Some(
                                "Messenger signed this session out. Sign in again with: \
                                 ./discreet-messenger login --replace"
                                    .into(),
                            ),
                        );
                        idle(io, engine, enc).await;
                        return 3;
                    }
                    Exit::Lost(why) => {
                        let lasted = up_since.elapsed();
                        diag!("connection lost after {} s: {why}", lasted.as_secs());
                        attempt = attempt_after_loss(attempt, lasted);
                    }
                }
            }
            Err(ConnectError::NeedsUser(status, detail)) => {
                diag!("{detail}");
                io.status(status, 0, Some(detail));
                idle(io, engine, enc).await;
                return 3;
            }
            Err(ConnectError::Transient(why)) => {
                diag!(
                    "connect failed after {} ms: {why}",
                    started.elapsed().as_millis()
                );
                attempt = attempt.saturating_add(1);
                io.status(WireStatus::Reconnecting, attempt, Some(why));
            }
        }
        if backoff(io, engine, enc, attempt).await {
            io.status(WireStatus::Disconnected, 0, None);
            return 0;
        }
    }
}

/// Opens a connection, then saves whatever cookies Meta rotated on the way (page, snapshots
/// and gateway alike), also when the attempt failed for a transient reason: the rotated
/// ones may be the only valid ones now. Not after a sign-out, which may only have deleted.
async fn connect(
    web: &Web,
    session: &mut Session,
    engine: &mut Engine,
) -> Result<(Socket, Option<E2eeAuth>), ConnectError> {
    let before = session.jar.to_json();
    let result = open(web, session, engine).await;
    if !matches!(result, Err(ConnectError::NeedsUser(..))) && session.jar.to_json() != before {
        match session::save_rotation(session) {
            Ok(()) => diag!("saved rotated cookies"),
            Err(e) => diag!("rotated cookies not saved: {e}"),
        }
    }
    result
}

async fn open(
    web: &Web,
    session: &mut Session,
    engine: &mut Engine,
) -> Result<(Socket, Option<E2eeAuth>), ConnectError> {
    let t = Instant::now();
    let crate::web::Home {
        state,
        config,
        e2ee: auth,
    } = web
        .home(&mut session.jar)
        .await
        .map_err(|e| ConnectError::Transient(e.to_string()))?;
    let page_ms = t.elapsed().as_millis();
    match state {
        PageState::LoginRequired => {
            return Err(ConnectError::NeedsUser(
                WireStatus::AuthExpired,
                "Messenger shows the sign-in page: the saved session expired. Sign in again \
                 with: ./discreet-messenger login --replace"
                    .into(),
            ));
        }
        PageState::Checkpoint => {
            return Err(ConnectError::NeedsUser(
                WireStatus::Failed,
                "Messenger wants a security check confirmed. Open messenger.com in your \
                 browser, complete it there, then restart discreet-messenger."
                    .into(),
            ));
        }
        PageState::Blocked => {
            return Err(ConnectError::Transient(
                "Messenger refused the request; waiting before retrying".into(),
            ));
        }
        PageState::Active | PageState::Unknown => {}
    }
    let config = config.ok_or_else(|| {
        ConnectError::Transient("the Messenger page did not carry its client config".into())
    })?;

    let t = Instant::now();
    let mut cursors = Vec::new();
    for preloader in &config.preloaders {
        let Ok(group) = u8::try_from(preloader.database) else {
            continue;
        };
        if group != map::INBOX && group != map::ENCRYPTED {
            continue;
        }
        let steps = web
            .snapshot(&mut session.jar, &config, preloader)
            .await
            .map_err(|e| ConnectError::Transient(e.to_string()))?;
        engine.snapshot(&steps, group);
        match ls::sync_cursor(&steps) {
            Some(c) => cursors.push(c),
            None => diag!("snapshot of database {group} had no sync cursor"),
        }
    }
    let snapshot_ms = t.elapsed().as_millis();
    diag!("{}", engine.dir.summary());
    if !cursors.iter().any(|c| c.database == u32::from(map::INBOX)) {
        return Err(ConnectError::Transient(
            "no sync cursor for the inbox".into(),
        ));
    }

    let t = Instant::now();
    let mut socket = Socket::connect(&config, &mut session.jar)
        .await
        .map_err(|e| match e {
            GatewayError::Deauth => ConnectError::NeedsUser(
                WireStatus::AuthExpired,
                "Messenger signed this session out. Sign in again with: \
                 ./discreet-messenger login --replace"
                    .into(),
            ),
            e => ConnectError::Transient(describe(&e)),
        })?;
    for c in &cursors {
        socket
            .open_sync(c.database, &c.next)
            .await
            .map_err(|e| ConnectError::Transient(describe(&e)))?;
    }
    diag!(
        "page {page_ms} ms, snapshots {snapshot_ms} ms, gateway {} ms, sync streams {}",
        t.elapsed().as_millis(),
        cursors.len()
    );
    Ok((socket, auth))
}

fn describe(e: &GatewayError) -> String {
    let s = e.to_string();
    s.chars().take(200).collect()
}

fn exit_for(e: GatewayError) -> Exit {
    match e {
        GatewayError::Deauth => Exit::AuthExpired,
        e => Exit::Lost(describe(&e)),
    }
}

async fn send_tasks(
    socket: &mut Socket,
    tasks: Vec<crate::engine::Task>,
) -> Result<(), GatewayError> {
    for t in tasks {
        socket.send_task(t.label, &t.queue, t.payload).await?;
    }
    Ok(())
}

async fn drive(socket: &mut Socket, engine: &mut Engine, io: &mut Io, enc: &mut Encrypted) -> Exit {
    loop {
        while let Some(ev) = enc.try_event() {
            enc.handle(Some(ev), engine, io, true);
        }
        enc.tick(io);
        loop {
            let cmd = match io.cmds.try_recv() {
                Ok(WireCommand::Shutdown) | Err(TryRecvError::Disconnected) => {
                    return Exit::Shutdown;
                }
                Ok(cmd) => cmd,
                Err(TryRecvError::Empty) => break,
            };
            let tasks = command(cmd, engine, enc, io);
            if let Err(e) = send_tasks(socket, tasks).await {
                return exit_for(e);
            }
        }
        let now = Instant::now();
        let deadline = engine
            .next_deadline()
            .map_or(now + POLL, |d| d.min(now + POLL));
        let out = match socket
            .next_event(tokio::time::Instant::from_std(deadline))
            .await
        {
            Ok(Some(event)) => engine.on_event(event, Instant::now(), wall_us() / 1000),
            Ok(None) => engine.tick(Instant::now(), wall_us() / 1000),
            Err(e) => return exit_for(e),
        };
        let tasks = io.emit_all(out);
        if let Err(e) = send_tasks(socket, tasks).await {
            return exit_for(e);
        }
    }
}

/// Waits before the next attempt while still answering AIO. True on shutdown.
async fn backoff(io: &mut Io, engine: &mut Engine, enc: &mut Encrypted, attempt: u32) -> bool {
    let wait = backoff_for(attempt);
    let until = tokio::time::Instant::now() + wait;
    loop {
        let tick = enc.deadline();
        tokio::select! {
            () = tokio::time::sleep_until(until) => return false,
            () = tokio::time::sleep_until(tick) => enc.tick(io),
            ev = enc.event() => enc.handle(ev, engine, io, false),
            cmd = io.cmds.recv() => match cmd {
                None | Some(WireCommand::Shutdown) => return true,
                Some(cmd) => {
                    command(cmd, engine, enc, io);
                }
            }
        }
    }
}

/// Signed out or stopped: answer from what is known until AIO shuts the connector down.
async fn idle(io: &mut Io, engine: &mut Engine, enc: &mut Encrypted) {
    io.emit_all(engine.close());
    loop {
        let tick = enc.deadline();
        tokio::select! {
            () = tokio::time::sleep_until(tick) => enc.tick(io),
            ev = enc.event() => enc.handle(ev, engine, io, false),
            cmd = io.cmds.recv() => match cmd {
                None | Some(WireCommand::Shutdown) => return,
                Some(cmd) => {
                    command(cmd, engine, enc, io);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_lines_stay_one_line_without_escapes() {
        assert_eq!(
            one_line("closed: \u{1b}]2;x\u{7}\nforged line"),
            "closed: ?]2;x??forged line"
        );
        assert_eq!(one_line("chào 👋"), "chào 👋");
    }

    #[test]
    fn a_connection_that_keeps_dropping_backs_off() {
        // Up for a minute: the next attempt starts again at 1 s.
        assert_eq!(attempt_after_loss(5, Duration::from_secs(60)), 1);
        // Dropped right after connecting, again and again: the wait grows.
        let mut a = 0;
        for _ in 0..4 {
            a = attempt_after_loss(a, Duration::from_secs(2));
        }
        assert_eq!(a, 4);
        assert_eq!(backoff_for(a), Duration::from_secs(8));
        assert_eq!(backoff_for(1), Duration::from_secs(1));
        assert_eq!(backoff_for(40), BACKOFF_MAX);
    }
}
