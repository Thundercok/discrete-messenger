//! App tests that drive a whole App, many against a fake connector process.

use super::*;

#[test]
fn text_sent_before_any_chat_is_open_is_handed_back() {
    let mut app = test_app();
    assert!(app.current_room.is_none());
    app.execute_input("chào cả nhà".into(), false);
    assert_eq!(app.input, "chào cả nhà");
    assert_eq!(app.cursor_byte, "chào cả nhà".len());
    assert!(
        app.status
            .starts_with("Chats are still loading: your text is kept"),
        "{}",
        app.status
    );
}

/// One Messenger connector.
pub(super) fn one(d: Direct) -> Connectors {
    Connectors {
        list: vec![(Platform::Messenger, d)],
    }
}

pub(super) fn test_app() -> App {
    let (_tx, rx) = mpsc::channel();
    App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(None, rx)),
        Vec::new(),
    )
}

/// Direct mode end to end against a fake connector process: list, open, history,
/// send and its confirmation, a live message, and the refusals.
#[cfg(unix)]
#[test]
fn an_older_connector_is_not_sent_what_it_does_not_list() {
    use crate::connector::ConnectorHost;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let log = std::env::temp_dir().join(format!("aio-old-conn-{}", std::process::id()));
    let _ = std::fs::remove_file(&log);
    const CAPS: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":true}"#;
    let script = format!(
        r#"echo '{{"v":1,"event":"hello","platform":"messenger","account":"100","commands":["load_conversations","load_history","send","load_more_conversations","shutdown"]}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"222","title":"Team","is_group":true,"last_activity_ms":20,"capabilities":{CAPS}}}]}}'
while IFS= read -r line; do
  case "$line" in
*'"cmd":"load_history"'*) echo '{{"v":1,"event":"history","conversation":"222","reached_start":true,"messages":[{{"id":"mid.1","conversation":"222","sender":{{"id":"200","name":"Lan"}},"ts_ms":15,"content":{{"type":"text","text":"chào"}}}}]}}' ;;
*'"cmd":"shutdown"'*) exit 0 ;;
*) printf '%s\n' "$line" >> '{log}' ;;
  esac
done
"#,
        log = log.display()
    );
    let (tx, rx) = mpsc::channel();
    let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(Some(host), rx)),
        Vec::new(),
    );
    app.focused = true;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !app
        .messages
        .get("messenger:222")
        .is_some_and(|m| !m.is_empty())
    {
        assert!(Instant::now() < deadline, "timed out waiting for history");
        app.handle_events();
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..5 {
        app.handle_events();
    }
    app.execute_input("/react 👍".into(), false);
    assert!(
        app.status
            .contains("Messenger can't do that: its connector does not support /react"),
        "{}",
        app.status
    );
    app.execute_input("/mute".into(), false);
    assert!(
        app.status.contains("does not support /mute"),
        "{}",
        app.status
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap_or_default(),
        "",
        "no mark_read, react or mute went out"
    );
    let _ = std::fs::remove_file(&log);
    // This connector never confirms a send: quitting says so instead of staying silent.
    assert_eq!(app.quit_note(Duration::from_millis(50)), None);
    app.execute_input("hẹn mai".into(), false);
    assert_eq!(
        app.quit_note(Duration::from_millis(100)).as_deref(),
        Some("1 message not confirmed when you quit: check in Messenger that it arrived")
    );
    let _ = std::fs::remove_file(&log);
}

#[cfg(unix)]
#[test]
fn the_shown_chat_is_marked_read_once_per_newest_message_and_only_when_focused() {
    use crate::connector::ConnectorHost;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let log = std::env::temp_dir().join(format!("aio-mark-read-{}", std::process::id()));
    let _ = std::fs::remove_file(&log);
    const CAPS: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":true}"#;
    let script = format!(
        r#"echo '{{"v":1,"event":"hello","platform":"messenger","account":"100"}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"222","title":"Team","is_group":true,"last_activity_ms":20,"capabilities":{CAPS}}}]}}'
while IFS= read -r line; do
  case "$line" in
*'"cmd":"load_history"'*) echo '{{"v":1,"event":"history","conversation":"222","reached_start":true,"messages":[{{"id":"mid.1","conversation":"222","sender":{{"id":"200","name":"Lan"}},"ts_ms":15,"content":{{"type":"text","text":"chào"}}}}]}}' ;;
*'"cmd":"mark_read"'*) printf '%s\n' "$line" >> '{log}' ;;
*'"cmd":"shutdown"'*) exit 0 ;;
  esac
