//! The TUI's command line.

use crate::app::{DEFAULT_INLINE_LINES, MAX_INLINE_LINES, MIN_INLINE_LINES};
use crate::platform::{Platform, PlatformFilter};
use std::path::PathBuf;

const DEFAULT_WEB_PORT: u16 = 47913;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOptions {
    pub sidebar: bool,
    pub inline_lines: u16,
    pub platform_filter: PlatformFilter,
    pub initial_chat: Option<String>,
    /// `--connector PLATFORM=PATH`, in order; none: Messenger's connector, found as usual.
    pub connectors: Vec<(Platform, String)>,
    /// `--web`: serve the web app instead of the terminal UI.
    pub web: bool,
    /// The built web app; always set when `web` is.
    pub web_root: Option<PathBuf>,
    pub port: u16,
    pub show_help: bool,
    pub show_version: bool,
}

pub fn usage_text() -> &'static str {
    // concat! keeps each line's leading spaces; a `\` line continuation would strip them.
    concat!(
        "Usage: discrete-messenger-tui [OPTIONS] [CHAT...]\n",
        "\n",
        "CHAT opens the first chat whose name contains it (Vietnamese accents and case ignored).\n",
        "Inside the app, /help lists commands and keys.\n",
        "\n",
        "Options:\n",
        "  -s, --sidebar, --full          Start in fullscreen sidebar mode\n",
        "  -z, --zen, --inline            Start in compact inline mode\n",
        "  -l, --lines <N>                Inline dock height in lines (6-24, default 10)\n",
        "  -p, --platform <NAME>          Initial platform filter (all|messenger|discord)\n",
        "      --connector <P>=<PATH>     Run PATH as platform P's connector (repeatable)\n",
        "      --web                      Serve the web app instead of the terminal UI\n",
        "      --web-root <DIR>           The built web app (with --web)\n",
        "      --port <N>                 Web port (default 47913)\n",
        "  -h, --help                     Show this help\n",
        "  -V, --version                  Print the version (for bug reports)\n",
        "\n",
        "DM_MESSENGER_CONNECTOR names the connector binary. Other settings: README, section\n",
        "Settings.\n",
    )
}

/// Flags of the removed Matrix setup, refused with a reason instead of "unknown option".
const MATRIX_FLAGS: &[&str] = &[
    "--work-client",
    "--memory-only",
    "-w",
    "--homeserver",
    "--hs",
    "--user",
    "-u",
    "--login-user",
    "--logout-on-exit",
    "--allow-remote-https",
    "--token",
    "-t",
    "--access-token",
];

fn parse_lines_arg(raw: &str) -> Result<u16, String> {
    let val: u16 = raw
        .parse()
        .map_err(|_| format!("invalid --lines value: {raw:?} (expected integer)"))?;
    if !(MIN_INLINE_LINES..=MAX_INLINE_LINES).contains(&val) {
        return Err(format!(
            "--lines {val}: the dock is {MIN_INLINE_LINES} to {MAX_INLINE_LINES} lines \
             (-s starts full screen)"
        ));
    }
    Ok(val)
}

fn parse_platform_arg(raw: &str) -> Result<PlatformFilter, String> {
    PlatformFilter::from_arg(raw).ok_or_else(|| {
        format!("invalid --platform value: {raw:?} (expected all|messenger|discord)")
    })
}

fn parse_connector_arg(raw: &str) -> Result<(Platform, String), String> {
    let usage =
        || format!("--connector {raw:?}: expected PLATFORM=PATH, like messenger=/path/to/it");
    let (name, path) = raw.split_once('=').ok_or_else(usage)?;
    if name.is_empty() || path.is_empty() {
        return Err(usage());
    }
    let platform = Platform::from_name(name)
        .ok_or_else(|| format!("--connector: unknown platform {name} (messenger or discord)"))?;
    Ok((platform, path.to_string()))
}

fn parse_web_root_arg(raw: &str) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("--web-root needs a directory".into());
    }
    Ok(PathBuf::from(raw))
}

