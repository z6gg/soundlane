//! Wire protocol between peers (unchanged from the Python tool).
//!
//! Two WebRTC data channels:
//! * `ctl`   (reliable, ordered): JSON text messages, field `"t"` is the type.
//! * `audio` (unordered, maxPacketLifeTime 250 ms): binary frames, first byte is the kind.
//!
//! audio frames
//!   `A` u32be idx + opus        host -> guests   (the broadcast)
//!   `S` u32be idx + opus        guest -> host    (a permitted guest streaming)
//!   `B` u8 src + u32be idx + opus   host -> other guests (relayed `S`)
//!   `P` f64be t1                guest -> host    (clock ping)
//!   `R` f64be t1 + f64be t2     host -> guest    (clock pong)

use base64::Engine as _;
use serde_json::{json, Value};

use crate::api::TrackInfo;

pub const AUDIO_BUF_LIMIT: usize = 64 * 1024;
pub const MAX_TRACK_ART_BYTES: usize = 48 * 1024;

pub fn clean_name(v: &str) -> String {
    let s: String = v.chars().filter(|c| (*c as u32) >= 32 && (*c as u32) != 127).collect();
    s.trim().chars().take(30).collect()
}

pub fn frame_a(idx: u32, opus: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(5 + opus.len());
    m.push(b'A');
    m.extend_from_slice(&idx.to_be_bytes());
    m.extend_from_slice(opus);
    m
}

pub fn frame_s(idx: u32, opus: &[u8]) -> Vec<u8> {
    let mut m = frame_a(idx, opus);
    m[0] = b'S';
    m
}

pub fn frame_b(src: u8, idx_bytes: &[u8], opus: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(6 + opus.len());
    m.push(b'B');
    m.push(src);
    m.extend_from_slice(idx_bytes);
    m.extend_from_slice(opus);
    m
}

pub fn frame_ping(t1: f64) -> Vec<u8> {
    let mut m = vec![b'P'];
    m.extend_from_slice(&t1.to_be_bytes());
    m
}

pub fn frame_pong(t1: f64, t2: f64) -> Vec<u8> {
    let mut m = vec![b'R'];
    m.extend_from_slice(&t1.to_be_bytes());
    m.extend_from_slice(&t2.to_be_bytes());
    m
}

pub fn be_f64(b: &[u8]) -> f64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[..8]);
    f64::from_be_bytes(a)
}

pub fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

// ---- ctl messages ---------------------------------------------------------

pub fn hello(t0: f64, delay: f64, app: &str) -> String {
    json!({"t": "hello", "T0": t0, "delay": delay, "app": app, "v": 1}).to_string()
}
pub fn hi(name: &str) -> String {
    json!({"t": "hi", "name": name}).to_string()
}
pub fn perm(stream: bool, media: bool) -> String {
    json!({"t": "perm", "stream": stream, "media": media}).to_string()
}
pub fn media_result(ok: bool, msg: &str) -> String {
    json!({"t": "media_result", "ok": ok, "msg": msg}).to_string()
}
pub fn simple(t: &str) -> String {
    json!({ "t": t }).to_string()
}
pub fn promote(members: &[(u32, String)], from: &str) -> String {
    let m: Vec<Value> = members.iter().map(|(id, n)| json!({"id": id, "name": n})).collect();
    json!({"t": "promote", "members": m, "from": from}).to_string()
}
pub fn promote_reply(ok: bool) -> String {
    json!({"t": "promote_reply", "ok": ok}).to_string()
}
/// guest -> host: `{"t":"relay","to":id,"msg":{...}}`
pub fn relay_to(to: u32, msg: Value) -> String {
    json!({"t": "relay", "to": to, "msg": msg}).to_string()
}
/// host -> guest: `{"t":"relay","from":id,"msg":{...}}`
pub fn relay_from(from: u32, msg: Value) -> String {
    json!({"t": "relay", "from": from, "msg": msg}).to_string()
}

/// host -> guests: `{"t":"app","app":"..."}` when the host switches source live.
pub fn app_msg(app: &str) -> String {
    json!({"t": "app", "app": app}).to_string()
}

/// host -> guests: `{"t":"track","title":"...","artist":"...","art":"<base64>"}`
/// (empty title+artist clears the track display).
pub fn track_msg(track: Option<&TrackInfo>) -> String {
    match track {
        Some(tr) => {
            let mut obj = json!({
                "t": "track",
                "title": tr.title,
                "artist": tr.artist,
            });
            if let Some(art) = tr.art.as_ref().filter(|b| !b.is_empty() && b.len() <= MAX_TRACK_ART_BYTES) {
                let b64 = base64::engine::general_purpose::STANDARD.encode(art);
                obj["art"] = Value::String(b64);
            }
            obj.to_string()
        }
        None => json!({"t": "track", "title": "", "artist": ""}).to_string(),
    }
}

/// Parse a `"track"` control message into `Option<TrackInfo>`.
pub fn parse_track_msg(o: &Value) -> Option<TrackInfo> {
    let clean = |s: &str, max: usize| -> String {
        s.chars()
            .filter(|c| (*c as u32) >= 32 && (*c as u32) != 127)
            .collect::<String>()
            .trim()
            .chars()
            .take(max)
            .collect()
    };
    let title = o.get("title").and_then(|v| v.as_str()).map(|s| clean(s, 140)).unwrap_or_default();
    let artist = o.get("artist").and_then(|v| v.as_str()).map(|s| clean(s, 120)).unwrap_or_default();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let art = o
        .get("art")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && s.len() <= MAX_TRACK_ART_BYTES * 2)
        .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
        .filter(|b| !b.is_empty() && b.len() <= MAX_TRACK_ART_BYTES);
    Some(TrackInfo { title, artist, art })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_cleaning() {
        assert_eq!(clean_name("  hi\x01 there\x7f \n"), "hi there");
        assert_eq!(clean_name(&"x".repeat(100)).len(), 30);
    }

    #[test]
    fn frames() {
        let f = frame_a(7, b"op");
        assert_eq!(f, [b'A', 0, 0, 0, 7, b'o', b'p']);
        assert_eq!(frame_s(7, b"op")[0], b'S');
        let p = frame_pong(1.5, 2.5);
        assert_eq!(be_f64(&p[1..9]), 1.5);
        assert_eq!(be_f64(&p[9..17]), 2.5);
        assert_eq!(be_u32(&f[1..5]), 7);
    }

    #[test]
    fn track_roundtrip_and_clear() {
        let tr = TrackInfo {
            title: "Midnight City".into(),
            artist: "M83".into(),
            art: Some(vec![0xFF, 0xD8, 0xFF, 0xD9]),
        };
        let raw = track_msg(Some(&tr));
        let val: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parse_track_msg(&val), Some(tr));

        let empty_raw = track_msg(None);
        let empty_val: Value = serde_json::from_str(&empty_raw).unwrap();
        assert_eq!(parse_track_msg(&empty_val), None);

        let a_raw = app_msg("firefox.exe");
        let a_val: Value = serde_json::from_str(&a_raw).unwrap();
        assert_eq!(a_val.get("t").and_then(|v| v.as_str()), Some("app"));
        assert_eq!(a_val.get("app").and_then(|v| v.as_str()), Some("firefox.exe"));
    }
}