done
"#,
        log = log.display()
    );
    let (tx, rx) = mpsc::channel();
    let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(Some(host), rx)),
        Vec::new(),
    );
    app.focused = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !app
        .messages
        .get("messenger:222")
        .is_some_and(|m| !m.is_empty())
    {
        assert!(Instant::now() < deadline, "timed out waiting for history");
        app.handle_events();
        std::thread::sleep(Duration::from_millis(5));
    }
    let lines = || {
        std::thread::sleep(Duration::from_millis(150));
        std::fs::read_to_string(&log).unwrap_or_default()
    };
    assert_eq!(lines(), "", "not focused: nothing marked");

    app.focused = true;
    for _ in 0..5 {
        app.handle_events();
    }
    let got = lines();
    assert_eq!(got.lines().count(), 1, "{got}");
    assert!(
        got.contains(r#""conversation":"222""#) && got.contains(r#""up_to_ms":15"#),
        "{got}"
    );
    let _ = std::fs::remove_file(&log);
}

#[cfg(unix)]
#[test]
fn typing_follows_the_input_and_stops_on_a_chat_switch() {
    use crate::connector::ConnectorHost;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let log = std::env::temp_dir().join(format!("aio-typing-{}", std::process::id()));
    let _ = std::fs::remove_file(&log);
    const CAPS: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":true}"#;
    let script = format!(
        r#"echo '{{"v":1,"event":"hello","platform":"messenger","account":"100","commands":["load_conversations","load_history","send","typing","shutdown"]}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","last_activity_ms":20,"capabilities":{CAPS}}},{{"id":"2","title":"Minh","last_activity_ms":10,"capabilities":{CAPS}}}]}}'
while IFS= read -r line; do
  case "$line" in
*'"cmd":"typing"'*) printf '%s\n' "$line" >> '{log}' ;;
*'"cmd":"shutdown"'*) exit 0 ;;
  esac
done
"#,
        log = log.display()
    );
    let (tx, rx) = mpsc::channel();
    let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(Some(host), rx)),
        Vec::new(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.rooms.len() < 2 {
        assert!(Instant::now() < deadline, "timed out waiting for chats");
        app.handle_events();
        std::thread::sleep(Duration::from_millis(5));
    }
    let now = Instant::now();
    app.current_room = Some("messenger:1".into());
    app.input = "/mute".into();
    app.sync_typing(now);
    app.input = "chào".into();
    app.sync_typing(now);
    app.sync_typing(now);
    app.current_room = Some("messenger:2".into());
    app.sync_typing(now);
    app.input.clear();
    app.sync_typing(now);
    std::thread::sleep(Duration::from_millis(150));
    let got: Vec<String> = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            format!("{}={}", v["conversation"].as_str().unwrap(), v["typing"])
        })
        .collect();
    assert_eq!(got, ["1=true", "1=false", "2=true", "2=false"]);
    let _ = std::fs::remove_file(&log);
}

#[test]
fn direct_mode_against_a_fake_connector() {
    use crate::connector::ConnectorHost;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    const FULL: &str = r#"{"send_text":true,"send_attachment":false,"react":false,"full_history":true,"open_marks_read":false}"#;
    const NONE: &str = r#"{"send_text":false,"send_attachment":false,"react":false,"full_history":false,"open_marks_read":false}"#;
    let script = format!(
        r#"echo '{{"v":1,"event":"hello","platform":"messenger","account":"100"}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"222","title":"Team","is_group":true,"last_activity_ms":20,"capabilities":{FULL}}},{{"id":"111","participants":[{{"id":"200","name":"Lan"}}],"e2ee":true,"muted_until_ms":-1,"last_activity_ms":10,"capabilities":{NONE}}}]}}'
while IFS= read -r line; do
  case "$line" in
*'"cmd":"load_history"'*'"222"'*) echo '{{"v":1,"event":"history","conversation":"222","reached_start":true,"messages":[{{"id":"mid.1","conversation":"222","sender":{{"id":"200","name":"Lan"}},"ts_ms":15,"content":{{"type":"text","text":"chào cả nhóm"}}}}]}}' ;;
*'"cmd":"load_history"'*) echo '{{"v":1,"event":"history","conversation":"111","reached_start":true,"messages":[]}}' ;;
*'"cmd":"send"'*) echo '{{"v":1,"event":"send_confirmed","conversation":"222","local":1,"id":"mid.2","ts_ms":30}}'
                  echo '{{"v":1,"event":"received","message":{{"id":"mid.3","conversation":"222","sender":{{"id":"200","name":"Lan"}},"ts_ms":31,"content":{{"type":"text","text":"ok"}}}}}}' ;;
*'"cmd":"shutdown"'*) exit 0 ;;
  esac
