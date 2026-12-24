# Messenger E2EE spike in Rust: report (2026-12-24)

## Result

- **Registered:** worked on the first attempt. ICDC returned HTTP 200, inner `status=200`, `type="new"`, `product="msgr"`, `wa_device_id=122`. One device in total. Its keys are in `e2ee-spike/device.json` (mode 0600).
- **Connected:** worked. The websocket upgraded (101), the Noise XX handshake finished, and the server's cert chain verified against the WhatsApp root key. The login reply was `<success>`.
- **Set up:** the server had 0 prekeys, so the spike uploaded 100 prekeys plus the signed prekey. The server accepted them, and `passive=false` was acknowledged.
- **Listening:** yes. Listener PID 3409 writes to `e2ee-spike/listen.log` and exits by itself after 30 minutes. The second run reused device 122 and did not register again. The server reported 100 prekeys.
- **Decryption proven (later the same day):** the user sent `spike-ok-7319` from their phone; the log shows 2 `decrypted:` lines (`pkmsg` v3 → armadillo text), one with `match=true`. Both were the user's own messages echoed to the new device (`from_me=true`, sender device 104).
- Nothing failed. No retries were needed, and nothing was sent besides these: the login, the prekey count and upload IQs, the `passive` IQ, keepalive `w:p` pings, ping replies, and acks or delivery receipts (`inactive`/`sender`) for incoming stanzas.
- No secrets in logs. The page fetch logs only the names of the `Set-Cookie` headers; none came back, so no rotation was missed. The CAT and cookies are never written. The fbid and chat ids appear only as 8-hex sha256 hashes.

Spike files:
- `e2ee-spike/src/main.rs` (731 lines): page, ICDC, client payload, Noise socket, IQs, receive and decrypt
- `e2ee-spike/src/store.rs` (337 lines): device and Signal stores in JSON
- `e2ee-spike/src/armadillo.rs` (446 lines): copied unchanged from messenger-client
- Logs: `run1.log` (registration run) and `listen.log` (current listener)

## whatsapp-rust 0.9: fit

**Verdict: use its lower crates as libraries. Do not use its `Client`. No fork is needed.**

Used as-is, and all of them worked live on the first try:

| Crate | What it did |
|---|---|
| `wacore-noise` | `XxHandshakeState::new(noise_kp, payload_bytes, WA_CONN_HEADER)` takes raw client-payload bytes, so the Messenger payload goes straight in. Also `NoiseCipher` and `FrameDecoder`/`encode_frame`. The cert check passed against Meta's E2EE server. |
| `wacore-binary` | Binary XML `marshal`, `unmarshal_ref` and `util::unpack`. `Jid` already knows the `msgr` server. |
| `wacore-libsignal` | Key generation, XEdDSA signature, `message_decrypt`, and the record types. It ships no store implementation, so the spike has a roughly 150-line in-memory store copied from the shape in its `tests/pqxdh.rs`. |
| `waproto` | `ClientPayload` already has `product=MESSENGER`, `fbCat` and `fbUserAgent`. Also `ConsumerApplication` and the v2 `Message`. |

Missing for Messenger mode, and why the high-level `whatsapp-rust::Client` does not fit:
- **Client payload:** `Device::get_client_payload()` is hard-wired to WhatsApp (login or pairing payload), and there is no hook to replace it. whatsmeow has `GetClientPayload` for this. So `Client` cannot log in to Messenger without a fork.
- **CAT auth:** nothing exists. Messenger passes the CAT in `fbCat`, and refreshing it needs the `MAWCatQuery` GraphQL call. That is our own code.
- **ICDC registration** (`reg-e2ee.facebook.com/v2/fb_register_v2`): nothing exists. It is our own code, about 60 lines.
- **Armadillo protos** (`waMsgTransport`, `waMsgApplication`, `waCommon`, the `waArmadillo*` set): not in waproto. waproto only has `ConsumerApplication`. whatsapp-rust's receive path assumes v2 padded `wa::Message`, while Messenger uses `enc v="3"` with no padding.
- **FB message types:** whatsmeow's `events.FBMessage` / `sendfb.go` has no counterpart.
- **msmsg:** whatsapp-rust handles it only for Meta AI bot secrets. Ordinary Messenger 1:1 messages arrive as `pkmsg`/`msg` v3, so msmsg is not needed for the basic feature.
- **Post-login flows:** `Client` also runs WhatsApp-only steps (app-state sync, usync, props, LID migration). whatsmeow skips these when `MessengerConfig != nil`.
- **WS URL and Origin:** `wss://web-chat-e2ee.facebook.com/ws/chat` with `Origin: https://www.messenger.com`. The spike uses tokio-tungstenite directly. I did not check whether whatsapp-rust's transport factory accepts a custom URL.

