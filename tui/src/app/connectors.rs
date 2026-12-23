//! Several connectors in one App: which one owns a chat, and how a chat is named.
//!
//! Each connector numbers its own chats, so two platforms can both have a chat "1". The App
//! names a chat by its platform and id together (`discord:1`): room ids, unread counts,
//! drafts, pins and armed unsends all use that name.

use super::*;
use std::time::Instant;

/// A chat as the App names it: the platform whose connector owns it, and that connector's id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChatKey {
    pub platform: Platform,
    pub id: ConversationId,
}

impl ChatKey {
    pub fn new(platform: Platform, id: ConversationId) -> Self {
        Self { platform, id }
    }

    /// `"{platform}:{id}"`, the App's room id.
    pub fn to_room_id(&self) -> String {
        format!("{}:{}", self.platform.name(), self.id.0)
    }

    /// Splits at the first `:`; the id itself may hold more. An unknown platform is `None`.
    pub fn parse(room_id: &str) -> Option<ChatKey> {
        let (platform, id) = room_id.split_once(':')?;
        Some(Self::new(
            Platform::from_name(platform)?,
            ConversationId(id.into()),
        ))
    }
}

/// The connectors that started, one per platform, in the order they were named.
pub struct Connectors {
    pub list: Vec<(Platform, Direct)>,
}

impl Connectors {
    pub fn get(&self, p: Platform) -> Option<&Direct> {
        self.list.iter().find(|(q, _)| *q == p).map(|(_, d)| d)
    }

    pub fn get_mut(&mut self, p: Platform) -> Option<&mut Direct> {
        self.list.iter_mut().find(|(q, _)| *q == p).map(|(_, d)| d)
    }

    /// The connector that owns `room_id`, and the chat's id in that connector.
    pub fn route(&mut self, room_id: &str) -> Option<(&mut Direct, ConversationId)> {
        let key = ChatKey::parse(room_id)?;
        Some((self.get_mut(key.platform)?, key.id))
    }

    /// As `route`, read only.
    pub fn route_ref(&self, room_id: &str) -> Option<(&Direct, ConversationId)> {
        let key = ChatKey::parse(room_id)?;
        Some((self.get(key.platform)?, key.id))
    }

    /// What every connector sent since the last call, each event with its platform.
    pub fn poll(&mut self) -> Vec<(Platform, Instant, AppEvent)> {
        self.list
            .iter_mut()
            .flat_map(|(p, d)| {
                let p = *p;
                d.poll().into_iter().map(move |(at, ev)| (p, at, ev))
            })
            .collect()
    }

    pub fn platforms(&self) -> Vec<Platform> {
        self.list.iter().map(|(p, _)| *p).collect()
    }

    /// Every connector has sent its chat list once, or has stopped.
    pub fn all_listed(&self) -> bool {
        self.list.iter().all(|(_, d)| d.listed() || !d.running())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector::ConnectorHost;
    use std::path::{Path, PathBuf};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    const CAPS: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":false}"#;

    fn temp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("dm-conn-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    /// A fake connector for `platform` that lists one chat, id "1", titled "Lan", last
    /// active at `last_ms`, and writes every command it reads to `log`. With `stop`, it
    /// says hello and exits.
    fn fake(platform: Platform, last_ms: i64, log: &Path, stop: bool) -> Direct {
        let name = platform.name();
        let body = if stop {
            "exit 0".to_string()
        } else {
            format!(
                r#"echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","is_group":false,"last_activity_ms":{last_ms},"capabilities":{CAPS}}}]}}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{log}'
  case "$line" in
*'"cmd":"load_history"'*) echo '{{"v":1,"event":"history","conversation":"1","reached_start":true,"messages":[]}}' ;;
*'"cmd":"shutdown"'*) exit 0 ;;
  esac
done"#,
                log = log.display()
            )
        };
        let script = format!(
            "echo '{{\"v\":1,\"event\":\"hello\",\"platform\":\"{name}\",\"account\":\"a-{name}\"}}'\n{body}\n"
        );
        let (tx, rx) = mpsc::channel();
        let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
        Direct::with(Some(host), rx)
    }

    fn app_with(list: Vec<(Platform, Direct)>, initial: Option<&str>) -> App {
        let mut app = App::new(
            true,
            initial.map(String::from),
            PlatformFilter::All,
            DEFAULT_INLINE_LINES,
            Connectors { list },
            Vec::new(),
        );
        app.focused = true;
        app
    }