done
"#
    );
    let (tx, rx) = mpsc::channel();
    let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(Some(host), rx)),
        Vec::new(),
    );
    // Pins go to a file of this test's own, not the real one.
    let pins = std::env::temp_dir().join(format!("aio-pins-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&pins);
    app.pinned.clear();
    app.pins_path = Some(pins.clone());
    let wait = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done(app) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            app.handle_events();
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    wait(&mut app, "the list", &|a| a.rooms.len() == 2);
    assert_eq!(app.rooms[0].name, "Team", "most recent first");
    assert_eq!(app.rooms[1].name, "Lan 🔒 🔕");
    assert_eq!(
        app.current_room.as_deref(),
        Some("messenger:222"),
        "first chat opens itself"
    );

    wait(&mut app, "history", &|a| {
        a.messages
            .get("messenger:222")
            .is_some_and(|m| !m.is_empty())
    });
    assert_eq!(app.messages["messenger:222"][0].body, "chào cả nhóm");
    assert_eq!(app.member_names.get("200").map(String::as_str), Some("Lan"));

    app.execute_input("chào".into(), false);
    app.scroll_from_bottom = 3;
    assert!(app.messages["messenger:222"]
        .last()
        .unwrap()
        .body
        .ends_with("(sending…)"));
    wait(&mut app, "the confirmation and the reply", &|a| {
        a.messages["messenger:222"].len() == 3
    });
    let bodies: Vec<&str> = app.messages["messenger:222"]
        .iter()
        .map(|m| m.body.as_str())
        .collect();
    assert_eq!(bodies, ["chào cả nhóm", "chào", "ok"]);
    assert_eq!(app.messages["messenger:222"][1].sender, direct::ME);
    // "ok" came in from Lan while reading older messages: said, until back at the newest.
    assert!(app.new_below(), "scrolled up when Lan's reply came");
    app.scroll_from_bottom = 0;
    app.handle_events();
    app.scroll_from_bottom = 3;
    assert!(!app.new_below(), "cleared once the newest was on screen");
    app.scroll_from_bottom = 0;

    // A mistyped command stays here; `//` sends text that starts with a slash.
    app.execute_input("/unsnd".into(), false);
    assert!(
        app.status.starts_with("Unknown command /unsnd"),
        "{}",
        app.status
    );
    assert_eq!(
        app.messages["messenger:222"].len(),
        3,
        "the typo was not sent"
    );
    app.execute_input("//shrug".into(), false);
    assert!(
        app.messages["messenger:222"][3].body.starts_with("/shrug"),
        "{}",
        app.messages["messenger:222"][3].body
    );

    assert_eq!(app.read_only_reason(), None);
    // Switching to the encrypted chat: read-only, and sending is refused locally.
    app.select_index(1);
    assert_eq!(app.empty_chat_text("messenger:111"), "Loading messages…");
    wait(&mut app, "the encrypted chat's history", &|a| {
        a.empty_chat_text("messenger:111") == "No messages"
    });
    assert!(
        app.status
            .contains("Earlier messages are in the Messenger app"),
        "{}",
        app.status
    );
    assert_eq!(
        app.read_only_reason().as_deref(),
        Some("🔒 read-only here: reply in the Messenger app")
    );
    let health = app.link(Platform::Messenger);
    app.set_link(
        Platform::Messenger,
        LinkState::LoggedOut("sign in again".into()),
    );
    assert!(app
        .read_only_reason()
        .is_some_and(|r| r.contains("discreet-messenger login --replace")));
    // Once other status text replaces "reconnecting", the footer still says so.
    let status = std::mem::replace(&mut app.status, "Pinned".into());
    app.set_link(Platform::Messenger, LinkState::Connected);
    assert_eq!(app.link_note(), None);
    app.set_link(Platform::Messenger, LinkState::Checking);
    assert_eq!(app.link_note(), None, "starting up is not reconnecting");
    app.reconnecting.insert(Platform::Messenger);
    assert_eq!(app.link_note().as_deref(), Some("Messenger reconnecting…"));
    app.show_connection(
        Platform::Messenger,
        &ConnectionStatus::Reconnecting {
            attempt: 2,
            detail: None,
        },
    );
    assert_eq!(app.link_note(), None, "the status already says it");
    app.status = "Pinned".into();
    app.set_link(Platform::Messenger, LinkState::Offline);
    assert_eq!(
        app.link_note().as_deref(),
        Some("Messenger not connected: /reconnect")
    );
    app.reconnecting.remove(&Platform::Messenger);
    app.status = status;
    app.set_link(Platform::Messenger, health);
    app.execute_input("x".into(), false);
    assert!(app.status.starts_with("Not sent:"), "{}", app.status);
    assert!(app
        .messages
        .get("messenger:111")
        .is_none_or(|m| m.is_empty()));

    // A pinned chat goes to the top, marked, and is saved by id alone.
    app.execute_input("/pin".into(), false);
    assert!(app.status.starts_with("Pinned"), "{}", app.status);
    assert_eq!(app.rooms[0].name, "📌 Lan 🔒 🔕");
    assert_eq!(
        std::fs::read_to_string(&pins).unwrap(),
        r#"["messenger:111"]"#
    );
    assert_eq!(
        direct::load_pins(&pins),
        HashSet::from(["messenger:111".to_string()])
    );
    app.execute_input("/pin".into(), false);
    assert!(app.status.starts_with("Already pinned"), "{}", app.status);
    app.execute_input("/unpin".into(), false);
    assert_eq!(app.status, "Unpinned");
    assert_eq!(app.rooms[0].name, "Team");
    assert_eq!(std::fs::read_to_string(&pins).unwrap(), "[]");
    let _ = std::fs::remove_file(&pins);

    // Commands that need a missing feature are refused, and what follows /login is never echoed.
    app.execute_input("/login c_user=1; xs=secret".into(), false);
    assert!(!app.status.contains("secret"));
    app.execute_input("/p".into(), false);
    assert!(app.status.contains("not available in direct mode"));
    app.execute_input("/o".into(), false);
    assert!(app.status.contains("No media"), "{}", app.status);
    app.execute_input("/status".into(), false);
    let shown = app.help.clone().unwrap_or_default();
    // Two "ok" replies came in: one for "chào", one for "/shrug".
    for metric in ["send.ack n=1", "startup.first_list n=1", "ui.incoming n=2"] {
        assert!(shown.iter().any(|l| l.starts_with(metric)), "{shown:?}");
    }
    assert_eq!(shown[0], "2 chats listed");
    assert_eq!(shown[1], "Messenger connector running · connected");
    assert!(
        shown.iter().any(|l| l.starts_with("send.ack n=1")),
        "{shown:?}"
    );

    // No background work was left behind.
    assert!(app.rx.try_recv().is_err());
    assert!(app.frecency.contains_key("messenger:222"));
    drop(app);
}

#[test]
fn each_image_link_is_asked_for_once() {
    let ev = |t: &str, url: Option<&str>| MsgEvent {
        sender: "200".into(),
        ts_ms: 1,
        msgtype: t.into(),
        body: "x".into(),
        url: url.map(Into::into),
    };
    let events = vec![
        ev("m.image", Some("https://a/1")),
        ev("m.file", Some("https://a/2")),
        ev("m.image", None),
        ev("m.image", Some("https://a/3")),
        ev("m.image", Some("https://a/1")),
    ];
    let mut have = HashMap::new();
    have.insert("https://a/3".to_string(), Vec::new());
    let mut pending = HashSet::new();
    assert_eq!(new_thumbs(&events, &have, &mut pending), ["https://a/1"]);
    assert!(new_thumbs(&events, &have, &mut pending).is_empty());
}

#[test]
fn replies_reactions_edits_and_unsends_against_a_fake_connector() {
    use crate::connector::ConnectorHost;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    const FULL: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":false}"#;
    let script = format!(
        r#"echo '{{"v":1,"event":"hello","platform":"messenger","account":"100"}}'
echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"222","title":"Team","is_group":true,"last_activity_ms":20,"participants":[{{"id":"200","name":"Lan"}},{{"id":"300","name":"Minh Anh"}}],"capabilities":{FULL}}}]}}'
while IFS= read -r line; do
  case "$line" in