fn parse_port_arg(raw: &str) -> Result<u16, String> {
    raw.parse()
        .map_err(|_| format!("invalid --port value: {raw:?} (expected 0 to 65535)"))
}

pub fn parse_cli_args<I, S>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut sidebar = false;
    let mut inline_lines = DEFAULT_INLINE_LINES;
    let mut platform_filter = PlatformFilter::All;
    let mut show_help = false;
    let mut show_version = false;
    let mut web = false;
    let mut web_root = None;
    let mut port = DEFAULT_WEB_PORT;
    let mut query_parts: Vec<String> = Vec::new();
    let mut connectors: Vec<(Platform, String)> = Vec::new();
    let mut add_connector = |c: (Platform, String)| {
        if connectors.iter().any(|(p, _)| *p == c.0) {
            return Err(format!("--connector: {} is named twice", c.0.name()));
        }
        connectors.push(c);
        Ok(())
    };

    let mut iter = args.into_iter().map(|s| s.as_ref().to_string());
    while let Some(arg) = iter.next() {
        let flag = arg.split('=').next().unwrap_or("");
        if MATRIX_FLAGS.contains(&flag) {
            return Err(format!("{flag}: the Matrix setup was removed"));
        }
        match arg.as_str() {
            "--help" | "-h" => show_help = true,
            "--version" | "-V" => show_version = true,
            "--sidebar" | "-s" | "--full" => sidebar = true,
            "--zen" | "-z" | "--inline" => sidebar = false,
            // From when there were two modes: accepted and ignored.
            "--direct" => {}
            "--web" => web = true,
            "--web-root" => {
                let v = iter
                    .next()
                    .ok_or_else(|| format!("{arg} requires a directory"))?;
                web_root = Some(parse_web_root_arg(&v)?);
            }
            "--port" => {
                let v = iter
                    .next()
                    .ok_or_else(|| format!("{arg} requires a port number"))?;
                port = parse_port_arg(&v)?;
            }
            _ if arg.starts_with("--web-root=") => {
                web_root = Some(parse_web_root_arg(&arg["--web-root=".len()..])?);
            }
            _ if arg.starts_with("--port=") => {
                port = parse_port_arg(&arg["--port=".len()..])?;
            }
            "--lines" | "-l" => {
                let v = iter
                    .next()
                    .ok_or_else(|| format!("{arg} requires an integer value"))?;
                inline_lines = parse_lines_arg(&v)?;
            }
            "--platform" | "-p" => {
                let v = iter
                    .next()
                    .ok_or_else(|| format!("{arg} requires a platform name"))?;
                platform_filter = parse_platform_arg(&v)?;
            }
            "--connector" => {
                let v = iter
                    .next()
                    .ok_or_else(|| format!("{arg} requires PLATFORM=PATH"))?;
                add_connector(parse_connector_arg(&v)?)?;
            }
            _ if arg.starts_with("--connector=") => {
                add_connector(parse_connector_arg(&arg["--connector=".len()..])?)?;
            }
            _ if arg.starts_with("--lines=") => {
                inline_lines = parse_lines_arg(&arg["--lines=".len()..])?;
            }
            _ if arg.starts_with("--platform=") => {
                platform_filter = parse_platform_arg(&arg["--platform=".len()..])?;
            }
            _ if !arg.starts_with('-') => query_parts.push(arg),
            other => {
                return Err(format!("unknown option: {other} (try --help)"));
            }
        }
    }

    if web && web_root.is_none() && !show_help && !show_version {
        return Err("--web needs --web-root DIR".into());
    }

    let initial_chat = (!query_parts.is_empty()).then(|| query_parts.join(" "));
    Ok(CliOptions {
        sidebar,
        inline_lines,
        platform_filter,
        initial_chat,
        connectors,
        web,
        web_root,
        port,
        show_help,
        show_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_keeps_its_indentation_and_points_to_in_app_help() {
        let text = usage_text();
        for opt in ["-s, --sidebar", "-h, --help", "-p, --platform"] {
            assert!(
                text.lines().any(|l| l.starts_with(&format!("  {opt}"))),
                "{opt} is not indented"
            );
        }
        assert!(text.contains("/help lists commands and keys"));
        assert!(
            text.lines().all(|l| l.chars().count() <= 92),
            "a line is too wide"
        );
    }

    #[test]
    fn matrix_flags_say_the_matrix_setup_was_removed() {
        for flag in ["--work-client", "--homeserver=http://x", "--token", "-u"] {
            let e = parse_cli_args([flag]).unwrap_err();
            assert!(e.contains("the Matrix setup was removed"), "{flag}: {e}");
        }
    }

    #[test]
    fn direct_is_accepted_and_chats_are_named() {
        let o = parse_cli_args(["--direct", "-s", "Lan"]).unwrap();
        assert!(o.sidebar);
        assert_eq!(o.initial_chat.as_deref(), Some("Lan"));
        assert!(parse_cli_args(["-V"]).unwrap().show_version);
        let o = parse_cli_args(["team", "a"]).unwrap();
        assert!(!o.sidebar);
        assert_eq!(o.initial_chat.as_deref(), Some("team a"));
    }

    #[test]
    fn lines_and_platform_are_checked() {
        assert_eq!(parse_cli_args(["-l", "16"]).unwrap().inline_lines, 16);
        assert!(parse_cli_args(["-l", "30"])
            .unwrap_err()
            .contains("6 to 24"));
        assert_eq!(
            parse_cli_args(["-p", "discord"]).unwrap().platform_filter,
            PlatformFilter::Discord
        );
        assert!(parse_cli_args(["-p", "zalo"]).is_err());
    }

    #[test]
    fn connectors_are_named_by_platform() {
        assert!(parse_cli_args(["Lan"]).unwrap().connectors.is_empty());
        let o = parse_cli_args([
            "--connector",
            "messenger=/opt/m",
            "--connector=discord=/opt/d=x",
        ])
        .unwrap();
        assert_eq!(
            o.connectors,
            [
                (Platform::Messenger, "/opt/m".to_string()),
                (Platform::Discord, "/opt/d=x".to_string())
            ]
        );
        assert_eq!(
            parse_cli_args(["--connector", "foo=/x"]).unwrap_err(),
            "--connector: unknown platform foo (messenger or discord)"
        );
        for bad in ["messenger", "messenger=", "=/x"] {
            assert!(parse_cli_args(["--connector", bad]).is_err(), "{bad}");
        }
        assert!(parse_cli_args(["--connector"]).is_err());
    }

    #[test]
    fn web_options_parse() {
        let o = parse_cli_args(["--web", "--web-root", "/x", "--port", "5000"]).unwrap();
        assert!(o.web);
        assert_eq!(o.web_root, Some(PathBuf::from("/x")));
        assert_eq!(o.port, 5000);
        let o = parse_cli_args(["--web", "--web-root=/x", "--port=0"]).unwrap();
        assert_eq!(o.web_root, Some(PathBuf::from("/x")));
        assert_eq!(o.port, 0);
        let o = parse_cli_args(["Lan"]).unwrap();
        assert!(!o.web);
        assert_eq!(o.web_root, None);
        assert_eq!(o.port, 47913);
        assert_eq!(parse_cli_args(["--port", "0"]).unwrap().port, 0);
    }

    #[test]
    fn web_options_are_checked() {
        assert_eq!(
            parse_cli_args(["--web"]).unwrap_err(),
            "--web needs --web-root DIR"
        );
        for bad in ["x", "-1", "65536", ""] {
            assert!(parse_cli_args(["--port", bad]).is_err(), "{bad:?}");
        }
        assert!(parse_cli_args(["--port"]).is_err());
        assert!(parse_cli_args(["--web-root"]).is_err());
        assert!(parse_cli_args(["--web", "--web-root="]).is_err());
    }

    #[test]
    fn usage_lists_the_web_options() {
        let text = usage_text();
        for line in [
            "      --web                      Serve the web app instead of the terminal UI",
            "      --web-root <DIR>           The built web app (with --web)",
            "      --port <N>                 Web port (default 47913)",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}");
        }
    }
}
