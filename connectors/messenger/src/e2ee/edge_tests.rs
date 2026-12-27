//! Edge cases of the encrypted-chat receive path and key store, in the style of `recv.rs`'s
//! own tests (tokio tests, `test_support::Peer` as the other party, temp stores on disk).
//!
//! These pin the properties this repo's glue around wacore-libsignal must keep: no plaintext
//! from a replayed, tampered, truncated or foreign ciphertext; a bad message does not break
//! the session; every message key is fresh; the key file stays 0600 and a widened file is
//! refused; a contact's key change is trusted but shown.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use wacore_libsignal::protocol::{
    Direction, IdentityChange, IdentityKey, IdentityKeyStore, KeyPair, ProtocolAddress,
};

use super::armadillo::{Content, Outgoing};
use super::recv::test_support::{Peer, stanza, tempdir};
use super::recv::{Inbound, Incoming, handle_message};
use super::socket::attr;
use super::store::{Store, StoreError};

const PEER_DEV: &str = "200.0:3@msgr";

fn text_of(i: &Inbound) -> Option<&str> {
    match i {
        Inbound::Message(Incoming { decoded, .. }) => match &decoded.content {
            Content::Text { text, .. } => Some(text),
            _ => None,
        },
        _ => None,
    }
}

fn is_placeholder(events: &[Inbound], id: &str) -> bool {
    matches!(events, [Inbound::Undecryptable(m)] if m.id == id)
}

fn has_retry(replies: &[super::socket::Node]) -> bool {
    replies
        .iter()
        .any(|r| r.tag == "receipt" && attr(r, "type").as_deref() == Some("retry"))
}

