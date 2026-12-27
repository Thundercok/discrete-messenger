//! The encrypted-chat device of one account: keys and Signal state in one JSON file
//! (`e2ee-<h16 fbid>.json`, mode 0600, atomic replace) beside the session file.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use wacore_libsignal::protocol::{
    Direction, IdentityChange, IdentityKey, IdentityKeyPair, IdentityKeyStore, KeyPair,
    PreKeyBundle, PreKeyId, PreKeyRecord, PreKeyStore, PrivateKey, ProtocolAddress, PublicKey,
    SenderKeyName, SenderKeyRecord, SenderKeyStore, SessionRecord, SessionStore,
    SignalProtocolError, SignedPreKeyId, SignedPreKeyRecord, SignedPreKeyStore,
    error::Result as SResult,
};

use super::{elog, h8, h16};
use crate::session;

pub const STORE_VERSION: u32 = 1;
const PREKEYS: u32 = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Registration {
    Pending {
        device_uuid: String,
    },
    Registered {
        device_uuid: String,
        wa_device_id: u32,
    },
    Rejected {
        device_uuid: String,
        wa_device_id: u32,
    },
}

impl Registration {
    fn device_uuid(&self) -> &str {
        match self {
            Self::Pending { device_uuid }
            | Self::Registered { device_uuid, .. }
            | Self::Rejected { device_uuid, .. } => device_uuid,
        }
    }
}

#[derive(Debug)]
pub enum StoreError {
    /// Written by a newer version of this app: never touched, never re-registered over.
    Newer {
        found: u32,
    },
    Unreadable(String),
    /// Group or other users can read it.
    Exposed {
        mode: u32,
    },
    /// The file belongs to another account.
    OtherAccount,
    /// A store already exists where a new one was to be created.
    Exists,
    Write(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Newer { found } => write!(
                f,
                "encrypted-chat keys have format {found}, newer than this app"
            ),
            Self::Unreadable(why) => write!(f, "encrypted-chat keys cannot be read ({why})"),
            Self::Exposed { mode } => write!(
                f,
                "the encrypted-chat key file is readable by other users (mode {mode:o}); chmod 600 it"
            ),
            Self::OtherAccount => {
                write!(f, "the encrypted-chat key file belongs to another account")
            }
            Self::Exists => write!(f, "an encrypted-chat key file already exists"),
            Self::Write(why) => write!(f, "cannot save the encrypted-chat keys ({why})"),
        }
    }
}

type Pair = (String, String);

#[derive(Serialize, Deserialize)]
struct DiskSigned {
    id: u32,
    pair: Pair,
    signature: String,
}

#[derive(Serialize, Deserialize)]
struct Disk {
    version: u32,
    account: String,
    registration: Registration,
    registration_id: u32,
    noise: Pair,
    identity: Pair,
    signed_prekey: DiskSigned,
    next_prekey_id: u32,
    prekeys: BTreeMap<u32, Pair>,
    /// address -> (name, device, record)
    sessions: BTreeMap<String, (String, u32, String)>,
    identities: BTreeMap<String, (String, u32, String)>,
    /// sender-key name -> (group, sender, record)
    #[serde(default)]
    sender_keys: BTreeMap<String, (String, String, String)>,
}

/// The spike's `device.json` (see docs/messenger-e2ee-spike-report.md).
#[derive(Deserialize)]
struct SpikeDisk {
    fbid: u64,
    fb_uuid: String,
    wa_device_id: Option<u32>,
    registration_id: u32,
    noise: Pair,
    identity: Pair,
    spk_id: u32,
    spk: Pair,
    spk_sig: String,
    prekeys: BTreeMap<u32, Pair>,
    sessions: BTreeMap<String, (String, u32, String)>,
    identities: BTreeMap<String, (String, u32, String)>,
}

pub struct Sessions(HashMap<ProtocolAddress, SessionRecord>);
pub struct Identities {
    pair: IdentityKeyPair,
    reg: u32,
    known: HashMap<ProtocolAddress, IdentityKey>,
    /// Contacts whose key was replaced since the last `take_identity_changes`.
    changed: Vec<ProtocolAddress>,
}
pub struct PreKeys(HashMap<u32, KeyPair>);
pub struct SignedKeys {
    id: u32,
    pair: KeyPair,
    signature: Vec<u8>,
    record: SignedPreKeyRecord,
}
pub struct SenderKeys(HashMap<SenderKeyName, SenderKeyRecord>);

