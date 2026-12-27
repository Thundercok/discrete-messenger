//! `logout [--force]`: removes this app's encrypted-chat device from Messenger, then deletes
//! the keys, the stored encrypted messages and the session. When the removal fails nothing is
//! deleted, unless `--force`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::e2ee::store::{Registration, Store};

/// How long the removal may take before it counts as offline.
pub const REMOVE_TIMEOUT: Duration = Duration::from_secs(20);

pub const STAYS_LISTED: &str =
    "the encrypted-chat device stays listed in Messenger's settings until you remove it there";

/// Why the device could not be removed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unremoved {
    Offline,
    SignedOut,
    Refused,
}

impl Unremoved {
    fn word(self) -> &'static str {
        match self {
            Unremoved::Offline => "offline",
            Unremoved::SignedOut => "signed out",
            Unremoved::Refused => "refused",
        }
    }
}

/// What `logout` deletes.
pub struct Paths {
    pub session: PathBuf,
    pub store: PathBuf,
    /// This account's folder of stored encrypted messages.
    pub messages: Option<PathBuf>,
}

/// Deletes the store, the stored messages and the session. Writes the marker that keeps the
/// spike's device from being taken over again once a store has existed.
fn delete_all(paths: &Paths, had_store: bool) -> Result<(), String> {
    let gone = |p: &Path| match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not delete {}: {e}", p.display())),
    };
    if had_store {
        let marker = crate::e2ee::register::logged_out_marker(&paths.store);
        std::fs::write(&marker, b"")
            .map_err(|e| format!("could not write {}: {e}", marker.display()))?;
    }
    // The session first: if a later delete fails, no start can sign in and register anew.
    gone(&paths.session)?;
    if let Some(dir) = &paths.messages {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("could not delete {}: {e}", dir.display())),
        }
    }
    // Keys of a device the server rejected are archived beside the store as
    // `<store name>.rejected-<secs>` (Store::archive_and_recreate): private keys too.
    for old in rejected_archives(&paths.store) {
        gone(&old)?;
    }
    gone(&paths.store)
}

/// The archives `Store::archive_and_recreate` left beside `store`.
fn rejected_archives(store: &Path) -> Vec<std::path::PathBuf> {
    let (Some(dir), Some(name)) = (
        store.parent().filter(|d| !d.as_os_str().is_empty()),
        store.file_name().and_then(|n| n.to_str()),
    ) else {
        return Vec::new();
    };
    let prefix = format!("{name}.rejected-");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(&prefix))
        })
        .map(|e| e.path())
        .collect()
}

