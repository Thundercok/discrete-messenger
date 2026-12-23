//! The machine's own tools: opener, clipboard, notifications and bell.

/// `DM_BELL=0` turns the bell for incoming messages off.
/// `DM_NOTIFY=1`: a desktop notification through the terminal (OSC 9: iTerm2, kitty,
/// WezTerm, Ghostty). Off by default: other terminals may print it or ignore it.
pub(super) fn notify_enabled() -> bool {
    crate::settings::var("NOTIFY").is_some_and(|v| v == "1")
}

pub(super) fn bell_enabled() -> bool {
    crate::settings::var("BELL").is_none_or(|v| v != "0")
}

pub(super) fn open_path(path: &std::path::Path) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// The clipboard program of the machine the user sits at, if this runs on it: pbcopy on
/// macOS, wl-copy or xclip on a Linux desktop, nothing over SSH (it would fill the server's).
pub(super) fn clipboard_command(
    macos: bool,
    ssh: bool,
    wayland: bool,
    x11: bool,
) -> Option<(&'static str, &'static [&'static str])> {
    match () {
        _ if ssh => None,
        _ if macos => Some(("pbcopy", &[])),
        _ if wayland => Some(("wl-copy", &[])),
        _ if x11 => Some(("xclip", &["-selection", "clipboard"])),
        _ => None,
    }
}

/// Puts `text` on the system clipboard; false when there is no clipboard program here or it
/// failed (OSC 52 through the terminal is then the only way).
pub(super) fn copy_locally(text: &str) -> bool {
    use std::io::Write;
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    let Some((prog, args)) = clipboard_command(
        cfg!(target_os = "macos"),
        set("SSH_CONNECTION") || set("SSH_TTY"),
        set("WAYLAND_DISPLAY"),
        set("DISPLAY"),
    ) else {
        return false;
    };
    let Ok(mut child) = std::process::Command::new(prog)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && wrote
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn copy_uses_the_local_clipboard_only_on_the_users_own_machine() {
        assert_eq!(
            clipboard_command(true, false, false, false).unwrap().0,
            "pbcopy"
        );
        assert_eq!(
            clipboard_command(false, false, true, true).unwrap().0,
            "wl-copy"
        );
        assert_eq!(
            clipboard_command(false, false, false, true).unwrap().0,
            "xclip"
        );
        assert_eq!(
            clipboard_command(true, true, false, false),
            None,
            "over SSH"
        );
        assert_eq!(clipboard_command(false, false, false, false), None);
    }
}
