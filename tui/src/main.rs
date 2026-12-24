mod aio_core;
mod app;
mod cli;
mod connector;
mod direct;
mod platform;
mod settings;
#[cfg(test)]
pub(crate) mod testkit;
mod ui;
mod view;
mod web;

use crossterm::{
    event::{DisableBracketedPaste, DisableFocusChange},
    execute,
    terminal::{disable_raw_mode, LeaveAlternateScreen},
};
use std::{env, io, path::PathBuf};

use app::{App, Connectors, Focus, UiExit};
use cli::{parse_cli_args, usage_text, CliOptions};
use platform::Platform;
use ui::{run_fullscreen, run_inline};

fn main() {
    // Display, not the Debug form `?` on main would print (`Custom { kind: NotFound, … }`).
    if let Err(e) = run() {
        eprintln!("discreet-messenger-tui: {e}");
        std::process::exit(1);
    }
}

fn run() -> io::Result<()> {
    let opts = match parse_cli_args(env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("discreet-messenger-tui: {e}");
            std::process::exit(2);
        }
    };

    if opts.show_version {
        println!("discreet-messenger-tui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if opts.show_help {
        print!("{}", usage_text());
        return Ok(());
    }
    if opts.web {
        // No terminal UI: the bridge serves the web app until SIGINT or SIGTERM.
        let (connectors, start_errors) = start_connectors(&opts)?;
        return web::run(&opts, connectors, start_errors);
    }

    // Restore the terminal if anything panics.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableFocusChange,
            LeaveAlternateScreen
        );
        let _ = disable_raw_mode();
        default_hook(info);
    }));

    run_direct(&opts)
}

/// `$DM_MESSENGER_CONNECTOR`, else the connector built next to this binary in the same
/// checkout, else `dm-messenger-connector` on PATH.
fn connector_program() -> String {
    if let Some(p) = settings::var("MESSENGER_CONNECTOR") {
        if !p.trim().is_empty() {
            return p;
        }
    }
    let built = env::current_exe().ok().and_then(|exe| {
        // <repo>/tui/target/<profile>/discreet-messenger-tui
        let repo = exe.parent()?.parent()?.parent()?.parent()?.to_path_buf();
        let p: PathBuf = repo.join("connectors/messenger/target/release/dm-messenger-connector");
        p.is_file().then_some(p)
    });
    built
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "dm-messenger-connector".into())
}

/// What to tell someone whose connector would not start: the cause, and the one step that
/// fixes the usual causes.
fn connector_start_error(platform: Platform, program: &str, e: &io::Error) -> String {
    let fix = match (e.kind(), platform) {
        (io::ErrorKind::NotFound, Platform::Messenger) => {
            ": it is not built yet. ./discreet-messenger builds it, or run cargo build \
             --release in connectors/messenger, or set DM_MESSENGER_CONNECTOR to its path"
                .to_string()
        }
        (io::ErrorKind::NotFound, p) => {
            format!(
                ": it is not there. Give its path with --connector {}=PATH",
                p.name()
            )
        }
        (io::ErrorKind::PermissionDenied, _) => ": it is not executable (chmod +x it)".into(),
        _ => String::new(),
    };
    format!(
        "cannot start the {} connector ({program}): {e}{fix}",
        platform.label()
    )
}

/// Starts each connector named on the command line (else Messenger's). One that will not
/// start is reported in the app and kept, stopped; none starting at all is an error.
fn start_connectors(opts: &CliOptions) -> io::Result<(Connectors, Vec<(Platform, String)>)> {
    let wanted = if opts.connectors.is_empty() {
        vec![(Platform::Messenger, connector_program())]
    } else {
        opts.connectors.clone()
    };
    let mut list = Vec::new();
    let mut errors = Vec::new();
    let mut kind = io::ErrorKind::Other;
    let args = ["run".to_string()];
    for (platform, program) in wanted {
        match direct::Direct::start(platform, &program, &args) {
            Ok(d) => list.push((platform, d)),
            Err(e) => {
                kind = e.kind();
                errors.push((platform, connector_start_error(platform, &program, &e)));
                // Kept, stopped, so it has a status dot and /reconnect can start it.
                list.push((
                    platform,
                    direct::Direct::unstarted(platform, &program, &args),
                ));
            }
        }
    }
    if errors.len() == list.len() {
        let why: Vec<String> = errors.into_iter().map(|(_, e)| e).collect();
        return Err(io::Error::new(kind, why.join("\n")));
    }
    Ok((Connectors { list }, errors))
}

/// Every connector's chats in one app.
fn run_direct(opts: &CliOptions) -> io::Result<()> {
    let (connectors, start_errors) = start_connectors(opts)?;
    let mut app = App::new(
        !opts.sidebar,
        opts.initial_chat.clone(),
        opts.platform_filter,
        opts.inline_lines,
        connectors,
        start_errors,
    );
    let mut fullscreen = opts.sidebar;
    let res = loop {
        let exit = if fullscreen {
            app.show_sidebar = true;
            run_fullscreen(&mut app)
        } else {
            app.focus = Focus::Input;
            run_inline(&mut app)
        };
        match exit {
            Ok(UiExit::Quit) => break Ok(()),
            Ok(UiExit::SwitchMode) => fullscreen = !fullscreen,
            Err(e) => break Err(e),
        }
    };
    let note = if res.is_ok() {
        app.quit_note(std::time::Duration::from_secs(3))
    } else {
        None
    };
    // Dropping the app stops the connector (shutdown, then kill after 2 s).
    drop(app);
    for line in note.iter().flat_map(|n| n.lines()) {
        eprintln!("discreet-messenger-tui: {line}");
    }
    res
}

#[cfg(test)]
mod connector_error_tests {
    use super::connector_start_error;
    use crate::platform::Platform;
    use std::io;

    #[test]
    fn a_missing_connector_says_how_to_build_it() {
        let e = io::Error::from(io::ErrorKind::NotFound);
        let msg = connector_start_error(Platform::Messenger, "dm-messenger-connector", &e);
        assert!(msg.contains("not built yet"), "{msg}");
        assert!(msg.contains("./discreet-messenger builds it"), "{msg}");
        assert!(msg.contains("DM_MESSENGER_CONNECTOR"), "{msg}");
        let e = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(connector_start_error(Platform::Messenger, "x", &e).contains("chmod +x"));
        let e = io::Error::other("boom");
        assert_eq!(
            connector_start_error(Platform::Messenger, "x", &e),
            "cannot start the Messenger connector (x): boom"
        );
        let e = io::Error::from(io::ErrorKind::NotFound);
        let msg = connector_start_error(Platform::Discord, "/opt/d", &e);
        assert!(
            msg.starts_with("cannot start the Discord connector (/opt/d)"),
            "{msg}"
        );
        assert!(msg.contains("--connector discord=PATH"), "{msg}");
    }
}