pub struct Stores<'a> {
    pub sessions: &'a mut Sessions,
    pub identities: &'a mut Identities,
    pub prekeys: &'a mut PreKeys,
    pub signed: &'a SignedKeys,
    pub sender_keys: &'a mut SenderKeys,
}

pub struct Store {
    path: PathBuf,
    account: String,
    registration: Registration,
    noise: KeyPair,
    next_prekey_id: u32,
    sessions: Sessions,
    identities: Identities,
    prekeys: PreKeys,
    signed: SignedKeys,
    sender_keys: SenderKeys,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("account", &h8(&self.account))
            .field("registration", &self.registration)
            .field("prekeys", &self.prekeys.0.len())
            .field("sessions", &self.sessions.0.len())
            .field("sender_keys", &self.sender_keys.0.len())
            .finish_non_exhaustive()
    }
}

fn bad(what: &str) -> StoreError {
    StoreError::Unreadable(what.to_owned())
}

fn pair_to(k: &KeyPair) -> Pair {
    (
        B64.encode(k.public_key.public_key_bytes()),
        B64.encode(k.private_key.serialize()),
    )
}

fn pair_from(t: &Pair) -> Result<KeyPair, StoreError> {
    let pb = B64
        .decode(&t.0)
        .map_err(|_| bad("a public key is not base64"))?;
    let sb = B64
        .decode(&t.1)
        .map_err(|_| bad("a private key is not base64"))?;
    let public =
        PublicKey::from_djb_public_key_bytes(&pb).map_err(|_| bad("a public key is malformed"))?;
    let private = PrivateKey::deserialize(&sb).map_err(|_| bad("a private key is malformed"))?;
    Ok(KeyPair::new(public, private))
}

fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// What serde says about a broken file, without quoting any of it.
fn json_why(e: &serde_json::Error) -> String {
    format!("{:?} error at line {}", e.classify(), e.line())
}

fn sessions_from(m: &BTreeMap<String, (String, u32, String)>) -> Result<Sessions, StoreError> {
    let mut out = HashMap::new();
    for (name, dev, rec) in m.values() {
        let bytes = B64
            .decode(rec)
            .map_err(|_| bad("a session is not base64"))?;
        let r = SessionRecord::deserialize(&bytes).map_err(|_| bad("a session is malformed"))?;
        out.insert(ProtocolAddress::new(name, (*dev).into()), r);
    }
    Ok(Sessions(out))
}

fn identities_from(
    m: &BTreeMap<String, (String, u32, String)>,
) -> Result<HashMap<ProtocolAddress, IdentityKey>, StoreError> {
    let mut out = HashMap::new();
    for (name, dev, key) in m.values() {
        let bytes = B64
            .decode(key)
            .map_err(|_| bad("an identity is not base64"))?;
        let k = IdentityKey::decode(&bytes).map_err(|_| bad("an identity is malformed"))?;
        out.insert(ProtocolAddress::new(name, (*dev).into()), k);
    }
    Ok(out)
}

fn signed_from(id: u32, pair: KeyPair, signature: Vec<u8>) -> Result<SignedKeys, StoreError> {
    let record = SignedPreKeyRecord::new(id.into(), 0u64, &pair, &signature)
        .map_err(|_| bad("the signed prekey is malformed"))?;
    Ok(SignedKeys {
        id,
        pair,
        signature,
        record,
    })
}

impl Store {
    /// `<session dir>/e2ee-<h16(account)>.json`.
    pub fn path_for(session_path: &Path, account: &str) -> PathBuf {
        let dir = session_path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        dir.join(format!("e2ee-{}.json", h16(account)))
    }