*'"cmd":"load_history"'*) echo '{{"v":1,"event":"history","conversation":"222","reached_start":true,"messages":[{{"id":"mid.0","conversation":"222","sender":{{"id":"100","name":"Me"}},"from_me":true,"ts_ms":14,"content":{{"type":"text","text":"của tôi"}}}},{{"id":"mid.1","conversation":"222","sender":{{"id":"200","name":"Lan"}},"ts_ms":15,"content":{{"type":"text","text":"chào cả nhóm"}}}}]}}' ;;
*'"cmd":"send"'*'"reply_to":"mid.1"'*) echo '{{"v":1,"event":"send_confirmed","conversation":"222","local":1,"id":"mid.5","ts_ms":40}}'
  echo '{{"v":1,"event":"read_by","conversation":"222","reader":"200","up_to_ms":40}}'
  echo '{{"v":1,"event":"typing","conversation":"222","sender":"200","typing":true}}' ;;
*'"cmd":"send"'*) echo '{{"v":1,"event":"send_failed","conversation":"222","local":1,"error":"no reply_to"}}' ;;
*'"cmd":"react"'*'"mid.1"'*'"👍"'*) echo '{{"v":1,"event":"reaction","conversation":"222","message":"mid.1","actor":"100","emoji":"👍"}}' ;;
*'"cmd":"react"'*'"emoji":""'*) echo '{{"v":1,"event":"reaction","conversation":"222","message":"mid.1","actor":"100","emoji":""}}' ;;
*'"cmd":"react"'*) echo '{{"v":1,"event":"action_failed","conversation":"222","message":"mid.0","action":"react","error":"Messenger did not confirm it in time; it may still apply"}}' ;;
*'"cmd":"edit"'*'"mid.5"'*) echo '{{"v":1,"event":"received","message":{{"id":"mid.5","conversation":"222","sender":{{"id":"100","name":"Me"}},"from_me":true,"ts_ms":40,"content":{{"type":"text","text":"ừ nhé"}},"reply_to":"mid.1","edited":true}}}}' ;;
*'"cmd":"mute"'*'"until_ms":-1'*) echo '{{"v":1,"event":"conversation_updated","conversation":{{"id":"222","title":"Team","is_group":true,"last_activity_ms":20,"muted_until_ms":-1,"capabilities":{FULL}}}}}' ;;
*'"cmd":"mute"'*) echo '{{"v":1,"event":"action_failed","conversation":"222","message":"","action":"mute","error":"Messenger did not confirm it in time; it may still apply"}}' ;;
*'"cmd":"delete_for_me"'*'"mid.0"'*) echo '{{"v":1,"event":"removed","conversation":"222","message":"mid.0"}}' ;;
*'"cmd":"unsend"'*'"mid.5"'*) echo '{{"v":1,"event":"received","message":{{"id":"mid.5","conversation":"222","sender":{{"id":"100","name":"Me"}},"from_me":true,"ts_ms":40,"content":{{"type":"unsupported","kind":"unsent"}}}}}}' ;;
*'"cmd":"shutdown"'*) exit 0 ;;
  esac
