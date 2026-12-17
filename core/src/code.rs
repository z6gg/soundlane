//! Invite / answer codes: SDP -> compact binary -> base64url.
//!
//! This is the whole "signalling server": the two people paste one short line
//! to each other. The binary layout is identical to the original Python tool
//! of the original Python prototype, so old and new builds can talk to each other.
//!
//! layout: `[0x01 | 20 bytes base62(ufrag+pwd)]` or `[0x00 len ufrag len pwd]`,
//! then 32 byte sha-256 fingerprint, then per candidate
//! `[type | 0x10 if v6][ip bytes][port be16]`, then a 16 bit crc.

use anyhow::{anyhow, bail, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const B62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn cand_type_id(t: &str) -> Option<u8> {
    match t {
        "host" => Some(0),
        "srflx" => Some(1),
        "relay" => Some(2),
        "prflx" => Some(3),
        _ => None,
    }
}

fn cand_type_name(i: u8) -> Option<&'static str> {
    match i {
        0 => Some("host"),
        1 => Some("srflx"),
        2 => Some("relay"),
        3 => Some("prflx"),
        _ => None,
    }
}

fn v6_seg0(a: &Ipv6Addr) -> u16 {
    a.segments()[0]
}

pub fn is_link_local(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => (v6_seg0(a) & 0xffc0) == 0xfe80,
    }
}

fn is_teredo_or_6to4(a: &Ipv6Addr) -> bool {
    let s = a.segments();
    (s[0] == 0x2001 && s[1] == 0) || s[0] == 0x2002
}

/// Addresses worth putting into a code.
pub fn useful_ip(ip: &IpAddr) -> bool {
    if ip.is_loopback() || is_link_local(ip) || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    if let IpAddr::V6(a) = ip {
        if (v6_seg0(a) & 0xfe00) == 0xfc00 {
            return false; // fd.. / fc.. useless off-LAN
        }
        if is_teredo_or_6to4(a) {
            return false;
        }
    }
    true
}

fn is_global(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_multicast()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || o[0] == 0
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                || (o[0] == 198 && (o[1] & 0xfe) == 18)
                || o[0] >= 240)
        }
        IpAddr::V6(a) => {
            !(a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (v6_seg0(a) & 0xfe00) == 0xfc00
                || (v6_seg0(a) & 0xffc0) == 0xfe80
                || (a.segments()[0] == 0x2001 && a.segments()[1] == 0x0db8))
        }
    }
}

// ---- 160 bit big number <-> base62 (26 chars) ---------------------------------

fn b62_index(c: u8) -> Option<u32> {
    B62.iter().position(|x| *x == c).map(|p| p as u32)
}

fn ids_to_bytes(ids: &[u8]) -> [u8; 20] {
    let mut n = [0u8; 20];
    for &c in ids {
        let mut carry = b62_index(c).unwrap();
        for b in n.iter_mut().rev() {
            let v = *b as u32 * 62 + carry;
            *b = (v & 0xff) as u8;
            carry = v >> 8;
        }
    }
    n
}

fn bytes_to_ids(bytes: &[u8]) -> Vec<u8> {
    let mut n = [0u8; 20];
    n.copy_from_slice(&bytes[..20]);
    let mut chars = Vec::with_capacity(26);
    for _ in 0..26 {
        let mut rem = 0u32;
        for b in n.iter_mut() {
            let v = rem * 256 + *b as u32;
            *b = (v / 62) as u8;
            rem = v % 62;
        }
        chars.push(B62[rem as usize]);
    }
    chars.reverse();
    chars
}

/// Random 4 char ufrag + 22 char pwd (base62) so the code gets the compact form.
pub fn random_ice_credentials() -> (String, String) {
    use rand::RngExt;
    let mut rng = rand::rng();
    let mut pick = |n: usize| -> String {
        (0..n).map(|_| B62[rng.random_range(0..62usize)] as char).collect()
    };
    (pick(4), pick(22))
}

fn crc16(raw: &[u8]) -> [u8; 2] {
    ((crc32fast::hash(raw) & 0xFFFF) as u16).to_be_bytes()
}

