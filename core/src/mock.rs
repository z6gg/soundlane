//! A fake core with the exact same API ([`CoreHandle`], [`Command`], [`Event`]).
//!
//! It never touches the network or the sound card; it answers commands with
//! plausible dummy events. Frontend authors (tui / gui) build and demo against
//! `soundlane_core::mock::spawn()` first, then swap in `soundlane_core::spawn()`.

use crate::api::*;
use crate::{CoreHandle, Emitter};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn spawn() -> CoreHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
    let (ev_tx, ev_rx) = mpsc::channel::<Event>();
    std::thread::Builder::new()
        .name("soundlane-mock".into())
        .spawn(move || run(cmd_rx, Emitter(ev_tx)))
        .expect("mock thread");
    CoreHandle::from_channels(cmd_tx, ev_rx)
}

struct MockPeer {
    id: u32,
    name: &'static str,
    stream: bool,
    media: bool,
}

fn run(rx: mpsc::Receiver<Command>, ev: Emitter) {
    let mut role: Option<Role> = None;
    let mut name = String::from("me");
    let mut peers: Vec<MockPeer> = Vec::new();
    let mut invites = 0u32;
    let mut last_tick = Instant::now();
    let mut ticks = 0u32;
    const FRIENDS: [&str; 3] = ["alice", "bob", "carol"];
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(cmd) => match cmd {
                Command::Quit => break,
                Command::Host(o) => {
                    name = o.name.clone();
                    role = Some(Role::Host);
                    let app = match &o.source {
                        Source::App(a) => a.clone(),
                        Source::Device(d) => format!("device {d}"),
                    };
                    ev.emit(Event::RoleChanged(Role::Host));
                    ev.emit(Event::Hosting { app, delay_ms: 400, monitored: true, note: None });
                }
                Command::Join { options, .. } => {
                    name = options.name.clone();
                    role = Some(Role::Guest);
                    ev.emit(Event::AnswerReady { code: "A-MOCKANSWERCODE".into() });
                    ev.emit(Event::Connected { app: "spotify.exe".into() });
                    ev.emit(Event::RoleChanged(Role::Guest));
                    ev.emit(Event::ChatMessage { from: "host".into(), text: "welcome (mock)".into(), own: false });
                }
                Command::NewInvite => {
                    invites += 1;
                    ev.emit(Event::InviteReady { code: format!("O-MOCKINVITECODE{invites}"), stun: false });
                }
                Command::SubmitAnswer(code) if !code.trim().is_empty() => {
                    let id = peers.len() as u32 + 1;
                    let n = FRIENDS[(id as usize - 1) % FRIENDS.len()];
                    peers.push(MockPeer { id, name: n, stream: false, media: false });
                    ev.emit(Event::PeerJoined { id, name: n.into() });
                }
                Command::SendChat(t) => {
                    ev.emit(Event::ChatMessage { from: name.clone(), text: t.clone(), own: true });
                    if let Some(p) = peers.first() {
                        ev.emit(Event::ChatMessage { from: p.name.into(), text: format!("echo: {t}"), own: false });
                    }
                }
                Command::ListPeers => ev.emit(Event::Peers(
                    peers
                        .iter()
                        .map(|p| PeerInfo {
                            id: p.id,
                            name: p.name.into(),
                            state: "connected".into(),
                            can_stream: p.stream,
                            can_media: p.media,
                        })
                        .collect(),
                )),
                Command::Kick(id) => {
                    if let Some(i) = peers.iter().position(|p| p.id == id) {
                        let p = peers.remove(i);
                        ev.emit(Event::PeerLeft { id, name: p.name.into(), reason: "kicked".into() });
                    }
                }
                Command::Allow { peer, permission } | Command::Deny { peer, permission } => {
                    // (allow and deny share a shape; the mock just reports the state it set)
                    let _ = (peer, permission);
                    ev.emit(Event::Info("permissions updated (mock)".into()));
                }
                Command::Handoff(id) => {
                    ev.emit(Event::HandoffStatus(format!("asking peer {id} to become the party host ...")));
                    std::thread::sleep(Duration::from_millis(500));
                    ev.emit(Event::HandoffStatus("handoff done (mock)".into()));
                    role = Some(Role::Guest);
                    ev.emit(Event::RoleChanged(Role::Guest));
                }
                Command::Status => ev.emit(Event::Latency(fake_latency(ticks))),
                Command::ListApps => ev.emit(Event::Apps(vec!["spotify.exe".into(), "firefox".into()])),
                Command::PlayPause => ev.emit(Event::MediaResult { ok: true, message: "toggled (mock)".into() }),
                Command::NextTrack => ev.emit(Event::MediaResult { ok: true, message: "next track (mock)".into() }),
                Command::PrevTrack => ev.emit(Event::MediaResult { ok: true, message: "previous track (mock)".into() }),
                _ => {}
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if last_tick.elapsed() >= Duration::from_secs(1) {
            last_tick = Instant::now();
            ticks += 1;
            if role == Some(Role::Guest) {
                ev.emit(Event::Latency(fake_latency(ticks)));
            }
        }
    }
    ev.emit(Event::Ended { reason: "bye".into() });
}

fn fake_latency(t: u32) -> LatencyInfo {
    LatencyInfo {
        app: "spotify.exe".into(),
        delay_ms: 400,
        trim_ms: 0,
        rtt_ms: Some(20.0 + (t % 5) as f64),
        offset_ms: Some(1234.5),
        sync_error_ms: ((t % 3) as f64 - 1.0) * 0.4,
        buffered_ms: 395.0,
        resyncs: 0,
        gaps: 0,
        frames: t as u64 * 50,
    }
}