done
"#
    );
    let (tx, rx) = mpsc::channel();
    let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(Some(host), rx)),
        Vec::new(),
    );
    let wait = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done(app) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {}",
                app.status
            );
            app.handle_events();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let last = |a: &App| {
        a.messages["messenger:222"]
            .last()
            .map(|m| m.body.clone())
            .unwrap_or_default()
    };
    wait(&mut app, "history", &|a| {
        a.messages
            .get("messenger:222")
            .is_some_and(|m| m.len() == 2)
    });

    // Tab completes a tag from the chat's members.
    let tab = |app: &mut App, typed: &str| {
        app.input = typed.into();
        app.cursor_byte = typed.len();
        app.complete_mention()
    };
    assert!(tab(&mut app, "hỏi @mi"));
    assert_eq!(app.input, "hỏi @Minh Anh ");
    assert!(tab(&mut app, "(@an"));
    assert_eq!(app.input, "(@Minh Anh ");
    assert!(tab(&mut app, "@"));
    assert_eq!(app.input, "@");
    assert_eq!(app.status, "Tab: type more of Lan, Minh Anh");
    assert!(tab(&mut app, "@zz"));
    assert!(
        app.status.starts_with("Nobody in this chat"),
        "{}",
        app.status
    );
    assert!(!tab(&mut app, "a@b"));
    assert!(!tab(&mut app, "no tag"));
    app.input.clear();
    app.cursor_byte = 0;

    app.execute_input("/unmute".into(), false);
    assert_eq!(app.status, "Notifications for Team are already on");
    app.execute_input("/mute 2w".into(), false);
    assert!(app.status.starts_with("/mute [15m"), "{}", app.status);
    app.execute_input("/mute".into(), false);
    assert!(
        app.status
            .starts_with("Muting Team until you turn it back on"),
        "{}",
        app.status
    );
    wait(&mut app, "the mute", &|a| a.rooms[0].name == "Team 🔕");
    app.execute_input("/unmute".into(), false);
    assert!(app.status.contains("back on"), "{}", app.status);
    wait(&mut app, "the refusal", &|a| {
        a.status.starts_with("Mute change not done")
    });

    app.execute_input("/help".into(), false);
    let help = app.help.clone().expect("/help shows its lines");
    assert!(help.iter().any(|l| l.contains("/mute")) && help.len() > 5);
    app.execute_input("".into(), false);
    assert!(app.help.is_none(), "Enter closes the help");
    assert!(!app.status.contains("Enter closes"), "{}", app.status);

    app.execute_input("/find CHAO".into(), false);
    assert!(
        app.status.starts_with("1 found") && app.status.contains("1: Lan's “chào cả nhóm”"),
        "{}",
        app.status
    );
    app.execute_input("/find  tôi ".into(), false);
    assert!(app.status.contains("2: your “của tôi”"), "{}", app.status);
    app.execute_input("/find xyz".into(), false);
    assert!(
        app.status.starts_with("Nothing with “xyz” in the 2 loaded"),
        "{}",
        app.status
    );
    app.execute_input("/find".into(), false);
    assert!(app.status.starts_with("/find TEXT"), "{}", app.status);

    app.execute_input("/copy 2".into(), false);
    assert_eq!(app.take_clipboard().as_deref(), Some("của tôi"));
    assert!(
        app.status.starts_with("Copied your “của tôi”"),
        "{}",
        app.status
    );
    app.execute_input("/copy 7".into(), false);
    assert!(app.status.starts_with("Nothing copied"), "{}", app.status);
    app.execute_input("/link".into(), false);
    assert!(app.status.contains("No link"), "{}", app.status);
    app.execute_input("/link x".into(), false);
    assert!(app.status.contains("counts back"), "{}", app.status);

    app.execute_input("/reply".into(), false);
    assert!(app.status.contains("type the reply"), "{}", app.status);
    app.execute_input("/reply ừ".into(), false);
    assert!(
        app.status.contains("Lan's “chào cả nhóm”"),
        "{}",
        app.status
    );
    wait(&mut app, "the reply's confirmation", &|a| {
        a.messages["messenger:222"].len() == 3 && !last(a).contains("sending")
    });
    assert!(
        last(&app).contains("↪ Lan's “chào cả nhóm”"),
        "the reply quotes what it answers: {}",
        last(&app)
    );
    wait(&mut app, "Lan's read mark", &|a| {
        last(a).contains("✓ Seen by Lan")
    });
    assert_eq!(app.typing_text().as_deref(), Some("Lan is typing…"));

    app.execute_input("/react 👍".into(), false);
    assert!(
        app.status.starts_with("Reacting 👍 to Lan's"),
        "{}",
        app.status
    );
    wait(&mut app, "the reaction", &|a| {
        a.messages["messenger:222"][1].body.contains("[👍]")
    });
    app.execute_input("/unreact".into(), false);
    wait(&mut app, "the reaction removed", &|a| {
        !a.messages["messenger:222"][1].body.contains('👍')
    });
    app.execute_input("/react ❤ 3".into(), false);
    wait(&mut app, "the refused reaction", &|a| {
        a.status.starts_with("Reaction not done")
    });
    app.execute_input("/react ❤ 9".into(), false);
    assert!(app.status.contains("not loaded"), "{}", app.status);
    app.execute_input("/react ❤ x".into(), false);
    assert!(app.status.contains("counts back"), "{}", app.status);
    app.execute_input("/react".into(), false);
    assert!(app.status.contains("type an emoji"), "{}", app.status);
    app.execute_input("/react xyz".into(), false);
    assert!(
        app.status.contains("“xyz” is not an emoji"),
        "{}",
        app.status
    );
    app.execute_input("/react 9 ❤".into(), false);
    assert!(app.status.contains("not loaded"), "{}", app.status);

    app.execute_input("/edit ừ nhé".into(), false);
    assert!(
        app.status.starts_with("Changing your “ừ”"),
        "{}",
        app.status
    );
    wait(&mut app, "the edit", &|a| {
        last(a).contains("ừ nhé") && last(a).contains("(edited)")
    });

    app.execute_input("/unsend".into(), false);
    assert!(app.status.contains("again within 10 s"), "{}", app.status);
    assert!(!last(&app).contains("removed"));
    // Anything else in between disarms it.
    app.execute_input("/react 👍".into(), false);
    app.execute_input("/unsend".into(), false);
    assert!(app.status.contains("again within 10 s"), "{}", app.status);
    app.execute_input("/unsend".into(), false);
    assert!(app.status.contains("Removing it"), "{}", app.status);
    wait(&mut app, "the unsend", &|a| last(a).contains("removed"));

    // Oldest of the three: your "của tôi". Typed once it only asks.
    app.execute_input("/delete 3".into(), false);
    assert!(
        app.status.contains("your “của tôi”") && app.status.contains("again within 10 s"),
        "{}",
        app.status
    );
    assert_eq!(app.messages["messenger:222"].len(), 3);
    app.execute_input("/delete".into(), false);
    assert!(
        app.status.starts_with("Removing it from your view"),
        "{}",
        app.status
    );
    wait(&mut app, "the removal", &|a| {
        a.messages["messenger:222"].len() == 2
    });
    assert!(app.messages["messenger:222"]
        .iter()
        .all(|m| m.body != "của tôi"));
    drop(app);
}