    /// `Ok(None)` when there is no file. Never creates one.
    pub fn load(path: &Path, account: &str) -> Result<Option<Store>, StoreError> {
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(StoreError::Unreadable(e.kind().to_string())),
        };
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(StoreError::Exposed { mode });
        }
        let raw =
            fs::read_to_string(path).map_err(|e| StoreError::Unreadable(e.kind().to_string()))?;
        let v: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| StoreError::Unreadable(json_why(&e)))?;
        let found = v
            .get("version")
            .and_then(|x| x.as_u64())
            .ok_or_else(|| bad("no format version"))?;
        if found > u64::from(STORE_VERSION) {
            return Err(StoreError::Newer {
                found: found as u32,
            });
        }
        if v.get("account").and_then(|x| x.as_str()) != Some(account) {
            return Err(StoreError::OtherAccount);
        }
        let d: Disk =
            serde_json::from_value(v).map_err(|e| StoreError::Unreadable(json_why(&e)))?;
        Self::from_disk(path, d).map(Some)
    }

    fn from_disk(path: &Path, d: Disk) -> Result<Store, StoreError> {
        let ident = pair_from(&d.identity)?;
        let sig = B64
            .decode(&d.signed_prekey.signature)
            .map_err(|_| bad("the signature is not base64"))?;
        let mut prekeys = HashMap::new();
        for (id, t) in &d.prekeys {
            prekeys.insert(*id, pair_from(t)?);
        }
        let mut sender_keys = HashMap::new();
        for (group, sender, rec) in d.sender_keys.values() {
            let bytes = B64
                .decode(rec)
                .map_err(|_| bad("a sender key is not base64"))?;
            let r = SenderKeyRecord::deserialize(&bytes)
                .map_err(|_| bad("a sender key is malformed"))?;
            sender_keys.insert(SenderKeyName::from_parts(group, sender), r);
        }
        Ok(Store {
            path: path.to_owned(),
            account: d.account,
            registration: d.registration,
            noise: pair_from(&d.noise)?,
            next_prekey_id: d.next_prekey_id,
            sessions: sessions_from(&d.sessions)?,
            identities: Identities {
                pair: IdentityKeyPair::new(IdentityKey::new(ident.public_key), ident.private_key),
                reg: d.registration_id,
                known: identities_from(&d.identities)?,
                changed: Vec::new(),
            },
            prekeys: PreKeys(prekeys),
            signed: signed_from(d.signed_prekey.id, pair_from(&d.signed_prekey.pair)?, sig)?,
            sender_keys: SenderKeys(sender_keys),
        })
    }

    /// New keys for a device not registered yet, saved before anything is sent anywhere.
    pub fn create_pending(path: &Path, account: &str) -> Result<Store, StoreError> {
        if fs::symlink_metadata(path).is_ok() {
            return Err(StoreError::Exists);
        }
        let mut rng = rand::rng();
        let ident = KeyPair::generate(&mut rng);
        let pair = IdentityKeyPair::new(IdentityKey::new(ident.public_key), ident.private_key);
        let spk = KeyPair::generate(&mut rng);
        let sig = pair
            .private_key()
            .calculate_signature(&spk.public_key.serialize(), &mut rng)
            .map_err(|_| StoreError::Write("cannot sign the prekey".into()))?
            .to_vec();
        let reg = {
            let b = uuid::Uuid::new_v4();
            let b = b.as_bytes();
            (u32::from(b[0]) << 8 | u32::from(b[1])) % 16379 + 1
        };
        let mut store = Store {
            path: path.to_owned(),
            account: account.to_owned(),
            registration: Registration::Pending {
                device_uuid: uuid::Uuid::new_v4().to_string(),
            },
            noise: KeyPair::generate(&mut rng),
            next_prekey_id: 1,
            sessions: Sessions(HashMap::new()),
            identities: Identities {
                pair,
                reg,
                known: HashMap::new(),
                changed: Vec::new(),
            },
            prekeys: PreKeys(HashMap::new()),
            signed: signed_from(1, spk, sig)?,
            sender_keys: SenderKeys(HashMap::new()),
        };
        store.add_prekeys(PREKEYS);
        store.save()?;
        Ok(store)
    }

    /// Takes over the device the spike registered, when it is this account's and registered.
    /// The spike file is only read.
    pub fn import_spike(
        spike: &Path,
        path: &Path,
        account: &str,
    ) -> Result<Option<Store>, StoreError> {
        let raw = match fs::read_to_string(spike) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(StoreError::Unreadable(e.kind().to_string())),
        };
        let d: SpikeDisk =
            serde_json::from_str(&raw).map_err(|e| StoreError::Unreadable(json_why(&e)))?;
        let Some(wa_device_id) = d.wa_device_id else {
            return Ok(None);
        };
        if d.fbid.to_string() != account {
            return Ok(None);
        }
        if fs::symlink_metadata(path).is_ok() {
            return Err(StoreError::Exists);
        }
        let disk = Disk {
            version: STORE_VERSION,
            account: account.to_owned(),
            registration: Registration::Registered {
                device_uuid: d.fb_uuid,
                wa_device_id,
            },
            registration_id: d.registration_id,
            noise: d.noise,
            identity: d.identity,
            signed_prekey: DiskSigned {
                id: d.spk_id,
                pair: d.spk,
                signature: d.spk_sig,
            },
            next_prekey_id: d.prekeys.keys().max().map_or(1, |m| m + 1),
            prekeys: d.prekeys,
            sessions: d.sessions,
            identities: d.identities,
            sender_keys: BTreeMap::new(),
        };
        let store = Self::from_disk(path, disk)?;
        store.save()?;
        Ok(Some(store))
    }

    pub fn registration(&self) -> &Registration {
        &self.registration
    }

    pub fn set_registration(&mut self, r: Registration) -> Result<(), StoreError> {
        self.registration = r;
        self.save()
    }

    /// Keeps the old file as `<name>.rejected-<secs>` and starts a new pending device.
    pub fn archive_and_recreate(self) -> Result<Store, StoreError> {
        let name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("e2ee.json")
            .to_owned();
        let archived = self
            .path
            .with_file_name(format!("{name}.rejected-{}", now_s()));
        fs::rename(&self.path, &archived).map_err(|e| StoreError::Write(e.kind().to_string()))?;
        elog!(
            "archived the removed device's keys for {}",
            h8(&self.account)
        );
        Store::create_pending(&self.path, &self.account)
    }

    pub fn remove(self) -> Result<(), StoreError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(StoreError::Write(e.kind().to_string())),
        }
    }

    pub fn save(&self) -> Result<(), StoreError> {
        let disk = Disk {
            version: STORE_VERSION,
            account: self.account.clone(),
            registration: self.registration.clone(),
            registration_id: self.identities.reg,
            noise: pair_to(&self.noise),
            identity: (
                B64.encode(self.identities.pair.public_key().public_key_bytes()),
                B64.encode(self.identities.pair.private_key().serialize()),
            ),
            signed_prekey: DiskSigned {
                id: self.signed.id,
                pair: pair_to(&self.signed.pair),
                signature: B64.encode(&self.signed.signature),
            },
            next_prekey_id: self.next_prekey_id,
            prekeys: self
                .prekeys
                .0
                .iter()
                .map(|(k, v)| (*k, pair_to(v)))
                .collect(),
            sessions: self
                .sessions
                .0
                .iter()
                .filter_map(|(a, r)| {
                    let rec = r.serialize().ok()?;
                    Some((
                        a.to_string(),
                        (
                            a.name().to_owned(),
                            u32::from(a.device_id()),
                            B64.encode(rec),
                        ),
                    ))
                })
                .collect(),
            identities: self
                .identities
                .known
                .iter()
                .map(|(a, k)| {
                    (
                        a.to_string(),
                        (
                            a.name().to_owned(),
                            u32::from(a.device_id()),
                            B64.encode(k.serialize()),
                        ),
                    )
                })
                .collect(),
            sender_keys: self
                .sender_keys
                .0
                .iter()
                .filter_map(|(n, r)| {
                    let rec = r.serialize().ok()?;
                    Some((
                        n.cache_key().to_owned(),
                        (
                            n.group_id().to_owned(),
                            n.sender_id().to_owned(),
                            B64.encode(rec),
                        ),
                    ))
                })
                .collect(),
        };
        let json = serde_json::to_vec_pretty(&disk)
            .map_err(|_| StoreError::Write("cannot encode".into()))?;
        session::atomic_write(&self.path, &json).map_err(|e| StoreError::Write(e.to_string()))
    }

    pub fn account(&self) -> &str {
        &self.account
    }
    pub fn noise_keypair(&self) -> KeyPair {
        self.noise.clone()
    }
    pub fn identity_public(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out.copy_from_slice(self.identities.pair.public_key().public_key_bytes());
        out
    }
    pub fn registration_id(&self) -> u32 {
        self.identities.reg
    }
    pub fn signed_prekey(&self) -> (u32, [u8; 32], Vec<u8>) {
        let mut public = [0u8; 32];
        public.copy_from_slice(self.signed.pair.public_key.public_key_bytes());
        (self.signed.id, public, self.signed.signature.clone())
    }
    pub fn device_uuid(&self) -> &str {
        self.registration.device_uuid()
    }
    pub fn session_count(&self) -> usize {
        self.sessions.0.len()
    }
    pub fn prekeys_public(&self) -> Vec<(u32, [u8; 32])> {
        let mut out: Vec<(u32, [u8; 32])> = self
            .prekeys
            .0
            .iter()
            .map(|(id, k)| {
                let mut p = [0u8; 32];
                p.copy_from_slice(k.public_key.public_key_bytes());
                (*id, p)
            })
            .collect();
        out.sort_by_key(|(id, _)| *id);
        out
    }

    /// New one-time prekeys after the highest id used so far (not saved: the caller saves).
    pub fn add_prekeys(&mut self, n: u32) -> Vec<(u32, [u8; 32])> {
        let mut rng = rand::rng();
        let mut out = Vec::new();
        for _ in 0..n {
            let id = self.next_prekey_id;
            self.next_prekey_id += 1;
            let k = KeyPair::generate(&mut rng);
            let mut p = [0u8; 32];
            p.copy_from_slice(k.public_key.public_key_bytes());
            self.prekeys.0.insert(id, k);
            out.push((id, p));
        }
        out
    }

    /// This device's bundle as a peer would fetch it (used by tests to play the peer).
    pub fn bundle(&self, device: u32) -> PreKeyBundle {
        let (pid, pk) = self
            .prekeys
            .0
            .iter()
            .min_by_key(|(id, _)| **id)
            .map(|(id, k)| (*id, k.public_key))
            .expect("a store always has prekeys");
        PreKeyBundle::new(
            self.identities.reg,
            device.into(),
            Some((PreKeyId::from(pid), pk)),
            SignedPreKeyId::from(self.signed.id),
            self.signed.pair.public_key,
            self.signed.signature.clone(),
            *self.identities.pair.identity_key(),
        )
        .expect("our own bundle is well formed")
    }

    /// Contacts whose key changed since the last call (trust on first use stays: the new
    /// key is used; the caller shows that it changed).
    pub fn take_identity_changes(&mut self) -> Vec<ProtocolAddress> {
        std::mem::take(&mut self.identities.changed)
    }

    pub fn has_session(&self, addr: &ProtocolAddress) -> bool {
        self.sessions.0.contains_key(addr)
    }

    pub fn stores(&mut self) -> Stores<'_> {
        Stores {
            sessions: &mut self.sessions,
            identities: &mut self.identities,
            prekeys: &mut self.prekeys,
            signed: &self.signed,
            sender_keys: &mut self.sender_keys,
        }
    }
}