fn mode(p: &std::path::Path) -> u32 {
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

/// Ours and a peer whose session is already past the prekey message.
async fn established(tag: &str) -> (std::path::PathBuf, Store, Peer) {
    let d = tempdir(tag);
    let path = d.join("ours.json");
    let mut ours = Store::create_pending(&path, "100").unwrap();
    let mut peer = Peer::new(&d, "peer.json", "200", &ours).await;
    let first = peer.enc("first").await;
    let (ev, _) = handle_message(&stanza("S0", PEER_DEV, None, first), &mut ours, "100").await;
    assert_eq!(text_of(&ev[0]), Some("first"));
    (path, ours, peer)
}

// --- replay -----------------------------------------------------------------------------

#[tokio::test]
async fn a_replayed_ciphertext_after_a_restart_shows_nothing() {
    let (path, mut ours, mut peer) = established("replay-restart").await;
    let n = stanza("R1", PEER_DEV, None, peer.enc("once").await);
    let (ev, _) = handle_message(&n, &mut ours, "100").await;
    assert_eq!(text_of(&ev[0]), Some("once"));
    drop(ours);
    // The ratchet state on disk must already have moved past R1's counter.
    let mut reloaded = Store::load(&path, "100").unwrap().unwrap();
    let (ev, replies) = handle_message(&n, &mut reloaded, "100").await;
    assert!(
        ev.is_empty(),
        "a replay after restart was shown again: {ev:?}"
    );
    assert!(
        !has_retry(&replies),
        "a replay must not ask the sender to resend"
    );
}

#[tokio::test]
async fn a_replayed_prekey_message_after_a_restart_shows_nothing() {
    let d = tempdir("replay-pk");
    let path = d.join("ours.json");
    let mut ours = Store::create_pending(&path, "100").unwrap();
    let mut peer = Peer::new(&d, "peer.json", "200", &ours).await;
    let pk = peer.enc("hello").await;
    assert_eq!(pk.0, "pkmsg");
    let n = stanza("P1", PEER_DEV, None, pk);
    assert_eq!(handle_message(&n, &mut ours, "100").await.0.len(), 1);
    let mut reloaded = Store::load(&path, "100").unwrap().unwrap();
    let (ev, _) = handle_message(&n, &mut reloaded, "100").await;
    assert!(
        ev.iter().all(|e| text_of(e).is_none()),
        "the consumed one-time prekey let a replayed pkmsg decrypt again: {ev:?}"
    );
}

/// Byte range of field 4 (the signed message) in a serialized prekey message:
/// one version byte, then protobuf fields.
fn inner_message_range(ct: &[u8]) -> std::ops::Range<usize> {
    fn varint(b: &[u8], i: &mut usize) -> usize {
        let (mut v, mut shift) = (0usize, 0);
        loop {
            let x = b[*i];
            *i += 1;
            v |= ((x & 0x7f) as usize) << shift;
            if x & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    }
    let mut i = 1;
    while i < ct.len() {
        let key = varint(ct, &mut i);
        match key & 7 {
            0 => {
                varint(ct, &mut i);
            }
            2 => {
                let len = varint(ct, &mut i);
                if key >> 3 == 4 {
                    return i..i + len;
                }
                i += len;
            }
            w => panic!("unexpected wire type {w}"),
        }
    }
    panic!("no signed message in the prekey message")
}

// --- tampering, truncation, wrong key -----------------------------------------------------

#[tokio::test]
async fn a_tampered_ciphertext_is_a_placeholder_and_the_session_survives() {
    let (_, mut ours, mut peer) = established("tamper").await;
    for at in [0usize, 5, usize::MAX] {
        let (kind, mut ct) = peer.enc("secret").await;
        // A prekey message wraps the signed message in an unauthenticated protobuf
        // (registration id, prekey ids): tamper inside the signed message itself.
        let inner = if kind == "pkmsg" {
            inner_message_range(&ct)
        } else {
            0..ct.len()
        };
        let i = match at {
            0 => 0,
            usize::MAX => inner.end - 1, // the last byte of the 8-byte MAC
            n => inner.start + n,
        };
        // Byte 0 is the version byte; only its high nibble is read, so change the
        // version itself (3 -> 2 is refused).
        ct[i] ^= if i == 0 { 0x10 } else { 0x01 };
        let id = format!("T{i}");
        let (ev, replies) =
            handle_message(&stanza(&id, PEER_DEV, None, (kind, ct)), &mut ours, "100").await;
        assert!(is_placeholder(&ev, &id), "byte {i}: {ev:?}");
        assert!(ev.iter().all(|e| text_of(e).is_none()));
        assert!(
            has_retry(&replies),
            "byte {i}: a retry receipt asks for it again"
        );
    }
    // The failures did not move the receiving chain: the next genuine message decrypts.
    let (ev, _) = handle_message(
        &stanza("T-ok", PEER_DEV, None, peer.enc("still fine").await),
        &mut ours,
        "100",
    )
    .await;
    assert_eq!(text_of(&ev[0]), Some("still fine"));
}

#[tokio::test]
async fn a_truncated_or_empty_ciphertext_is_a_placeholder_not_a_panic() {
    let (_, mut ours, mut peer) = established("trunc").await;
    let (kind, ct) = peer.enc("cut me").await;
    for (id, bytes) in [
        ("U-half", ct[..ct.len() / 2].to_vec()),
        ("U-nomac", ct[..ct.len() - 8].to_vec()),
        ("U-one", ct[..1].to_vec()),
        ("U-empty", Vec::new()),
    ] {
        let empty = bytes.is_empty();
        let (ev, replies) =
            handle_message(&stanza(id, PEER_DEV, None, (kind, bytes)), &mut ours, "100").await;
        assert!(
            ev.iter().all(|e| text_of(e).is_none()),
            "{id}: no plaintext"
        );
        if !empty {
            // An `<enc>` with no bytes may be skipped as carrying nothing; any bytes that do
            // not decrypt are a placeholder.
            assert!(is_placeholder(&ev, id), "{id}: {ev:?}");
        }
        assert!(replies.iter().any(|r| r.tag == "ack"), "{id}: acked");
    }
}

#[tokio::test]
async fn a_message_sealed_for_another_device_does_not_decrypt_here() {
    let d = tempdir("wrongkey");
    let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
    // Same prekey ids and signed-prekey id 1, different private keys.
    let other = Store::create_pending(&d.join("other.json"), "100").unwrap();
    let mut peer = Peer::new(&d, "peer.json", "200", &other).await;
    let (ev, replies) = handle_message(
        &stanza("W1", PEER_DEV, None, peer.enc("not for you").await),
        &mut ours,
        "100",
    )
    .await;
    assert!(is_placeholder(&ev, "W1"), "{ev:?}");
    assert!(has_retry(&replies));
}

#[tokio::test]
async fn an_unknown_enc_type_is_ignored_not_decrypted() {
    let (_, mut ours, mut peer) = established("enctype").await;
    let (_, ct) = peer.enc("x").await;
    let (ev, replies) = handle_message(
        &stanza("Y1", PEER_DEV, None, ("frskmsg", ct)),
        &mut ours,
        "100",
    )
    .await;
    assert!(ev.is_empty(), "{ev:?}");
    assert!(replies.iter().all(|r| r.tag == "ack"), "only acked");
}

// --- fresh keys (no nonce / message-key reuse) ---------------------------------------------

#[tokio::test]
async fn the_same_plaintext_twice_gives_different_ciphertexts_and_both_decrypt() {
    let (_, mut ours, mut peer) = established("fresh").await;
    let a = peer.enc("same words").await;
    let b = peer.enc("same words").await;
    assert_ne!(a.1, b.1, "a message key was reused");
    for (id, c) in [("F1", a), ("F2", b)] {
        let (ev, _) = handle_message(&stanza(id, PEER_DEV, None, c), &mut ours, "100").await;
        assert_eq!(text_of(&ev[0]), Some("same words"), "{id}");
    }
}

#[test]
fn each_outgoing_message_gets_a_fresh_franking_key() {
    let out = Outgoing::Text {
        text: "same".into(),
        reply_to: None,
    };
    let a = super::send::prepare(&out);
    let b = super::send::prepare(&out);
    assert_eq!(a.tag.len(), 32, "HMAC-SHA256");
    assert_ne!(a.tag, b.tag, "the franking key was reused");
    assert_ne!(
        a.app, b.app,
        "the franking key travels inside the application"
    );
}

// --- plaintext sizes ----------------------------------------------------------------------

#[tokio::test]
async fn an_empty_text_is_handled_without_a_retry() {
    let (_, mut ours, mut peer) = established("empty").await;
    let (ev, replies) = handle_message(
        &stanza("Z1", PEER_DEV, None, peer.enc("").await),
        &mut ours,
        "100",
    )
    .await;
    assert!(!is_placeholder(&ev, "Z1"), "{ev:?}");
    assert!(!has_retry(&replies));
}

#[tokio::test]
async fn a_one_mebibyte_text_round_trips_exactly() {
    let (_, mut ours, mut peer) = established("huge").await;
    let big: String = "chào 👋 ".repeat(1 << 17); // > 1 MiB of UTF-8
    assert!(big.len() > 1 << 20);
    let (ev, _) = handle_message(
        &stanza("H1", PEER_DEV, None, peer.enc(&big).await),
        &mut ours,
        "100",
    )
    .await;
    assert_eq!(text_of(&ev[0]).map(str::len), Some(big.len()));
    assert_eq!(text_of(&ev[0]), Some(big.as_str()));
}

// --- the key file at rest -----------------------------------------------------------------

#[tokio::test]
async fn the_key_file_is_0600_before_and_after_decrypts_and_a_widened_file_is_refused() {
    let (path, mut ours, mut peer) = established("perm").await;
    assert_eq!(mode(&path), 0o600);
    handle_message(
        &stanza("K1", PEER_DEV, None, peer.enc("k").await),
        &mut ours,
        "100",
    )
    .await;
    assert_eq!(mode(&path), 0o600, "atomic replace keeps 0600");
    for widened in [0o640, 0o604, 0o644, 0o666] {
        fs::set_permissions(&path, fs::Permissions::from_mode(widened)).unwrap();
        match Store::load(&path, "100") {
            Err(StoreError::Exposed { mode }) => assert_eq!(mode, widened),
            Err(e) => panic!("{widened:o}: {e:?}"),
            Ok(found) => panic!("{widened:o}: loaded (a store: {})", found.is_some()),
        }
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(Store::load(&path, "100").unwrap().is_some());
    // Another account's file is refused, never reused.
    assert!(matches!(
        Store::load(&path, "999"),
        Err(StoreError::OtherAccount)
    ));
}

#[test]
fn the_private_keys_are_in_the_file_in_plain_base64() {
    // Pins the at-rest model the README states: 0600 file, no encryption at rest.
    let d = tempdir("plain");
    let path = d.join("ours.json");
    let _ = Store::create_pending(&path, "100").unwrap();
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let private = v["identity"][1].as_str().expect("identity private key");
    assert!(!private.is_empty());
    assert_eq!(v["version"], 1);
}

// --- identity keys ------------------------------------------------------------------------

#[tokio::test]
async fn a_contacts_key_change_is_trusted_and_shown() {
    // Trust on first use stays: any new key is used. The change is now reported once, so the
    // chat can show it (finding DM-05: it used to be only logged).
    let d = tempdir("idchange");
    let mut ours = Store::create_pending(&d.join("ours.json"), "100").unwrap();
    let addr = ProtocolAddress::new("200", 3u32.into());
    let first = IdentityKey::new(KeyPair::generate(&mut rand::rng()).public_key);
    let second = IdentityKey::new(KeyPair::generate(&mut rand::rng()).public_key);
    let ids = ours.stores().identities;
    assert!(matches!(
        ids.save_identity(&addr, &first).await.unwrap(),
        IdentityChange::NewOrUnchanged
    ));
    assert!(matches!(
        ids.save_identity(&addr, &second).await.unwrap(),
        IdentityChange::ReplacedExistingWithKeys { .. }
    ));
    assert!(
        ids.is_trusted_identity(&addr, &first, Direction::Sending)
            .await
            .unwrap()
    );
    assert_eq!(ids.get_identity(&addr).await.unwrap(), Some(second));
    assert_eq!(ours.take_identity_changes(), vec![addr.clone()]);
    assert!(ours.take_identity_changes().is_empty(), "reported once");

    // End to end: a re-installed peer's first message decrypts, then the notice follows.
    let mut old = Peer::new(&d, "old.json", "200", &ours).await;
    handle_message(
        &stanza("I1", PEER_DEV, None, old.enc("before").await),
        &mut ours,
        "100",
    )
    .await;
    let mut new = Peer::new(&d, "new.json", "200", &ours).await;
    let (ev, _) = handle_message(
        &stanza("I2", PEER_DEV, None, new.enc("after").await),
        &mut ours,
        "100",
    )
    .await;
    assert_eq!(
        ev.len(),
        2,
        "the message, then the key-change notice: {ev:?}"
    );
    assert_eq!(text_of(&ev[0]), Some("after"));
    assert!(matches!(&ev[1], Inbound::KeyChanged(m) if m.id == "I2"));
    // The same key again is no change.
    let (ev, _) = handle_message(
        &stanza("I3", PEER_DEV, None, new.enc("again").await),
        &mut ours,
        "100",
    )
    .await;
    assert_eq!(ev.len(), 1, "{ev:?}");
}
