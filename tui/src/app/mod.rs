use ratatui::{text::Line, widgets::ListState};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::{self, Receiver, Sender},
};

use crate::{
    aio_core::{ConnectionStatus, ConversationId},
    direct::{self, AppError, AppEvent, Direct, SendResult, Target},
    platform::{LinkState, Platform, PlatformFilter},
    view::{
        as_file_path, frecency_score, now_ms, search_form, spawn_fetch_url_thumb, FrecencyEntry,
        MsgEvent, Room, UiEvent,
    },
};

mod chats;
mod commands;
mod connectors;
pub(crate) mod events;
mod input;
mod send;
mod system;
#[cfg(test)]
mod tests;

pub use self::connectors::{ChatKey, Connectors};
use self::{commands::*, events::*, system::*};

pub const MIN_INLINE_LINES: u16 = 6;
pub const DEFAULT_INLINE_LINES: u16 = 10;

/// How long the first chat list may take before the screen says more than "Loading chats…".
const SLOW_LOAD: std::time::Duration = std::time::Duration::from_secs(20);

/// A command that acts on a chat, typed before one is open.
const NO_CHAT_OPEN: &str = "No chat is open yet: open one (^O) and type the command again";

/// The open chat's connector is not among those running (it would not start).
pub(crate) const NO_CONNECTOR: &str = "This chat's connector is not running";

/// With a chat named on the command line, how long to wait for every connector's list
/// before picking from the chats that are there.
const INITIAL_CHAT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// What /help shows in direct mode, one entry per line, most used first.
pub const DIRECT_HELP: [&str; 11] = [
    "Type a message and press Enter · ^J (or Alt+Enter) new line · a paste keeps its line breaks",
    "In a group, @name tags someone; Tab after @ and a few letters completes the name",
    "/reply TEXT · /react 👍|like|love|haha [N] · /unreact [N] · /edit TEXT · /unsend · /delete [N] (twice)",
    "/o [N] open · /s [N] save an attachment · /link [N] open a link · /copy [N] copy text",
    "N counts back from the newest message: 1 is the newest, 2 the one before",
    "/find TEXT search the loaded messages · /older earlier messages · /more older chats",
    "/mute [15m|1h|8h|1d|forever] · /unmute · /pin keeps a chat at the top · /unpin",
    "/retry resend a failed message · /reconnect · /status connection and timings",
    "Keys: ←→ chat · ^U next unread (docked) · ^O pick a chat · PgUp/PgDn scroll · ^F dock or full screen · ^C quit",
    "/lines N or /tall changes the dock height",
    "DM_NOTIFY=1 desktop notifications · DM_BELL=0 no bell · DM_READ_RECEIPTS=0 (README)",
];
pub const MAX_INLINE_LINES: u16 = 24;

