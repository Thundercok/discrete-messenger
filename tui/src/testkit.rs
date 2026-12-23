//! Fake connectors for tests: `sh` scripts that speak the connector protocol and write
//! every command they read to a log file, so a test can check what reached them.

use crate::connector::ConnectorHost;
use crate::direct::Direct;
use crate::platform::Platform;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;

pub const CAPS: &str = r#"{"send_text":true,"send_attachment":false,"react":true,"full_history":true,"open_marks_read":false}"#;

/// A fresh path in the temp dir for `tag`, removed if it was left over.
pub fn temp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("dm-conn-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

/// A running fake connector for `platform`: says hello, then runs `body` (`sh`).
pub fn script(platform: Platform, body: &str) -> Direct {
    let name = platform.name();
    let script = format!(
        "echo '{{\"v\":1,\"event\":\"hello\",\"platform\":\"{name}\",\"account\":\"a-{name}\"}}'\n{body}\n"
    );
    let (tx, rx) = mpsc::channel();
    let host = ConnectorHost::spawn("sh", &["-c".into(), script], Stdio::null(), tx).unwrap();
    Direct::with(Some(host), rx)
}

/// Reads commands until `shutdown`, appending each to `log`; `cases` are extra `case` arms
/// (`pattern) action ;;`) tried before the `shutdown` one.
pub fn command_loop(log: &Path, cases: &str) -> String {
    format!(
        r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> '{log}'
  case "$line" in
{cases}
*'"cmd":"shutdown"'*) exit 0 ;;
  esac
done"#,
        log = log.display()
    )
}

/// A fake connector for `platform` that lists one chat, id "1", titled "Lan", last
/// active at `last_ms`, and writes every command it reads to `log`. With `stop`, it
/// says hello and exits.
pub fn fake(platform: Platform, last_ms: i64, log: &Path, stop: bool) -> Direct {
    let body = if stop {
        "exit 0".to_string()
    } else {
        format!(
            r#"echo '{{"v":1,"event":"status","status":"connected"}}'
echo '{{"v":1,"event":"conversations","conversations":[{{"id":"1","title":"Lan","is_group":false,"last_activity_ms":{last_ms},"capabilities":{CAPS}}}]}}'
{}"#,
            command_loop(
                log,
                r#"*'"cmd":"load_history"'*) echo '{"v":1,"event":"history","conversation":"1","reached_start":true,"messages":[]}' ;;"#
            )
        )
    };
    script(platform, &body)
}

/// A running connector that never says anything.
pub fn silent() -> Direct {
    let (tx, rx) = mpsc::channel();
    let host =
        ConnectorHost::spawn("sh", &["-c".into(), "sleep 30".into()], Stdio::null(), tx).unwrap();
    Direct::with(Some(host), rx)
}

/// The lines of `log` that are the command `cmd`.
pub fn commands(log: &Path, cmd: &str) -> Vec<String> {
    let tag = format!(r#""cmd":"{cmd}""#);
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains(&tag))
        .map(String::from)
        .collect()
}

/// The `send` commands in `log`.
pub fn sends(log: &Path) -> Vec<String> {
    commands(log, "send")
}
