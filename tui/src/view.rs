//! What the screen shows: chat rows, message lines and the helpers that format them.
//! Filled from the connector through `direct`; nothing here talks to the network except the
//! thumbnail fetch.

use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};
use std::{
    collections::HashMap,
    env, fs,
    path::PathBuf,
    process::Command,
    sync::mpsc::Sender,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::platform::Platform;

/// The sender id this account's own messages carry, so the renderer labels them "me".
pub const ME: &str = "direct:me";

#[derive(Clone, Debug)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub last_ts: i64,
    pub source: Platform,
}

#[derive(Clone, Debug)]
pub struct MsgEvent {
    pub sender: String,
    pub ts_ms: i64,
    pub msgtype: String,
    pub body: String,
    pub url: Option<String>,
}

/// Results of background work the App picks up on its next frame.
pub enum UiEvent {
    /// A line for the status bar (a download finished or failed).
    Status(String),
    /// A picture's preview lines, keyed by its link.
    ThumbReady {
        mxc: String,
        lines: Vec<Line<'static>>,
    },
}

/// How often and how lately a chat was used, to sort the list. Kept in memory only.
#[derive(Clone, Debug, Default)]
pub struct FrecencyEntry {
    pub sends: u32,
    pub opens: u32,
    pub last_interacted_ms: i64,
}

fn time_decay(ts_ms: i64, now: i64, half_life_days: f64) -> f64 {
    if ts_ms <= 0 || now <= ts_ms {
        return if ts_ms > 0 { 1.0 } else { 0.0 };
    }
    let age_days = (now - ts_ms) as f64 / 86_400_000.0;
    0.5_f64.powf(age_days / half_life_days)
}

pub fn frecency_score(room: &Room, entry: Option<&FrecencyEntry>, now: i64) -> f64 {
    let msg_recency = time_decay(room.last_ts, now, 3.0) * 2.0;
    let Some(e) = entry else {
        return msg_recency;
    };
    let send_score = (e.sends as f64).ln_1p() * time_decay(e.last_interacted_ms, now, 14.0) * 3.0;
    let open_score = (e.opens as f64).ln_1p() * time_decay(e.last_interacted_ms, now, 7.0) * 1.0;
    send_score + open_score + msg_recency
}

pub fn is_me(sender: &str) -> bool {
    sender == ME
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn home_dir() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".into()))
}

/// `s` lowercased without Vietnamese marks, precomposed ("ễ") or decomposed ("e" and
/// combining marks, as Unikey's "Unicode tổ hợp" and macOS file names write them).
pub fn fold_vi(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ'
            | 'ẩ' | 'ẫ' | 'ậ' => 'a',
            'đ' => 'd',
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' => {
                'e'
            }
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' => 'i',
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ'
            | 'ở' | 'ỡ' | 'ợ' => 'o',
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' => {
                'u'
            }
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
            _ => c,
        })
        .collect()
}

/// `s` in the form to search it with `typed`, lowercased: without Vietnamese marks when
/// `typed` has none, so "lan" finds "Lân"; with them when it has some, so "lân" finds
/// "Lân" and not "Lan". Compare against `typed.to_lowercase()`.
pub fn search_form(typed: &str, s: &str) -> String {
    if fold_vi(typed) == typed.to_lowercase() {
        fold_vi(s)
    } else {
        s.to_lowercase()
    }
}

pub fn sender_label(sender: &str, member_names: &HashMap<String, String>) -> String {
    if is_me(sender) {
        return "me".to_string();
    }
    match member_names.get(sender) {
        Some(name) if !name.is_empty() => name.clone(),
        _ => sender.to_string(),
    }
}

pub fn format_rel_time(ts_ms: i64) -> String {
    if ts_ms <= 0 {
        return String::new();
    }
    let now = now_ms();
    let secs = ((now - ts_ms) / 1000).max(0);
    if secs < 60 {
        "now".into()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86400)
    }
}

pub fn sender_color(sender: &str) -> Color {
    if is_me(sender) {
        return Color::Cyan;
    }
    const PALETTE: &[Color] = &[
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightMagenta,
        Color::LightBlue,
        Color::Green,
        Color::Yellow,
    ];
    let sum: usize = sender.bytes().map(|b| b as usize).sum();
    PALETTE[sum % PALETTE.len()]
}

/// A pasted/dragged path (`'/a b.png'`, `/a\ b.png`, `~/x.png`, `file://…`)
/// that points at an existing file.
pub fn as_file_path(s: &str) -> Option<PathBuf> {
    let s = s.trim();
    let s = s
        .strip_prefix('\'')
        .and_then(|x| x.strip_suffix('\''))
        .or_else(|| s.strip_prefix('"').and_then(|x| x.strip_suffix('"')))
        .unwrap_or(s);
    let s = s.strip_prefix("file://").unwrap_or(s);
    if !(s.starts_with('/') || s.starts_with("~/")) {
        return None;
    }
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    let out = out.replace("%20", " ");
    let path = match out.strip_prefix("~/") {
        Some(rest) => home_dir().join(rest),
        None => PathBuf::from(out),
    };
    path.is_file().then_some(path)
}