**Alternative already in our dependency tree.** Our connector depends on `messenger-client` (rgryta/messenger-sync, pinned a9f52ba, AGPL). It already has:
- `e2ee.rs`: the Messenger client payload and connect, the same as this spike
- `armadillo.rs`: the decoder used here
- the `whatsapp-client` crate (rgryta/whatsapp-sync, git-pinned, AGPL) for Noise and Signal

But it adopts a browser device instead of registering through ICDC, and its device store is Postgres (`sqlx`). We would need to vendor parts of it or replace the store. whatsapp-rust's crates are on crates.io, MIT, maintained and need no Postgres.

**Recommendation:** build on `wacore-noise`, `wacore-binary`, `wacore-libsignal` and `waproto`, plus our own Messenger layer: ICDC, payload, CAT, armadillo protos, file-backed store. Take the armadillo decode from messenger-client.

## Protocol steps, in order, with their source

1. **Page:** `GET https://www.messenger.com/` with the session cookies. From the page take `CurrentUserInitialData.USER_ID`, `MessengerWebInitData.appId`, `MessengerWebInitData.cryptoAuthToken.{encrypted_serialized_cat, expiration_time_in_seconds}` (valid about 14 days) and `__spin_r`.
   - Source: mautrix-meta `types/account.go`, `httpclient/configs.go`; messenger-client `page.rs`.
2. **Keys:** generate the noise keypair, identity keypair, registration id (14-bit), signed prekey id 1 (signature over the 33-byte `0x05||pub`), 100 one-time prekeys, and a random device UUID. Store them before registering.
   - Source: whatsmeow `store`, `prekeys.go`.
3. **ICDC register:** `POST https://reg-e2ee.facebook.com/v2/fb_register_v2`, form-encoded and sent without cookies.
   - Fields: `fbid`, `fb_cat`, `app_id`, `device_id`=UUID, `e_regid` (b64 u32 BE), `e_keytype`=b64(0x05), `e_ident` (b64 32 bytes), `e_skey_id` (b64 3 bytes BE), `e_skey_val`, `e_skey_sig`.
   - Headers: Origin and Referer `https://www.messenger.com`.
   - Reply: `{status:200, type:"new", product:"msgr", wa_device_id:N}`. The device JID is `fbid.0:N@msgr`.
   - Source: mautrix-meta `pkg/messagix/e2ee-register.go`, `endpoints/facebook.go`.
4. **Socket:** `wss://web-chat-e2ee.facebook.com/ws/chat` with headers `Origin: https://www.messenger.com` and a Chrome User-Agent.
   - Source: whatsmeow `client.go` (the `MessengerConfig` branch of `Connect`), mautrix-meta `e2ee-client.go`.
5. **Noise XX:** prologue `WA\x06\x03`. The ClientFinish payload is a `ClientPayload` with:
   - `username=fbid`, `device=N`, `product=MESSENGER`, `fbCat=CAT`, `fbUserAgent=UA`, `passive=false`, `pull=true`, `connectType=WIFI_UNKNOWN`, `connectReason=USER_ACTIVATED`
   - user agent: `platform=BLUE_WEB`, `appVersion=302.0.<__spin_r>`, `RELEASE`, `Linux`/`Chrome`, mcc/mnc `000`
   - Sources: whatsmeow `handshake.go`, mautrix-meta `getClientPayload` in `e2ee-client.go`.
6. **Login result:** `<success>` or `<failure reason>`. Then:
   - `<iq xmlns=encrypt type=get><count/>`; if fewer than 5, upload prekeys with `<iq xmlns=encrypt type=set>` containing `registration`, `type`, `identity`, `list`, `skey`.
   - Then `<iq xmlns=passive type=set><active/>`.
   - Keepalive: `<iq xmlns=w:p type=get>` every 20–30 s; reply to `urn:xmpp:ping`.
   - Source: whatsmeow `connectionevents.go` (`handleConnectSuccess`), `prekeys.go`, `keepalive.go`.
