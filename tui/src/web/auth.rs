//! Who may talk to the web bridge: the one-time key and the connection checks.

use serde_json::Value;
use std::fs::File;
use std::io::{self, Read};

/// 32 random bytes as lowercase hex.
pub fn new_key() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether a WebSocket's `Origin` is the page this bridge served.
pub fn origin_ok(origin: Option<&str>, port: u16) -> bool {
    origin == Some(format!("http://127.0.0.1:{port}").as_str())
}

/// Compares in constant time; only the length can be learned from the timing.
pub fn key_ok(sent: &str, key: &str) -> bool {
    if sent.len() != key.len() {
        return false;
    }
    let diff = sent
        .bytes()
        .zip(key.bytes())
        .fold(0u8, |diff, (a, b)| diff | (a ^ b));
    std::hint::black_box(diff) == 0
}

/// The key in a `{"type":"hello","key":…}` frame; None for any other frame.
pub fn hello_key(frame: &str) -> Option<String> {
    let value: Value = serde_json::from_str(frame).ok()?;
    let fields = value.as_object()?;
    if fields.len() != 2 || fields.get("type")?.as_str()? != "hello" {
        return None;
    }
    fields.get("key")?.as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_key_is_64_lowercase_hex_characters_and_not_repeated() {
        let a = new_key().unwrap();
        let b = new_key().unwrap();
        for k in [&a, &b] {
            assert_eq!(k.len(), 64);
            assert!(k.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
        }
        // Not assert_ne!: a failure would print the keys.
        assert!(a != b);
    }

    #[test]
    fn only_the_bridges_own_origin_is_accepted() {
        assert!(origin_ok(Some("http://127.0.0.1:47913"), 47913));
        for bad in [
            "http://localhost:47913",
            "https://127.0.0.1:47913",
            "http://127.0.0.1:47914",
            "http://127.0.0.1:47913/",
            "http://127.0.0.1:479130",
            "null",
            "",
        ] {
            assert!(!origin_ok(Some(bad), 47913), "{bad}");
        }
        assert!(!origin_ok(None, 47913));
    }

    #[test]
    fn only_the_exact_key_is_accepted() {
        assert!(key_ok("abc123", "abc123"));
        for bad in ["abc124", "bbc123", "abc12", "abc1234", "ABC123", ""] {
            assert!(!key_ok(bad, "abc123"), "{bad}");
        }
    }

    #[test]
    fn the_key_comes_only_from_a_hello_frame() {
        assert_eq!(
            hello_key(r#"{"type":"hello","key":"k1"}"#).as_deref(),
            Some("k1")
        );
        assert_eq!(
            hello_key(r#"{"key":"k1","type":"hello"}"#).as_deref(),
            Some("k1")
        );
        for bad in [
            r#"{"type":"open","key":"k1"}"#,
            r#"{"key":"k1"}"#,
            r#"{"type":"hello"}"#,
            r#"{"type":"hello","key":1}"#,
            r#"{"type":"hello","key":null}"#,
            r#"{"type":"hello","key":"k1","chat":"x"}"#,
            r#"["hello","k1"]"#,
            r#""k1""#,
            "hello",
            "",
        ] {
            assert_eq!(hello_key(bad), None, "{bad}");
        }
    }
}