#[async_trait]
impl SessionStore for Sessions {
    async fn load_session(&self, address: &ProtocolAddress) -> SResult<Option<SessionRecord>> {
        Ok(self.0.get(address).cloned())
    }
    async fn store_session(
        &mut self,
        address: &ProtocolAddress,
        record: SessionRecord,
    ) -> SResult<()> {
        self.0.insert(address.clone(), record);
        Ok(())
    }
}

#[async_trait]
impl IdentityKeyStore for Identities {
    async fn get_identity_key_pair(&self) -> SResult<IdentityKeyPair> {
        Ok(self.pair.clone())
    }
    async fn get_local_registration_id(&self) -> SResult<u32> {
        Ok(self.reg)
    }
    /// Trust on first use; a replaced key is accepted and logged.
    async fn save_identity(
        &mut self,
        address: &ProtocolAddress,
        identity: &IdentityKey,
    ) -> SResult<IdentityChange> {
        Ok(match self.known.insert(address.clone(), *identity) {
            Some(previous) if previous != *identity => {
                elog!("identity changed for {}", h8(address.name()));
                self.changed.push(address.clone());
                IdentityChange::ReplacedExistingWithKeys {
                    previous,
                    current: *identity,
                }
            }
            _ => IdentityChange::NewOrUnchanged,
        })
    }
    async fn is_trusted_identity(
        &self,
        _: &ProtocolAddress,
        _: &IdentityKey,
        _: Direction,
    ) -> SResult<bool> {
        Ok(true)
    }
    async fn get_identity(&self, address: &ProtocolAddress) -> SResult<Option<IdentityKey>> {
        Ok(self.known.get(address).copied())
    }
}