#[test]
fn scrolling_is_clamped_and_kept_when_messages_arrive() {
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(Direct::with(None, rx)),
        Vec::new(),
    );
    app.current_room = Some("messenger:1".into());
    app.max_scroll.set(10);
    app.scroll_up(4);
    app.scroll_up(8);
    assert_eq!(app.scroll_from_bottom, 10, "not past the top");
    app.project_messages("messenger:1");
    assert_eq!(
        app.scroll_from_bottom, 10,
        "a new message does not pull the view down"
    );
    app.max_scroll.set(6);
    app.scroll_down(2);
    assert_eq!(app.scroll_from_bottom, 4, "down counts from the real top");
    app.scroll_down(9);
    assert_eq!(app.scroll_from_bottom, 0);
}

#[test]
fn scrolling_past_the_top_asks_for_older_messages() {
    use crate::aio_core::{Account, AccountId, Capabilities, ConnectorEvent, Conversation};
    use crate::connector::HostEvent;
    use crate::platform::Platform;
    let (tx, rx) = std::sync::mpsc::channel();
    let mut d = Direct::with(None, rx);
    let _ = d.store.add_account(
        Account {
            id: AccountId("100".into()),
            platform: Platform::Messenger,
            display_name: "me".into(),
            status: ConnectionStatus::Connected,
        },
        std::time::Instant::now(),
    );
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(d),
        Vec::new(),
    );
    let id = ConversationId("1".into());
    let send = |e| {
        tx.send((std::time::Instant::now(), HostEvent::Event(e)))
            .unwrap()
    };
    send(ConnectorEvent::Conversations {
        account: AccountId("100".into()),
        conversations: vec![Conversation {
            id: id.clone(),
            account_id: AccountId("100".into()),
            platform: Platform::Messenger,
            title: "Team".into(),
            participants: vec![],
            last_activity_ms: 1,
            unread_count: 0,
            unread_known: true,
            end_to_end_encrypted: false,
            muted_until_ms: 0,
            capabilities: Capabilities::FULL,
        }],
    });
    app.handle_events();
    app.current_room = Some("messenger:1".into());
    let _ = app
        .connectors
        .get_mut(Platform::Messenger)
        .unwrap()
        .open(&id);
    send(ConnectorEvent::History {
        conversation: id.clone(),
        messages: vec![],
        reached_start: false,
    });
    app.handle_events();
    app.status.clear();
    app.max_scroll.set(0);
    app.scroll_up(4);
    assert_eq!(app.status, "Loading older messages…");
    app.status.clear();
    app.scroll_up(4);
    assert!(app.status.is_empty(), "one page at a time");
}

