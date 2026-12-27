//! dm-messenger-connector: discreet-messenger's connector for a personal Messenger account.
//! AGPL-3.0-only (see LICENSE and README.md). It runs as its own process; the TUI talks to it
//! over stdin/stdout and never links it.

mod e2ee;
mod engine;
mod login;
mod logout;
mod map;
mod run;
mod session;
mod settings;
mod web;
mod wire;

use std::path::PathBuf;

const USAGE: &str = "\
usage: dm-messenger-connector [--session PATH] <command>

commands:
  run               speak the connector protocol on stdin/stdout (the TUI starts this)
  login [--replace] open Chrome, sign in by hand, save the session
  check             report whether the saved session is signed in
  setup-e2ee        set up encrypted chats (once; login offers it)
  logout [--force]  remove this app's encrypted-chat device from Messenger, then delete
                    the keys, stored encrypted messages, saved session and the sign-in
                    browser profile (Meta keeps the
                    browser login listed until you log it out in its own settings);
                    --force deletes even when the device cannot be removed
  path              print where the session is kept
  browser           print the browser login would open, or why none was found

The session file defaults to $DM_MESSENGER_SESSION, else
$XDG_CONFIG_HOME/discreet-messenger/messenger/session.json (~/.config/... without XDG_CONFIG_HOME).";

#[tokio::main]
async fn main() {
    std::process::exit(real_main().await);
}

async fn real_main() -> i32 {
    let mut args = std::env::args().skip(1);
    let mut session: Option<PathBuf> = None;
    let mut command: Option<String> = None;
    let mut replace = false;
    let mut force = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--session" => match args.next() {
                Some(p) if !p.is_empty() && !p.starts_with('-') => session = Some(p.into()),
                _ => {
                    eprintln!("--session needs a file path\n\n{USAGE}");
                    return 64;
                }
            },
            "--replace" => replace = true,
            "--force" => force = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return 0;
            }
            "--version" => {
                println!("dm-messenger-connector {}", env!("CARGO_PKG_VERSION"));
                return 0;
            }
            c if command.is_none() && !c.starts_with('-') => command = Some(c.to_owned()),
            other => {
                eprintln!("unknown argument {other:?}\n\n{USAGE}");
                return 64;
            }
        }
    }
    let Some(path) = session.or_else(session::default_path) else {
        eprintln!("cannot tell where to keep the session: HOME is not set");
        return 1;
    };
    match command.as_deref() {
        Some("run") => run::run(&path).await,
        Some("login") if path.exists() && !replace => {
            println!("{}", login::already_signed_in_text(&path));
            offer_setup(&path).await
        }
        Some("setup-e2ee") => setup_e2ee(&path).await,
        Some("login") => match login::run(&path, replace).await {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("login failed: {e:#}");
                1
            }
        },
        Some("check") => check(&path).await,
        Some("logout") if path.exists() && session::load(&path).is_ok() => {
            logout(&path, force).await
        }
        Some("logout") => {
            let code = match session::forget(&path) {
                Ok(true) => {
                    println!(
                        "removed {}; Meta still lists this login until you log it out in its \
                         own security settings (the list of devices you're logged in on)",
                        path.display()
                    );
                    0
                }
                Ok(false) => {
                    println!("no saved session at {}", path.display());
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            };
            if forget_browser_profile() { code } else { 1 }
        }
        Some("browser") => match login::find_chrome() {
            Ok(p) => {
                println!("{}", p.display());
                0
            }
            Err(e) => {
                eprintln!("{e:#}");
                1
            }
        },
        Some("path") => {
            println!("{}", path.display());
            0
        }
        _ => {
            eprintln!("{USAGE}");
            64
        }
    }
}

/// Whether `login` should offer to set up encrypted chats: until a device is registered.
pub fn setup_offer(described: &str) -> bool {
    let device = described
        .strip_prefix("encrypted chats: device ")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    !device
}

fn e2ee_paths(path: &std::path::Path, account: &str) -> e2ee::register::StorePaths {
    e2ee::register::StorePaths::for_session(path, account)
}