7. **Receive:** `<message from=fbid.0:dev@msgr id t [recipient] ...><enc type=pkmsg|msg v=3>`.
   - The Signal address is `(fbid, device)`.
   - Messages your own phone sends arrive with `from` = your own fbid and `recipient` = the chat.
   - Reply with `<receipt type=inactive|sender>`; for other stanzas, `<ack class=...>`.
   - Source: whatsmeow `message.go` (`handleEncryptedMessage`, `parseMessageSource`), `receipt.go`.
8. **Decrypt:** libsignal `message_decrypt`, no unpadding for v3, then `MessageTransport` → `MessageApplication` (version 2 = FB) → `ConsumerApplication` (text, media, edit, revoke, reaction).
   - Source: whatsmeow `message.go` (`decryptDM`, `unpadMessage`), `armadillomessage.go`, `proto/waMsgTransport`, `waMsgApplication`, `waConsumerApplication`; messenger-client `armadillo.rs`.
9. **CAT refresh:** when the CAT is under a day from expiry, or the login fails, use the GraphQL `MAWCatQuery` (`secure_message_over_wa_cat_query`), or fetch the page again.
   - Source: mautrix-meta `e2ee-client.go` (`refreshCAT`).

## Size of the real feature (rough)

| Piece | Rust LOC |
|---|---|
| Device registration, durable store (file or SQLite), locking, prekey refill, signed-prekey rotation | ~500 |
| Socket: reconnect, backoff, keepalive, CAT refresh, stream errors, offline backlog | ~500 |
| Receive: 1:1 and group (`skmsg` sender keys, SKDM), retry receipts, identity changes | ~700 |
| Armadillo decode: text, reply, media refs, edit, unsend, reaction, group metadata (446 lines exist) | ~300 more |
| Send: device-list query, prekey bundle fetch, session setup, encrypt fan-out to the peer's and our own devices, armadillo encode, stanza with participants (whatsmeow `sendfb.go` is 676 Go lines) | ~1,000 |
| Reactions, edits, unsend outbound (ConsumerApplication variants) | ~250 |
| Read receipts (`<receipt type=read>`) and typing | ~100 |
| Mapping into our JSON-lines wire protocol (E2EE thread ↔ LightSpeed thread keys, echoes, dedupe) | ~400 |
| Tests (golden protos, fake socket) | ~1,000 |
| **Total** | **~4,500–5,000** |

- Estimate: about 3–4 weeks for one developer.
- Media download and upload are not included; they add about 1 more week.

## Risks

- **Device limits and account flags:**
  - `wa_device_id=122` means this account has had many E2EE devices registered. Meta's cap on live companion devices is not known.
  - ICDC re-registration should never loop. The UUID and keys must persist.
  - Rapid re-registering, or a mismatched client payload (version, platform), may trigger checkpoints.
  - Each install is a new device that the user's contacts' clients fan out to.
- **Device cleanup:** this spike's device 122 stays registered until it is removed. Removal is `<iq xmlns=fbid:devices type=set><remove id=N><identity/>` (whatsmeow `client.go` Logout). The spike did not run it. Removing it is the user's call.
- **Key storage:** the identity, noise, signed-prekey and prekey private keys and the Signal sessions are as sensitive as the cookies. They need a 0600 file, atomic writes, and the same locking as `session.json`. Losing the store means re-registering, and the peers' sessions break (retry receipts recover).
- **Cookie rotation:** each page fetch can rotate cookies. The real connector must save rotations, as `run.rs` already does. The spike only logs cookie names and saw none.
- **Untested paths:**
  - Group `skmsg`, retry receipts and PQ (Kyber) prekeys are not done. The server's count reply includes `pq_count`, so Meta supports PQXDH. Without Kyber prekeys, senders should fall back to classic X3DH, but this is unverified.
- **Licence:** whatsapp-rust is MIT and mautrix-meta is AGPL, the same as our connector. The armadillo code copied from messenger-client is AGPL. That is fine for the connector, which is already AGPL.