/// `kind` is `'O'` (offer / invite) or `'A'` (answer).
pub fn pack_code(sdp: &str, kind: char) -> Result<String> {
    let (mut ufrag, mut pwd, mut fp) = (None::<String>, None::<String>, None::<Vec<u8>>);
    let mut cands: Vec<(String, IpAddr, u16)> = Vec::new();
    for line in sdp.lines() {
        let line = line.trim_end();
        if let Some(v) = line.strip_prefix("a=ice-ufrag:") {
            ufrag = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("a=ice-pwd:") {
            pwd = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("a=fingerprint:sha-256 ") {
            let hex: String = v.chars().filter(|c| *c != ':' && !c.is_whitespace()).collect();
            if hex.len() == 64 {
                let mut b = Vec::new();
                for i in 0..32 {
                    b.push(u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?);
                }
                fp = Some(b);
            }
        } else if line.starts_with("a=candidate:") {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() < 8 || !p[2].eq_ignore_ascii_case("udp") || cand_type_id(p[7]).is_none() {
                continue;
            }
            let Ok(ip) = p[4].parse::<IpAddr>() else { continue };
            if !useful_ip(&ip) {
                continue;
            }
            let Ok(port) = p[5].parse::<u16>() else { continue };
            if cands.iter().any(|(t, i, pt)| t == p[7] && *i == ip && *pt == port) {
                continue;
            }
            cands.push((p[7].to_string(), ip, port));
        }
    }
    let (ufrag, pwd, fp) = match (ufrag, pwd, fp) {
        (Some(a), Some(b), Some(c)) if !a.is_empty() && !b.is_empty() => (a, b, c),
        _ => bail!("missing ICE/DTLS data"),
    };
    let mut out: Vec<u8> = Vec::new();
    let compact = ufrag.len() == 4
        && pwd.len() == 22
        && ufrag.bytes().chain(pwd.bytes()).all(|c| B62.contains(&c));
    if compact {
        let ids: Vec<u8> = ufrag.bytes().chain(pwd.bytes()).collect();
        out.push(1);
        out.extend_from_slice(&ids_to_bytes(&ids));
    } else {
        out.push(0);
        out.push(ufrag.len() as u8);
        out.extend_from_slice(ufrag.as_bytes());
        out.push(pwd.len() as u8);
        out.extend_from_slice(pwd.as_bytes());
    }
    out.extend_from_slice(&fp);
    for (typ, ip, port) in &cands {
        let mut t = cand_type_id(typ).unwrap();
        match ip {
            IpAddr::V6(a) => {
                t |= 0x10;
                out.push(t);
                out.extend_from_slice(&a.octets());
            }
            IpAddr::V4(a) => {
                out.push(t);
                out.extend_from_slice(&a.octets());
            }
        }
        out.extend_from_slice(&port.to_be_bytes());
    }
    let crc = crc16(&out);
    out.extend_from_slice(&crc);
    Ok(format!("{}-{}", kind, URL_SAFE_NO_PAD.encode(out)))
}

/// Rebuild a minimal data-channel-only SDP from a code.
pub fn unpack_code(code: &str, kind: char) -> Result<String> {
    let code: String = code.split_whitespace().collect();
    let prefix = format!("{kind}-");
    if !code.starts_with(&prefix) {
        bail!("that does not look like the right kind of code (expected one starting with {prefix})");
    }
    let body = code[prefix.len()..].trim_end_matches('=');
    let raw = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| anyhow!("code is damaged or cut off - copy the whole line again"))?;
    if raw.len() < 3 {
        bail!("code is damaged or cut off - copy the whole line again");
    }
    let (raw, crc) = raw.split_at(raw.len() - 2);
    if crc16(raw) != crc {
        bail!("code is damaged or cut off - copy the whole line again");
    }
    let short = || anyhow!("code is damaged or cut off - copy the whole line again");
    let mut i;
    let (ufrag, pwd);
    if raw[0] == 1 {
        if raw.len() < 21 {
            return Err(short());
        }
        let ids = String::from_utf8(bytes_to_ids(&raw[1..21]))?;
        i = 21;
        ufrag = ids[..4].to_string();
        pwd = ids[4..].to_string();
    } else {
        let l = *raw.get(1).ok_or_else(short)? as usize;
        ufrag = String::from_utf8(raw.get(2..2 + l).ok_or_else(short)?.to_vec())?;
        i = 2 + l;
        let l = *raw.get(i).ok_or_else(short)? as usize;
        pwd = String::from_utf8(raw.get(i + 1..i + 1 + l).ok_or_else(short)?.to_vec())?;
        i += 1 + l;
    }
    let fpb = raw.get(i..i + 32).ok_or_else(short)?;
    i += 32;
    let fp = fpb.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":");
    let mut lines = Vec::new();
    let mut idx = 0u32;
    let mut first_port = String::from("9");
    while i < raw.len() {
        let t = raw[i];
        i += 1;
        let v6 = t & 0x10 != 0;
        let typ = cand_type_name(t & 0x0f).ok_or_else(|| anyhow!("unknown candidate type"))?;
        let ln = if v6 { 16 } else { 4 };
        let ipb = raw.get(i..i + ln).ok_or_else(short)?;
        let ip: IpAddr = if v6 {
            let mut a = [0u8; 16];
            a.copy_from_slice(ipb);
            Ipv6Addr::from(a).into()
        } else {
            Ipv4Addr::new(ipb[0], ipb[1], ipb[2], ipb[3]).into()
        };
        i += ln;
        let pb = raw.get(i..i + 2).ok_or_else(short)?;
        let port = u16::from_be_bytes([pb[0], pb[1]]);
        i += 2;
        let tp: u32 = match typ {
            "host" => 126,
            "prflx" => 110,
            "srflx" => 100,
            _ => 0,
        };
        let prio = (tp << 24) | ((65535 - idx) << 8) | 255;
        if idx == 0 {
            first_port = port.to_string();
        }
        lines.push(format!("a=candidate:{idx} 1 udp {prio} {ip} {port} typ {typ}"));
        idx += 1;
    }
    let mut sdp: Vec<String> = vec![
        "v=0".into(),
        "o=- 1 1 IN IP4 0.0.0.0".into(),
        "s=-".into(),
        "t=0 0".into(),
        "a=group:BUNDLE 0".into(),
        "a=msid-semantic:WMS *".into(),
        format!("m=application {first_port} UDP/DTLS/SCTP webrtc-datachannel"),
        "c=IN IP4 0.0.0.0".into(),
        "a=mid:0".into(),
        "a=sctp-port:5000".into(),
        "a=max-message-size:65536".into(),
    ];
    sdp.extend(lines);
    sdp.push("a=end-of-candidates".into());
    sdp.push(format!("a=ice-ufrag:{ufrag}"));
    sdp.push(format!("a=ice-pwd:{pwd}"));
    sdp.push(format!("a=fingerprint:sha-256 {fp}"));
    sdp.push(if kind == 'O' { "a=setup:actpass".into() } else { "a=setup:active".into() });
    Ok(sdp.join("\r\n") + "\r\n")
}