    fn wait_for(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done(app) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            app.handle_events();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn sends(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains(r#""cmd":"send""#))
            .map(String::from)
            .collect()
    }

    fn two(tag: &str) -> (App, PathBuf, PathBuf) {
        let (ml, dl) = (temp(&format!("{tag}-m")), temp(&format!("{tag}-d")));
        let app = app_with(
            vec![
                (
                    Platform::Messenger,
                    fake(Platform::Messenger, 10, &ml, false),
                ),
                (Platform::Discord, fake(Platform::Discord, 20, &dl, false)),
            ],
            None,
        );
        (app, ml, dl)
    }

    #[test]
    fn chat_key_round_trips() {
        let k = ChatKey::parse("discord:12:3").unwrap();
        assert_eq!(k.platform, Platform::Discord);
        assert_eq!(k.id, ConversationId("12:3".into()));
        assert_eq!(k.to_room_id(), "discord:12:3");
        assert_eq!(ChatKey::parse("zalo:1"), None);
        assert_eq!(ChatKey::parse("123"), None);
    }

    #[test]
    fn legacy_bare_pins_read_as_messenger() {
        let p = temp("pins");
        std::fs::write(&p, r#"["123","discord:9"]"#).unwrap();
        let pins = direct::load_pins(&p);
        assert!(pins.contains("messenger:123"), "{pins:?}");
        assert!(pins.contains("discord:9"), "{pins:?}");
        direct::save_pins(&p, &pins).unwrap();
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            r#"["discord:9","messenger:123"]"#
        );
        let _ = std::fs::remove_file(&p);
    }

    #[cfg(unix)]
    #[test]
    fn two_connectors_with_the_same_chat_id_list_two_chats() {
        let (mut app, ml, dl) = two("list");
        wait_for(&mut app, "both lists", |a| a.rooms.len() == 2);
        let ids: Vec<&str> = app.rooms.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["discord:1", "messenger:1"], "newest first");
        assert_eq!(app.rooms[0].source, Platform::Discord);
        assert!(app.multi_platform());
        drop(app);
        let _ = (std::fs::remove_file(ml), std::fs::remove_file(dl));
    }

    #[cfg(unix)]
    #[test]
    fn a_message_goes_only_to_the_connector_that_owns_the_chat() {
        let (mut app, ml, dl) = two("send");
        wait_for(&mut app, "both lists", |a| a.rooms.len() == 2);
        let pos = app
            .visible_indices()
            .iter()
            .position(|&ri| app.rooms[ri].id == "discord:1")
            .unwrap();
        app.select_index(pos);
        assert_eq!(app.current_room.as_deref(), Some("discord:1"));
        app.execute_input("hi".into(), false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while sends(&dl).is_empty() {
            assert!(Instant::now() < deadline, "the send never reached Discord");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        let d = sends(&dl);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(d[0].contains(r#""conversation":"1""#), "{}", d[0]);
        assert!(sends(&ml).is_empty(), "Messenger got {:?}", sends(&ml));
        drop(app);
        let _ = (std::fs::remove_file(ml), std::fs::remove_file(dl));
    }

    #[cfg(unix)]
    #[test]
    fn initial_chat_by_name_opens_the_most_recent_match() {
        let (ml, dl) = (temp("init-m"), temp("init-d"));
        let mut app = app_with(
            vec![
                (
                    Platform::Messenger,
                    fake(Platform::Messenger, 10, &ml, false),
                ),
                (Platform::Discord, fake(Platform::Discord, 20, &dl, false)),
            ],
            Some("lan"),
        );
        wait_for(&mut app, "a chat to open", |a| a.current_room.is_some());
        assert_eq!(app.current_room.as_deref(), Some("discord:1"));
        drop(app);
        let _ = (std::fs::remove_file(ml), std::fs::remove_file(dl));
    }

    /// A running connector that never says anything.
    fn silent() -> Direct {
        let (tx, rx) = mpsc::channel();
        let host = ConnectorHost::spawn("sh", &["-c".into(), "sleep 30".into()], Stdio::null(), tx)
            .unwrap();
        Direct::with(Some(host), rx)
    }

    #[cfg(unix)]
    #[test]
    fn a_chat_picked_by_hand_during_the_wait_is_kept() {
        let ml = temp("hand-m");
        let mut app = app_with(
            vec![
                (
                    Platform::Messenger,
                    fake(Platform::Messenger, 10, &ml, false),
                ),
                (Platform::Discord, silent()),
            ],
            Some("nobody"),
        );
        wait_for(&mut app, "the Messenger chat", |a| a.rooms.len() == 1);
        assert!(app.current_room.is_none(), "still waiting for Discord");
        app.select_index(0);
        app.focus = Focus::Chats;
        app.started -= INITIAL_CHAT_WAIT * 2;
        app.first_list_at = app.first_list_at.map(|t| t - INITIAL_CHAT_WAIT * 2);
        app.handle_events();
        assert_eq!(app.current_room.as_deref(), Some("messenger:1"));
        assert_eq!(app.focus, Focus::Chats, "the hand pick is left alone");
        assert!(!app.status.contains("nobody"), "{}", app.status);
        drop(app);
        let _ = std::fs::remove_file(ml);
    }

    #[cfg(unix)]
    #[test]
    fn the_initial_chat_wait_starts_with_the_first_chat_list() {
        let ml = temp("late-m");
        let mut app = app_with(
            vec![
                (
                    Platform::Messenger,
                    fake(Platform::Messenger, 10, &ml, false),
                ),
                (Platform::Discord, silent()),
            ],
            Some("lan"),
        );
        // A slow start: the app has been up past the wait before any chat arrived.
        app.started -= INITIAL_CHAT_WAIT * 2;
        wait_for(&mut app, "the Messenger chat", |a| a.rooms.len() == 1);
        assert!(
            app.current_room.is_none(),
            "the other connector still gets its wait"
        );
        drop(app);
        let _ = std::fs::remove_file(ml);
    }

    #[cfg(unix)]
    #[test]
    fn one_connector_stopping_keeps_the_others_chats() {
        let (ml, dl) = (temp("stop-m"), temp("stop-d"));
        let mut app = app_with(
            vec![
                (
                    Platform::Messenger,
                    fake(Platform::Messenger, 10, &ml, true),
                ),
                (Platform::Discord, fake(Platform::Discord, 20, &dl, false)),
            ],
            None,
        );
        wait_for(&mut app, "the Discord chat and the stop", |a| {
            a.current_room.as_deref() == Some("discord:1")
                && !a.connectors.get(Platform::Messenger).unwrap().running()
        });
        assert_eq!(app.rooms.len(), 1);
        app.execute_input("hi".into(), false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while sends(&dl).is_empty() {
            assert!(Instant::now() < deadline, "the send never reached Discord");
            std::thread::sleep(Duration::from_millis(5));
        }
        app.execute_input("/status".into(), false);
        let status = app.help.clone().unwrap_or_default().join("\n");
        assert!(status.contains("Messenger"), "{status}");
        assert!(status.contains("stopped"), "{status}");
        assert!(status.contains("Discord"), "{status}");
        drop(app);
        let _ = (std::fs::remove_file(ml), std::fs::remove_file(dl));
    }

    #[cfg(unix)]
    #[test]
    fn a_connector_that_would_not_start_is_named() {
        let dl = temp("nostart-d");
        let app = App::new(
            true,
            None,
            PlatformFilter::All,
            DEFAULT_INLINE_LINES,
            Connectors {
                list: vec![(Platform::Discord, fake(Platform::Discord, 20, &dl, false))],
            },
            vec![(
                Platform::Messenger,
                "cannot start the connector (x): boom".into(),
            )],
        );
        assert!(app.status.contains("Messenger"), "{}", app.status);
        assert!(app.status.contains("boom"), "{}", app.status);
        drop(app);
        let _ = std::fs::remove_file(dl);
    }

    #[cfg(unix)]
    #[test]
    fn a_connector_that_would_not_start_has_a_dot_and_starts_on_reconnect() {
        let (ml, dl) = (temp("late-start-m"), temp("late-start-d"));
        let script = format!(
            "echo '{{\"v\":1,\"event\":\"hello\",\"platform\":\"messenger\",\"account\":\"a\"}}'\nwhile IFS= read -r line; do printf '%s\\n' \"$line\" >> '{}'; done",
            ml.display()
        );
        let mut app = app_with(
            vec![
                (
                    Platform::Messenger,
                    Direct::unstarted(Platform::Messenger, "sh", &["-c".into(), script]),
                ),
                (Platform::Discord, fake(Platform::Discord, 20, &dl, false)),
            ],
            None,
        );
        assert_eq!(app.platforms(), [Platform::Messenger, Platform::Discord]);
        assert_eq!(app.link(Platform::Messenger), LinkState::Offline);
        assert!(!app.connectors.get(Platform::Messenger).unwrap().running());
        app.start_errors = vec![(Platform::Messenger, "boom".into())];
        let said = app.reconnect(Some("messenger"));
        assert!(said.starts_with("Starting the Messenger"), "{said}");
        assert!(app.connectors.get(Platform::Messenger).unwrap().running());
        let status = app.status_report().join("\n");
        assert!(!status.contains("did not start"), "{status}");
        drop(app);
        let _ = (std::fs::remove_file(ml), std::fs::remove_file(dl));
    }
}
