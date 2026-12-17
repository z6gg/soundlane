//! Thin helpers around webrtc-rs: building peer connections and the
//! "no signalling server" offer/answer dance.

use crate::api::NetOptions;
use crate::code::random_ice_credentials;
use anyhow::{bail, Result};
use bytes::Bytes;
use std::sync::Arc;
use std::time::Duration;
use webrtc::api::setting_engine::SettingEngine;
use webrtc::api::APIBuilder;
use webrtc::data_channel::data_channel_state::RTCDataChannelState;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice::mdns::MulticastDnsMode;
use webrtc::ice::network_type::NetworkType;
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::RTCPeerConnection;

/// Returns `true` only if the OS routing table has a global IPv6 path to the internet.
/// Connecting a UDP socket sends no packets; it only queries the local routing table.
/// Skipping `Udp6` on IPv4-only networks avoids webrtc-ice's 5 s IPv6 STUN gather timeout.
fn has_ipv6_route() -> bool {
    std::net::UdpSocket::bind("[::]:0")
        .and_then(|s| {
            s.connect("[2001:4860:4860::8888]:53")?;
            s.local_addr()
        })
        .map(|addr| match addr.ip() {
            std::net::IpAddr::V6(v6) => crate::code::useful_ip(&std::net::IpAddr::V6(v6)),
            std::net::IpAddr::V4(_) => false,
        })
        .unwrap_or(false)
}

/// An explicit empty list = NO ice servers at all (pure P2P).
pub async fn make_pc(net: &NetOptions) -> Result<Arc<RTCPeerConnection>> {
    let mut se = SettingEngine::default();
    let (ufrag, pwd) = random_ice_credentials();
    se.set_ice_credentials(ufrag, pwd);
    let mut net_types = vec![NetworkType::Udp4];
    if has_ipv6_route() {
        net_types.push(NetworkType::Udp6);
    }
    se.set_network_types(net_types);
    se.set_ice_multicast_dns_mode(MulticastDnsMode::Disabled);
    // keep ICE probing for ~2 min so slow copy/paste doesn't kill the attempt
    se.set_ice_timeouts(
        Some(Duration::from_secs(8)),
        Some(Duration::from_secs(120)),
        Some(Duration::from_secs(2)),
    );
    let api = APIBuilder::new().with_setting_engine(se).build();

    let mut servers = Vec::new();
    if let Some(stun) = &net.stun {
        servers.push(RTCIceServer { urls: vec![stun.clone()], ..Default::default() });
    }
    if let Some(turn) = &net.turn {
        let parts: Vec<&str> = turn.split(',').map(|s| s.trim()).collect();
        if parts.len() != 3 {
            bail!("--turn needs \"url,username,password\"");
        }
        servers.push(RTCIceServer {
            urls: parts[0].split('|').map(|u| u.trim().to_string()).collect(),
            username: parts[1].to_string(),
            credential: parts[2].to_string(),
        });
    }
    let cfg = RTCConfiguration { ice_servers: servers, ..Default::default() };
    Ok(Arc::new(api.new_peer_connection(cfg).await?))
}

/// Wait until ICE gathering finished and return the complete local SDP.
pub async fn gathered_local_sdp(
    pc: &RTCPeerConnection,
    desc: webrtc::peer_connection::sdp::session_description::RTCSessionDescription,
) -> Result<String> {
    let mut done = pc.gathering_complete_promise().await;
    pc.set_local_description(desc).await?;
    let _ = tokio::time::timeout(Duration::from_secs(15), done.recv()).await;
    match pc.local_description().await {
        Some(d) => Ok(d.sdp),
        None => bail!("no local description"),
    }
}

/// Fire-and-forget text send; ignores errors like the Python `try/except: pass`.
pub async fn send_text(dc: &Arc<RTCDataChannel>, text: String) {
    if dc.ready_state() == RTCDataChannelState::Open {
        let _ = dc.send_text(text).await;
    }
}

/// Send a binary audio/control frame unless the channel is closed or backed up.
pub async fn send_audio(dc: &Arc<RTCDataChannel>, msg: &[u8]) {
    if dc.ready_state() == RTCDataChannelState::Open
        && dc.buffered_amount().await < crate::protocol::AUDIO_BUF_LIMIT
    {
        let _ = dc.send(&Bytes::copy_from_slice(msg)).await;
    }
}

pub async fn send_raw(dc: &Arc<RTCDataChannel>, msg: &[u8]) {
    if dc.ready_state() == RTCDataChannelState::Open {
        let _ = dc.send(&Bytes::copy_from_slice(msg)).await;
    }
}