#[test]
fn chat_list_edge_cases_and_per_chat_notices_are_said_plainly() {
    use crate::aio_core::{Account, AccountId, Capabilities, ConnectorEvent, Conversation};
    use crate::connector::HostEvent;
    use crate::platform::Platform;
    let make = |initial: Option<&str>| {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut d = Direct::with(None, rx);
        let _ = d.store.add_account(
            Account {
                id: AccountId("100".into()),
                platform: Platform::Messenger,
                display_name: "me".into(),
                status: ConnectionStatus::Connected,
            },
            std::time::Instant::now(),
        );
        let app = App::new(
            true,
            initial.map(str::to_owned),
            PlatformFilter::All,
            DEFAULT_INLINE_LINES,
            one(d),
            Vec::new(),
        );
        (app, tx)
    };
    let list = |titles: &[&str]| ConnectorEvent::Conversations {
        account: AccountId("100".into()),
        conversations: titles
            .iter()
            .enumerate()
            .map(|(i, t)| Conversation {
                id: ConversationId(i.to_string()),
                account_id: AccountId("100".into()),
                platform: Platform::Messenger,
                title: (*t).into(),
                participants: vec![],
                last_activity_ms: 10 - i as i64,
                unread_count: 0,
                unread_known: true,
                end_to_end_encrypted: t.starts_with("Khoá"),
                muted_until_ms: 0,
                capabilities: if t.starts_with("Khoá") {
                    Capabilities::READ_ONLY
                } else {
                    Capabilities::FULL
                },
            })
            .collect(),
    };
    let send = |tx: &std::sync::mpsc::Sender<_>, e| {
        tx.send((std::time::Instant::now(), HostEvent::Event(e)))
            .unwrap()
    };

    let (mut app, tx) = make(None);
    assert_eq!(app.no_chat_text(), "Loading chats…");
    let started = app.started;
    if let Some(earlier) = started.checked_sub(SLOW_LOAD) {
        app.started = earlier;
        assert!(app.no_chat_text().starts_with("Still loading chats"));
        app.started = started;
    }
    send(&tx, list(&[]));
    app.handle_events();
    assert!(app.no_chat_text().starts_with("No chats yet"));
    assert_eq!(app.status, app.no_chat_text());
    for cmd in [
        "/find lan",
        "/react 👍",
        "/copy",
        "/pin",
        "/mute 1h",
        "/older",
    ] {
        app.execute_input(cmd.into(), false);
        assert_eq!(app.status, NO_CHAT_OPEN, "{cmd}");
    }
    app.execute_input("chào".into(), false);
    assert!(app.status.starts_with("No chat is open: your text is kept"));
    assert_eq!(app.input, "chào");
    app.input.clear();
    app.cursor_byte = 0;

    let (mut app, tx) = make(Some("Lam"));
    send(&tx, list(&["Mẹ", "Lan"]));
    app.handle_events();
    assert_eq!(app.status, "No chat name contains “Lam”; opened the newest");
    assert_eq!(app.current_room.as_deref(), Some("messenger:0"));

    // Text that cannot go out comes back to the input instead of vanishing.
    let (mut app, tx) = make(Some("khoa"));
    send(&tx, list(&["Mẹ", "Khoá Lan"]));
    app.handle_events();
    assert_eq!(app.current_room.as_deref(), Some("messenger:1"));
    app.execute_input("em đây".into(), false);
    assert!(
        app.status
            .starts_with("Not sent: this chat is read-only here"),
        "{}",
        app.status
    );
    assert_eq!(app.input, "em đây");
    app.execute_input("/unsnd".into(), false);
    assert!(app.status.starts_with("Unknown command /unsnd"));
    assert_eq!(app.input, "/unsnd");
    // Without a connector the message stays in the chat as failed, for /retry,
    // so the input is not filled a second time.
    app.input.clear();
    app.cursor_byte = 0;
    app.select_index(0);
    app.execute_input("về chưa".into(), false);
    assert_eq!(app.status, "Not sent: the connector is not running");
    assert!(app.input.is_empty());

    let (mut app, tx) = make(Some("lan"));
    send(&tx, list(&["Mẹ", "Lan"]));
    app.handle_events();
    assert_eq!(app.status, "2 chats");
    assert_eq!(app.current_room.as_deref(), Some("messenger:1"));

    let (mut app, tx) = make(Some("mẹ"));
    app.input = "chiều nay con về".into();
    send(&tx, list(&["Mẹ", "Team"]));
    app.handle_events();
    assert_eq!(app.input, "chiều nay con về", "typed while loading: kept");
    app.select_index(1);
    assert!(app.input.is_empty(), "the draft for Mẹ stays with Mẹ");
    app.input = "ok".into();
    app.select_index(0);
    assert_eq!(app.input, "chiều nay con về");
    assert_eq!(app.cursor_byte, app.input.len());
    app.input.clear();
    app.select_index(1);
    assert_eq!(app.input, "ok");
    app.select_index(0);
    assert!(app.input.is_empty(), "an emptied draft is forgotten");
    app.input = "chiều nay con về".into();
    app.filter = "zzz".into();
    app.select_index(0);
    assert!(app.current_room.is_none() && app.input.is_empty());
    app.filter.clear();
    app.select_index(0);
    assert_eq!(
        app.input, "chiều nay con về",
        "back after a search that found nothing"
    );
    assert!(!app.quit_requested('d'), "^D keeps a message being typed");
    assert!(app.status.contains("^C clears it"), "{}", app.status);
    assert!(!app.quit_requested('c') && app.input.is_empty());
    assert!(app.status.is_empty(), "the hint goes with the text");
    assert!(app.quit_requested('d') && app.quit_requested('c'));

    let (mut app, tx) = make(None);
    send(&tx, list(&["Khoá Lan", "Mẹ"]));
    app.handle_events();
    assert_eq!(app.status, E2EE_STATUS, "the newest chat is encrypted");
    app.select_index(1);
    assert!(app.status.is_empty(), "Mẹ is not encrypted: {}", app.status);
}