#[async_trait]
impl PreKeyStore for PreKeys {
    async fn get_pre_key(&self, id: PreKeyId) -> SResult<PreKeyRecord> {
        self.0
            .get(&u32::from(id))
            .map(|kp| PreKeyRecord::new(id, kp))
            .ok_or(SignalProtocolError::InvalidPreKeyId)
    }
    async fn save_pre_key(&mut self, _id: PreKeyId, _record: &PreKeyRecord) -> SResult<()> {
        Ok(())
    }
    async fn remove_pre_key(&mut self, id: PreKeyId) -> SResult<()> {
        self.0.remove(&u32::from(id));
        Ok(())
    }
}

#[async_trait]
impl SignedPreKeyStore for SignedKeys {
    async fn get_signed_pre_key(&self, id: SignedPreKeyId) -> SResult<SignedPreKeyRecord> {
        if u32::from(id) == self.id {
            Ok(self.record.clone())
        } else {
            Err(SignalProtocolError::InvalidSignedPreKeyId)
        }
    }
    async fn save_signed_pre_key(
        &mut self,
        _id: SignedPreKeyId,
        _record: &SignedPreKeyRecord,
    ) -> SResult<()> {
        Ok(())
    }
}

#[async_trait]
impl SenderKeyStore for SenderKeys {
    async fn store_sender_key(
        &mut self,
        name: &SenderKeyName,
        record: SenderKeyRecord,
    ) -> SResult<()> {
        self.0.insert(name.clone(), record);
        Ok(())
    }
    async fn load_sender_key(&self, name: &SenderKeyName) -> SResult<Option<SenderKeyRecord>> {
        Ok(self.0.get(name).cloned())
    }
}