/// Split an unpacked SDP into `(sdp_without_candidates, candidate_values)`.
/// Used by the guest to defer adding remote ICE candidates until after its own
/// answer is gathered and published, avoiding premature 7-request ICE pair failure.
pub fn split_sdp_candidates(sdp: &str) -> (String, Vec<String>) {
    let mut kept = Vec::new();
    let mut cands = Vec::new();
    for line in sdp.lines() {
        if let Some(val) = line.strip_prefix("a=candidate:") {
            cands.push(val.trim().to_string());
        } else if line != "a=end-of-candidates" {
            kept.push(line);
        }
    }
    (kept.join("\r\n") + "\r\n", cands)
}

/// `(ip, type)` of every candidate line in an SDP.
pub fn sdp_candidates(sdp: &str) -> Vec<(String, String)> {
    sdp.lines()
        .filter(|l| l.starts_with("a=candidate:"))
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p.len() >= 8).then(|| (p[4].to_string(), p[7].to_string()))
        })
        .collect()
}

fn routable(ip: &str, typ: &str) -> bool {
    if typ == "srflx" || typ == "relay" {
        return true;
    }
    match ip.parse::<IpAddr>() {
        Ok(a) => {
            if let IpAddr::V6(v6) = &a {
                let s = v6.segments();
                if s[0] == 0x2001 && s[1] == 0 {
                    return false;
                }
            }
            is_global(&a)
        }
        Err(_) => false,
    }
}

fn private_v4_net24(ip: &str) -> Option<[u8; 3]> {
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) if a.is_private() => {
            let o = a.octets();
            Some([o[0], o[1], o[2]])
        }
        _ => None,
    }
}

