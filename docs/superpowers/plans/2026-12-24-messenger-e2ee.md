# Encrypted Messenger chats in the connector — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Read and send in Messenger's end-to-end encrypted 1:1 and group chats from the TUI and the web app, through a new E2EE link inside the Rust connector.

**Architecture:** A module tree `connectors/messenger/src/e2ee/` runs one tokio task (the E2EE link) beside today's LightSpeed socket. `run.rs` routes commands for encrypted chats to a `Bridge` (id mapping, dedupe, local message store), which talks to the link over channels; decrypted messages become the wire events the TUI already knows. The TUI and web app change only where they hardcode "encrypted = read-only".

**Tech Stack:** Rust 2024 / tokio (connector, AGPL), `wacore-noise`, `wacore-binary`, `wacore-libsignal`, `waproto`, `prost`; TUI crate (non-AGPL); React + vitest web app.

**Spec:** `docs/superpowers/specs/2026-12-24-messenger-e2ee-design.md` (approved as written; binding). Protocol reference: `docs/messenger-e2ee-spike-report.md` (copied in Task 1). Spike source to port from (read-only, outside git): `~/.local/share/discrete-messenger/messenger/e2ee-spike/src/{main,store,armadillo}.rs`. Upstream references: whatsmeow `64f7de6`, mautrix-meta `fcd011b`.

## Global Constraints

