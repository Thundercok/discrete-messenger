//! Registering this app as an encrypted-chat device (ICDC `fb_register_v2`), and the rules that
//! keep it to one device per account: see the spec's "Device lifecycle".

use std::path::{Path, PathBuf};

use anyhow::Context;
use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::Value;

use super::auth::E2eeAuth;
use super::store::{Registration, Store, StoreError};
use super::{data_dir, elog, h8};

pub const ICDC_URL: &str = "https://reg-e2ee.facebook.com/v2/fb_register_v2";
const ORIGIN: &str = "https://www.messenger.com";

/// The registration form, field order as the web client sends it. Holds the CAT: never log it.
pub fn icdc_form(auth: &E2eeAuth, store: &Store) -> Vec<(&'static str, String)> {
    let (spk_id, spk_pub, spk_sig) = store.signed_prekey();
    vec![
        ("fbid", auth.fbid.clone()),
        ("fb_cat", auth.cat.clone()),
        ("app_id", auth.app_id.clone()),
        ("device_id", store.device_uuid().to_owned()),
        ("e_regid", B64.encode(store.registration_id().to_be_bytes())),
        ("e_keytype", B64.encode([5u8])),
        ("e_ident", B64.encode(store.identity_public())),
        ("e_skey_id", B64.encode(&spk_id.to_be_bytes()[1..])),
        ("e_skey_val", B64.encode(spk_pub)),
        ("e_skey_sig", B64.encode(spk_sig)),
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub enum IcdcError {
    Network,
    Http(u16),
    Refused(i64),
    Malformed,
}

impl std::fmt::Display for IcdcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network => write!(
                f,
                "the encrypted-chat setup request did not reach Messenger"
            ),
            Self::Http(code) => write!(
                f,
                "Messenger answered the encrypted-chat setup with HTTP {code}"
            ),
            Self::Refused(code) => write!(
                f,
                "Messenger refused the encrypted-chat device (status {code})"
            ),
            Self::Malformed => write!(
                f,
                "Messenger's answer to the encrypted-chat setup was not understood"
            ),
        }
    }
}

pub fn parse_icdc(status: u16, body: &str) -> Result<u32, IcdcError> {
    if !(200..300).contains(&status) {
        return Err(IcdcError::Http(status));
    }
    let v: Value = serde_json::from_str(body).map_err(|_| IcdcError::Malformed)?;
    match v.get("status").and_then(Value::as_i64) {
        Some(200) => {}
        Some(other) => return Err(IcdcError::Refused(other)),
        None => return Err(IcdcError::Malformed),
    }
    v.get("wa_device_id")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(IcdcError::Malformed)
}

#[async_trait]
pub trait Registrar: Sync {
    async fn register(&self, auth: &E2eeAuth, store: &Store) -> Result<u32, IcdcError>;
}

/// The real registrar: one POST, no cookies (the CAT is the credential).
pub struct Icdc {
    http: reqwest::Client,
}

impl Icdc {
    pub fn new() -> anyhow::Result<Icdc> {
        let http = reqwest::Client::builder()
            .user_agent(messenger_client::gateway::USER_AGENT)
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .context("building the HTTP client")?;
        Ok(Icdc { http })
    }
}

#[async_trait]
impl Registrar for Icdc {
    async fn register(&self, auth: &E2eeAuth, store: &Store) -> Result<u32, IcdcError> {
        let resp = self
            .http
            .post(ICDC_URL)
            .header(
                "Content-Type",
                "application/x-www-form-urlencoded; charset=UTF-8",
            )
            .header("accept-language", "en-US,en;q=0.9")
            .header("sec-fetch-dest", "empty")
            .header("sec-fetch-mode", "cors")
            .header("sec-fetch-site", "cross-site")
            .header("origin", ORIGIN)
            .header("referer", format!("{ORIGIN}/"))
            .form(&icdc_form(auth, store))
            .send()
            .await
            .map_err(|_| IcdcError::Network)?;
        let status = resp.status().as_u16();
        let body = resp.text().await.map_err(|_| IcdcError::Network)?;
        let out = parse_icdc(status, &body);
        match &out {
            Ok(id) => elog!("registered device {id} for {}", h8(&auth.fbid)),
            Err(e) => elog!("registration for {} failed: {e}", h8(&auth.fbid)),
        }
        out
    }
}