#[cfg(test)]
pub mod tests_support {
    use super::*;

    /// A spike `device.json` carrying `store`'s keys, no sessions.
    pub fn spike_json(store: &Store, fbid: u64, device: Option<u32>) -> String {
        serde_json::json!({
            "fbid": fbid, "fb_uuid": store.device_uuid(), "wa_device_id": device, "reg_attempts": 1,
            "registration_id": store.identities.reg, "noise": pair_to(&store.noise),
            "identity": (
                B64.encode(store.identities.pair.public_key().public_key_bytes()),
                B64.encode(store.identities.pair.private_key().serialize()),
            ),
            "spk_id": store.signed.id, "spk": pair_to(&store.signed.pair),
            "spk_sig": B64.encode(&store.signed.signature),
            "prekeys": store.prekeys.0.iter().map(|(k, v)| (k.to_string(), pair_to(v))).collect::<BTreeMap<_, _>>(),
            "sessions": {}, "identities": {},
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as B64;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use wacore_libsignal::protocol::{
        KeyPair, ProtocolAddress, SessionStore, UsePQRatchet, process_prekey_bundle,
    };

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    }

    fn tempdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dm-e2ee-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn kp() -> (String, String) {
        let k = KeyPair::generate(&mut rand::rng());
        (
            B64.encode(k.public_key.public_key_bytes()),
            B64.encode(k.private_key.serialize()),
        )
    }

    /// A spike `device.json` with fresh keys, a registered device 122 and one session.
    fn spike_file(dir: &Path, fbid: u64, device: Option<u32>) -> (PathBuf, [u8; 32]) {
        // A real session record: a second store runs the bundle of a third.
        let tag = uuid::Uuid::new_v4();
        let mut other = Store::create_pending(&dir.join(format!("o-{tag}.json")), "1").unwrap();
        let peer = Store::create_pending(&dir.join(format!("p-{tag}.json")), "2").unwrap();
        let addr = ProtocolAddress::new("2.0", 0u32.into());
        rt().block_on(async {
            let s = other.stores();
            process_prekey_bundle(
                &addr,
                s.sessions,
                s.identities,
                &peer.bundle(0),
                &mut rand::rng(),
                UsePQRatchet::No,
            )
            .await
            .unwrap();
        });
        let rec = rt()
            .block_on(other.stores().sessions.load_session(&addr))
            .unwrap()
            .unwrap()
            .serialize()
            .unwrap();
        let ident = kp();
        let mut id_pub = [0u8; 32];
        id_pub.copy_from_slice(&B64.decode(&ident.0).unwrap());
        let spk = KeyPair::generate(&mut rand::rng());
        let json = serde_json::json!({
            "fbid": fbid, "fb_uuid": "u-1", "wa_device_id": device, "reg_attempts": 1,
            "registration_id": 77, "noise": kp(), "identity": ident, "spk_id": 1,
            "spk": (B64.encode(spk.public_key.public_key_bytes()), B64.encode(spk.private_key.serialize())),
            "spk_sig": B64.encode([7u8; 64]),
            "prekeys": { "5": kp(), "9": kp() },
            "sessions": { "2.0:0": ("2.0", 0, B64.encode(rec)) },
            "identities": {},
        });
        let p = dir.join("device.json");
        fs::write(&p, json.to_string()).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        (p, id_pub)
    }

    #[test]
    fn pending_store_round_trips_0600_and_atomic() {
        let d = tempdir("rt");
        let p = Store::path_for(&d.join("session.json"), "100");
        let s = Store::create_pending(&p, "100").unwrap();
        let back = Store::load(&p, "100").unwrap().unwrap();
        assert_eq!(back.identity_public(), s.identity_public());
        assert_eq!(back.registration_id(), s.registration_id());
        assert_eq!(back.prekeys_public().len(), 100);
        assert!(matches!(back.registration(), Registration::Pending { .. }));
        assert_eq!(back.device_uuid(), s.device_uuid());
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let names: Vec<String> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains(".tmp")), "{names:?}");
    }