- Work on `main`, no worktree. **No commits** — the user commits at milestones. No AI attribution anywhere.
- Every task ends with `sh scripts/check.sh` printing `all checks passed`. Never run the launcher outside check.sh.
- Tests never touch the network or the user's real folders: every path is injected (temp dirs); only `main.rs`/`run.rs` resolve real defaults.
- **Never open, print or copy `device.json`** while building; only the import code reads it at run time.
- Connector stays AGPL-3.0-only, Rust 2024, tokio, JSON-lines protocol `v` = 1. Additions are backward compatible: a new command appears in `hello`'s `commands`; no new field unless unavoidable.
- Pinned deps (spike's resolved versions, exact): `wacore-binary = "=0.9.0"`, `wacore-libsignal = "=0.9.0"`, `wacore-noise = "=0.9.0"` (dev-dependency adds `features = ["test-util"]`), `waproto = "=0.9.0"`, `prost = "=0.14.6"`, `rand = "=0.10.5"`, `base64 = "=0.23.1"`, `sha2 = "=0.11.3"`, `hmac = "=0.13.0"`, `uuid = { version = "=1.30.0", features = ["v4"] }`, `async-trait = "=0.1.92"`, `bytes = "=1.12.2"`; `tokio-tungstenite` gains feature `rustls-tls-webpki-roots`.
- Armadillo protos come from whatsmeow (MPL-2.0); vendored `.proto` files carry a header naming whatsmeow `64f7de6` and MPL-2.0, and are listed in `connectors/messenger/README.md` attribution.
- AGPL-ported code (mautrix-meta, messenger-client, whatsmeow ports) never enters `tui/`; the TUI never links the connector.
- Every file the feature writes: mode 0600 (dirs 0700), atomic replace (`session::atomic_write`), written while this process holds `session.json.lock`.
- At most one device per install; automatic registration at most once per account store; never re-register on an unreadable or newer store.
- Error texts and logs never hold keys, tokens, cookies, the CAT, ids in clear, or message text; ids in logs are 8-hex hashes (`e2ee::h8`). Types that hold secrets (`Store`, `E2eeAuth`, key pairs) get a hand-written `Debug` that prints sizes only, so a panic or `{:?}` cannot leak them; no `unwrap`/`expect` message quotes content.
- Vendored proto subset: the four files below (`waArmadillo*` are not needed for consumer messages; the spec leaves the subset to the builder).
- The web disguise gets new failures only as existing codes (`refused`, `send_failed`, `action_failed`, `offline`, `signed_out`, `session_in_use`).
- The non-encrypted LightSpeed path (groups) keeps working unchanged.
- Local message store keeps the last 500 messages per encrypted chat; messages with a disappearing timer are never written.
- A chat is sendable only on positive evidence (peer device list has devices, or an E2EE message arrived in it) **and** the link is up.

Paths (decided here):
- Device store: `<session dir>/e2ee-<h16(fbid)>.json` (default `~/.config/discrete-messenger/messenger/`).
- Data dir: `$XDG_DATA_HOME/discrete-messenger/messenger`, else `~/.local/share/discrete-messenger/messenger`.
- Message store: `<data dir>/e2ee-messages/<h16(fbid)>/<h16(conversation)>.jsonl`.
- Spike device: `<data dir>/e2ee-spike/device.json`.

Builder choices the spec left open (decided): prekey refill below 10 on the server, batch of 50; keepalive ping every 25 s, 20 s timeout → reconnect; backoff reuses `run::backoff_for`/`attempt_after_loss`; CAT refresh when < 86 400 s left or on login `<failure reason="401">` (one refresh; a second 401 with a fresh CAT → `rejected`); no Kyber prekeys (`wacore-libsignal` refuses `UsePQRatchet::Yes`; bundles are processed classically); armadillo structs hand-written with `prost::Message` derives (as the spike), the `.proto` files vendored for reference only; store JSON `version: 1`.

## Review Focus

1. **Crash after keys are saved as `pending` but before the ICDC reply, or a corrupt/newer store:** the next start must not register; link stays off with the setup note. Test: Task 2 `pending_unreadable_or_newer_never_calls_the_registrar`.
2. **The same message delivered twice** (offline queue redelivered after a reconnect, retry, our own echo): shown once, stored once. Test: Task 7 `a_redelivered_message_is_shown_and_stored_once`.
3. **A message from a chat not in the LightSpeed list** (new contact, new group): the chat is listed, the message is not dropped. Test: Task 7 `a_message_from_an_unlisted_chat_lists_the_chat_first`.
4. **The link drops while a send is pending, or a send arrives while it is down:** pending sends fail with "may still have been delivered"; new sends fail at once with the reason; capabilities flip back to read-only. Test: Task 11 `sends_fail_loudly_when_the_link_is_down_or_drops`.
5. **Garbled or unknown content, or a decrypt failure:** one placeholder line, a retry receipt, and the link keeps going. Test: Task 5 `a_failed_decrypt_yields_a_placeholder_and_a_retry_receipt`.

---

## Stage 1 — store, registration/import, socket, receive 1:1 text, local message store

### Task 1: Device store

**Files:**
- Modify: `connectors/messenger/Cargo.toml` (deps above), `connectors/messenger/src/main.rs` (`mod e2ee;`)
- Create: `connectors/messenger/src/e2ee/mod.rs`, `connectors/messenger/src/e2ee/store.rs`
- Create: `docs/messenger-e2ee-spike-report.md` (copy of `~/.local/share/discrete-messenger/messenger/e2ee-spike/e2ee-spike-report.md`; it holds no secrets)

**Interfaces:**
- Produces (`e2ee/mod.rs`): `pub fn h8(s: &str) -> String` (first 4 bytes of sha256, hex), `pub fn h16(s: &str) -> String` (first 8 bytes), `pub fn data_dir() -> Option<PathBuf>`.
- Produces (`e2ee/store.rs`): `pub const STORE_VERSION: u32 = 1;`
  `#[serde(tag = "state", rename_all = "snake_case")] pub enum Registration { Pending { device_uuid: String }, Registered { device_uuid: String, wa_device_id: u32 }, Rejected { device_uuid: String, wa_device_id: u32 } }`
  `pub enum StoreError { Newer { found: u32 }, Unreadable(String), Exposed { mode: u32 }, OtherAccount, Exists, Write(String) }` (Display, no content).
  `pub struct Store` with: `path_for(session_path: &Path, account: &str) -> PathBuf`; `load(path: &Path, account: &str) -> Result<Option<Store>, StoreError>`; `create_pending(path: &Path, account: &str) -> Result<Store, StoreError>`; `import_spike(spike: &Path, path: &Path, account: &str) -> Result<Option<Store>, StoreError>`; `registration(&self) -> &Registration`; `set_registration(&mut self, r: Registration) -> Result<(), StoreError>`; `archive_and_recreate(self) -> Result<Store, StoreError>`; `remove(self) -> Result<(), StoreError>`; `save(&self) -> Result<(), StoreError>`; `noise_keypair(&self) -> KeyPair`; `identity_public(&self) -> [u8; 32]`; `registration_id(&self) -> u32`; `signed_prekey(&self) -> (u32, [u8; 32], Vec<u8>)`; `device_uuid(&self) -> &str`; `prekeys_public(&self) -> Vec<(u32, [u8; 32])>`; `add_prekeys(&mut self, n: u32) -> Vec<(u32, [u8; 32])>`; `stores(&mut self) -> Stores<'_>`.
  `pub struct Stores<'a> { pub sessions: &'a mut Sessions, pub identities: &'a mut Identities, pub prekeys: &'a mut PreKeys, pub signed: &'a SignedKeys, pub sender_keys: &'a mut SenderKeys }` implementing `SessionStore`, `IdentityKeyStore` (trust on first use; replaced keys accepted, logged as `identity changed for <h8>`), `PreKeyStore`, `SignedPreKeyStore`, `SenderKeyStore`.

- [ ] **Step 1: Write the failing tests** in `store.rs` (temp dirs only; fake spike file built in the test from freshly generated keys in the spike's `Disk` shape — `fbid` (u64), `fb_uuid`, `wa_device_id`, `reg_attempts`, `registration_id`, `noise`/`identity`/`spk` as `(b64 pub 32 B, b64 priv 32 B)`, `spk_id`, `spk_sig`, `prekeys: {id: (pub, priv)}`, `sessions`/`identities: {addr: (name, device, b64)}`):

```rust
#[test] fn pending_store_round_trips_0600_and_atomic() // create_pending → load → same keys, Pending, mode 0o600, no .tmp left
#[test] fn stores_are_per_account()                    // path_for("100") != path_for("200"); load(path_100, "200") == Err(OtherAccount)
#[test] fn newer_or_exposed_or_garbled_is_refused()    // version 2 → Newer{found:2}; mode 0644 → Exposed; "{" → Unreadable; Display never contains a key string
#[test] fn create_pending_never_overwrites()            // second create_pending → Err(Exists)
#[test] fn spike_import_keeps_device_sessions_and_prekeys() // Registered{wa_device_id:122}, same identity_public, session count kept, spike file untouched
#[test] fn spike_of_another_account_or_unregistered_is_ignored() // Ok(None) for fbid mismatch or wa_device_id null
#[test] fn rejected_store_is_archived_not_deleted()    // archive_and_recreate → old file renamed `.rejected-<secs>`, new Pending with a new uuid
#[tokio::test] async fn decrypt_state_survives_save_and_load() // session stored via Stores, save, load, load_session(addr) is Some
```

- [ ] **Step 2: Run** `cd connectors/messenger && cargo test e2ee::store` → FAIL (module missing).
- [ ] **Step 3: Implement** `store.rs`. Disk JSON (`version`, `account`, `registration`, `registration_id`, `noise`, `identity`, `signed_prekey {id, pair, signature}`, `next_prekey_id`, `prekeys`, `sessions`, `identities`, `sender_keys {name: (group, sender, device, b64)}`), keys base64 as the spike. Key generation as spike `Device::generate` (registration id `% 16379 + 1`, signed prekey id 1, 100 prekeys). `load` checks mode like `session::load`; `save` uses `session::atomic_write`. `import_spike` maps the spike `Disk` (see spike `store.rs`) and saves; `next_prekey_id = max(id) + 1`. `data_dir()` reads `XDG_DATA_HOME`/`HOME` only.
- [ ] **Step 4: Run** `cargo test e2ee::store` → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 2: Page auth, ICDC registration and the device lifecycle

**Files:**
- Create: `connectors/messenger/src/e2ee/auth.rs`, `connectors/messenger/src/e2ee/register.rs`
- Modify: `connectors/messenger/src/web.rs` (`home` returns `Home`), `src/run.rs`, `src/main.rs`, `src/login.rs` (call sites)

**Interfaces:**
- Consumes: Task 1 `Store`, `Registration`, `StoreError`, `data_dir`.
- Produces (`auth.rs`): `#[derive(Clone, PartialEq)] pub struct E2eeAuth { pub fbid: String, pub app_id: String, pub cat: String, pub cat_expires_s: i64, pub revision: u32 }` (manual `Debug` prints `cat: <n chars>`); `pub fn from_page(body: &str) -> Option<E2eeAuth>`; `impl E2eeAuth { pub fn needs_refresh(&self, now_s: i64) -> bool }` (`cat_expires_s - now_s < 86_400`).
- Produces (`web.rs`): `pub struct Home { pub state: PageState, pub config: Option<page::PageConfig>, pub e2ee: Option<E2eeAuth> }`; `Web::home(&self, jar: &Jar) -> Result<Home>`.
- Produces (`register.rs`): `pub const ICDC_URL: &str = "https://reg-e2ee.facebook.com/v2/fb_register_v2";`
  `pub fn icdc_form(auth: &E2eeAuth, store: &Store) -> Vec<(&'static str, String)>`;
  `pub enum IcdcError { Network, Http(u16), Refused(i64), Malformed }`; `pub fn parse_icdc(status: u16, body: &str) -> Result<u32, IcdcError>`;
  `pub trait Registrar { async fn register(&self, auth: &E2eeAuth, store: &Store) -> Result<u32, IcdcError>; }` and `pub struct Icdc { http: reqwest::Client }` (`Icdc::new() -> anyhow::Result<Icdc>`, 30 s timeout, no cookies, headers as spike `icdc_register`);
  `pub struct StorePaths { pub store: PathBuf, pub spike: Option<PathBuf> }`, `StorePaths::for_session(session_path: &Path, account: &str) -> StorePaths`;
  `#[derive(Clone, Copy, Debug, PartialEq)] pub enum Off { NeedsSetup, Removed, NewerStore, Unreadable }`, `pub fn note(self) -> &'static str`;
  `pub async fn prepare<R: Registrar>(paths: &StorePaths, account: &str, auth: &E2eeAuth, reg: &R) -> Result<Store, Off>`;
  `pub async fn setup<R: Registrar>(paths: &StorePaths, account: &str, auth: &E2eeAuth, reg: &R) -> Result<u32, String>`;
  `pub fn describe(paths: &StorePaths, account: &str) -> String`.

Note texts (exact):
- `NeedsSetup`: `encrypted chats are not set up: run ./discrete-messenger login, or Settings → Set up encrypted chats`
- `Removed`: `this app's encrypted-chat device was removed: set it up again with ./discrete-messenger login`
- `NewerStore`: `encrypted-chat keys were saved by a newer version: update discrete-messenger`
- `Unreadable`: `encrypted-chat keys cannot be read: see the connector log`

- [ ] **Step 1: Write the failing tests** (a `FakeRegistrar` counting calls and returning a scripted result):

```rust
#[test] fn page_gives_fbid_app_cat_expiry_and_revision() // fixture body with CurrentUserInitialData / MessengerWebInitData / "__spin_r":123 → all fields; missing CAT → None
#[test] fn icdc_form_matches_the_spike_fields()         // keys in order: fbid fb_cat app_id device_id e_regid e_keytype e_ident e_skey_id e_skey_val e_skey_sig; e_keytype == "BQ=="; e_skey_id is 3 bytes b64 ("AAAB")
#[test] fn icdc_reply_parsing()                         // (200, {"status":200,"wa_device_id":122}) → Ok(122); (200,{"status":400}) → Refused(400); (500,_) → Http(500); (200,"<html>") → Malformed
#[test] fn icdc_errors_never_quote_the_reply_or_cat()   // Display of each error lacks the body text and the CAT
#[tokio::test] async fn first_start_registers_once_and_saves_pending_first() // no store: registrar sees a Pending store on disk; after Ok(7) → Registered{7}; calls == 1
#[tokio::test] async fn pending_unreadable_or_newer_never_calls_the_registrar() // Pending → Err(NeedsSetup); garbled → Err(Unreadable); version 2 → Err(NewerStore); Rejected → Err(Removed); calls == 0 in all
#[tokio::test] async fn a_failed_first_request_leaves_pending()  // registrar Err → Err(NeedsSetup), store Pending, a second prepare makes no call
#[tokio::test] async fn spike_device_is_imported_instead_of_registering() // spike file present → Registered{122}, calls == 0
#[tokio::test] async fn setup_retries_with_the_same_uuid_and_keys() // Pending(uuid U) → registrar sees uuid U and same identity; one call
#[tokio::test] async fn setup_after_rejection_archives_and_uses_new_keys() // Rejected → new uuid, archived file exists; one call
#[tokio::test] async fn setup_when_registered_makes_no_request() // Ok(existing id), calls == 0
```

- [ ] **Step 2: Run** `cargo test e2ee::auth e2ee::register` → FAIL.
- [ ] **Step 3: Implement.** `from_page` ports spike `fetch_page`'s `define`/`val_text` parsing (body only, no network). `Web::home` builds `Home` with `e2ee: auth::from_page(&body)` when the state is `Active`/`Unknown`; update the three call sites. `prepare`/`setup` follow spec "Device lifecycle" exactly; each makes at most one `register` call; `setup` on `None` tries the spike import first. `describe` → `encrypted chats: device N` / `not set up yet` / `waiting for setup` / `device removed: set up again with ./discrete-messenger login` / the `NewerStore`/`Unreadable` note.
- [ ] **Step 4: Run** the tests → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 3: Noise socket

**Files:**
- Create: `connectors/messenger/src/e2ee/socket.rs`

**Interfaces:**
- Consumes: Task 1 `Store::noise_keypair`; Task 2 `E2eeAuth`.
- Produces: `pub const WS_URL: &str = "wss://web-chat-e2ee.facebook.com/ws/chat";` `pub const ORIGIN: &str = "https://www.messenger.com";` `pub const UA: &str` (the spike's Chrome 141 string);
  `pub trait Frames: Send { async fn send(&mut self, frame: Vec<u8>) -> anyhow::Result<()>; async fn recv(&mut self) -> anyhow::Result<Vec<u8>>; }`; `pub struct WsFrames`; `pub async fn dial(url: &str) -> anyhow::Result<WsFrames>` (Origin + User-Agent headers);
  `pub fn client_payload(auth: &E2eeAuth, wa_device_id: u32) -> Vec<u8>`;
  `pub struct NoiseConn<F: Frames>`; `pub async fn handshake<F: Frames>(frames: F, noise: KeyPair, payload: Vec<u8>, policy: NoiseCertPolicy) -> anyhow::Result<NoiseConn<F>>`;
  `impl<F: Frames> NoiseConn<F> { pub async fn send(&mut self, node: &Node) -> anyhow::Result<()>; pub async fn recv(&mut self) -> anyhow::Result<Node>; pub fn next_id(&mut self) -> String; pub async fn iq(&mut self, node: Node, timeout: Duration, later: &mut VecDeque<Node>) -> anyhow::Result<Node> }` (`iq` sets `id`, reads until `<iq id=…>` with `type=result|error`; other stanzas go to `later`; `type=error` → `Err` naming the code only);
  helpers `pub fn node(tag: &str, attrs: &[(&str, NodeValue)], content: Option<NodeContent>) -> Node`, `pub fn attr(n: &Node, k: &str) -> Option<String>`, `pub fn attr_jid(n: &Node, k: &str) -> Option<Jid>`, `pub fn children(n: &Node) -> &[Node]`, `pub fn bytes_of(n: &Node) -> Option<&[u8]>`;
  `#[cfg(test)] pub mod fake { pub fn pipe() -> (PipeFrames, PipeFrames); pub struct FakeServer; impl FakeServer { pub async fn accept(frames: PipeFrames) -> (FakeServer, Vec<u8> /*client payload*/); pub async fn send(&mut self, n: &Node); pub async fn recv(&mut self) -> Node } }`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn client_payload_is_messenger_web()         // decode with waproto: product MESSENGER, username == fbid, device == 122, passive false, pull true, fb_cat == cat bytes, platform BLUE_WEB, app_version 302.0.<revision>
#[tokio::test] async fn handshake_and_nodes_round_trip_with_a_fake_server() // fake gets the same payload; client sends <iq>, server reads it; server sends <success/>, client recv() == it
#[tokio::test] async fn iq_waits_for_its_answer_and_keeps_the_rest()        // server sends <message> then <iq id=X type=result>; iq() returns the result, later == [message]
#[tokio::test] async fn iq_error_and_timeout_are_errors_without_content()   // type=error code=404 → Err containing "404"; silence → Err after timeout (tokio::time::pause)
```

- [ ] **Step 2: Run** `cargo test e2ee::socket` → FAIL.
- [ ] **Step 3: Implement** by porting spike `client_payload`, `connect`, `Conn::{send,recv}` onto `Frames` (`XxHandshakeState::new_with_cert_policy`, prologue `WA_CONN_HEADER`). `FakeServer` ports `TestResponder` from wacore-noise `src/handshake.rs` tests (lines ~926–1030) with `wacore_noise::test_util::build_cert_chain_bytes`; tests pass `NoiseCertPolicy::DangerSkipCertChainVerify`, production passes `Strict`.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 4: Armadillo decode and encode

**Files:**
- Create: `connectors/messenger/src/e2ee/armadillo.rs`
- Create: `connectors/messenger/proto/{WAMsgTransport,WAMsgApplication,WAConsumerApplication,WACommon}.proto` (copied from whatsmeow `proto/`, header comment: source repo, commit `64f7de6`, MPL-2.0)
- Modify: `connectors/messenger/README.md` (attribution: whatsmeow protos MPL-2.0; armadillo decode ported from messenger-client `armadillo.rs`, AGPL; `wacore-*`/`waproto` MIT)

**Interfaces:**
- Produces: `pub enum Content { Text { text: String, reply_to: Option<String> }, Media { kind: &'static str, name: Option<String>, mime: Option<String>, caption: Option<String>, reply_to: Option<String> }, Edit { target: String, text: String }, Revoke { target: String }, Reaction { target: String, emoji: String }, Other(String) }`;
  `pub struct Decoded { pub content: Content, pub ephemeral_s: Option<u32>, pub skdm: Option<(String, Vec<u8>)> }` (`skdm` = group id + axolotl SKDM bytes from `MessageTransport.protocol.ancillary.skdm`);
  `pub fn decode(plaintext: &[u8]) -> Result<Decoded, ArmadilloError>`;
  `pub struct Quote { pub id: String, pub sender: String }`;
  `pub enum Outgoing { Text { text: String, reply_to: Option<Quote> }, Reaction { target: Quote, emoji: String }, Edit { target: String, text: String }, Revoke { target: String } }`;
  `pub fn encode_application(out: &Outgoing, franking_key: &[u8; 32]) -> Vec<u8>` (MessageApplication bytes, version 2 consumer payload, `frankingKey`, `frankingVersion = 0`);
  `pub fn encode_transport(app: &[u8], dsm_destination: Option<&str>, skdm: Option<(&str, &[u8])>, message_id: &str) -> Vec<u8>` (BackupDirective UPSERT with `message_id`, padding as whatsmeow `padMessage`);
  `pub fn stanza_kind(out: &Outgoing) -> (&'static str, Option<&'static str>)` → `("text", None)`, reaction `("reaction", None)`, edit `("text", Some("1"))`, revoke `("text", Some("8"))` (verify against whatsmeow `getAttrsFromFBConsumerMessage`).

- [ ] **Step 1: Write the failing tests** (golden bytes built in the test with the same prost structs, plus one hand-assembled byte vector per type so a wrong field number fails):

```rust
#[test] fn text_reply_reaction_edit_revoke_round_trip() // decode(encode_transport(encode_application(x))) gives the matching Content for each Outgoing
#[test] fn media_becomes_a_named_placeholder()          // image/file/video/audio payloads → Media{kind:"image"|"file"|…, name, mime}
#[test] fn a_timer_is_reported_not_hidden()             // chatEphemeralSetting{ephemeralExpiration:86400} → ephemeral_s == Some(86400)
#[test] fn skdm_is_extracted()                          // ancillary skdm{groupID:"g@g.us", bytes} → Some(("g@g.us", bytes))
#[test] fn calls_polls_and_unknown_are_other_not_errors() // unknown consumer field → Content::Other; truncated bytes → Err, Display names the layer only
```

- [ ] **Step 2: Run** `cargo test e2ee::armadillo` → FAIL.
- [ ] **Step 3: Implement**: copy spike `armadillo.rs` (messenger-client's decoder), add the `ephemeral`, `skdm`, franking and backup-directive fields by their whatsmeow field numbers, and the encode functions.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 5: Receive and decrypt

**Files:**
- Create: `connectors/messenger/src/e2ee/recv.rs`

**Interfaces:**
- Consumes: Task 1 `Store::stores`, Task 3 node helpers, Task 4 `decode`, `Decoded`.
- Produces: `pub struct Meta { pub id: String, pub chat: Jid, pub sender: Jid, pub from_me: bool, pub ts_ms: i64 }`; `pub struct Incoming { pub meta: Meta, pub decoded: Decoded }`;
  `pub enum Inbound { Message(Incoming), Undecryptable(Meta) }` (Tasks 13 and 15 add variants);
  `pub async fn handle_message(n: &Node, store: &mut Store, own_fbid: &str) -> (Vec<Inbound>, Vec<Node>)` (events + reply stanzas);
  `pub fn ack_for(n: &Node) -> Node`; `pub fn retry_receipt(n: &Node, store: &Store, count: u32) -> Node`.

- [ ] **Step 1: Write the failing tests** — a second in-memory party built with `wacore-libsignal` (`process_prekey_bundle` against our store's bundle, `message_encrypt`) produces real `pkmsg`/`msg` stanzas:

```rust
#[tokio::test] async fn a_pkmsg_then_msg_decrypt_to_text_and_get_inactive_receipts() // both Inbound::Message with the text; replies are <receipt type="inactive" id to>; consumed prekey removed from the store and saved
#[tokio::test] async fn our_own_other_device_is_from_me_in_the_recipient_chat()      // from = own fbid.0:104@msgr, recipient = peer@msgr → from_me, chat == peer@msgr, receipt type "sender"
#[tokio::test] async fn a_failed_decrypt_yields_a_placeholder_and_a_retry_receipt()  // garbage enc → Inbound::Undecryptable; reply is <receipt type="retry"> with <retry count="1"> and <registration>; no panic
#[tokio::test] async fn a_changed_identity_is_accepted()                              // peer re-keys → still decrypts; no error
```

- [ ] **Step 2: Run** `cargo test e2ee::recv` → FAIL.
- [ ] **Step 3: Implement** by porting spike `handle_message` (no unpadding for v3; `message_decrypt(..., UsePQRatchet::No)`; save after each decrypt), plus `retry_receipt` from whatsmeow `retry.go` `sendRetryReceipt` (keys included from count 2). Logs: chat/sender as `h8`, never plaintext.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 6: The E2EE link task

**Files:**
- Create: `connectors/messenger/src/e2ee/link.rs`
- Modify: `connectors/messenger/src/e2ee/mod.rs` (channel types)

**Interfaces:**
- Consumes: Tasks 1–5.
- Produces (`mod.rs`): `pub enum E2eeCmd { Auth(E2eeAuth), Shutdown }` (later tasks add variants); `pub enum E2eeEvent { Note(Option<&'static str>), Inbound(Inbound), NeedAuth }` (`Note(None)` = link up); `pub const RECONNECTING: &str = "encrypted chats reconnecting…";`
- Produces (`link.rs`): `pub const PREKEY_LOW: u32 = 10; pub const PREKEY_BATCH: u32 = 50; pub const KEEPALIVE: Duration = Duration::from_secs(25); pub const PONG_TIMEOUT: Duration = Duration::from_secs(20); pub const IQ_TIMEOUT: Duration = Duration::from_secs(20);`
  `pub struct LinkConfig { pub paths: StorePaths, pub account: String, pub auth: E2eeAuth }`; `pub struct LinkHandle { pub cmds: UnboundedSender<E2eeCmd>, pub events: UnboundedReceiver<E2eeEvent> }`; `pub fn spawn(cfg: LinkConfig) -> LinkHandle`;
  `pub enum Ended { Shutdown, Lost(String), AuthFailed, Rejected }`;
  `pub async fn login<F: Frames>(conn: &mut NoiseConn<F>, store: &mut Store, later: &mut VecDeque<Node>) -> Result<(), Ended>` (`<success>` → prekey count IQ, upload when < `PREKEY_LOW`, `<iq xmlns="passive" type="set"><active/>`; `<failure reason="401|403">` → `AuthFailed`);
  `pub async fn serve<F: Frames>(conn: &mut NoiseConn<F>, store: &mut Store, own_fbid: &str, cmds: &mut UnboundedReceiver<E2eeCmd>, events: &UnboundedSender<E2eeEvent>) -> Ended`.

- [ ] **Step 1: Write the failing tests** against `FakeServer` (`tokio::time::pause` for timers):

```rust
#[tokio::test] async fn login_uploads_prekeys_when_low_then_goes_active() // server count 3 → upload IQ with 50 keys + skey; then passive/active IQ; count 40 → no upload
#[tokio::test] async fn failure_401_is_auth_failed()
#[tokio::test] async fn messages_become_events_and_get_receipts()       // pkmsg from a test party → E2eeEvent::Inbound(Message); server receives a receipt
#[tokio::test] async fn keepalive_pings_and_a_missing_pong_ends_the_link() // ping after 25 s; no reply in 20 s → Ended::Lost
#[tokio::test] async fn server_ping_is_answered_and_low_prekey_notification_refills() // urn:xmpp:ping iq → result; <notification type="encrypt"><count value="2"/> → upload
#[tokio::test] async fn shutdown_ends_cleanly()
```

- [ ] **Step 2: Run** `cargo test e2ee::link` → FAIL.
- [ ] **Step 3: Implement.** `spawn` runs: `register::prepare` with `Icdc` (on `Err(off)` → `Note(Some(off.note()))` and wait for commands only); then loop: `dial(WS_URL)` → `handshake(.., Strict)` → `login` → `Note(None)` → `serve`. On `Lost`: `Note(Some(RECONNECTING))`, wait `run::backoff_for(run::attempt_after_loss(..))`. On `AuthFailed` or `auth.needs_refresh(now)`: emit `NeedAuth`, wait for `E2eeCmd::Auth`; a second `AuthFailed` with a fresh CAT → `store.set_registration(Rejected{..})`, `Note(Some(Off::Removed.note()))`. Log lines: states, counts, timings, `h8` ids only.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 7: Local message store and bridge (receive side)

**Files:**
- Create: `connectors/messenger/src/e2ee/msgstore.rs`, `connectors/messenger/src/e2ee/bridge.rs`
- Modify: `connectors/messenger/src/map.rs` (`Directory.e2ee_ready`, `ensure_e2ee_thread`)

**Interfaces:**
- Consumes: Task 5 `Inbound`, `Meta`; `map::Directory`; `wire::{WireMessage, WireEvent, WireContent, WireMedia}`.
- Produces (`msgstore.rs`): `pub const KEEP: usize = 500;` `pub struct MsgStore`; `pub fn open(root: &Path, account: &str) -> MsgStore`; `pub fn disabled() -> MsgStore`; `pub fn put(&mut self, msg: &WireMessage) -> Result<(), String>` (upsert by id, newest `KEEP`, atomic rewrite); `pub fn get(&mut self, conversation: &str, id: &str) -> Option<WireMessage>`; `pub fn page(&mut self, conversation: &str, before_ms: Option<i64>, limit: usize) -> (Vec<WireMessage>, bool)`.
- Produces (`map.rs`): `pub e2ee_ready: HashSet<String>`; `pub fn ensure_e2ee_thread(&mut self, key: &str, is_group: bool, ts_ms: i64) -> bool`.
- Produces (`bridge.rs`): `pub struct BridgeOut { pub events: Vec<WireEvent>, pub link: Vec<E2eeCmd> }`; `pub struct Bridge`; `pub fn new(me: String, store: MsgStore) -> Bridge`; `pub fn on_inbound(&mut self, ev: Inbound, dir: &mut Directory, now: Instant, wall_ms: i64) -> BridgeOut`; `pub fn tick(&mut self, now: Instant, wall_ms: i64) -> BridgeOut`; `pub fn next_deadline(&self) -> Option<Instant>`; `pub fn conversation_for(jid: &Jid, dir: &mut Directory, ts_ms: i64) -> (String, bool)`; `pub fn jid_for(conversation: &str, dir: &Directory) -> Option<Jid>`.

Id mapping: user JID (`msgr`) → the thread whose `dir.peers` value is `jid.user`, else the thread keyed `jid.user`, else `ensure_e2ee_thread(jid.user, false, ts)`; group JID (`g.us`) → `dir.peers` reverse, else thread keyed `jid.user`, else `ensure_e2ee_thread(jid.user, true, ts)`. `jid_for` is the inverse (`<peer or key>@msgr`, `<key>@g.us` for groups). Message id = stanza id. Undecryptable → `WireContent::Unsupported { kind: "undecryptable" }`. Media → `WireContent::{Image,File,Video,Audio}(WireMedia { name, mime, size: None, remote_ref: None, path: None })`. `Other` → `Unsupported { kind: "no_text" }`.

- [ ] **Step 1: Write the failing tests** (temp msgstore root):

```rust
#[test] fn store_keeps_the_newest_500_0600_and_pages_back()   // 510 puts → page(None, 50) newest 50, reached_start false; paging to the end → reached_start true; mode 0600, dir 0700
#[test] fn stores_of_two_accounts_never_mix()
#[test] fn a_text_becomes_received_and_is_stored()            // Received{from_me:false, content Text}, msgstore.get == Some
#[test] fn own_echo_is_from_me_in_the_peer_chat()
#[test] fn a_redelivered_message_is_shown_and_stored_once()   // same Inbound twice (and after a Bridge::new over the same store) → one Received
#[test] fn a_message_from_an_unlisted_chat_lists_the_chat_first() // ConversationUpdated (e2ee: true) precedes Received
#[test] fn evidence_is_recorded()                             // after an inbound, dir.e2ee_ready contains the conversation
#[test] fn a_disappearing_message_is_shown_never_stored_and_removed_on_time() // ephemeral_s 60 → Received; get == None; tick at +60 s → Removed
#[test] fn undecryptable_and_media_become_placeholders()
```

- [ ] **Step 2: Run** `cargo test e2ee::msgstore e2ee::bridge` → FAIL.
- [ ] **Step 3: Implement** as specified; dedupe set bounded at 5 000 ids plus `msgstore.get`.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 8: Wire the link into the connector run loop

**Files:**
- Modify: `connectors/messenger/src/engine.rs` (`Route`, `route`), `connectors/messenger/src/e2ee/bridge.rs` (`on_command`), `connectors/messenger/src/run.rs`

**Interfaces:**
- Consumes: Task 6 `spawn`, `LinkHandle`, `E2eeEvent`; Task 7 `Bridge`.
- Produces (`engine.rs`): `#[derive(Debug, PartialEq)] pub enum Route { LightSpeed, E2ee }`; `pub fn route(cmd: &WireCommand, dir: &Directory) -> Route` — `LoadHistory`, `Send`, `React`, `Edit`, `Unsend`, `DeleteForMe`, `MarkRead` on a thread with `encrypted(dir)` → `E2ee`; everything else (including `Mute`) → `LightSpeed`.
- Produces (`bridge.rs`): `pub fn on_command(&mut self, cmd: WireCommand, dir: &Directory, note: Option<&'static str>, now: Instant, wall_us: i64) -> BridgeOut` — Stage 1: `LoadHistory` → `History` from `MsgStore::page`; `Send` → `SendFailed` with `note.unwrap_or(NOT_YET)`; actions → `ActionFailed`; `MarkRead` → nothing. `pub const NOT_YET: &str = "encrypted chat: sending from this app comes in a later version";` (removed in Task 11).

- [ ] **Step 1: Write the failing tests:**

```rust
// engine.rs
#[test] fn encrypted_chat_commands_route_to_the_link_others_to_lightspeed() // send/react/load_history on "111" (encrypted) → E2ee; on "222" (group) → LightSpeed; mute and load_conversations → LightSpeed
// bridge.rs
#[test] fn history_of_an_encrypted_chat_comes_from_the_store()  // stored 3 → History with 3, reached_start true
#[test] fn a_send_before_sending_exists_fails_with_the_note()    // note Some(NeedsSetup text) → SendFailed error == that text
```

- [ ] **Step 2: Run** `cargo test engine::tests::encrypted_chat_commands bridge` → FAIL.
- [ ] **Step 3: Implement `run.rs`.** `connect` returns `(Socket, Option<E2eeAuth>)` from `Home.e2ee`. `supervise` owns `link: Option<LinkHandle>`, `bridge: Bridge` (`MsgStore::open(data_dir()/e2ee-messages, account)`, or `disabled()` without a data dir), `note: Option<&'static str>`. First auth → `link::spawn(LinkConfig { paths: StorePaths::for_session(&session.path, &account), .. })`; later auths → `E2eeCmd::Auth`. `drive`, `backoff` and `idle` also take link events (`select!`/`try_recv`): `Note(n)` → store it, emit `Status { Connected, detail: n }` when LightSpeed is up; `Inbound` → `bridge.on_inbound`; `NeedAuth` → `web.home` (30 s) → save cookie rotation as `connect` does → `E2eeCmd::Auth`. Commands go through `route`. Every `Connected` status carries the current note. `Shutdown` → `E2eeCmd::Shutdown`.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 9: "Set up encrypted chats": CLI, launcher, web Settings

**Files:**
- Modify: `connectors/messenger/src/main.rs`, `discrete-messenger` (launcher), `scripts/check.sh` (help lists `setup-e2ee`)
- Modify: `tui/src/web/wire.rs`, `tui/src/web/state.rs`
- Modify: `web/src/realBackend.ts`, `web/src/backend.ts`, `web/src/backendTypes.ts`, `web/src/components/SettingsModal.tsx`, `web/src/App.tsx`

**Interfaces:**
- Consumes: Task 2 `register::{setup, describe, StorePaths, Icdc}`, `session::lock`.
- Produces: connector command `setup-e2ee` (exit 0 + `encrypted chats are set up (device N)`; exit 1 + one-line reason; session lock busy → `quit discrete-messenger (terminal or web) first: it is using the session`); `login` while signed in prints `already_signed_in_text`, then, if `describe` is not `encrypted chats: device N`: on a terminal asks `Set up encrypted chats now? [y/N] ` and runs `setup-e2ee` on `y`, otherwise prints `To set up encrypted chats: ./discrete-messenger setup-e2ee`; `check` adds one `describe` line. Pure helper `pub fn setup_offer(described: &str) -> bool` in `main.rs`.
- Produces (TUI web): `ClientMsg::SetupEncryption` (wire name `setup_encryption`); `fn start_account_command(&mut self, args: &'static [&'static str], waiting: &str, out: &mut Vec<ServerMsg>) -> Result<(), Refusal>` (today's `start_login` body, which becomes `start_account_command(&["login", "--replace"], "Waiting for sign-in window", out)`); setup uses `&["setup-e2ee"]`, `"Setting up encrypted chats"`.
- Produces (web): `Backend.setupEncryption(): boolean`; `SettingsModal` prop `onSetupEncryption?: () => void` → button "Set up encrypted chats".

- [ ] **Step 1: Write the failing tests:**

```rust
// connectors/messenger/src/main.rs
#[test] fn login_offers_setup_until_a_device_is_registered() // setup_offer("encrypted chats: device 7") == false; other describe texts → true
// tui/src/web/state.rs (fake connector script, as logout_clears_chats_and_marks_signed_out)
#[test] fn setup_encryption_stops_the_connector_runs_setup_and_restarts_it() // script log shows "setup-e2ee"; connector restarted; a failing script → error with code action_failed and its last line
```
```ts
// web/src/realBackend.test.ts
it('sends setup_encryption', ...) // backend.setupEncryption() writes {"type":"setup_encryption"}
```

- [ ] **Step 2: Run** `cargo test setup` in both crates and `cd web && npm test` → FAIL.
- [ ] **Step 3: Implement.** Launcher: add `setup-e2ee` to the `check|path|logout|browser)` case and a usage line `$SELF setup-e2ee          set up encrypted chats (once; login offers it)`; check.sh asserts `--help` contains `setup-e2ee`.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 10: TUI and web show the link state, placeholders and the history line; import device 122

**Files:**
- Modify: `tui/src/aio_core.rs` (`ConnectorEvent::Status` gains `note`), `tui/src/connector.rs`, `tui/src/direct.rs` (`notice`, `unsupported_label`), `tui/src/app/mod.rs`, `tui/src/app/events.rs`, `tui/src/web/state.rs`
- Modify: `web/src/wire.ts`, `web/src/backendTypes.ts`, `web/src/components/MessageLog.tsx`

**Interfaces:**
- Produces (TUI): `ConnectorEvent::Status { account: AccountId, status: ConnectionStatus, note: Option<String> }` (`note` = non-empty `detail` of a `connected` status, else `None`; the 10 existing sites add `note: None` or bind `..`); `DirectConnector.notice: Option<String>` (last status's note); `unsupported_label("undecryptable") == "[Couldn't show this message]"`; on opening a chat with `end_to_end_encrypted && !capabilities.full_history`, status `🔒 Earlier messages are in the Messenger app.` (replaces `E2EE_STATUS`; the TUI has no in-log banner, so the status line is that one line); `read_only_reason` for an encrypted chat without `send_text` → `🔒 {notice}` when a notice exists, else today's text; web `Link.text` = notice while connected.
- Produces (web): `Chat.e2ee: boolean` (from `wc.e2ee`); `export function historyNote(chat: Chat): string | null` → `'Earlier messages are in the Messenger app.'` when `chat.e2ee && !chat.hasOlderMessages`, else `null`; `MessageLog` renders it above the first message; the disguise sheet (`sheet/ChatSheet.tsx`) does not; unsupported kind `undecryptable` shows `Couldn't show this message`.

- [ ] **Step 1: Write the failing tests:**

```rust
// tui/src/connector.rs
#[test] fn a_connected_status_with_detail_carries_the_note() // {"status":"connected","detail":"x"} → Status{Connected, note: Some("x")}; without detail → None
// tui/src/app/tests.rs
#[test] fn an_encrypted_chat_shows_the_history_line_and_the_setup_note() // open e2ee chat → status == "🔒 Earlier messages are in the Messenger app."; with notice "n" → read_only_reason == "🔒 n"
// tui/src/direct.rs
#[test] fn undecryptable_has_a_label()
```
```ts
// web/src/wire.test.ts (new)
it('shows the history note only for encrypted chats at their start', ...)
it('labels undecryptable messages', ...)
```

- [ ] **Step 2: Run** `cd tui && cargo test note history undecryptable`; `cd web && npm test` → FAIL.
- [ ] **Step 3: Implement** as above; `sample.jsonl` gains one `{"v":1,"event":"status","status":"connected","attempt":0,"detail":"encrypted chats reconnecting…"}` line (both crates' sample tests still pass).
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5 (manual, real account — Stage 1 done):** start `./discrete-messenger` once; `DM_CONNECTOR_LOG` shows `imported the earlier test device` and `encrypted chats up`; `./discrete-messenger check` prints `encrypted chats: device 122`; `ls ~/.config/discrete-messenger/messenger/` shows one `e2ee-*.json` (mode 600); send yourself a message from the phone → it appears in the TUI and in `./discrete-messenger web`; restart → still there. `device.json` stays where it is (deleting the spike folder is the user's call).
- [ ] **Step 6:** no commit — the user commits at milestones.

## Stage 2 — send text and replies; read receipts; typing

### Task 11: Send text and replies (1:1)

**Files:**
- Create: `connectors/messenger/src/e2ee/send.rs`
- Modify: `e2ee/mod.rs`, `e2ee/link.rs`, `e2ee/bridge.rs`, `map.rs` (`capabilities`), `e2ee/recv.rs` (incoming retry receipts)

**Interfaces:**
- Consumes: Tasks 3–8.
- Produces (`mod.rs`): `E2eeCmd::Send { local: u64, conversation: String, chat: Jid, out: Outgoing }`; `E2eeCmd::Devices { users: Vec<String> }`; `E2eeEvent::Sent { local: u64, id: String, ts_ms: i64 }`, `E2eeEvent::SendFailed { local: u64, error: String }`, `E2eeEvent::Devices { user: String, count: usize }`.
- Produces (`send.rs`): `pub fn message_id() -> String` (whatsmeow `GenerateMessageID` format: `3EB0` + 18 uppercase hex); `pub async fn devices<F: Frames>(conn: &mut NoiseConn<F>, users: &[String], later: &mut VecDeque<Node>) -> anyhow::Result<Vec<Jid>>` (`fbid:devices` IQ, chunks of 15, as whatsmeow `getFBIDDevices`/`parseFBDeviceList`); `pub async fn ensure_sessions<F: Frames>(conn, store: &mut Store, devices: &[Jid], later) -> anyhow::Result<()>` (prekey-bundle IQ for devices without a session, `process_prekey_bundle(.., UsePQRatchet::No)`); `pub async fn send_dm<F: Frames>(conn, store: &mut Store, own_fbid: &str, own_device: u32, to: &Jid, id: &str, out: &Outgoing, later) -> anyhow::Result<usize>` (port of whatsmeow `SendFBMessage` → `sendDMV3` → `prepareMessageNodeV3`: devices of `to` and of us minus this device; DSM transport for our own devices; franking tag = HMAC-SHA256(franking key, application bytes); returns devices reached).
- Produces (`link.rs`): a bounded cache of the last 50 sent `(id, to, out)` to answer incoming `<receipt type="retry">` by re-encrypting for that device; `<ack class="message" id>` → `Sent`; no ack in `SEND_TIMEOUT` → `SendFailed`.
- Produces (`map.rs`): `pub fn capabilities_for(t: &ThreadInfo, dir: &Directory) -> WireCapabilities` — encrypted and (`dir.e2ee_ready` contains it) and `dir.e2ee_up` → `send_text: true, react: true, open_marks_read: true, send_attachment: false, full_history: false`; other encrypted → all false; not encrypted → today's. `Directory.e2ee_up: bool` set by `run.rs` from `Note(None)`/`Note(Some)`; a change emits `ConversationUpdated` for every `e2ee_ready` chat.
- Produces (`bridge.rs`): `Send` text with optional `reply_to` (quote sender from `msgstore.get`) → `E2eeCmd::Send`; pacing reuses `engine::SEND_LIMITS` rules; `Sent` → `SendConfirmed` and a stored own `WireMessage`; `Devices{count>0}` → evidence; opening an `encrypted` chat's history also sends `E2eeCmd::Devices` for its peer once per run. `NOT_YET` removed.

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn a_dm_reaches_every_peer_and_own_device_but_this_one() // fake server answers devices (peer: 0,5; us: 0,104,this) and bundles; message node has <participants> with 4 <to>; each decrypts in a test party; own-device payload carries DSM destination
#[tokio::test] async fn the_server_ack_confirms_and_silence_fails()
#[tokio::test] async fn a_retry_receipt_resends_to_that_device_only()
#[test] fn a_reply_quotes_the_stored_message()                  // Outgoing::Text{reply_to: Some(Quote{id, sender})}
#[test] fn sendable_only_with_evidence_and_the_link_up()       // capabilities_for: no evidence → false; evidence + down → false; both → send_text true
#[test] fn sends_fail_loudly_when_the_link_is_down_or_drops()  // send while e2ee_up false → SendFailed(note) at once; pending send + Note(Some) → SendFailed "may still have been delivered"; ConversationUpdated shows read-only
```

- [ ] **Step 2: Run** `cargo test e2ee` → FAIL.
- [ ] **Step 3: Implement** as above. Docs: `docs/connector-protocol.md` capability rows note that encrypted chats turn sendable only when proven encrypted and connected.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 12: TUI and web follow capabilities, not the encrypted flag

**Files:**
- Modify: `tui/src/direct.rs` (`act`, `send_text_reply`), `tui/src/app/mod.rs` (`read_only_reason`), `tui/src/app/events.rs`, `tui/src/web/state.rs` (`chat`: `can_send: c.capabilities.send_text`)
- Modify: `web/src/wire.ts` (`mapWireChat`), `web/src/App.tsx` (header label), `web/src/backend.ts` (mock chat stays read-only via `can_send`)

**Interfaces:**
- Produces: TUI `act` refuses `React` when `!capabilities.react`, `Edit`/`Unsend` when `!capabilities.send_text`, with `"this chat is read-only here"` (encrypted: the connector's notice when present); no `end_to_end_encrypted` check remains in `act`/`send_text_reply`/`read_only_reason`. Web: `e2eeReadOnly: !wc.can_send`; `e2eeReason`: `undefined` when sendable, else `wc.e2ee ? 'Encrypted chat: read-only here for now.' : 'This chat is read-only.'`; header shows `end-to-end encrypted` when `chat.e2ee`, plus ` · read-only` only when `e2eeReadOnly`.

- [ ] **Step 1: Write the failing tests:**

```rust
// tui/src/direct.rs
#[test] fn a_sendable_encrypted_chat_takes_text_reactions_and_edits() // conv e2ee + send_text/react → send_text Ok, act(React) reaches the connector
#[test] fn a_read_only_encrypted_chat_still_refuses()
// tui/src/web/state.rs
#[test] fn can_send_follows_capabilities() // e2ee + send_text → can_send true
```
```ts
// web/src/wire.test.ts
it('an encrypted chat that can send is not read-only', ...)
```

- [ ] **Step 2: Run** `cd tui && cargo test`; `cd web && npm test` → FAIL.
- [ ] **Step 3: Implement** as above.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

### Task 13: Read receipts and typing, both ways

**Files:**
- Modify: `connectors/messenger/src/wire.rs` (`WireCommand::Typing`, `COMMANDS` → 12), `docs/connector-protocol/sample.jsonl` (hello lists `typing`), `docs/connector-protocol.md` (row `typing`: `conversation`, `typing` → nothing; ignored outside sendable encrypted chats), `engine.rs` (`route`: `Typing` → `E2ee` for encrypted, ignored otherwise), `e2ee/{mod,recv,link,bridge}.rs`
- Modify: `tui/src/aio_core.rs` (`Command::Typing { account, conversation, typing }`), `tui/src/connector.rs`, `tui/src/app/input.rs`, `tui/src/web/{wire,state}.rs`
- Modify: `web/src/realBackend.ts`, `web/src/backend.ts`, `web/src/components/MessageComposer.tsx`

**Interfaces:**
- Produces (connector): `WireCommand::Typing { conversation: String, typing: bool }`; `Inbound::Read { chat: Jid, reader: Jid, ids: Vec<String> }`, `Inbound::Typing { chat: Jid, sender: Jid, typing: bool }`; `E2eeCmd::Read { chat: Jid, sender: Option<Jid>, ids: Vec<String>, ts_s: i64 }` (`<receipt type="read">` with `<list><item id/></list>`, whatsmeow `MarkRead`), `E2eeCmd::Typing { chat: Jid, typing: bool }` (`<chatstate to><composing/>` or `<paused/>`). Bridge: `MarkRead{up_to_ms}` → ids of stored messages from others at or before it, not yet marked; inbound read → `ReadBy { up_to_ms: newest stored ts among ids }` (never for this account); inbound chatstate → `Typing`.
- Produces (TUI/web): typing `true` when the input of a sendable chat becomes non-empty, again at most every 3 s while keys arrive, `false` on send, clear, or chat switch; only when the connector lists `typing`, and not when read receipts are off (`DM_READ_RECEIPTS=0` / web `readReceipts: false`). Web `ClientMsg::Typing { chat, typing }` (wire name `typing`); `Backend.setTyping(chat: string, typing: boolean)`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn hello_lists_every_command_by_its_wire_name() // (existing test, now 12 incl. typing)
#[test] fn mark_read_sends_one_receipt_for_unread_ids_from_others() // ids 1,2 (others), 3 (mine) → Read{ids:[1,2]}; repeat → nothing
#[test] fn a_peer_read_receipt_becomes_read_by_their_newest_message()
#[tokio::test] async fn chatstates_go_both_ways() // inbound <chatstate><composing/> → Typing true; E2eeCmd::Typing → server gets <chatstate><composing/>
// tui
#[test] fn typing_is_sent_once_per_3_s_and_stops_on_send() 
#[test] fn no_typing_when_read_receipts_are_off()
```
```ts
it('sends typing at most every 3 s and false on send', ...)
```

- [ ] **Step 2: Run** both crates' `cargo test` and `npm test` → FAIL.
- [ ] **Step 3: Implement** as above.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

## Stage 3 — reactions, edits, unsend

### Task 14: Reactions, edits and unsend, both ways

**Files:**
- Modify: `connectors/messenger/src/e2ee/bridge.rs`, `e2ee/link.rs`

**Interfaces:**
- Consumes: Task 4 `Outgoing::{Reaction, Edit, Revoke}`, `stanza_kind`; Task 11 `E2eeCmd::Send` (reused with those `out` values; `local` = 0 for actions, matched by target).
- Produces (bridge): inbound `Reaction{target, emoji}` → `WireEvent::Reaction { actor: sender fbid }`; `Edit` → `Received` of the stored message with new text and `edited: true` (store updated; unknown target → ignored and logged); `Revoke` → `Received` with `Unsupported { kind: "unsent" }` (store updated). Outbound `React` → `Outgoing::Reaction`; `Edit`/`Unsend` only for stored messages with `from_me` (else `ActionFailed "only your own messages"`); `DeleteForMe` → `ActionFailed "not available in encrypted chats yet"`. Settle on the server ack (`Reaction` from this account / `Received` edited / unsent), or `ActionFailed` after `engine::ACTION_TIMEOUT`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn inbound_reaction_edit_and_revoke_reach_the_host_and_the_store()
#[test] fn edit_and_unsend_only_touch_our_own_stored_messages()
#[test] fn an_action_settles_on_ack_and_fails_after_15_s()
#[tokio::test] async fn an_edit_goes_out_with_edit_attr_1_and_a_revoke_with_8()
```

- [ ] **Step 2: Run** `cargo test e2ee::bridge e2ee::link` → FAIL.
- [ ] **Step 3: Implement** as above.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

## Stage 4 — encrypted group chats

### Task 15: Group chats with sender keys

**Files:**
- Modify: `connectors/messenger/src/e2ee/{recv,send,link,bridge}.rs`

**Interfaces:**
- Consumes: Task 1 `SenderKeys`; Task 4 `Decoded.skdm`; Task 11 `send.rs`.
- Produces (`recv.rs`): `skmsg` → `group_decrypt` with `SenderKeyName::new(group_jid, sender address)`; an `skdm` inside any decrypted 1:1 payload → `process_sender_key_distribution_message` (saved); a missing sender key → `Undecryptable` + retry receipt.
- Produces (`send.rs`): `pub async fn group_members<F: Frames>(conn, group: &Jid, later) -> anyhow::Result<Vec<String>>` (group info IQ, port of whatsmeow `getGroupInfo`); `pub async fn send_group<F: Frames>(conn, store: &mut Store, own_fbid: &str, own_device: u32, group: &Jid, id: &str, out: &Outgoing, later) -> anyhow::Result<usize>` (port of `sendGroupV3`: SKDM to every member device each send, `<enc type="skmsg">`, `phash`).
- Produces (`bridge.rs`/`map.rs`): group evidence = an inbound group message, or `group_members` non-empty; group chats follow the same capabilities rules; senders named from `dir.names`.

- [ ] **Step 1: Write the failing tests** (three in-memory parties):

```rust
#[tokio::test] async fn a_group_message_decrypts_after_its_skdm()      // party B sends SKDM in pkmsg, then skmsg → Inbound::Message in the group chat, sender B
#[tokio::test] async fn a_group_send_distributes_our_sender_key_and_members_decrypt() // B and C both decrypt the skmsg
#[tokio::test] async fn an_skmsg_without_a_sender_key_is_a_placeholder_with_retry()
#[test] fn a_group_jid_maps_to_its_thread_and_back()
```

- [ ] **Step 2: Run** `cargo test e2ee` → FAIL.
- [ ] **Step 3: Implement** as above.
- [ ] **Step 4: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 5:** no commit — the user commits at milestones.

## Stage 5 — logout removes the device; checklist and docs

### Task 16: Logout removes the device; checklist and docs

**Files:**
- Modify: `connectors/messenger/src/main.rs` (`logout [--force]`), `e2ee/link.rs` (`remove_device`), `discrete-messenger` (usage `logout [--force]`), `tui/src/web/state.rs` (`logout`)
- Modify: `docs/messenger-checklist.md`, `connectors/messenger/README.md`, `README.md` (encrypted chats section: what works, placeholders, plain-text store trade-off, setup, logout)

**Interfaces:**
- Consumes: Task 1 `Store::remove`, Task 3 `handshake`, Task 6 `login`.
- Produces: `pub async fn remove_device<F: Frames>(conn: &mut NoiseConn<F>, store: &Store, later: &mut VecDeque<Node>) -> anyhow::Result<()>` (`<iq xmlns="fbid:devices" type="set" to="s.whatsapp.net"><remove id="N"><identity>pub</identity></remove></iq>`, whatsmeow `Logout` Messenger branch). `logout` (holds the session lock): registered store → page → connect → `remove_device` within 20 s → remove store, message store folder, session; on failure exit 1 with `could not remove this app's encrypted-chat device (<offline|signed out|refused>); nothing was deleted. Try again online, or run: ./discrete-messenger logout --force`. `--force`: deletes anyway and prints `the encrypted-chat device stays listed in Messenger's settings until you remove it there`. Pending/rejected/no store: deletes locally, no request. Web `logout`: stop the connector, run `logout`, check its status; failure → `refuse(Code::ActionFailed, last stderr line)` and reconnect, chats kept; success → today's reset.

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn remove_device_sends_the_fbid_devices_iq() // fake server sees id=N and our identity; result → Ok
#[tokio::test] async fn logout_keeps_everything_when_removal_fails_and_force_deletes() // logout_with(..) over a fake: Err → store, msgstore, session all still exist; force → all gone
// tui/src/web/state.rs
#[test] fn a_failed_logout_is_shown_and_keeps_the_session() // fake script exits 1 → error code action_failed with its line; link not signed_out
```

- [ ] **Step 2: Run** the tests → FAIL.
- [ ] **Step 3: Implement** as above (`logout_with` takes injected paths and a connect closure so the test needs no network).
- [ ] **Step 4: Add checklist rows** to `docs/messenger-checklist.md` (replace row 32): receive in an encrypted 1:1; send to yourself (phone shows it); send to a consenting friend; reply; react / remove reaction; edit; unsend; read receipt both ways; typing both ways; encrypted group: receive, send, react; restart keeps messages and shows "Earlier messages are in the Messenger app."; messages sent while the app was closed arrive at the next start; web: send in an encrypted chat, disguise shows no new wording; `logout` removes the device (Messenger settings no longer list it); `logout` offline fails and keeps keys; `logout --force` says the device stays listed.
- [ ] **Step 5: Run** → PASS; `sh scripts/check.sh` → `all checks passed`.
- [ ] **Step 6 (manual, real account):** walk the new checklist rows; each ❌ gets an offline test, then a fix.
- [ ] **Step 7:** no commit — the user commits at milestones.