/// The lines to print on success, or the error. `remove` asks the server to forget the
/// device of a registered store; it is not called for any other store.
pub async fn logout_with(
    paths: &Paths,
    account: &str,
    force: bool,
    remove: impl AsyncFnOnce(&mut Store) -> Result<(), Unremoved>,
) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let (had_store, registered) = match Store::load(&paths.store, account) {
        Ok(Some(s)) => {
            let registered = matches!(s.registration(), Registration::Registered { .. });
            (true, registered.then_some(s))
        }
        Ok(None) => (false, None),
        Err(e) if force => {
            lines.push(format!("the encrypted-chat keys were unreadable ({e})"));
            lines.push(STAYS_LISTED.into());
            (true, None)
        }
        Err(e) => {
            return Err(format!(
                "could not read this app's encrypted-chat keys ({e}); nothing was deleted. \
                 Run: ./discreet-messenger logout --force"
            ));
        }
    };
    if let Some(mut store) = registered {
        let outcome = tokio::time::timeout(REMOVE_TIMEOUT, remove(&mut store))
            .await
            .unwrap_or(Err(Unremoved::Offline));
        match outcome {
            Ok(()) => lines.push("removed this app's encrypted-chat device from Messenger".into()),
            Err(_) if force => lines.push(STAYS_LISTED.into()),
            Err(why) => {
                return Err(format!(
                    "could not remove this app's encrypted-chat device ({}); nothing was \
                     deleted. Try again online, or run: ./discreet-messenger logout --force",
                    why.word()
                ));
            }
        }
    }
    delete_all(paths, had_store)?;
    lines.push(format!("removed {}", paths.session.display()));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2ee::recv::test_support::tempdir;

    fn setup(tag: &str, registered: bool) -> Paths {
        let d = tempdir(tag);
        let paths = Paths {
            session: d.join("session.json"),
            store: d.join("e2ee.json"),
            messages: Some(d.join("messages/acct")),
        };
        std::fs::write(&paths.session, "{}").unwrap();
        std::fs::create_dir_all(paths.messages.as_ref().unwrap()).unwrap();
        std::fs::write(paths.messages.as_ref().unwrap().join("c.jsonl"), "x").unwrap();
        let mut s = Store::create_pending(&paths.store, "100").unwrap();
        if registered {
            let device_uuid = s.device_uuid().to_owned();
            s.set_registration(Registration::Registered {
                device_uuid,
                wa_device_id: 122,
            })
            .unwrap();
        }
        paths
    }

    fn all_there(p: &Paths) -> bool {
        p.session.exists() && p.store.exists() && p.messages.as_ref().unwrap().exists()
    }

    fn all_gone(p: &Paths) -> bool {
        !p.session.exists() && !p.store.exists() && !p.messages.as_ref().unwrap().exists()
    }

    #[tokio::test]
    async fn logout_keeps_everything_when_removal_fails_and_force_deletes() {
        for why in [Unremoved::Offline, Unremoved::SignedOut, Unremoved::Refused] {
            let p = setup("logout-fail", true);
            let err = logout_with(&p, "100", false, async |_: &mut Store| Err(why))
                .await
                .unwrap_err();
            assert!(err.contains(why.word()), "{err}");
            assert!(err.contains("nothing was deleted"), "{err}");
            assert!(err.contains("logout --force"), "{err}");
            assert!(all_there(&p));
            let lines = logout_with(&p, "100", true, async |_: &mut Store| Err(why))
                .await
                .unwrap();
            assert!(lines.iter().any(|l| l == STAYS_LISTED), "{lines:?}");
            assert!(all_gone(&p));
        }
    }

    #[tokio::test]
    async fn logout_removes_a_registered_device_then_deletes() {
        let p = setup("logout-ok", true);
        let mut asked = None;
        let lines = logout_with(&p, "100", false, async |s: &mut Store| {
            asked = Some(s.registration().clone());
            Ok(())
        })
        .await
        .unwrap();
        assert!(matches!(
            asked,
            Some(Registration::Registered {
                wa_device_id: 122,
                ..
            })
        ));
        assert!(!lines.iter().any(|l| l == STAYS_LISTED));
        assert!(all_gone(&p));
        assert!(crate::e2ee::register::logged_out_marker(&p.store).exists());
    }

    #[tokio::test]
    async fn a_store_that_cannot_be_deleted_still_signs_out() {
        // The device is gone from the server; a session left behind would register a new one.
        let p = setup("logout-stuck", true);
        let store = p.store.clone();
        let err = logout_with(&p, "100", false, async |_: &mut Store| {
            std::fs::remove_file(&store).unwrap();
            std::fs::create_dir_all(store.join("stuck")).unwrap();
            Ok(())
        })
        .await
        .unwrap_err();
        assert!(err.contains("could not delete"), "{err}");
        assert!(!p.session.exists(), "the session must go first");
    }

    #[tokio::test]
    async fn a_pending_or_missing_store_is_deleted_without_a_request() {
        let p = setup("logout-pending", false);
        logout_with(
            &p,
            "100",
            false,
            async |_: &mut Store| -> Result<(), Unremoved> {
                panic!("no request for a store without a device")
            },
        )
        .await
        .unwrap();
        assert!(all_gone(&p));
        // No store at all: the session still goes, and no marker is left.
        let d = tempdir("logout-none");
        let p = Paths {
            session: d.join("session.json"),
            store: d.join("e2ee.json"),
            messages: None,
        };
        std::fs::write(&p.session, "{}").unwrap();
        logout_with(&p, "100", false, async |_: &mut Store| Ok(()))
            .await
            .unwrap();
        assert!(!p.session.exists());
        assert!(!crate::e2ee::register::logged_out_marker(&p.store).exists());
    }

    #[tokio::test]
    async fn archived_keys_of_a_rejected_device_are_deleted_too() {
        let p = setup("logout-archived", false);
        let name = p.store.file_name().unwrap().to_str().unwrap().to_owned();
        let archived = p
            .store
            .with_file_name(format!("{name}.rejected-1766000000"));
        std::fs::write(&archived, "{}").unwrap();
        let other = p.store.with_file_name("e2ee-other.json.rejected-1");
        std::fs::write(&other, "{}").unwrap();
        logout_with(&p, "100", false, async |_: &mut Store| Ok(()))
            .await
            .unwrap();
        assert!(all_gone(&p));
        assert!(
            !archived.exists(),
            "an archived private key survived logout"
        );
        assert!(other.exists(), "another account's archive is not touched");
    }
}
