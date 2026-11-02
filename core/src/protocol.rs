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

use serde_json::{json, Value};

pub const AUDIO_BUF_LIMIT: usize = 64 * 1024;

pub fn clean_chat(v: &str) -> String {
    let s: String = v.chars().filter(|c| (*c as u32) >= 32 && (*c as u32) != 127).collect();
    s.trim().chars().take(300).collect()
}

pub fn clean_name(v: &str) -> String {
    clean_chat(v).chars().take(30).collect()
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
pub fn chat_from(from: &str, text: &str) -> String {
    json!({"t": "chat", "from": from, "text": text}).to_string()
}
pub fn chat_to_host(text: &str) -> String {
    json!({"t": "chat", "text": text}).to_string()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_cleaning() {
        assert_eq!(clean_chat("  hi\x01 there\x7f \n"), "hi there");
        assert_eq!(clean_chat(&"x".repeat(500)).len(), 300);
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
}