/// After `login` on a signed-in session: offers the setup when encrypted chats are not set up.
async fn offer_setup(path: &std::path::Path) -> i32 {
    use std::io::{BufRead, IsTerminal, Write};
    let Ok(s) = session::load(path) else {
        return 0;
    };
    if !setup_offer(&e2ee::register::describe(
        &e2ee_paths(path, &s.account),
        &s.account,
    )) {
        return 0;
    }
    if !std::io::stdin().is_terminal() {
        println!("To set up encrypted chats: ./discreet-messenger setup-e2ee");
        return 0;
    }
    print!("Set up encrypted chats now? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    let _ = std::io::stdin().lock().read_line(&mut answer);
    if answer.trim().eq_ignore_ascii_case("y") {
        setup_e2ee(path).await
    } else {
        0
    }
}

/// Registers this app as an encrypted-chat device: at most one request.
async fn setup_e2ee(path: &std::path::Path) -> i32 {
    let fail = |why: &str| {
        eprintln!("{why}");
        1
    };
    let s = match session::load(path) {
        Ok(s) => s,
        Err(e) => return fail(&e.to_string()),
    };
    let _lock = match session::lock(path) {
        Ok(l) => l,
        Err(session::SessionError::InUse) => {
            return fail(
                "quit discreet-messenger (terminal or web) first: it is using the session",
            );
        }
        Err(e) => return fail(&e.to_string()),
    };
    let web = match web::Web::new() {
        Ok(w) => w,
        Err(e) => return fail(&format!("{e:#}")),
    };
    // Cookies this load rotates are not saved: the next `run` loads the page again.
    let mut jar = s.jar.clone();
    let auth = match web.home(&mut jar).await {
        Ok(web::Home {
            e2ee: Some(auth), ..
        }) => auth,
        Ok(web::Home { state, .. }) if state != web::PageState::Active => {
            return fail(&format!(
                "cannot set up encrypted chats: {}",
                state.explain()
            ));
        }
        Ok(_) => {
            return fail("cannot set up encrypted chats: the Messenger page did not offer them");
        }
        Err(e) => return fail(&format!("{e:#}")),
    };
    let icdc = match e2ee::register::Icdc::new() {
        Ok(i) => i,
        Err(e) => return fail(&format!("{e:#}")),
    };
    match e2ee::register::setup(&e2ee_paths(path, &s.account), &s.account, &auth, &icdc).await {
        Ok(device) => {
            println!("encrypted chats are set up (device {device})");
            0
        }
        Err(why) => fail(&format!("encrypted chats were not set up: {why}")),
    }
}

/// Deletes the sign-in browser profile, which stays signed in to Facebook after `login`
/// (deleting the session alone left that login on disk). False when it could not be removed.
fn forget_browser_profile() -> bool {
    match login::forget_profile() {
        Ok(true) => {
            println!("removed the sign-in browser profile, with the Facebook login it kept");
            true
        }
        Ok(false) => true,
        Err(e) => {
            eprintln!("the sign-in browser profile was not removed: {e:#}");
            false
        }
    }
}

/// `logout` of a readable session: the device first, then everything on disk.
async fn logout(path: &std::path::Path, force: bool) -> i32 {
    let s = match session::load(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let _lock = match session::lock(path) {
        Ok(l) => l,
        Err(session::SessionError::InUse) => {
            eprintln!("quit discreet-messenger (terminal or web) first: it is using the session");
            return 1;
        }
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let paths = logout::Paths {
        session: path.to_owned(),
        store: e2ee::store::Store::path_for(path, &s.account),
        messages: e2ee::data_dir().map(|d| d.join("e2ee-messages").join(e2ee::h16(&s.account))),
    };
    let remove = async |store: &mut e2ee::store::Store| {
        let web = web::Web::new().map_err(|_| logout::Unremoved::Offline)?;
        let mut jar = s.jar.clone();
        match web.home(&mut jar).await {
            Ok(web::Home {
                e2ee: Some(auth), ..
            }) => e2ee::link::remove_this_device(&auth, store).await,
            Ok(web::Home { state, .. }) if state != web::PageState::Active => {
                Err(logout::Unremoved::SignedOut)
            }
            Ok(_) => Err(logout::Unremoved::Refused),
            Err(_) => Err(logout::Unremoved::Offline),
        }
    };
    match logout::logout_with(&paths, &s.account, force, remove).await {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            let profile_ok = forget_browser_profile();
            println!(
                "Meta still lists this browser login until you log it out in its own security \
                 settings (the list of devices you're logged in on)"
            );
            if profile_ok { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

async fn check(path: &std::path::Path) -> i32 {
    let mut s = match session::load(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let web = match web::Web::new() {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{e:#}");
            return 1;
        }
    };
    println!(
        "{}",
        e2ee::register::describe(&e2ee_paths(path, &s.account), &s.account)
    );
    let before = s.jar.to_json();
    match web.home(&mut s.jar).await {
        Ok(web::Home { state, config, .. }) => {
            // Cookies Meta rotated while answering are kept, as `run` keeps them.
            // Only when no running app holds the session: that one saves its own.
            if state == web::PageState::Active
                && s.jar.to_json() != before
                && let Ok(_lock) = session::lock(path)
                && let Err(e) = session::save_rotation(&s)
            {
                eprintln!("rotated cookies not saved: {e}");
            }
            println!(
                "account {}: {} ({:?}{})",
                s.account,
                state.explain(),
                state,
                if config.is_some() {
                    ", client config found"
                } else {
                    ""
                }
            );
            i32::from(state != web::PageState::Active)
        }
        Err(e) => {
            eprintln!("{e:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_offers_setup_until_a_device_is_registered() {
        assert!(!setup_offer("encrypted chats: device 7"));
        assert!(!setup_offer("encrypted chats: device 122"));
        for d in [
            "encrypted chats: not set up yet",
            "encrypted chats: waiting for setup",
            "encrypted chats: device removed: set up again with ./discreet-messenger login",
            "encrypted chats: keys unreadable",
            "encrypted chats: device ",
        ] {
            assert!(setup_offer(d), "{d}");
        }
    }
}
