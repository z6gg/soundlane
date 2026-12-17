//! A fake core with the exact same API ([`CoreHandle`], [`Command`], [`Event`]).
//!
//! It never touches the network or the sound card; it answers commands with
//! plausible dummy events. Frontend authors (gui / cli) build and demo against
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
    let mut peers: Vec<MockPeer> = Vec::new();
    let mut invites = 0u32;
    let mut room_code: Option<String> = None;
    let mut code_gen = 0usize;
    let mut last_tick = Instant::now();
    let mut last_level = Instant::now();
    let start = Instant::now();
    let mut ticks = 0u32;
    let mut track_idx = 0usize;
    let mut broadcast_muted = false;
    const FRIENDS: [&str; 3] = ["alice", "bob", "carol"];
    const MOCK_CODES: [&str; 3] = ["K7M-4QP", "R9X-2NB", "W4H-8TV"];
    loop {
        match rx.recv_timeout(Duration::from_millis(45)) {
            Ok(cmd) => match cmd {
                Command::Quit => break,
                Command::Host(o) => {
                    role = Some(Role::Host);
                    let app = match &o.source {
                        Source::App(a) => a.clone(),
                        Source::Device(d) => format!("device {d}"),
                    };
                    broadcast_muted = false;
                    ev.emit(Event::RoleChanged(Role::Host));
                    ev.emit(Event::Hosting { app, delay_ms: 400, monitored: o.monitor, note: None });
                    ev.emit(Event::NowPlaying(Some(fake_track(track_idx))));
                    if o.net.signal.is_some() {
                        let code = MOCK_CODES[code_gen % MOCK_CODES.len()].to_string();
                        room_code = Some(code.clone());
                        ev.emit(Event::RoomCode { code, locked: false });
                    }
                }
                Command::SetRoomLocked(locked) => {
                    if let Some(code) = &room_code {
                        ev.emit(Event::RoomCode { code: code.clone(), locked });
                    } else {
                        ev.error("signalling is not enabled for this room".into());
                    }
                }
                Command::RegenerateRoomCode => {
                    code_gen += 1;
                    let code = MOCK_CODES[code_gen % MOCK_CODES.len()].to_string();
                    room_code = Some(code.clone());
                    ev.emit(Event::RoomCode { code, locked: false });
                }
                Command::Join { invite, options: _ } => {
                    role = Some(Role::Guest);
                    if crate::signal::is_manual_invite(&invite) {
                        ev.emit(Event::AnswerReady { code: "A-MOCKANSWERCODE".into() });
                    }
                    ev.emit(Event::Connected { app: "spotify.exe".into() });
                    ev.emit(Event::RoleChanged(Role::Guest));
                    ev.emit(Event::NowPlaying(Some(fake_track(track_idx))));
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
                Command::SwitchSource(src) => {
                    let app = match src {
                        Source::App(a) => a,
                        Source::Device(d) => format!("device {d}"),
                    };
                    track_idx = track_idx.wrapping_add(1);
                    ev.emit(Event::SourceChanged { app });
                    ev.emit(Event::NowPlaying(Some(fake_track(track_idx))));
                }
                Command::SetBroadcastMuted(muted) => {
                    broadcast_muted = muted;
                    ev.emit(Event::BroadcastMuted(muted));
                    if muted {
                        ev.emit(Event::AudioLevel(0.0));
                    }
                }
                Command::Status => ev.emit(Event::Latency(fake_latency(ticks))),
                Command::ListApps => ev.emit(Event::Apps(vec![
                    "spotify.exe".into(),
                    "chrome.exe".into(),
                    "discord.exe".into(),
                    "firefox".into(),
                ])),
                Command::CheckForUpdates => {
                    ev.emit(Event::Update(UpdateStatus::Checking));
                    ev.emit(Event::Update(UpdateStatus::Available(UpdateInfo {
                        current_version: crate::VERSION.into(),
                        latest_version: "v0.9.0-mock".into(),
                        asset_name: "soundlane-gui-windows-x64.exe".into(),
                        download_url: "https://example.invalid/mock".into(),
                        checksum_url: None,
                        release_url: "https://github.com/z6gg/soundlane/releases".into(),
                        size_bytes: Some(10_485_760),
                        notes: "Mock update preview.".into(),
                    })));
                }
                Command::InstallUpdate(info) => {
                    ev.emit(Event::Update(UpdateStatus::Downloading {
                        downloaded: 5_242_880,
                        total: Some(10_485_760),
                        percent: 50,
                    }));
                    std::thread::sleep(Duration::from_millis(250));
                    ev.emit(Event::Update(UpdateStatus::Installing));
                    std::thread::sleep(Duration::from_millis(250));
                    ev.emit(Event::Update(UpdateStatus::ReadyToRestart {
                        version: info.latest_version,
                    }));
                }
                Command::PlayPause => ev.emit(Event::MediaResult { ok: true, message: "toggled (mock)".into() }),
                Command::NextTrack => {
                    track_idx = track_idx.wrapping_add(1);
                    ev.emit(Event::NowPlaying(Some(fake_track(track_idx))));
                    ev.emit(Event::MediaResult { ok: true, message: "next track (mock)".into() });
                }
                Command::PrevTrack => {
                    track_idx = track_idx.wrapping_add(2);
                    ev.emit(Event::NowPlaying(Some(fake_track(track_idx))));
                    ev.emit(Event::MediaResult { ok: true, message: "previous track (mock)".into() });
                }
                _ => {}
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if role.is_some() && last_level.elapsed() >= Duration::from_millis(45) {
            last_level = Instant::now();
            if broadcast_muted && role == Some(Role::Host) {
                ev.emit(Event::AudioLevel(0.0));
            } else {
                let t = start.elapsed().as_secs_f32();
                // Organic mock music pulse (kick + melody contour)
                let beat = ((t * 2.1).sin().max(0.0)).powf(1.8);
                let melody = 0.5 + 0.5 * (t * 5.7).sin();
                let shimmer = 0.5 + 0.5 * (t * 11.3).cos();
                let level = (0.14 + 0.52 * beat + 0.22 * melody + 0.12 * shimmer).clamp(0.0, 1.0);
                ev.emit(Event::AudioLevel(level));
            }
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

fn fake_track(idx: usize) -> TrackInfo {
    const TRACKS: [(&str, &str, [u8; 3], [u8; 3]); 3] = [
        ("Midnight City", "M83", [28, 16, 68], [204, 255, 0]),
        ("Blinding Lights", "The Weeknd", [92, 12, 36], [255, 168, 40]),
        ("Instant Crush", "Daft Punk", [18, 42, 66], [80, 210, 255]),
    ];
    let (title, artist, c0, c1) = TRACKS[idx % TRACKS.len()];
    let img = image::RgbImage::from_fn(96, 96, |x, y| {
        let t = ((x + y) as f32 / 192.0).clamp(0.0, 1.0);
        let r = (c0[0] as f32 * (1.0 - t) + c1[0] as f32 * t) as u8;
        let g = (c0[1] as f32 * (1.0 - t) + c1[1] as f32 * t) as u8;
        let b = (c0[2] as f32 * (1.0 - t) + c1[2] as f32 * t) as u8;
        image::Rgb([r, g, b])
    });
    let mut jpeg = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80);
    let art = enc.encode_image(&img).ok().map(|_| jpeg);
    TrackInfo { title: title.into(), artist: artist.into(), art }
}
