//! Wire protocol between peers (unchanged from the Python tool).
//!
//! Two WebRTC data channels:
//! * `ctl`   (reliable, ordered): JSON text messages, field `"t"` is the type.
//! * `audio` (unordered, maxPacketLifeTime 250 ms): binary frames, first byte is the kind.
//!
//! audio frames
//!   `A` u32be idx + opus        host -> guests   (the broadcast)
//!   `P` f64be t1                guest -> host    (clock ping)
//!   `R` f64be t1 + f64be t2     host -> guest    (clock pong)

use base64::Engine as _;
use serde_json::{json, Value};

use crate::api::{PeerInfo, TrackInfo};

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
pub fn perm(media: bool) -> String {
    json!({"t": "perm", "stream": false, "media": media}).to_string()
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
        .filter(|b| {
            !b.is_empty()
                && b.len() <= MAX_TRACK_ART_BYTES
                && crate::media::art_within_limits(b)
        });
    Some(TrackInfo { title, artist, art })
}

/// host -> guests: `{"t":"peers","host":"<name>","peers":[{"id":1,"name":"alice","can_media":true}, ...]}`
pub fn peers_msg(host_name: &str, peers: &[(u32, String, bool)]) -> String {
    let mut sorted: Vec<&(u32, String, bool)> = peers.iter().collect();
    sorted.sort_by_key(|(id, _, _)| *id);
    let list: Vec<Value> = sorted
        .into_iter()
        .map(|(id, name, can_media)| {
            json!({
                "id": id,
                "name": clean_name(name),
                "can_media": can_media,
            })
        })
        .collect();
    json!({
        "t": "peers",
        "host": clean_name(host_name),
        "peers": list,
    })
    .to_string()
}

/// Parse a `"peers"` control message into a `Vec<PeerInfo>` with the host first (`id: 0`,
/// `state: "host"`, `can_media: true`), followed by connected guests sorted by `id`.
pub fn parse_peers_msg(o: &Value) -> Vec<PeerInfo> {
    let mut roster = Vec::new();
    let host_name = o
        .get("host")
        .and_then(|v| v.as_str())
        .map(clean_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "host".into());
    roster.push(PeerInfo {
        id: 0,
        name: host_name,
        state: "host".into(),
        can_media: true,
    });

    let mut guests: Vec<PeerInfo> = o
        .get("peers")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_u64()? as u32;
                    if id == 0 {
                        return None;
                    }
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(clean_name)
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("peer{id}"));
                    let can_media =
                        item.get("can_media").and_then(|v| v.as_bool()).unwrap_or(false);
                    Some(PeerInfo {
                        id,
                        name,
                        state: "connected".into(),
                        can_media,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    guests.sort_by_key(|p| p.id);
    roster.extend(guests);
    roster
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
        let p = frame_pong(1.5, 2.5);
        assert_eq!(be_f64(&p[1..9]), 1.5);
        assert_eq!(be_f64(&p[9..17]), 2.5);
        assert_eq!(be_u32(&f[1..5]), 7);
    }

    #[test]
    fn track_roundtrip_and_clear() {
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb([10, 20, 30]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let art = crate::media::normalize_art(&png).unwrap();
        let tr = TrackInfo {
            title: "Midnight City".into(),
            artist: "M83".into(),
            art: Some(art),
        };
        let raw = track_msg(Some(&tr));
        let val: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parse_track_msg(&val), Some(tr.clone()));

        let bad = TrackInfo { art: Some(vec![0, 1, 2, 3]), ..tr };
        let bad_raw = track_msg(Some(&bad));
        let bad_val: Value = serde_json::from_str(&bad_raw).unwrap();
        assert_eq!(parse_track_msg(&bad_val).and_then(|t| t.art), None);

        let empty_raw = track_msg(None);
        let empty_val: Value = serde_json::from_str(&empty_raw).unwrap();
        assert_eq!(parse_track_msg(&empty_val), None);

        let a_raw = app_msg("firefox.exe");
        let a_val: Value = serde_json::from_str(&a_raw).unwrap();
        assert_eq!(a_val.get("t").and_then(|v| v.as_str()), Some("app"));
        assert_eq!(a_val.get("app").and_then(|v| v.as_str()), Some("firefox.exe"));
    }

    #[test]
    fn peers_roundtrip_sorts_guests_after_host() {
        let raw = peers_msg(
            "dj",
            &[
                (2, "bob".into(), false),
                (1, "alice".into(), true),
            ],
        );
        let val: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(val.get("t").and_then(|v| v.as_str()), Some("peers"));
        let roster = parse_peers_msg(&val);
        assert_eq!(roster.len(), 3);
        assert_eq!(roster[0].id, 0);
        assert_eq!(roster[0].name, "dj");
        assert_eq!(roster[0].state, "host");
        assert!(roster[0].can_media);

        assert_eq!(roster[1].id, 1);
        assert_eq!(roster[1].name, "alice");
        assert_eq!(roster[1].state, "connected");
        assert!(roster[1].can_media);

        assert_eq!(roster[2].id, 2);
        assert_eq!(roster[2].name, "bob");
        assert_eq!(roster[2].state, "connected");
        assert!(!roster[2].can_media);
    }
}