/// Shown when an end-to-end encrypted chat is opened; cleared when another chat is.
/// Opening an encrypted chat whose history the connector cannot fetch: what came before this
/// app's device is only on the phone.
const E2EE_STATUS: &str = "🔒 Earlier messages are in the Messenger app.";
const TYPED_QUIT_HINT: &str = "Text is typed: ^C clears it, then ^D quits";

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Focus {
    Chats,
    Search,
    Input,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum UiExit {
    Quit,
    SwitchMode,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CommandAction {
    None,
    Quit,
    SwitchMode,
    OpenPicker,
    ResizeInline(u16),
}

pub struct App {
    pub tx: Sender<UiEvent>,
    pub rx: Receiver<UiEvent>,
    pub rooms: Vec<Room>,
    pub list_state: ListState,
    pub current_room: Option<String>,
    pub messages: HashMap<String, Vec<MsgEvent>>,
    pub member_names: HashMap<String, String>,
    pub thumbs: HashMap<String, Vec<Line<'static>>>,
    pub thumb_pending: HashSet<String>,
    /// Chats kept at the top of the list (direct mode), and where they are saved.
    pub pinned: HashSet<String>,
    pub pins_path: Option<std::path::PathBuf>,
    pub unread: HashMap<String, usize>,
    pub frecency: HashMap<String, FrecencyEntry>,
    pub show_sidebar: bool,
    pub initial_chat: Option<String>,
    /// A connector has sent its chat list at least once.
    pub chats_listed: bool,
    /// The first chat was opened (the one named on the command line, or the newest).
    first_opened: bool,
    /// Connectors that reported a lost connection they are still retrying.
    reconnecting: HashSet<Platform>,
    /// When this app started, to tell a slow first load from a stuck one.
    started: std::time::Instant,
    /// The connection text last put in the status line, and whose: while it is still shown,
    /// that connector's footer note would say the same thing twice.
    link_status: Option<(Platform, String)>,
    /// When the first chats arrived: the wait for a chat named on the command line starts here.
    first_list_at: Option<std::time::Instant>,
    pub focus: Focus,
    pub filter: String,
    pub platform_filter: PlatformFilter,
    /// Each connector's link to its platform, for the footer dots and `/status`.
    pub links: Vec<(Platform, LinkState)>,
    pub inline_lines: u16,
    pub input: String,
    pub cursor_byte: usize,
    /// Unsent text of the chats you switched away from, put back when you return.
    pub drafts: HashMap<String, String>,
    pub scroll_from_bottom: u16,
    /// A message reached the open chat while you were scrolled up reading older ones.
    new_below: bool,
    pub status: String,
    /// The /help text, shown in place of the messages until the next Enter.
    pub help: Option<Vec<String>>,
    /// One connector process per platform.
    pub connectors: Connectors,
    /// Connectors that would not start, and why.
    pub start_errors: Vec<(Platform, String)>,
    /// Largest useful `scroll_from_bottom` for the chat as last drawn.
    pub max_scroll: std::cell::Cell<u16>,
    /// The terminal has focus (from focus events; true when the terminal sends none).
    pub focused: bool,
    bell: bool,
    /// A first `/unsend`: which message, in which chat, until when a second one confirms.
    unsend_armed: Option<(String, crate::aio_core::MessageId, std::time::Instant)>,
    delete_armed: Option<(String, crate::aio_core::MessageId, std::time::Instant)>,
    /// Text for the terminal's clipboard (OSC 52), written with the next frame.
    clipboard: Option<String>,
    /// A desktop notification owed to the terminal (`DM_NOTIFY=1`): the chat's name only.
    notification: Option<String>,
}

impl App {
    pub fn new(
        zen: bool,
        initial_chat: Option<String>,
        platform_filter: PlatformFilter,
        inline_lines: u16,
        connectors: Connectors,
        start_errors: Vec<(Platform, String)>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let pins_path = direct::pins_path();
        let pinned = pins_path
            .as_deref()
            .map(direct::load_pins)
            .unwrap_or_default();
        Self {
            tx,
            rx,
            rooms: Vec::new(),
            list_state: ListState::default(),
            current_room: None,
            messages: HashMap::new(),
            member_names: HashMap::new(),
            thumbs: HashMap::new(),
            thumb_pending: HashSet::new(),
            pinned,
            pins_path,
            unread: HashMap::new(),
            frecency: HashMap::new(),
            show_sidebar: !zen,
            initial_chat,
            chats_listed: false,
            first_opened: false,
            reconnecting: HashSet::new(),
            started: std::time::Instant::now(),
            first_list_at: None,
            link_status: None,
            focus: if zen { Focus::Input } else { Focus::Chats },
            filter: String::new(),
            platform_filter,
            links: connectors
                .list
                .iter()
                .map(|(p, d)| {
                    let state = if d.running() {
                        LinkState::Checking
                    } else {
                        LinkState::Offline
                    };
                    (*p, state)
                })
                .collect(),
            inline_lines: inline_lines.clamp(MIN_INLINE_LINES, MAX_INLINE_LINES),
            input: String::new(),
            cursor_byte: 0,
            drafts: HashMap::new(),
            scroll_from_bottom: 0,
            new_below: false,
            status: match start_errors.first() {
                Some((p, e)) => format!("{} did not start: {e}", p.label()),
                None => format!("Connecting to {}…", platform_names(&connectors.platforms())),
            },
            help: None,
            connectors,
            start_errors,
            max_scroll: std::cell::Cell::new(u16::MAX),
            focused: true,
            bell: false,
            unsend_armed: None,
            delete_armed: None,
            clipboard: None,
            notification: None,
        }
    }

    /// What the message area says when the open chat shows no message: still loading, or
    /// really empty.
    pub fn empty_chat_text(&self, rid: &str) -> &'static str {
        if self
            .connectors
            .route_ref(rid)
            .is_some_and(|(d, id)| d.history_on_its_way(&id))
        {
            "Loading messages…"
        } else {
            "No messages"
        }
    }

    /// What the message area says when no chat is shown.
    pub fn no_chat_text(&self) -> &'static str {
        if !self.rooms.is_empty() {
            "No chat matches the search"
        } else if self.chats_listed {
            "No chats yet: a chat started in the app shows up here"
        } else if self.started.elapsed() >= SLOW_LOAD {
            "Still loading chats after 20 s: /status says why; doctor checks sign-in"
        } else {
            "Loading chats…"
        }
    }

    pub fn selected_room(&self) -> Option<&Room> {
        let vis = self.visible_indices();
        self.list_state
            .selected()
            .and_then(|i| vis.get(i))
            .and_then(|&ri| self.rooms.get(ri))
    }

    /// `p`'s link state; a platform without a connector is offline.
    pub fn link(&self, p: Platform) -> LinkState {
        self.links
            .iter()
            .find(|(q, _)| *q == p)
            .map_or(LinkState::Offline, |(_, l)| l.clone())
    }

    pub fn set_link(&mut self, p: Platform, state: LinkState) {
        match self.links.iter_mut().find(|(q, _)| *q == p) {
            Some((_, l)) => *l = state,
            None => self.links.push((p, state)),
        }
    }

    /// A lasting note while a connector is not connected, kept in the footer after other
    /// status text replaces the one that said so (the dot alone is only a color).
    pub fn link_note(&self) -> Option<String> {
        // Not for a connector whose own connection text is the status line.
        let shown = |p: &Platform| {
            self.link_status
                .as_ref()
                .is_some_and(|(q, t)| q == p && *t == self.status)
        };
        self.links
            .iter()
            .filter(|(p, _)| !shown(p))
            .find_map(|(p, l)| match l {
                LinkState::Offline => Some(format!("{} not connected: /reconnect", p.label())),
                LinkState::Checking if self.reconnecting.contains(p) => {
                    Some(format!("{} reconnecting…", p.label()))
                }
                _ => None,
            })
    }

    /// Why nothing can be typed into the chat on screen, shown where the input would be so a
    /// narrow terminal does not cut it off like a status line.
    pub fn read_only_reason(&self) -> Option<String> {
        let room = self.selected_room()?;
        let p = room.source;
        if matches!(self.link(p), LinkState::LoggedOut(_)) {
            return Some(match p {
                Platform::Messenger => {
                    "signed out: quit, then ./discreet-messenger login --replace".into()
                }
                _ => format!(
                    "signed out of {}: quit, then ./discreet-messenger login {} --replace",
                    p.label(),
                    p.name()
                ),
            });
        }
        let (d, id) = self.connectors.route_ref(&room.id)?;
        let read_only = d
            .store
            .conversation(&id)
            .is_some_and(|c| !c.capabilities.send_text);
        read_only.then(|| match &d.notice {
            Some(n) => format!("🔒 {n}"),
            None => format!("🔒 read-only here: reply in the {} app", p.label()),
        })
    }

    /// Platforms whose chats can be on the list: those with a connector.
    pub fn platforms(&self) -> Vec<Platform> {
        self.connectors.platforms()
    }

    /// Whether chats from more than one platform can be on the list (badges, filter).
    pub fn multi_platform(&self) -> bool {
        self.platforms().len() > 1
    }

    /// Whether a message came in below while you read older ones, shown until you are back
    /// at the newest.
    pub fn new_below(&self) -> bool {
        self.new_below && self.scroll_from_bottom > 0
    }

    /// "Lan is typing…" for the chat on screen, while someone is.
    pub fn typing_text(&self) -> Option<String> {
        let (d, id) = self.connectors.route_ref(self.current_room.as_deref()?)?;
        direct::typing_note(&d.store.typing(&id, std::time::Instant::now()))
    }

    /// A desktop notification owed to the terminal; clears it.
    pub fn take_notification(&mut self) -> Option<String> {
        self.notification.take()
    }

    /// Text owed to the terminal clipboard; clears it.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard.take()
    }

    /// Whether a terminal bell is owed; clears it.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell)
    }
}

/// "Messenger", "Messenger and Discord".
pub(super) fn platform_names(ps: &[Platform]) -> String {
    let names: Vec<&str> = ps.iter().map(|p| p.label()).collect();
    match names.split_last() {
        None => "no platform".into(),
        Some((last, [])) => (*last).into(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}