/// Concise, human-readable "why it probably failed" summary for UI display.
pub fn diagnose(local_sdp: &str, remote_sdp: &str, stun: bool) -> String {
    let mine = sdp_candidates(local_sdp);
    let theirs = sdp_candidates(remote_sdp);
    let public = |c: &[(String, String)]| c.iter().any(|(i, t)| routable(i, t) && t != "host");
    let (my_pub, their_pub) = (public(&mine), public(&theirs));
    let nets = |c: &[(String, String)]| {
        c.iter().filter_map(|(ip, _)| private_v4_net24(ip)).collect::<std::collections::HashSet<_>>()
    };
    let same_lan = nets(&mine).intersection(&nets(&theirs)).next().is_some();

    if !stun || !their_pub {
        if same_lan {
            return "Could not connect on the local network — allow SoundLane through Windows Firewall (Private & Public) on both PCs.".into();
        }
        return "Could not connect — STUN is disabled on one side, so only same-LAN or VPN connections work.".into();
    }
    if !(my_pub && their_pub) {
        return "Could not discover a public address via STUN — check Windows Firewall or try a shared VPN (Tailscale / Radmin VPN).".into();
    }
    "Could not connect peer-to-peer — allow SoundLane through Windows Firewall (Private & Public) on both PCs, or check for strict NAT / CGNAT.".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDP: &str = "v=0\r\na=ice-ufrag:AbC1\r\na=ice-pwd:0123456789abcdefghijkL\r\n\
a=fingerprint:sha-256 00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF\r\n\
a=candidate:1 1 udp 2130706431 192.168.1.20 50000 typ host\r\n\
a=candidate:2 1 udp 2130706431 127.0.0.1 50001 typ host\r\n\
a=candidate:3 1 udp 1694498815 84.1.2.3 50002 typ srflx\r\n\
a=candidate:4 1 tcp 1 192.168.1.20 9 typ host\r\n";

    #[test]
    fn roundtrip_compact() {
        let code = pack_code(SDP, 'O').unwrap();
        assert!(code.starts_with("O-"));
        let sdp = unpack_code(&code, 'O').unwrap();
        assert!(sdp.contains("a=ice-ufrag:AbC1"));
        assert!(sdp.contains("a=ice-pwd:0123456789abcdefghijkL"));
        assert!(sdp.contains("192.168.1.20 50000 typ host"));
        assert!(sdp.contains("84.1.2.3 50002 typ srflx"));
        assert!(!sdp.contains("127.0.0.1"));
        assert!(sdp.contains("a=setup:actpass"));
    }

    #[test]
    fn roundtrip_long_ids() {
        let sdp = SDP.replace("AbC1", "ABCDEFGHIJ").replace("0123456789abcdefghijkL", "x".repeat(24).as_str());
        let code = pack_code(&sdp, 'A').unwrap();
        let back = unpack_code(&code, 'A').unwrap();
        assert!(back.contains("a=ice-ufrag:ABCDEFGHIJ"));
        assert!(back.contains("a=setup:active"));
    }

    #[test]
    fn detects_damage_and_wrong_kind() {
        let code = pack_code(SDP, 'O').unwrap();
        assert!(unpack_code(&code, 'A').is_err());
        let cut = &code[..code.len() - 4];
        assert!(unpack_code(cut, 'O').is_err());
    }

    #[test]
    fn base62_roundtrip() {
        let ids = b"AbC10123456789abcdefghijkL";
        assert_eq!(bytes_to_ids(&ids_to_bytes(ids)), ids.to_vec());
    }

    #[test]
    fn ipv6_candidate() {
        let sdp = format!("{SDP}a=candidate:5 1 udp 1 2a02:aa:bb::1 4000 typ host\r\n");
        let code = pack_code(&sdp, 'O').unwrap();
        assert!(unpack_code(&code, 'O').unwrap().contains("2a02:aa:bb::1 4000"));
    }

    #[test]
    fn split_candidates_strips_for_deferred_ice() {
        let code = pack_code(SDP, 'O').unwrap();
        let unpacked = unpack_code(&code, 'O').unwrap();
        let (stripped, cands) = split_sdp_candidates(&unpacked);
        assert!(!stripped.contains("a=candidate:"));
        assert!(!stripped.contains("a=end-of-candidates"));
        assert!(stripped.contains("a=ice-ufrag:AbC1"));
        assert_eq!(cands.len(), 2);
        assert!(cands.iter().any(|c| c.contains("84.1.2.3 50002 typ srflx")));
    }

    #[test]
    fn diagnose_is_single_line_and_actionable() {
        let msg = diagnose(SDP, SDP, true);
        assert!(!msg.contains('\n'));
        assert!(msg.contains("Firewall"));
    }
}