pub struct StorePaths {
    pub store: PathBuf,
    /// The spike's `device.json`, read once to take over its device instead of adding one.
    pub spike: Option<PathBuf>,
}

impl StorePaths {
    pub fn for_session(session_path: &Path, account: &str) -> StorePaths {
        StorePaths {
            store: Store::path_for(session_path, account),
            spike: data_dir().map(|d| d.join("e2ee-spike/device.json")),
        }
    }
}

/// Why the encrypted link is off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Off {
    NeedsSetup,
    Removed,
    /// The login was refused with a fresh page: the device is kept for the next start.
    Refused,
    NewerStore,
    Unreadable,
}

impl Off {
    pub fn note(self) -> &'static str {
        match self {
            Off::NeedsSetup => {
                "encrypted chats are not set up: run ./discreet-messenger login, or Settings → Set up encrypted chats"
            }
            Off::Removed => {
                "this app's encrypted-chat device was removed: set it up again with ./discreet-messenger login"
            }
            Off::Refused => {
                "encrypted chats were refused by the server: sign in to Messenger again, then restart discreet-messenger"
            }
            Off::NewerStore => {
                "encrypted-chat keys were saved by a newer version: update discreet-messenger"
            }
            Off::Unreadable => "encrypted-chat keys cannot be read: see the connector log",
        }
    }
}

fn off_for(e: &StoreError) -> Off {
    match e {
        StoreError::Newer { .. } => Off::NewerStore,
        other => {
            elog!("{other}");
            Off::Unreadable
        }
    }
}

/// Left by `logout` beside the store: the spike's device was removed, so it is never taken
/// over again.
pub fn logged_out_marker(store: &Path) -> PathBuf {
    store.with_extension("logged-out")
}

/// The spike's device, when it is this account's and registered. A spike file that exists
/// but cannot be read is an error, so a second device is never added beside it.
fn import(paths: &StorePaths, account: &str) -> Result<Option<Store>, StoreError> {
    match &paths.spike {
        Some(_) if logged_out_marker(&paths.store).exists() => Ok(None),
        Some(spike) => Store::import_spike(spike, &paths.store, account),
        None => Ok(None),
    }
}

/// One request; the store is Registered and saved on success, unchanged otherwise.
async fn register_now<R: Registrar>(
    store: &mut Store,
    auth: &E2eeAuth,
    reg: &R,
) -> Result<u32, IcdcError> {
    let id = reg.register(auth, store).await?;
    let device_uuid = store.device_uuid().to_owned();
    if let Err(e) = store.set_registration(Registration::Registered {
        device_uuid,
        wa_device_id: id,
    }) {
        // Registered server-side but not saved: the next setup retries with the same uuid and
        // keys, which the server answers with the same device.
        elog!("{e}");
    }
    Ok(id)
}

/// At start: the store to connect with, or why the link stays off. Registers only on the
/// very first start of an account (no store yet), and only once.
pub async fn prepare<R: Registrar>(
    paths: &StorePaths,
    account: &str,
    auth: &E2eeAuth,
    reg: &R,
) -> Result<Store, Off> {
    match Store::load(&paths.store, account) {
        Ok(Some(s)) => match s.registration() {
            Registration::Registered { .. } => Ok(s),
            Registration::Pending { .. } => Err(Off::NeedsSetup),
            Registration::Rejected { .. } => Err(Off::Removed),
        },
        Ok(None) => {
            if let Some(s) = import(paths, account).map_err(|e| off_for(&e))? {
                elog!("took over the spike's device for {}", h8(account));
                return Ok(s);
            }
            let mut store =
                Store::create_pending(&paths.store, account).map_err(|e| off_for(&e))?;
            match register_now(&mut store, auth, reg).await {
                Ok(_) => Ok(store),
                Err(_) => Err(Off::NeedsSetup),
            }
        }
        Err(e) => Err(off_for(&e)),
    }
}