    #[test]
    fn stores_are_per_account() {
        let d = tempdir("acct");
        let s = d.join("session.json");
        let p100 = Store::path_for(&s, "100");
        assert_ne!(p100, Store::path_for(&s, "200"));
        assert!(
            p100.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("e2ee-")
        );
        Store::create_pending(&p100, "100").unwrap();
        assert!(matches!(
            Store::load(&p100, "200"),
            Err(StoreError::OtherAccount)
        ));
        assert!(
            Store::load(&Store::path_for(&s, "200"), "200")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn newer_or_exposed_or_garbled_is_refused() {
        let d = tempdir("bad");
        let p = d.join("e.json");
        let s = Store::create_pending(&p, "100").unwrap();
        let ident = B64.encode(s.identity_public());
        let mut v: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        v["version"] = 2.into();
        fs::write(&p, v.to_string()).unwrap();
        let e = Store::load(&p, "100").err().unwrap();
        assert!(matches!(e, StoreError::Newer { found: 2 }));
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        let e = Store::load(&p, "100").err().unwrap();
        assert!(matches!(e, StoreError::Exposed { mode: 0o644 }));
        fs::write(&p, "{").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).unwrap();
        let e = Store::load(&p, "100").err().unwrap();
        assert!(matches!(e, StoreError::Unreadable(_)));
        for e in [
            StoreError::Newer { found: 2 },
            StoreError::Exposed { mode: 0o644 },
            StoreError::Unreadable("x".into()),
            StoreError::OtherAccount,
            StoreError::Exists,
            StoreError::Write("x".into()),
        ] {
            assert!(!e.to_string().contains(&ident));
        }
    }

    #[test]
    fn create_pending_never_overwrites() {
        let d = tempdir("ow");
        let p = d.join("e.json");
        let first = Store::create_pending(&p, "100").unwrap();
        assert!(matches!(
            Store::create_pending(&p, "100"),
            Err(StoreError::Exists)
        ));
        let back = Store::load(&p, "100").unwrap().unwrap();
        assert_eq!(back.identity_public(), first.identity_public());
    }

    #[test]
    fn spike_import_keeps_device_sessions_and_prekeys() {
        let d = tempdir("spike");
        let (spike, id_pub) = spike_file(&d, 100, Some(122));
        let before = fs::read(&spike).unwrap();
        let p = d.join("e.json");
        let s = Store::import_spike(&spike, &p, "100").unwrap().unwrap();
        assert!(matches!(
            s.registration(),
            Registration::Registered {
                wa_device_id: 122,
                ..
            }
        ));
        assert_eq!(s.identity_public(), id_pub);
        assert_eq!(s.registration_id(), 77);
        assert_eq!(s.device_uuid(), "u-1");
        let back = Store::load(&p, "100").unwrap().unwrap();
        assert_eq!(back.session_count(), 1);
        let ids: Vec<u32> = back.prekeys_public().iter().map(|(i, _)| *i).collect();
        assert_eq!(ids, vec![5, 9]);
        assert_eq!(fs::read(&spike).unwrap(), before);
        // A new prekey continues after the highest imported id.
        let mut back = back;
        assert_eq!(back.add_prekeys(1)[0].0, 10);
    }

    #[test]
    fn spike_of_another_account_or_unregistered_is_ignored() {
        let d = tempdir("spike2");
        let (spike, _) = spike_file(&d, 100, Some(122));
        assert!(
            Store::import_spike(&spike, &d.join("a.json"), "200")
                .unwrap()
                .is_none()
        );
        let (spike, _) = spike_file(&d, 100, None);
        assert!(
            Store::import_spike(&spike, &d.join("b.json"), "100")
                .unwrap()
                .is_none()
        );
        assert!(
            Store::import_spike(&d.join("none.json"), &d.join("c.json"), "100")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rejected_store_is_archived_not_deleted() {
        let d = tempdir("rej");
        let p = d.join("e.json");
        let mut s = Store::create_pending(&p, "100").unwrap();
        let old_uuid = s.device_uuid().to_owned();
        s.set_registration(Registration::Rejected {
            device_uuid: old_uuid.clone(),
            wa_device_id: 9,
        })
        .unwrap();
        let fresh = s.archive_and_recreate().unwrap();
        assert_ne!(fresh.device_uuid(), old_uuid);
        assert!(matches!(fresh.registration(), Registration::Pending { .. }));
        let archived = fs::read_dir(&d)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("e.json.rejected-")
            })
            .count();
        assert_eq!(archived, 1);
    }

    #[tokio::test]
    async fn decrypt_state_survives_save_and_load() {
        let d = tempdir("sess");
        let p = d.join("e.json");
        let mut s = Store::create_pending(&p, "100").unwrap();
        let peer = Store::create_pending(&d.join("peer.json"), "200").unwrap();
        let addr = ProtocolAddress::new("200.0", 3u32.into());
        {
            let st = s.stores();
            process_prekey_bundle(
                &addr,
                st.sessions,
                st.identities,
                &peer.bundle(3),
                &mut rand::rng(),
                UsePQRatchet::No,
            )
            .await
            .unwrap();
        }
        s.save().unwrap();
        let mut back = Store::load(&p, "100").unwrap().unwrap();
        assert!(
            back.stores()
                .sessions
                .load_session(&addr)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn debug_prints_no_key() {
        let d = tempdir("dbg");
        let s = Store::create_pending(&d.join("e.json"), "100").unwrap();
        let shown = format!("{s:?}");
        assert!(!shown.contains(&B64.encode(s.identity_public())));
        assert!(shown.contains("prekeys"));
    }
}