#[test]
fn the_link_note_is_hidden_only_by_its_own_connection_text() {
    let mut app = test_app();
    app.set_link(Platform::Messenger, LinkState::Offline);
    app.status = "Opened Connect Club".into();
    assert_eq!(
        app.link_note().as_deref(),
        Some("Messenger not connected: /reconnect"),
        "a chat name is not connection text"
    );
    app.set_link(Platform::Discord, LinkState::Offline);
    app.set_link(Platform::Messenger, LinkState::Checking);
    app.reconnecting.insert(Platform::Messenger);
    app.show_connection(
        Platform::Messenger,
        &ConnectionStatus::Reconnecting {
            attempt: 1,
            detail: None,
        },
    );
    assert_eq!(
        app.link_note().as_deref(),
        Some("Discord not connected: /reconnect"),
        "Messenger's status does not speak for Discord"
    );
    app.status = "Pinned".into();
    assert_eq!(app.link_note().as_deref(), Some("Messenger reconnecting…"));
}

#[test]
fn an_encrypted_chat_shows_the_history_line_and_the_setup_note() {
    use crate::aio_core::{Account, AccountId, Capabilities, ConnectorEvent, Conversation};
    use crate::connector::HostEvent;
    use crate::platform::Platform;
    let (tx, rx) = std::sync::mpsc::channel();
    let mut d = Direct::with(None, rx);
    let _ = d.store.add_account(
        Account {
            id: AccountId("100".into()),
            platform: Platform::Messenger,
            display_name: "me".into(),
            status: ConnectionStatus::Connected,
        },
        std::time::Instant::now(),
    );
    let mut app = App::new(
        true,
        None,
        PlatformFilter::All,
        DEFAULT_INLINE_LINES,
        one(d),
        Vec::new(),
    );
    let send = |e| {
        tx.send((std::time::Instant::now(), HostEvent::Event(e)))
            .unwrap()
    };
    send(ConnectorEvent::Conversations {
        account: AccountId("100".into()),
        conversations: vec![Conversation {
            id: ConversationId("1".into()),
            account_id: AccountId("100".into()),
            platform: Platform::Messenger,
            title: "Lan".into(),
            participants: vec![],
            last_activity_ms: 10,
            unread_count: 0,
            unread_known: true,
            end_to_end_encrypted: true,
            muted_until_ms: 0,
            capabilities: Capabilities::READ_ONLY,
        }],
    });
    app.handle_events();
    assert_eq!(app.status, "🔒 Earlier messages are in the Messenger app.");
    assert_eq!(
        app.read_only_reason().as_deref(),
        Some("🔒 read-only here: reply in the Messenger app")
    );
    send(ConnectorEvent::Status {
        account: AccountId("100".into()),
        status: ConnectionStatus::Connected,
        note: Some("n".into()),
    });
    app.handle_events();
    assert_eq!(app.read_only_reason().as_deref(), Some("🔒 n"));
}