/// The user's "set up encrypted chats": at most one request. Pending retries with the same
/// uuid and keys; Rejected archives the old keys and registers new ones.
pub async fn setup<R: Registrar>(
    paths: &StorePaths,
    account: &str,
    auth: &E2eeAuth,
    reg: &R,
) -> Result<u32, String> {
    let mut store = match Store::load(&paths.store, account) {
        Ok(Some(s)) => match s.registration().clone() {
            Registration::Registered { wa_device_id, .. } => return Ok(wa_device_id),
            Registration::Pending { .. } => s,
            Registration::Rejected { .. } => s.archive_and_recreate().map_err(|e| e.to_string())?,
        },
        Ok(None) => match import(paths, account).map_err(|e| e.to_string())? {
            Some(s) => {
                if let Registration::Registered { wa_device_id, .. } = s.registration() {
                    return Ok(*wa_device_id);
                }
                s
            }
            None => Store::create_pending(&paths.store, account).map_err(|e| e.to_string())?,
        },
        Err(StoreError::Newer { .. }) => return Err(Off::NewerStore.note().to_owned()),
        Err(e) => return Err(e.to_string()),
    };
    register_now(&mut store, auth, reg)
        .await
        .map_err(|e| e.to_string())
}

/// One line for `check`: the state of this account's encrypted-chat device.
pub fn describe(paths: &StorePaths, account: &str) -> String {
    match Store::load(&paths.store, account) {
        Ok(Some(s)) => match s.registration() {
            Registration::Registered { wa_device_id, .. } => {
                format!("encrypted chats: device {wa_device_id}")
            }
            Registration::Pending { .. } => "encrypted chats: waiting for setup".into(),
            Registration::Rejected { .. } => {
                "encrypted chats: device removed: set up again with ./discreet-messenger login"
                    .into()
            }
        },
        Ok(None) => "encrypted chats: not set up yet".into(),
        Err(StoreError::Newer { .. }) => Off::NewerStore.note().into(),
        Err(_) => Off::Unreadable.note().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::e2ee::store::{Registration, Store};
    use std::fs;
    use std::sync::Mutex;

    fn auth() -> E2eeAuth {
        E2eeAuth {
            fbid: "100".into(),
            app_id: "772021112871879".into(),
            cat: "SECRETCAT".into(),
            cat_expires_s: i64::MAX,
            revision: 1,
        }
    }

    #[derive(Default)]
    struct Seen {
        calls: usize,
        uuids: Vec<String>,
        idents: Vec<[u8; 32]>,
        pending_on_disk: Vec<bool>,
    }

    struct Fake {
        reply: Result<u32, IcdcError>,
        store_path: std::path::PathBuf,
        seen: Mutex<Seen>,
    }

    impl Fake {
        fn new(reply: Result<u32, IcdcError>, paths: &StorePaths) -> Fake {
            Fake {
                reply,
                store_path: paths.store.clone(),
                seen: Mutex::new(Seen::default()),
            }
        }
        fn calls(&self) -> usize {
            self.seen.lock().unwrap().calls
        }
    }

    #[async_trait::async_trait]
    impl Registrar for Fake {
        async fn register(&self, _auth: &E2eeAuth, store: &Store) -> Result<u32, IcdcError> {
            let on_disk = Store::load(&self.store_path, "100").ok().flatten();
            let mut s = self.seen.lock().unwrap();
            s.calls += 1;
            s.uuids.push(store.device_uuid().to_owned());
            s.idents.push(store.identity_public());
            s.pending_on_disk.push(matches!(
                on_disk.map(|d| d.registration().clone()),
                Some(Registration::Pending { .. })
            ));
            self.reply.clone()
        }
    }

    fn paths(tag: &str) -> StorePaths {
        let d = std::env::temp_dir().join(format!("dm-e2ee-reg-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        StorePaths {
            store: d.join("e2ee.json"),
            spike: Some(d.join("spike/device.json")),
        }
    }

    fn reg_of(p: &StorePaths) -> Registration {
        Store::load(&p.store, "100")
            .unwrap()
            .unwrap()
            .registration()
            .clone()
    }

    #[test]
    fn icdc_form_matches_the_spike_fields() {
        let p = paths("form");
        let s = Store::create_pending(&p.store, "100").unwrap();
        let form = icdc_form(&auth(), &s);
        let keys: Vec<&str> = form.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            keys,
            [
                "fbid",
                "fb_cat",
                "app_id",
                "device_id",
                "e_regid",
                "e_keytype",
                "e_ident",
                "e_skey_id",
                "e_skey_val",
                "e_skey_sig"
            ]
        );
        let get = |k: &str| form.iter().find(|(n, _)| *n == k).unwrap().1.clone();
        assert_eq!(get("e_keytype"), "BQ==");
        assert_eq!(get("e_skey_id"), "AAAB");
        assert_eq!(get("device_id"), s.device_uuid());
        assert_eq!(get("fb_cat"), "SECRETCAT");
    }

    #[test]
    fn icdc_reply_parsing() {
        assert_eq!(
            parse_icdc(200, r#"{"status":200,"wa_device_id":122}"#),
            Ok(122)
        );
        assert_eq!(
            parse_icdc(200, r#"{"status":400}"#),
            Err(IcdcError::Refused(400))
        );
        assert_eq!(parse_icdc(500, "{}"), Err(IcdcError::Http(500)));
        assert_eq!(parse_icdc(200, "<html>"), Err(IcdcError::Malformed));
        assert_eq!(
            parse_icdc(200, r#"{"status":200}"#),
            Err(IcdcError::Malformed)
        );
    }

    #[test]
    fn icdc_errors_never_quote_the_reply_or_cat() {
        for e in [
            IcdcError::Network,
            IcdcError::Http(500),
            IcdcError::Refused(400),
            IcdcError::Malformed,
        ] {
            let t = e.to_string();
            assert!(!t.contains("SECRETCAT") && !t.contains("<html>") && !t.is_empty());
        }
    }

    #[tokio::test]
    async fn first_start_registers_once_and_saves_pending_first() {
        let p = paths("first");
        let r = Fake::new(Ok(7), &p);
        let s = prepare(&p, "100", &auth(), &r).await.unwrap();
        assert!(matches!(
            s.registration(),
            Registration::Registered {
                wa_device_id: 7,
                ..
            }
        ));
        assert!(matches!(
            reg_of(&p),
            Registration::Registered {
                wa_device_id: 7,
                ..
            }
        ));
        assert_eq!(r.calls(), 1);
        assert_eq!(r.seen.lock().unwrap().pending_on_disk, vec![true]);
        // Started again: no second request.
        prepare(&p, "100", &auth(), &r).await.unwrap();
        assert_eq!(r.calls(), 1);
    }

    #[tokio::test]
    async fn pending_unreadable_or_newer_never_calls_the_registrar() {
        let p = paths("never");
        let r = Fake::new(Ok(7), &p);
        let mut s = Store::create_pending(&p.store, "100").unwrap();
        assert_eq!(
            prepare(&p, "100", &auth(), &r).await.err(),
            Some(Off::NeedsSetup)
        );
        let uuid = s.device_uuid().to_owned();
        s.set_registration(Registration::Rejected {
            device_uuid: uuid,
            wa_device_id: 7,
        })
        .unwrap();
        assert_eq!(
            prepare(&p, "100", &auth(), &r).await.err(),
            Some(Off::Removed)
        );
        let raw =
            fs::read_to_string(&p.store)
                .unwrap()
                .replacen("\"version\": 1", "\"version\": 2", 1);
        fs::write(&p.store, raw).unwrap();
        assert_eq!(
            prepare(&p, "100", &auth(), &r).await.err(),
            Some(Off::NewerStore)
        );
        fs::write(&p.store, "{").unwrap();
        assert_eq!(
            prepare(&p, "100", &auth(), &r).await.err(),
            Some(Off::Unreadable)
        );
        assert_eq!(r.calls(), 0);
    }

    #[tokio::test]
    async fn a_failed_first_request_leaves_pending() {
        let p = paths("failed");
        let r = Fake::new(Err(IcdcError::Network), &p);
        assert_eq!(
            prepare(&p, "100", &auth(), &r).await.err(),
            Some(Off::NeedsSetup)
        );
        assert!(matches!(reg_of(&p), Registration::Pending { .. }));
        assert_eq!(
            prepare(&p, "100", &auth(), &r).await.err(),
            Some(Off::NeedsSetup)
        );
        assert_eq!(r.calls(), 1);
    }

    #[tokio::test]
    async fn spike_device_is_imported_instead_of_registering() {
        let p = paths("spike");
        let spike = p.spike.clone().unwrap();
        fs::create_dir_all(spike.parent().unwrap()).unwrap();
        // A spike file is the store's own layout minus what the import fills in: build one
        // from a fresh store's keys.
        let donor = Store::create_pending(&spike.with_file_name("donor.json"), "100").unwrap();
        fs::write(
            &spike,
            crate::e2ee::store::tests_support::spike_json(&donor, 100, Some(122)),
        )
        .unwrap();
        let r = Fake::new(Ok(7), &p);
        let s = prepare(&p, "100", &auth(), &r).await.unwrap();
        assert!(matches!(
            s.registration(),
            Registration::Registered {
                wa_device_id: 122,
                ..
            }
        ));
        assert_eq!(s.identity_public(), donor.identity_public());
        assert_eq!(r.calls(), 0);

        // After a logout removed that device, it is never taken over again: a new one is
        // registered instead.
        fs::remove_file(&p.store).unwrap();
        fs::write(logged_out_marker(&p.store), b"").unwrap();
        let s = prepare(&p, "100", &auth(), &r).await.unwrap();
        assert!(matches!(
            s.registration(),
            Registration::Registered {
                wa_device_id: 7,
                ..
            }
        ));
        assert_ne!(s.identity_public(), donor.identity_public());
        assert_eq!(r.calls(), 1);
    }

    #[tokio::test]
    async fn setup_retries_with_the_same_uuid_and_keys() {
        let p = paths("retry");
        let s = Store::create_pending(&p.store, "100").unwrap();
        let r = Fake::new(Ok(9), &p);
        assert_eq!(setup(&p, "100", &auth(), &r).await, Ok(9));
        let seen = r.seen.lock().unwrap();
        assert_eq!(seen.calls, 1);
        assert_eq!(seen.uuids, vec![s.device_uuid().to_owned()]);
        assert_eq!(seen.idents, vec![s.identity_public()]);
        drop(seen);
        assert!(matches!(
            reg_of(&p),
            Registration::Registered {
                wa_device_id: 9,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn setup_after_rejection_archives_and_uses_new_keys() {
        let p = paths("rejected");
        let mut s = Store::create_pending(&p.store, "100").unwrap();
        let old = s.device_uuid().to_owned();
        s.set_registration(Registration::Rejected {
            device_uuid: old.clone(),
            wa_device_id: 7,
        })
        .unwrap();
        let r = Fake::new(Ok(8), &p);
        assert_eq!(setup(&p, "100", &auth(), &r).await, Ok(8));
        assert_eq!(r.calls(), 1);
        assert_ne!(r.seen.lock().unwrap().uuids[0], old);
        let dir = p.store.parent().unwrap();
        let archived = fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".rejected-")
            })
            .count();
        assert_eq!(archived, 1);
    }

    #[tokio::test]
    async fn setup_when_registered_makes_no_request() {
        let p = paths("registered");
        let mut s = Store::create_pending(&p.store, "100").unwrap();
        let u = s.device_uuid().to_owned();
        s.set_registration(Registration::Registered {
            device_uuid: u,
            wa_device_id: 5,
        })
        .unwrap();
        let r = Fake::new(Ok(8), &p);
        assert_eq!(setup(&p, "100", &auth(), &r).await, Ok(5));
        assert_eq!(r.calls(), 0);
        assert_eq!(describe(&p, "100"), "encrypted chats: device 5");
    }

    #[test]
    fn describe_names_each_state() {
        let p = paths("describe");
        assert_eq!(describe(&p, "100"), "encrypted chats: not set up yet");
        Store::create_pending(&p.store, "100").unwrap();
        assert_eq!(describe(&p, "100"), "encrypted chats: waiting for setup");
    }
}