fn render_bmp_halfblocks(bmp: &[u8]) -> Option<Vec<Line<'static>>> {
    if bmp.len() < 54 || &bmp[0..2] != b"BM" {
        return None;
    }
    let off = u32::from_le_bytes(bmp[10..14].try_into().ok()?) as usize;
    let w = i32::from_le_bytes(bmp[18..22].try_into().ok()?);
    let h_raw = i32::from_le_bytes(bmp[22..26].try_into().ok()?);
    let bpp = u16::from_le_bytes(bmp[28..30].try_into().ok()?) as usize;
    if w <= 0 || h_raw == 0 || (bpp != 24 && bpp != 32) {
        return None;
    }
    let width = w as usize;
    let height = h_raw.unsigned_abs() as usize;
    let top_down = h_raw < 0;
    let bytes_pp = bpp / 8;
    let stride = (width * bytes_pp).div_ceil(4) * 4;
    if bmp.len() < off + stride * height {
        return None;
    }

    let pixel = |x: usize, y: usize| -> (u8, u8, u8) {
        let row = if top_down { y } else { height - 1 - y };
        let i = off + row * stride + x * bytes_pp;
        (bmp[i + 2], bmp[i + 1], bmp[i])
    };

    let mut lines = Vec::with_capacity(height.div_ceil(2));
    let mut y = 0;
    while y < height {
        let mut spans = Vec::with_capacity(width + 1);
        spans.push(Span::raw("  "));
        for x in 0..width {
            let (r1, g1, b1) = pixel(x, y);
            let style = if y + 1 < height {
                let (r2, g2, b2) = pixel(x, y + 1);
                Style::default()
                    .fg(Color::Rgb(r1, g1, b1))
                    .bg(Color::Rgb(r2, g2, b2))
            } else {
                Style::default().fg(Color::Rgb(r1, g1, b1))
            };
            spans.push(Span::styled("▀", style));
        }
        lines.push(Line::from(spans));
        y += 2;
    }
    Some(lines)
}

/// Largest image fetched only to draw its thumbnail.
const THUMB_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// An image's thumbnail, from its https link.
pub fn spawn_fetch_url_thumb(url: String, tx: Sender<UiEvent>) {
    thread::spawn(move || {
        use std::hash::{Hash, Hasher};
        use std::io::Read;
        if !crate::direct::allowed_media_url(&url) {
            return;
        }
        let Ok(resp) = crate::direct::media_agent(std::time::Duration::from_secs(30))
            .get(&url)
            .call()
        else {
            return;
        };
        let mut bytes = Vec::new();
        if resp
            .into_reader()
            .take(THUMB_MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > THUMB_MAX_BYTES
        {
            return;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        url.hash(&mut h);
        let tag = format!("d{:016x}", h.finish());
        if let Some(lines) = thumb_lines(&tag, bytes) {
            let _ = tx.send(UiEvent::ThumbReady { mxc: url, lines });
        }
    });
}

/// Half-block lines for an image: BMP is drawn in memory; anything else goes through
/// macOS `sips` via two temp files.
fn thumb_lines(tag: &str, bytes: Vec<u8>) -> Option<Vec<Line<'static>>> {
    if let Some(lines) = render_bmp_halfblocks(&bytes) {
        return Some(lines);
    }
    let tmp = env::temp_dir();
    let in_path = tmp.join(format!("mthumb_{tag}.img"));
    let out_path = tmp.join(format!("mthumb_{tag}.bmp"));
    if fs::write(&in_path, bytes).is_err() {
        return None;
    }
    let ok = Command::new("sips")
        .args(["-s", "format", "bmp", "-Z", "32"])
        .arg(&in_path)
        .arg("--out")
        .arg(&out_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let bmp = if ok { fs::read(&out_path).ok() } else { None };
    let _ = fs::remove_file(&in_path);
    let _ = fs::remove_file(&out_path);
    bmp.and_then(|b| render_bmp_halfblocks(&b))
}

#[cfg(test)]
mod file_tests {
    use super::as_file_path;

    #[test]
    fn dragged_paths() {
        let d = std::env::temp_dir().join("a b.png");
        std::fs::write(&d, b"x").unwrap();
        let p = d.display().to_string();
        assert_eq!(as_file_path(&p.replace(' ', "\\ ")), Some(d.clone()));
        assert_eq!(as_file_path(&format!("'{p}' ")), Some(d.clone()));
        assert_eq!(as_file_path("/nope/x.png"), None);
        assert_eq!(as_file_path("hello"), None);
    }
}

#[cfg(test)]
mod search_tests {
    use super::search_form;

    #[test]
    fn marks_count_only_when_typed() {
        let finds =
            |typed: &str, name: &str| search_form(typed, name).contains(&typed.to_lowercase());
        assert!(finds("lan", "Lân") && finds("lan", "Lan"));
        assert!(finds("Lân", "Lân") && !finds("lân", "Lan"));
        assert!(finds("da nang", "Team Đà Nẵng") && finds("Đà", "Team Đà Nẵng"));
        assert!(
            !finds("đa", "Team Đà Nẵng"),
            "đa and đà differ once marks are typed"
        );
    }

    /// Decomposed text (Unikey's "Unicode tổ hợp", file names from macOS) carries its
    /// marks as separate combining characters; typed without marks it is found too.
    #[test]
    fn decomposed_marks_fold_away() {
        let finds =
            |typed: &str, name: &str| search_form(typed, name).contains(&typed.to_lowercase());
        assert!(finds("nguyen", "Nguye\u{302}\u{303}n Va\u{306}n"));
        assert!(finds("bao cao", "Ba\u{301}o ca\u{301}o.pdf"));
        assert!(!finds("nguyen", "Nguyet"));
    }
}
